use unicode_segmentation::UnicodeSegmentation;

use crate::{
    config::CommentEditorMode,
    review::{CommentKind, MAX_COMMENT_CHARS},
    text,
};

const MAX_UNDO: usize = 64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VimMode {
    Insert,
    Normal,
    Visual { linewise: bool },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EditorOutcome {
    Continue,
    Save,
    Cancel,
    OpenExternalEditor,
    DismissHint,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum VimOp {
    Delete,
    Change,
    Yank,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum VimPending {
    G,
    Z,
    Find { forward: bool, till: bool },
    Replace,
    Operator(VimOp),
    OpTextObject { op: VimOp, around: bool },
    OpFind { op: VimOp, forward: bool, till: bool },
    VisualTextObject { around: bool },
}

#[derive(Clone, Debug)]
struct Snapshot {
    text: String,
    cursor: usize,
}

#[derive(Clone, Debug)]
pub struct WrappedRow {
    pub text: String,
    pub byte_start: usize,
    pub byte_end: usize,
}

#[derive(Clone, Debug)]
pub struct CommentEditor {
    pub text: String,
    pub cursor: usize,
    pub kind: CommentKind,
    pub mode_config: CommentEditorMode,
    pub vim_mode: VimMode,
    pub preferred_col: Option<usize>,
    pub visual_anchor: Option<usize>,
    pub kill_ring: String,
    pub scroll_top: usize,
    pub dirty: bool,
    pub confirm_discard: bool,
    pub limit_hit: bool,
    undo_stack: Vec<Snapshot>,
    redo_stack: Vec<Snapshot>,
    pending: Option<VimPending>,
    count: Option<usize>,
    last_find: Option<(char, bool, bool)>,
}

impl CommentEditor {
    pub fn new(initial: String, kind: CommentKind, mode_config: CommentEditorMode) -> Self {
        let truncated: String = initial.chars().take(MAX_COMMENT_CHARS).collect();
        let cursor = truncated.len();
        Self {
            text: truncated,
            cursor,
            kind,
            mode_config,
            vim_mode: VimMode::Insert,
            preferred_col: None,
            visual_anchor: None,
            kill_ring: String::new(),
            scroll_top: 0,
            dirty: false,
            confirm_discard: false,
            limit_hit: false,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            pending: None,
            count: None,
            last_find: None,
        }
    }

    pub fn char_count(&self) -> usize {
        self.text.chars().count()
    }

    pub fn mode_badge(&self) -> Option<&'static str> {
        if self.mode_config != CommentEditorMode::Vim {
            return None;
        }
        Some(match self.vim_mode {
            VimMode::Insert => "INSERT",
            VimMode::Normal => "NORMAL",
            VimMode::Visual { linewise: false } => "VISUAL",
            VimMode::Visual { linewise: true } => "V-LINE",
        })
    }

    pub fn replace_from_external(&mut self, content: String) {
        self.push_undo();
        let clean = content.replace("\r\n", "\n").replace('\r', "\n");
        let truncated: String = clean.chars().take(MAX_COMMENT_CHARS).collect();
        self.limit_hit = clean.chars().count() > MAX_COMMENT_CHARS;
        self.text = truncated;
        // A replacement has no relationship to the previous selection or pending motion.
        self.visual_anchor = None;
        self.pending = None;
        self.count = None;
        self.vim_mode = VimMode::Insert;
        self.scroll_top = 0;
        self.cursor = self.text.len();
        self.preferred_col = None;
        self.dirty = true;
        self.confirm_discard = false;
    }

    pub fn paste(&mut self, pasted: &str) {
        let clean = pasted.replace("\r\n", "\n").replace('\r', "\n");
        if clean.is_empty() {
            return;
        }
        self.confirm_discard = false;
        self.push_undo();
        if self.mode_config == CommentEditorMode::Vim
            && matches!(self.vim_mode, VimMode::Visual { .. })
        {
            self.delete_visual_selection();
            self.vim_mode = VimMode::Insert;
        }
        self.insert_str_raw(&clean);
    }

    pub fn handle_key(&mut self, key: &str, viewport_width: usize, viewport_height: usize) -> EditorOutcome {
        self.limit_hit = false;
        // Common kind cycling & save/external editor shortcuts
        if key == "Ctrl-s" || key == "Alt-Enter" {
            return EditorOutcome::Save;
        }
        if key == "Ctrl-g" {
            return EditorOutcome::OpenExternalEditor;
        }
        if key == "Ctrl-x" {
            return EditorOutcome::DismissHint;
        }
        if key == "BackTab" {
            self.kind = self.kind.cycle();
            self.dirty = true;
            self.confirm_discard = false;
            return EditorOutcome::Continue;
        }
        if let Some(rest) = key.strip_prefix("Alt-")
            && rest.len() == 1
            && let Some(kind) = CommentKind::from_digit(rest.chars().next().unwrap())
        {
            self.dirty |= self.kind != kind;
            self.kind = kind;
            self.confirm_discard = false;
            return EditorOutcome::Continue;
        }

        match self.mode_config {
            CommentEditorMode::Emacs => self.handle_emacs(key, viewport_width, viewport_height),
            CommentEditorMode::Vim => match self.vim_mode {
                VimMode::Insert => self.handle_vim_insert(key, viewport_width, viewport_height),
                VimMode::Normal => self.handle_vim_normal(key, viewport_width, viewport_height),
                VimMode::Visual { linewise } => {
                    self.handle_vim_visual(key, linewise, viewport_width, viewport_height)
                }
            },
        }
    }

    fn try_cancel(&mut self) -> EditorOutcome {
        if !self.dirty || self.confirm_discard {
            EditorOutcome::Cancel
        } else {
            self.confirm_discard = true;
            EditorOutcome::Continue
        }
    }

    fn handle_emacs(&mut self, key: &str, _width: usize, height: usize) -> EditorOutcome {
        if key == "Esc" {
            return self.try_cancel();
        }
        if key == "Ctrl-c" {
            return EditorOutcome::Cancel;
        }
        self.confirm_discard = false;

        match key {
            "Enter" | "Ctrl-j" => {
                self.push_undo();
                self.insert_str_raw("\n");
            }
            "Ctrl-o" => {
                self.push_undo();
                let pos = self.cursor;
                self.insert_str_raw("\n");
                self.cursor = pos;
            }
            "Ctrl-f" | "Right" => self.move_right(1),
            "Ctrl-b" | "Left" => self.move_left(1),
            "Ctrl-n" | "Down" => self.move_vertical(1),
            "Ctrl-p" | "Up" => self.move_vertical(-1),
            "Ctrl-a" | "Home" => self.move_line_start(),
            "Ctrl-e" | "End" => self.move_line_end(),
            "Alt-f" | "Ctrl-Right" | "Alt-Right" => self.move_word_forward_emacs(),
            "Alt-b" | "Ctrl-Left" | "Alt-Left" => self.move_word_backward(),
            "Alt-<" => {
                self.cursor = 0;
                self.preferred_col = None;
            }
            "Alt->" => {
                self.cursor = self.text.len();
                self.preferred_col = None;
            }
            "PageUp" => self.move_vertical(-(height.max(1) as isize)),
            "PageDown" => self.move_vertical(height.max(1) as isize),
            "Backspace" | "Ctrl-h" => self.backspace(),
            "Delete" | "Ctrl-d" => self.delete_forward(),
            "Ctrl-k" => self.kill_to_line_end(),
            "Ctrl-u" => self.kill_to_line_start(),
            "Ctrl-w" | "Alt-Backspace" => self.kill_word_backward(),
            "Alt-d" | "Alt-Delete" => self.kill_word_forward(),
            "Ctrl-y" => self.yank_kill_ring(),
            "Ctrl-t" => self.transpose_chars(),
            "Alt-u" => self.transform_word_case(CaseOp::Upper),
            "Alt-l" => self.transform_word_case(CaseOp::Lower),
            "Alt-c" => self.transform_word_case(CaseOp::Capitalize),
            "Ctrl-_" | "Ctrl-/" | "Ctrl-z" => self.undo(),
            "Alt-z" | "Ctrl-r" => self.redo(),
            "Tab" => {
                self.push_undo();
                self.insert_str_raw("  ");
            }
            "Space" => {
                self.push_undo();
                self.insert_str_raw(" ");
            }
            key if key.chars().count() == 1 => {
                self.push_undo();
                self.insert_str_raw(key);
            }
            _ => {}
        }
        EditorOutcome::Continue
    }

    fn handle_vim_insert(&mut self, key: &str, _width: usize, height: usize) -> EditorOutcome {
        if key == "Esc" || key == "Ctrl-[" {
            self.vim_mode = VimMode::Normal;
            self.pending = None;
            self.count = None;
            self.confirm_discard = false;
            // Vim steps back one grapheme when leaving insert if not at line start
            let line_start = self.current_line_start();
            if self.cursor > line_start {
                self.cursor = self.prev_grapheme(self.cursor);
            }
            self.preferred_col = None;
            return EditorOutcome::Continue;
        }
        if key == "Ctrl-c" {
            return EditorOutcome::Cancel;
        }
        self.confirm_discard = false;
        match key {
            "Enter" | "Ctrl-j" => {
                self.push_undo();
                self.insert_str_raw("\n");
            }
            "Ctrl-a" | "Home" => self.move_line_start(),
            "Ctrl-e" | "End" => self.move_line_end(),
            "Ctrl-f" | "Right" => self.move_right(1),
            "Ctrl-b" | "Left" => self.move_left(1),
            "Ctrl-n" | "Down" => self.move_vertical(1),
            "Ctrl-p" | "Up" => self.move_vertical(-1),
            "Alt-f" | "Ctrl-Right" | "Alt-Right" => self.move_word_forward_emacs(),
            "Alt-b" | "Ctrl-Left" | "Alt-Left" => self.move_word_backward(),
            "PageUp" => self.move_vertical(-(height.max(1) as isize)),
            "PageDown" => self.move_vertical(height.max(1) as isize),
            "Backspace" | "Ctrl-h" => self.backspace(),
            "Delete" | "Ctrl-d" => self.delete_forward(),
            "Ctrl-w" | "Alt-Backspace" => self.kill_word_backward(),
            "Ctrl-u" => self.kill_to_line_start(),
            "Ctrl-k" => self.kill_to_line_end(),
            "Tab" => {
                self.push_undo();
                self.insert_str_raw("  ");
            }
            "Space" => {
                self.push_undo();
                self.insert_str_raw(" ");
            }
            key if key.chars().count() == 1 => {
                self.push_undo();
                self.insert_str_raw(key);
            }
            _ => {}
        }
        EditorOutcome::Continue
    }

    fn handle_vim_normal(&mut self, key: &str, width: usize, height: usize) -> EditorOutcome {
        if key == "Ctrl-c" {
            return EditorOutcome::Cancel;
        }
        if key == "Esc" {
            if self.pending.is_some() || self.count.is_some() {
                self.pending = None;
                self.count = None;
                return EditorOutcome::Continue;
            }
            return self.try_cancel();
        }

        // Handle pending multi-key sequences first
        if let Some(pending) = self.pending.take() {
            return self.handle_vim_pending(pending, key, width);
        }

        // Accumulate numeric count
        if key.len() == 1 {
            let b = key.as_bytes()[0];
            if (b'1'..=b'9').contains(&b) || (b == b'0' && self.count.is_some()) {
                let d = usize::from(b - b'0');
                let next = self.count.unwrap_or(0).saturating_mul(10).saturating_add(d);
                self.count = Some(next.min(999));
                return EditorOutcome::Continue;
            }
        }

        let count = self.count.take().unwrap_or(1);
        self.confirm_discard = false;

        match key {
            "q" => return self.try_cancel(),
            "h" | "Left" => {
                for _ in 0..count {
                    let start = self.current_line_start();
                    if self.cursor > start {
                        self.cursor = self.prev_grapheme(self.cursor);
                    }
                }
                self.preferred_col = None;
            }
            "l" | "Right" => {
                for _ in 0..count {
                    let end = self.current_line_end();
                    if self.cursor < end {
                        let next = self.next_grapheme(self.cursor);
                        if next < end {
                            self.cursor = next;
                        }
                    }
                }
                self.preferred_col = None;
            }
            "j" | "Down" => {
                self.move_vertical(count as isize);
                self.clamp_normal_cursor();
            }
            "k" | "Up" => {
                self.move_vertical(-(count as isize));
                self.clamp_normal_cursor();
            }
            "0" | "Home" => {
                self.move_line_start();
            }
            "^" => self.move_first_non_blank(),
            "$" | "End" => {
                self.move_line_end();
                self.clamp_normal_cursor();
            }
            "w" => {
                for _ in 0..count {
                    self.cursor = self.vim_word_forward(self.cursor, false);
                }
                self.preferred_col = None;
            }
            "W" => {
                for _ in 0..count {
                    self.cursor = self.vim_word_forward(self.cursor, true);
                }
                self.preferred_col = None;
            }
            "b" => {
                for _ in 0..count {
                    self.cursor = self.vim_word_backward(self.cursor, false);
                }
                self.preferred_col = None;
            }
            "B" => {
                for _ in 0..count {
                    self.cursor = self.vim_word_backward(self.cursor, true);
                }
                self.preferred_col = None;
            }
            "e" => {
                for _ in 0..count {
                    self.cursor = self.vim_word_end(self.cursor, false);
                }
                self.preferred_col = None;
            }
            "E" => {
                for _ in 0..count {
                    self.cursor = self.vim_word_end(self.cursor, true);
                }
                self.preferred_col = None;
            }
            "G" => {
                let last_start = self.text.rfind('\n').map_or(0, |i| i + 1);
                self.cursor = last_start;
                self.preferred_col = None;
            }
            "%" => self.jump_matching_bracket(),
            ";" => {
                if let Some((ch, fwd, till)) = self.last_find {
                    for _ in 0..count {
                        self.find_char_in_line(ch, fwd, till);
                    }
                }
            }
            "," => {
                if let Some((ch, fwd, till)) = self.last_find {
                    for _ in 0..count {
                        self.find_char_in_line(ch, !fwd, till);
                    }
                }
            }
            "g" => self.pending = Some(VimPending::G),
            "Z" => self.pending = Some(VimPending::Z),
            "f" => self.pending = Some(VimPending::Find { forward: true, till: false }),
            "F" => self.pending = Some(VimPending::Find { forward: false, till: false }),
            "t" => self.pending = Some(VimPending::Find { forward: true, till: true }),
            "T" => self.pending = Some(VimPending::Find { forward: false, till: true }),
            "r" => self.pending = Some(VimPending::Replace),
            "d" => self.pending = Some(VimPending::Operator(VimOp::Delete)),
            "c" => self.pending = Some(VimPending::Operator(VimOp::Change)),
            "y" => self.pending = Some(VimPending::Operator(VimOp::Yank)),
            "i" => self.vim_mode = VimMode::Insert,
            "I" => {
                self.move_first_non_blank();
                self.vim_mode = VimMode::Insert;
            }
            "a" => {
                let end = self.current_line_end();
                if self.cursor < end {
                    self.cursor = self.next_grapheme(self.cursor);
                }
                self.vim_mode = VimMode::Insert;
            }
            "A" => {
                self.move_line_end();
                self.vim_mode = VimMode::Insert;
            }
            "o" => {
                self.push_undo();
                self.move_line_end();
                self.insert_str_raw("\n");
                self.vim_mode = VimMode::Insert;
            }
            "O" => {
                self.push_undo();
                self.move_line_start();
                let pos = self.cursor;
                self.insert_str_raw("\n");
                self.cursor = pos;
                self.vim_mode = VimMode::Insert;
            }
            "s" => {
                self.push_undo();
                let end = self.current_line_end();
                if self.cursor < end {
                    let next = self.next_grapheme(self.cursor);
                    self.kill_ring = self.text[self.cursor..next].to_owned();
                    self.text.replace_range(self.cursor..next, "");
                    self.dirty = true;
                }
                self.vim_mode = VimMode::Insert;
            }
            "S" => {
                self.push_undo();
                let start = self.current_line_start();
                let end = self.current_line_end();
                self.kill_ring = self.text[start..end].to_owned();
                self.text.replace_range(start..end, "");
                self.cursor = start;
                self.dirty = true;
                self.vim_mode = VimMode::Insert;
            }
            "x" => {
                self.push_undo();
                let mut removed = String::new();
                for _ in 0..count {
                    let end = self.current_line_end();
                    if self.cursor < end {
                        let next = self.next_grapheme(self.cursor);
                        removed.push_str(&self.text[self.cursor..next]);
                        self.text.replace_range(self.cursor..next, "");
                        self.dirty = true;
                    }
                }
                if !removed.is_empty() {
                    self.kill_ring = removed;
                }
                self.clamp_normal_cursor();
            }
            "X" => {
                self.push_undo();
                let mut removed = String::new();
                for _ in 0..count {
                    let start = self.current_line_start();
                    if self.cursor > start {
                        let prev = self.prev_grapheme(self.cursor);
                        removed.insert_str(0, &self.text[prev..self.cursor]);
                        self.text.replace_range(prev..self.cursor, "");
                        self.cursor = prev;
                        self.dirty = true;
                    }
                }
                if !removed.is_empty() {
                    self.kill_ring = removed;
                }
            }
            "D" => {
                self.kill_to_line_end();
                self.clamp_normal_cursor();
            }
            "C" => {
                self.kill_to_line_end();
                self.vim_mode = VimMode::Insert;
            }
            "Y" => {
                let start = self.current_line_start();
                let end = self.current_line_end();
                self.kill_ring = format!("{}\n", &self.text[start..end]);
            }
            "J" => self.join_next_line(),
            "~" => {
                let end = self.current_line_end();
                if self.cursor < end {
                    self.push_undo();
                    let next = self.next_grapheme(self.cursor);
                    let toggled = toggle_case(&self.text[self.cursor..next]);
                    self.text.replace_range(self.cursor..next, &toggled);
                    self.cursor = self.cursor + toggled.len();
                    self.clamp_normal_cursor();
                    self.dirty = true;
                }
            }
            "p" => self.vim_paste(false),
            "P" => self.vim_paste(true),
            "v" => {
                self.visual_anchor = Some(self.cursor);
                self.vim_mode = VimMode::Visual { linewise: false };
            }
            "V" => {
                self.visual_anchor = Some(self.cursor);
                self.vim_mode = VimMode::Visual { linewise: true };
            }
            "u" => {
                self.undo();
                self.clamp_normal_cursor();
            }
            "Ctrl-r" => {
                self.redo();
                self.clamp_normal_cursor();
            }
            "PageUp" => {
                self.move_vertical(-(height.max(1) as isize));
                self.clamp_normal_cursor();
            }
            "PageDown" => {
                self.move_vertical(height.max(1) as isize);
                self.clamp_normal_cursor();
            }
            _ => {}
        }
        EditorOutcome::Continue
    }

    fn handle_vim_pending(&mut self, pending: VimPending, key: &str, width: usize) -> EditorOutcome {
        match pending {
            VimPending::G => match key {
                "g" => {
                    self.cursor = 0;
                    self.preferred_col = None;
                }
                "j" => self.move_visual_vertical(1, width),
                "k" => self.move_visual_vertical(-1, width),
                _ => {}
            },
            VimPending::Z => match key {
                "Z" => return EditorOutcome::Save,
                "Q" => return EditorOutcome::Cancel,
                _ => {}
            },
            VimPending::Find { forward, till } => {
                if let Some(ch) = single_char(key) {
                    self.last_find = Some((ch, forward, till));
                    self.find_char_in_line(ch, forward, till);
                }
            }
            VimPending::Replace => {
                if let Some(ch) = single_char(key) {
                    let end = self.current_line_end();
                    if self.cursor < end {
                        self.push_undo();
                        let next = self.next_grapheme(self.cursor);
                        let mut buf = [0u8; 4];
                        let rep = ch.encode_utf8(&mut buf);
                        self.text.replace_range(self.cursor..next, rep);
                        self.dirty = true;
                    }
                }
            }
            VimPending::Operator(op) => match key {
                "d" if op == VimOp::Delete => self.apply_line_op(op),
                "c" if op == VimOp::Change => self.apply_line_op(op),
                "y" if op == VimOp::Yank => self.apply_line_op(op),
                "i" => self.pending = Some(VimPending::OpTextObject { op, around: false }),
                "a" => self.pending = Some(VimPending::OpTextObject { op, around: true }),
                "f" => {
                    self.pending = Some(VimPending::OpFind {
                        op,
                        forward: true,
                        till: false,
                    });
                }
                "F" => {
                    self.pending = Some(VimPending::OpFind {
                        op,
                        forward: false,
                        till: false,
                    });
                }
                "t" => {
                    self.pending = Some(VimPending::OpFind {
                        op,
                        forward: true,
                        till: true,
                    });
                }
                "T" => {
                    self.pending = Some(VimPending::OpFind {
                        op,
                        forward: false,
                        till: true,
                    });
                }
                motion => {
                    if let Some((start, end)) = self.motion_range(motion) {
                        self.apply_range_op(op, start, end);
                    }
                }
            },
            VimPending::OpTextObject { op, around } => {
                if let Some(ch) = single_char(key)
                    && let Some((start, end)) = self.text_object_range(ch, around)
                {
                    self.apply_range_op(op, start, end);
                }
            }
            VimPending::OpFind { op, forward, till } => {
                if let Some(ch) = single_char(key) {
                    let orig = self.cursor;
                    if self.find_char_in_line(ch, forward, till) {
                        let (start, end) = if forward {
                            (orig, self.next_grapheme(self.cursor))
                        } else {
                            (self.cursor, orig)
                        };
                        self.cursor = orig;
                        self.apply_range_op(op, start, end);
                    }
                }
            }
            VimPending::VisualTextObject { around } => {
                if let Some(ch) = single_char(key)
                    && let Some((start, end)) = self.text_object_range(ch, around)
                {
                    self.visual_anchor = Some(start);
                    self.cursor = if end > start {
                        self.prev_grapheme(end)
                    } else {
                        start
                    };
                }
            }
        }
        EditorOutcome::Continue
    }

    fn handle_vim_visual(
        &mut self,
        key: &str,
        linewise: bool,
        width: usize,
        _height: usize,
    ) -> EditorOutcome {
        if key == "Esc" || key == "Ctrl-[" {
            self.visual_anchor = None;
            self.pending = None;
            self.vim_mode = VimMode::Normal;
            return EditorOutcome::Continue;
        }
        if key == "Ctrl-c" {
            return EditorOutcome::Cancel;
        }
        if let Some(pending) = self.pending.take() {
            return self.handle_vim_pending(pending, key, width);
        }
        match key {
            "v" if !linewise => {
                self.visual_anchor = None;
                self.vim_mode = VimMode::Normal;
            }
            "V" if linewise => {
                self.visual_anchor = None;
                self.vim_mode = VimMode::Normal;
            }
            "v" => self.vim_mode = VimMode::Visual { linewise: false },
            "V" => self.vim_mode = VimMode::Visual { linewise: true },
            "i" => self.pending = Some(VimPending::VisualTextObject { around: false }),
            "a" => self.pending = Some(VimPending::VisualTextObject { around: true }),
            "d" | "x" => {
                self.push_undo();
                self.delete_visual_selection();
                self.vim_mode = VimMode::Normal;
                self.clamp_normal_cursor();
            }
            "c" | "s" => {
                self.push_undo();
                self.delete_visual_selection();
                self.vim_mode = VimMode::Insert;
            }
            "y" => {
                if let Some((start, end)) = self.visual_range() {
                    self.kill_ring = self.text[start..end].to_owned();
                }
                self.visual_anchor = None;
                self.vim_mode = VimMode::Normal;
            }
            "~" => {
                if let Some((start, end)) = self.visual_range() {
                    self.push_undo();
                    let toggled = toggle_case(&self.text[start..end]);
                    self.text.replace_range(start..end, &toggled);
                    self.cursor = start;
                    self.dirty = true;
                }
                self.visual_anchor = None;
                self.vim_mode = VimMode::Normal;
            }
            // Reuse movement keys in visual mode
            "h" | "Left" => {
                let start = self.current_line_start();
                if self.cursor > start {
                    self.cursor = self.prev_grapheme(self.cursor);
                }
            }
            "l" | "Right" => {
                let end = self.current_line_end();
                if self.cursor < end {
                    let next = self.next_grapheme(self.cursor);
                    if next < end {
                        self.cursor = next;
                    }
                }
            }
            "j" | "Down" => {
                self.move_vertical(1);
                self.clamp_normal_cursor();
            }
            "k" | "Up" => {
                self.move_vertical(-1);
                self.clamp_normal_cursor();
            }
            "w" => self.cursor = self.vim_word_forward(self.cursor, false),
            "W" => self.cursor = self.vim_word_forward(self.cursor, true),
            "b" => self.cursor = self.vim_word_backward(self.cursor, false),
            "B" => self.cursor = self.vim_word_backward(self.cursor, true),
            "e" => self.cursor = self.vim_word_end(self.cursor, false),
            "E" => self.cursor = self.vim_word_end(self.cursor, true),
            "0" | "Home" => self.move_line_start(),
            "^" => self.move_first_non_blank(),
            "$" | "End" => {
                self.move_line_end();
                self.clamp_normal_cursor();
            }
            "G" => self.cursor = self.text.rfind('\n').map_or(0, |i| i + 1),
            _ => {}
        }
        EditorOutcome::Continue
    }

    pub fn visual_range(&self) -> Option<(usize, usize)> {
        let anchor = self.visual_anchor?;
        let linewise = matches!(self.vim_mode, VimMode::Visual { linewise: true });
        let (lo, hi) = if anchor <= self.cursor {
            (anchor, self.cursor)
        } else {
            (self.cursor, anchor)
        };
        if linewise {
            let start = self.line_start_at(lo);
            let mut end = self.line_end_at(hi);
            if end < self.text.len() {
                end += 1;
            }
            Some((start, end))
        } else {
            let end = if hi < self.text.len() && self.text.as_bytes()[hi] != b'\n' {
                self.next_grapheme(hi)
            } else {
                hi
            };
            Some((lo, end))
        }
    }

    fn delete_visual_selection(&mut self) {
        if let Some((start, end)) = self.visual_range() {
            self.kill_ring = self.text[start..end].to_owned();
            self.text.replace_range(start..end, "");
            self.cursor = start.min(self.text.len());
            self.dirty = true;
        }
        self.visual_anchor = None;
        self.preferred_col = None;
    }

    fn apply_line_op(&mut self, op: VimOp) {
        let start = self.current_line_start();
        let end = self.current_line_end();
        match op {
            VimOp::Yank => {
                self.kill_ring = format!("{}\n", &self.text[start..end]);
            }
            VimOp::Change => {
                self.push_undo();
                self.kill_ring = self.text[start..end].to_owned();
                self.text.replace_range(start..end, "");
                self.cursor = start;
                self.dirty = true;
                self.vim_mode = VimMode::Insert;
            }
            VimOp::Delete => {
                self.push_undo();
                self.kill_ring = format!("{}\n", &self.text[start..end]);
                if end < self.text.len() {
                    self.text.replace_range(start..=end, "");
                    self.cursor = start.min(self.text.len());
                } else if start > 0 {
                    self.text.replace_range((start - 1)..end, "");
                    self.cursor = self.line_start_at(start - 1);
                } else {
                    self.text.clear();
                    self.cursor = 0;
                }
                self.dirty = true;
                self.clamp_normal_cursor();
            }
        }
        self.preferred_col = None;
    }

    fn apply_range_op(&mut self, op: VimOp, start: usize, end: usize) {
        let (start, end) = (start.min(end), start.max(end).min(self.text.len()));
        if start == end {
            if op == VimOp::Change {
                self.vim_mode = VimMode::Insert;
            }
            return;
        }
        self.kill_ring = self.text[start..end].to_owned();
        if op == VimOp::Yank {
            return;
        }
        self.push_undo();
        self.text.replace_range(start..end, "");
        self.cursor = start.min(self.text.len());
        self.dirty = true;
        self.preferred_col = None;
        if op == VimOp::Change {
            self.vim_mode = VimMode::Insert;
        } else {
            self.clamp_normal_cursor();
        }
    }

    fn motion_range(&self, motion: &str) -> Option<(usize, usize)> {
        let cur = self.cursor;
        match motion {
            "w" => Some((cur, self.vim_word_forward(cur, false))),
            "W" => Some((cur, self.vim_word_forward(cur, true))),
            "b" => Some((self.vim_word_backward(cur, false), cur)),
            "B" => Some((self.vim_word_backward(cur, true), cur)),
            "e" => {
                let end = self.vim_word_end(cur, false);
                Some((cur, self.next_grapheme(end).min(self.text.len())))
            }
            "E" => {
                let end = self.vim_word_end(cur, true);
                Some((cur, self.next_grapheme(end).min(self.text.len())))
            }
            "$" | "End" => Some((cur, self.current_line_end())),
            "0" | "Home" => Some((self.current_line_start(), cur)),
            "^" => {
                let start = self.first_non_blank_at(self.current_line_start());
                Some((start.min(cur), start.max(cur)))
            }
            "h" | "Left" => {
                let start = self.current_line_start();
                if cur > start {
                    Some((self.prev_grapheme(cur), cur))
                } else {
                    None
                }
            }
            "l" | "Right" => {
                let end = self.current_line_end();
                if cur < end {
                    Some((cur, self.next_grapheme(cur)))
                } else {
                    None
                }
            }
            "j" | "Down" => {
                let start = self.current_line_start();
                let line_end = self.current_line_end();
                if line_end < self.text.len() {
                    let next_end = self.line_end_at(line_end + 1);
                    let end = (next_end + 1).min(self.text.len());
                    Some((start, end))
                } else {
                    Some((start, line_end))
                }
            }
            "k" | "Up" => {
                let start = self.current_line_start();
                let end = (self.current_line_end() + 1).min(self.text.len());
                if start > 0 {
                    Some((self.line_start_at(start - 1), end))
                } else {
                    Some((start, end))
                }
            }
            "%" => {
                let mut copy = self.clone();
                copy.jump_matching_bracket();
                if copy.cursor != cur {
                    let (lo, hi) = (cur.min(copy.cursor), cur.max(copy.cursor));
                    Some((lo, self.next_grapheme(hi).min(self.text.len())))
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    fn text_object_range(&self, ch: char, around: bool) -> Option<(usize, usize)> {
        match ch {
            'w' | 'W' => {
                let big = ch == 'W';
                if self.text.is_empty() {
                    return None;
                }
                let pos = self.cursor.min(self.text.len().saturating_sub(1));
                let cur_ch = self.text[pos..].chars().next()?;
                let cls = char_word_class(cur_ch, big);
                let mut start = pos;
                while start > 0 {
                    let prev = self.prev_grapheme(start);
                    let pch = self.text[prev..].chars().next()?;
                    if pch == '\n' || char_word_class(pch, big) != cls {
                        break;
                    }
                    start = prev;
                }
                let mut end = self.next_grapheme(pos);
                while end < self.text.len() {
                    let nch = self.text[end..].chars().next()?;
                    if nch == '\n' || char_word_class(nch, big) != cls {
                        break;
                    }
                    end = self.next_grapheme(end);
                }
                if around {
                    let orig_end = end;
                    while end < self.text.len()
                        && matches!(self.text.as_bytes()[end], b' ' | b'\t')
                    {
                        end += 1;
                    }
                    if end == orig_end {
                        while start > 0
                            && matches!(self.text.as_bytes()[start - 1], b' ' | b'\t')
                        {
                            start -= 1;
                        }
                    }
                }
                Some((start, end))
            }
            '"' | '\'' | '`' => {
                let line_start = self.current_line_start();
                let line_end = self.current_line_end();
                let slice = &self.text[line_start..line_end];
                let rel = self.cursor.saturating_sub(line_start);
                let positions: Vec<usize> = slice
                    .char_indices()
                    .filter_map(|(i, c)| (c == ch).then_some(i))
                    .collect();
                for pair in positions.chunks_exact(2) {
                    if rel <= pair[1] {
                        let open = line_start + pair[0];
                        let close = line_start + pair[1];
                        return Some(if around {
                            (open, close + ch.len_utf8())
                        } else {
                            (open + ch.len_utf8(), close)
                        });
                    }
                }
                None
            }
            '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' => {
                let (open, close) = match ch {
                    '(' | ')' => ('(', ')'),
                    '[' | ']' => ('[', ']'),
                    '{' | '}' => ('{', '}'),
                    _ => ('<', '>'),
                };
                self.surrounding_pair(open, close, around)
            }
            _ => None,
        }
    }

    fn surrounding_pair(&self, open: char, close: char, around: bool) -> Option<(usize, usize)> {
        let mut depth = 0usize;
        let mut start = None;
        for (idx, ch) in self.text[..=self.cursor.min(self.text.len().saturating_sub(1))]
            .char_indices()
            .rev()
        {
            if ch == close && idx != self.cursor {
                depth += 1;
            } else if ch == open {
                if depth == 0 {
                    start = Some(idx);
                    break;
                }
                depth -= 1;
            }
        }
        let open_idx = start?;
        let mut depth = 0usize;
        for (rel, ch) in self.text[open_idx + open.len_utf8()..].char_indices() {
            if ch == open {
                depth += 1;
            } else if ch == close {
                if depth == 0 {
                    let close_idx = open_idx + open.len_utf8() + rel;
                    return Some(if around {
                        (open_idx, close_idx + close.len_utf8())
                    } else {
                        (open_idx + open.len_utf8(), close_idx)
                    });
                }
                depth -= 1;
            }
        }
        None
    }

    fn jump_matching_bracket(&mut self) {
        let end = self.current_line_end();
        let mut pos = self.cursor;
        let pairs = [('(', ')'), ('[', ']'), ('{', '}')];
        let found = self.text[pos..end]
            .char_indices()
            .find_map(|(rel, ch)| {
                for (o, c) in pairs {
                    if ch == o {
                        return Some((pos + rel, o, c, true));
                    }
                    if ch == c {
                        return Some((pos + rel, o, c, false));
                    }
                }
                None
            });
        let Some((idx, open, close, forward)) = found else {
            return;
        };
        pos = idx;
        let mut depth = 0usize;
        if forward {
            for (rel, ch) in self.text[pos + 1..].char_indices() {
                if ch == open {
                    depth += 1;
                } else if ch == close {
                    if depth == 0 {
                        self.cursor = pos + 1 + rel;
                        self.preferred_col = None;
                        return;
                    }
                    depth -= 1;
                }
            }
        } else {
            for (i, ch) in self.text[..pos].char_indices().rev() {
                if ch == close {
                    depth += 1;
                } else if ch == open {
                    if depth == 0 {
                        self.cursor = i;
                        self.preferred_col = None;
                        return;
                    }
                    depth -= 1;
                }
            }
        }
    }

    fn find_char_in_line(&mut self, target: char, forward: bool, till: bool) -> bool {
        let start = self.current_line_start();
        let end = self.current_line_end();
        if forward {
            if self.cursor >= end {
                return false;
            }
            let after = self.next_grapheme(self.cursor);
            if let Some(rel) = self.text[after..end].find(target) {
                let hit = after + rel;
                self.cursor = if till { self.prev_grapheme(hit) } else { hit };
                self.preferred_col = None;
                return true;
            }
        } else if self.cursor > start
            && let Some(rel) = self.text[start..self.cursor].rfind(target)
        {
            let hit = start + rel;
            self.cursor = if till { self.next_grapheme(hit) } else { hit };
            self.preferred_col = None;
            return true;
        }
        false
    }

    fn join_next_line(&mut self) {
        let end = self.current_line_end();
        if end >= self.text.len() {
            return;
        }
        self.push_undo();
        let next_start = end + 1;
        let trimmed = self.text[next_start..]
            .find(|c: char| !matches!(c, ' ' | '\t'))
            .map_or(self.text.len(), |r| next_start + r);
        let need_space = end > self.current_line_start()
            && !self.text[..end].ends_with(' ')
            && trimmed < self.text.len()
            && self.text.as_bytes()[trimmed] != b'\n';
        let rep = if need_space { " " } else { "" };
        self.text.replace_range(end..trimmed, rep);
        self.cursor = end;
        self.dirty = true;
    }

    fn vim_paste(&mut self, before: bool) {
        if self.kill_ring.is_empty() {
            return;
        }
        self.push_undo();
        let content = self.kill_ring.clone();
        if content.ends_with('\n') {
            let line = content.trim_end_matches('\n');
            if before {
                let start = self.current_line_start();
                self.cursor = start;
                self.insert_str_raw(&format!("{line}\n"));
                self.cursor = start;
            } else {
                let end = self.current_line_end();
                self.cursor = end;
                self.insert_str_raw(&format!("\n{line}"));
                self.cursor = end + 1;
            }
        } else {
            if !before {
                let end = self.current_line_end();
                if self.cursor < end {
                    self.cursor = self.next_grapheme(self.cursor);
                }
            }
            self.insert_str_raw(&content);
            self.clamp_normal_cursor();
        }
    }

    fn push_undo(&mut self) {
        self.undo_stack.push(Snapshot {
            text: self.text.clone(),
            cursor: self.cursor,
        });
        if self.undo_stack.len() > MAX_UNDO {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    fn undo(&mut self) {
        if let Some(prev) = self.undo_stack.pop() {
            self.redo_stack.push(Snapshot {
                text: self.text.clone(),
                cursor: self.cursor,
            });
            self.text = prev.text;
            self.cursor = prev.cursor.min(self.text.len());
            self.preferred_col = None;
        }
    }

    fn redo(&mut self) {
        if let Some(next) = self.redo_stack.pop() {
            self.undo_stack.push(Snapshot {
                text: self.text.clone(),
                cursor: self.cursor,
            });
            self.text = next.text;
            self.cursor = next.cursor.min(self.text.len());
            self.preferred_col = None;
        }
    }

    fn insert_str_raw(&mut self, s: &str) {
        let current = self.char_count();
        let remaining = MAX_COMMENT_CHARS.saturating_sub(current);
        if remaining == 0 {
            self.limit_hit = true;
            return;
        }
        let clipped: String = s.chars().take(remaining).collect();
        if clipped.chars().count() < s.chars().count() {
            self.limit_hit = true;
        }
        self.text.insert_str(self.cursor, &clipped);
        self.cursor += clipped.len();
        self.preferred_col = None;
        self.dirty = true;
    }

    fn backspace(&mut self) {
        if self.cursor == 0 {
            return;
        }
        self.push_undo();
        let prev = self.prev_grapheme(self.cursor);
        self.text.replace_range(prev..self.cursor, "");
        self.cursor = prev;
        self.preferred_col = None;
        self.dirty = true;
    }

    fn delete_forward(&mut self) {
        if self.cursor >= self.text.len() {
            return;
        }
        self.push_undo();
        let next = self.next_grapheme(self.cursor);
        self.text.replace_range(self.cursor..next, "");
        self.preferred_col = None;
        self.dirty = true;
    }

    fn kill_to_line_end(&mut self) {
        let end = self.current_line_end();
        if self.cursor < end {
            self.push_undo();
            self.kill_ring = self.text[self.cursor..end].to_owned();
            self.text.replace_range(self.cursor..end, "");
            self.dirty = true;
        } else if end < self.text.len() {
            self.push_undo();
            self.kill_ring = "\n".into();
            self.text.replace_range(end..=end, "");
            self.dirty = true;
        }
        self.preferred_col = None;
    }

    fn kill_to_line_start(&mut self) {
        let start = self.current_line_start();
        if self.cursor > start {
            self.push_undo();
            self.kill_ring = self.text[start..self.cursor].to_owned();
            self.text.replace_range(start..self.cursor, "");
            self.cursor = start;
            self.dirty = true;
        }
        self.preferred_col = None;
    }

    fn kill_word_backward(&mut self) {
        if self.cursor == 0 {
            return;
        }
        let target = self.vim_word_backward(self.cursor, false);
        if target < self.cursor {
            self.push_undo();
            self.kill_ring = self.text[target..self.cursor].to_owned();
            self.text.replace_range(target..self.cursor, "");
            self.cursor = target;
            self.dirty = true;
        }
        self.preferred_col = None;
    }

    fn kill_word_forward(&mut self) {
        if self.cursor >= self.text.len() {
            return;
        }
        let mut end = self.cursor;
        while end < self.text.len() {
            let ch = self.text[end..].chars().next().unwrap();
            if ch.is_alphanumeric() || ch == '_' {
                break;
            }
            end += ch.len_utf8();
        }
        while end < self.text.len() {
            let ch = self.text[end..].chars().next().unwrap();
            if !(ch.is_alphanumeric() || ch == '_') {
                break;
            }
            end += ch.len_utf8();
        }
        if end > self.cursor {
            self.push_undo();
            self.kill_ring = self.text[self.cursor..end].to_owned();
            self.text.replace_range(self.cursor..end, "");
            self.dirty = true;
        }
        self.preferred_col = None;
    }

    fn yank_kill_ring(&mut self) {
        if self.kill_ring.is_empty() {
            return;
        }
        self.push_undo();
        let content = self.kill_ring.clone();
        self.insert_str_raw(&content);
    }

    fn transpose_chars(&mut self) {
        let start = self.current_line_start();
        let end = self.current_line_end();
        if end - start < 2 || self.cursor == start {
            return;
        }
        let pivot = if self.cursor == end {
            self.prev_grapheme(self.cursor)
        } else {
            self.cursor
        };
        if pivot <= start {
            return;
        }
        let first_start = self.prev_grapheme(pivot);
        let second_end = self.next_grapheme(pivot);
        self.push_undo();
        let first = self.text[first_start..pivot].to_owned();
        let second = self.text[pivot..second_end].to_owned();
        self.text
            .replace_range(first_start..second_end, &format!("{second}{first}"));
        self.cursor = second_end;
        self.dirty = true;
    }

    fn transform_word_case(&mut self, op: CaseOp) {
        if self.cursor >= self.text.len() {
            return;
        }
        let mut start = self.cursor;
        while start < self.text.len() {
            let ch = self.text[start..].chars().next().unwrap();
            if ch.is_alphanumeric() {
                break;
            }
            start += ch.len_utf8();
        }
        let mut end = start;
        while end < self.text.len() {
            let ch = self.text[end..].chars().next().unwrap();
            if !ch.is_alphanumeric() {
                break;
            }
            end += ch.len_utf8();
        }
        if start == end {
            return;
        }
        self.push_undo();
        let word = &self.text[start..end];
        let transformed = match op {
            CaseOp::Upper => word.to_uppercase(),
            CaseOp::Lower => word.to_lowercase(),
            CaseOp::Capitalize => {
                let mut chars = word.chars();
                match chars.next() {
                    Some(first) => {
                        format!("{}{}", first.to_uppercase(), chars.as_str().to_lowercase())
                    }
                    None => String::new(),
                }
            }
        };
        self.text.replace_range(start..end, &transformed);
        self.cursor = start + transformed.len();
        self.dirty = true;
    }

    fn move_left(&mut self, n: usize) {
        for _ in 0..n {
            if self.cursor > 0 {
                self.cursor = self.prev_grapheme(self.cursor);
            }
        }
        self.preferred_col = None;
    }

    fn move_right(&mut self, n: usize) {
        for _ in 0..n {
            if self.cursor < self.text.len() {
                self.cursor = self.next_grapheme(self.cursor);
            }
        }
        self.preferred_col = None;
    }

    fn move_line_start(&mut self) {
        self.cursor = self.current_line_start();
        self.preferred_col = None;
    }

    fn move_line_end(&mut self) {
        self.cursor = self.current_line_end();
        self.preferred_col = None;
    }

    fn move_first_non_blank(&mut self) {
        self.cursor = self.first_non_blank_at(self.current_line_start());
        self.preferred_col = None;
    }

    fn move_vertical(&mut self, delta: isize) {
        let line_start = self.current_line_start();
        let col = self
            .preferred_col
            .unwrap_or_else(|| text::width(&self.text[line_start..self.cursor]));
        self.preferred_col = Some(col);

        let lines: Vec<(usize, usize)> = self.logical_line_ranges();
        let cur_idx = lines
            .iter()
            .position(|&(s, e)| self.cursor >= s && self.cursor <= e)
            .unwrap_or(0);
        let target_idx = if delta < 0 {
            cur_idx.saturating_sub(delta.unsigned_abs())
        } else {
            (cur_idx + delta as usize).min(lines.len().saturating_sub(1))
        };
        let (ts, te) = lines[target_idx];
        self.cursor = self.byte_at_col(ts, te, col);
    }

    fn move_visual_vertical(&mut self, delta: isize, width: usize) {
        let (rows, cur_row, cur_col) = self.visual_lines(width.max(1));
        if rows.is_empty() {
            return;
        }
        let col = self.preferred_col.unwrap_or(cur_col);
        self.preferred_col = Some(col);
        let target_row = if delta < 0 {
            cur_row.saturating_sub(delta.unsigned_abs())
        } else {
            (cur_row + delta as usize).min(rows.len() - 1)
        };
        let row = &rows[target_row];
        self.cursor = self.byte_at_col(row.byte_start, row.byte_end, col);
        self.clamp_normal_cursor();
    }

    fn move_word_forward_emacs(&mut self) {
        let mut i = self.cursor;
        while i < self.text.len() {
            let ch = self.text[i..].chars().next().unwrap();
            if ch.is_alphanumeric() {
                break;
            }
            i += ch.len_utf8();
        }
        while i < self.text.len() {
            let ch = self.text[i..].chars().next().unwrap();
            if !ch.is_alphanumeric() {
                break;
            }
            i += ch.len_utf8();
        }
        self.cursor = i;
        self.preferred_col = None;
    }

    fn move_word_backward(&mut self) {
        self.cursor = self.vim_word_backward(self.cursor, false);
        self.preferred_col = None;
    }

    fn vim_word_forward(&self, mut pos: usize, big: bool) -> usize {
        if pos >= self.text.len() {
            return self.text.len();
        }
        let first = self.text[pos..].chars().next().unwrap();
        let cls = char_word_class(first, big);
        if cls != 0 {
            while pos < self.text.len() {
                let ch = self.text[pos..].chars().next().unwrap();
                if char_word_class(ch, big) != cls {
                    break;
                }
                pos += ch.len_utf8();
            }
        }
        while pos < self.text.len() {
            let ch = self.text[pos..].chars().next().unwrap();
            if !ch.is_whitespace() {
                break;
            }
            pos += ch.len_utf8();
        }
        pos
    }

    fn vim_word_backward(&self, mut pos: usize, big: bool) -> usize {
        if pos == 0 {
            return 0;
        }
        while pos > 0 {
            let prev = self.prev_grapheme(pos);
            let ch = self.text[prev..].chars().next().unwrap();
            pos = prev;
            if !ch.is_whitespace() {
                let cls = char_word_class(ch, big);
                while pos > 0 {
                    let p = self.prev_grapheme(pos);
                    let pch = self.text[p..].chars().next().unwrap();
                    if char_word_class(pch, big) != cls {
                        break;
                    }
                    pos = p;
                }
                return pos;
            }
        }
        0
    }

    fn vim_word_end(&self, mut pos: usize, big: bool) -> usize {
        if pos >= self.text.len() {
            return self.text.len();
        }
        let next = self.next_grapheme(pos);
        if next >= self.text.len() {
            return pos;
        }
        pos = next;
        while pos < self.text.len() {
            let ch = self.text[pos..].chars().next().unwrap();
            if !ch.is_whitespace() {
                break;
            }
            pos += ch.len_utf8();
        }
        if pos >= self.text.len() {
            return self.prev_grapheme(self.text.len());
        }
        let cls = char_word_class(self.text[pos..].chars().next().unwrap(), big);
        loop {
            let n = self.next_grapheme(pos);
            if n >= self.text.len() {
                return pos;
            }
            let nch = self.text[n..].chars().next().unwrap();
            if char_word_class(nch, big) != cls {
                return pos;
            }
            pos = n;
        }
    }

    fn clamp_normal_cursor(&mut self) {
        let start = self.current_line_start();
        let end = self.current_line_end();
        if self.cursor >= end && end > start {
            self.cursor = self.prev_grapheme(end);
        }
    }

    fn logical_line_ranges(&self) -> Vec<(usize, usize)> {
        let mut ranges = Vec::new();
        let mut start = 0;
        for (idx, b) in self.text.bytes().enumerate() {
            if b == b'\n' {
                ranges.push((start, idx));
                start = idx + 1;
            }
        }
        ranges.push((start, self.text.len()));
        ranges
    }

    fn line_start_at(&self, pos: usize) -> usize {
        self.text[..pos.min(self.text.len())]
            .rfind('\n')
            .map_or(0, |i| i + 1)
    }

    fn line_end_at(&self, pos: usize) -> usize {
        let clamped = pos.min(self.text.len());
        self.text[clamped..]
            .find('\n')
            .map_or(self.text.len(), |r| clamped + r)
    }

    fn current_line_start(&self) -> usize {
        self.line_start_at(self.cursor)
    }

    fn current_line_end(&self) -> usize {
        self.line_end_at(self.cursor)
    }

    fn first_non_blank_at(&self, line_start: usize) -> usize {
        let line_end = self.line_end_at(line_start);
        self.text[line_start..line_end]
            .find(|c: char| !matches!(c, ' ' | '\t'))
            .map_or(line_start, |r| line_start + r)
    }

    fn prev_grapheme(&self, pos: usize) -> usize {
        self.text[..pos.min(self.text.len())]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(i, _)| i)
    }

    fn next_grapheme(&self, pos: usize) -> usize {
        let clamped = pos.min(self.text.len());
        self.text[clamped..]
            .graphemes(true)
            .next()
            .map_or(self.text.len(), |g| clamped + g.len())
    }

    fn byte_at_col(&self, start: usize, end: usize, target_col: usize) -> usize {
        let mut col = 0;
        for (rel, g) in self.text[start..end].grapheme_indices(true) {
            let w = text::grapheme_width(g);
            if col + w > target_col {
                return start + rel;
            }
            col += w;
        }
        end
    }

    /// Soft-wrap the editor buffer into visual rows of at most `width` display cells,
    /// returning `(rows, cursor_row, cursor_col)`.
    pub fn visual_lines(&self, width: usize) -> (Vec<WrappedRow>, usize, usize) {
        let width = width.max(1);
        let mut rows = Vec::new();
        let mut cursor_row = 0;
        let mut cursor_col = 0;
        let mut cursor_found = false;

        for (line_start, line_end) in self.logical_line_ranges() {
            let slice = &self.text[line_start..line_end];
            if slice.is_empty() {
                if !cursor_found && self.cursor == line_start {
                    cursor_row = rows.len();
                    cursor_col = 0;
                    cursor_found = true;
                }
                rows.push(WrappedRow {
                    text: String::new(),
                    byte_start: line_start,
                    byte_end: line_start,
                });
                continue;
            }

            let mut row_start = line_start;
            let mut row_text = String::new();
            let mut row_w = 0usize;

            for (rel, g) in slice.grapheme_indices(true) {
                let abs = line_start + rel;
                let gw = text::grapheme_width(g);
                if row_w > 0 && row_w + gw > width {
                    rows.push(WrappedRow {
                        text: std::mem::take(&mut row_text),
                        byte_start: row_start,
                        byte_end: abs,
                    });
                    row_start = abs;
                    row_w = 0;
                }
                if !cursor_found && self.cursor == abs {
                    cursor_row = rows.len();
                    cursor_col = row_w;
                    cursor_found = true;
                }
                row_text.push_str(g);
                row_w += gw;
            }

            if !cursor_found && self.cursor == line_end {
                if row_w >= width {
                    rows.push(WrappedRow {
                        text: std::mem::take(&mut row_text),
                        byte_start: row_start,
                        byte_end: line_end,
                    });
                    row_start = line_end;
                    row_w = 0;
                }
                cursor_row = rows.len();
                cursor_col = row_w;
                cursor_found = true;
            }
            rows.push(WrappedRow {
                text: row_text,
                byte_start: row_start,
                byte_end: line_end,
            });
        }

        (rows, cursor_row, cursor_col)
    }

    pub fn ensure_scroll(&mut self, cursor_row: usize, visible_rows: usize) {
        let visible_rows = visible_rows.max(1);
        if cursor_row < self.scroll_top {
            self.scroll_top = cursor_row;
        } else if cursor_row >= self.scroll_top + visible_rows {
            self.scroll_top = cursor_row + 1 - visible_rows;
        }
    }
}

#[derive(Clone, Copy)]
enum CaseOp {
    Upper,
    Lower,
    Capitalize,
}

fn single_char(key: &str) -> Option<char> {
    if key == "Space" {
        return Some(' ');
    }
    let mut chars = key.chars();
    let ch = chars.next()?;
    chars.next().is_none().then_some(ch)
}

fn char_word_class(ch: char, big: bool) -> u8 {
    if ch.is_whitespace() {
        0
    } else if big {
        1
    } else if ch.is_alphanumeric() || ch == '_' {
        1
    } else {
        2
    }
}

fn toggle_case(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_uppercase() {
                c.to_lowercase().next().unwrap_or(c)
            } else if c.is_lowercase() {
                c.to_uppercase().next().unwrap_or(c)
            } else {
                c
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(ed: &mut CommentEditor, keys: &[&str]) -> EditorOutcome {
        let mut last = EditorOutcome::Continue;
        for key in keys {
            last = ed.handle_key(key, 40, 8);
        }
        last
    }

    #[test]
    fn external_replacement_discards_stale_vim_selection() {
        for key in ["v", "V"] {
            let mut ed = CommentEditor::new("abcdef".into(), CommentKind::Comment, CommentEditorMode::Vim);
            press(&mut ed, &["Esc", key, "Ctrl-g"]);
            ed.replace_from_external("x".into());
            press(&mut ed, &["d"]);
            assert_eq!(ed.text, "xd");
            assert!(ed.visual_anchor.is_none());
        }
    }

    #[test]
    fn kind_only_edits_require_confirmation_and_multiline_paste_is_one_undo_step() {
        for mode in [CommentEditorMode::Emacs, CommentEditorMode::Vim] {
            let mut ed = CommentEditor::new("draft".into(), CommentKind::Comment, mode);
            ed.paste(" one\r\n二");
            assert_eq!(ed.text, "draft one\n二");
            ed.undo();
            assert_eq!(ed.text, "draft");
            ed.redo();
            assert_eq!(ed.text, "draft one\n二");
        }
        let mut ed = CommentEditor::new("draft".into(), CommentKind::Comment, CommentEditorMode::Emacs);
        assert_eq!(press(&mut ed, &["Alt-2", "Esc"]), EditorOutcome::Continue);
        assert!(ed.confirm_discard);
        assert_eq!(press(&mut ed, &["Esc"]), EditorOutcome::Cancel);
    }

    #[test]
    fn emacs_navigation_kill_yank_and_undo() {
        let mut ed = CommentEditor::new(String::new(), CommentKind::Comment, CommentEditorMode::Emacs);
        press(&mut ed, &["h", "e", "l", "l", "o", "Space", "w", "o", "r", "l", "d"]);
        assert_eq!(ed.text, "hello world");

        press(&mut ed, &["Ctrl-a", "Ctrl-f", "Ctrl-f"]);
        assert_eq!(ed.cursor, 2);
        press(&mut ed, &["Ctrl-k"]);
        assert_eq!(ed.text, "he");
        assert_eq!(ed.kill_ring, "llo world");
        press(&mut ed, &["Ctrl-y"]);
        assert_eq!(ed.text, "hello world");

        press(&mut ed, &["Ctrl-w"]);
        assert_eq!(ed.text, "hello ");
        press(&mut ed, &["Ctrl-_"]);
        assert_eq!(ed.text, "hello world");
        press(&mut ed, &["Ctrl-r"]);
        assert_eq!(ed.text, "hello ");
    }

    #[test]
    fn vim_modal_motions_operators_and_text_objects() {
        let mut ed = CommentEditor::new(
            "alpha (beta gamma)\nsecond line".into(),
            CommentKind::Comment,
            CommentEditorMode::Vim,
        );
        // Enter Normal mode, jump to start, change inside parentheses
        press(&mut ed, &["Esc", "g", "g", "f", "(", "l", "c", "i", "(", "x", "y", "Esc"]);
        assert_eq!(ed.text, "alpha (xy)\nsecond line");
        assert_eq!(ed.vim_mode, VimMode::Normal);

        // Delete second line with j dd
        press(&mut ed, &["j", "d", "d"]);
        assert_eq!(ed.text, "alpha (xy)");

        // Undo restores second line
        press(&mut ed, &["u"]);
        assert_eq!(ed.text, "alpha (xy)\nsecond line");

        // Visual selection delete
        press(&mut ed, &["g", "g", "v", "e", "d"]);
        assert_eq!(ed.text, " (xy)\nsecond line");
    }

    #[test]
    fn enforces_5000_char_hard_limit_and_cjk_soft_wrap() {
        let mut ed = CommentEditor::new(
            "测".repeat(MAX_COMMENT_CHARS - 1),
            CommentKind::Comment,
            CommentEditorMode::Emacs,
        );
        ed.paste("试超");
        assert_eq!(ed.char_count(), MAX_COMMENT_CHARS);
        assert!(ed.limit_hit);

        let mut cjk = CommentEditor::new("你好世界abc".into(), CommentKind::Comment, CommentEditorMode::Emacs);
        let (rows, crow, ccol) = cjk.visual_lines(6);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].text, "你好世");
        assert_eq!(rows[1].text, "界abc");
        assert_eq!((crow, ccol), (1, 5));
        cjk.handle_key("Ctrl-b", 6, 4);
        let (_, crow2, ccol2) = cjk.visual_lines(6);
        assert_eq!((crow2, ccol2), (1, 4));
    }
}

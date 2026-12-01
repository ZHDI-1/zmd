# RFC: Document Review & Inline Commenting for AI Agent Workflows

- **Status**: Approved & Implementing (已确认，实施中)
- **Target**: `zmd` (pure-text SSH + tmux terminal Markdown reader)
- **Scope**:
  1. 文档审阅与精准划词评论（优先“阅读 + 一键复制给 AI Agent”）
  2. 评论复合锚定与本地状态机（`open` / `outdated` / `resolved`）
  3. 内置多行评论编辑器（模式 B：默认无模态 `emacs`，可选配置 `vim` 模态，完整快捷键）
  4. 状态存储重构（单文件 `positions.json` → 按文档分片存储 + 轻量一次性迁移 snippet）

---

## 1. 背景与设计目标

在 AI Coding Agent（Claude Code、Codex、Antigravity 等）工作流中，Agent 经常产出数百行的 Markdown 设计文档 / 实施计划（Plan / Spec / RFC）。直接在聊天框里口头描述“第 3 节第二个表格里的那个字段不对”极易丢失上下文、浪费 token 且修改不精准。

`zmd` 已经具备 **真实硬件光标、字符/行级 Visual Selection (`v`/`V`)、`AnchorIndex`、`LiveReload`、OSC 52 剪贴板、浮层 Picker** 等底座能力。本 RFC 旨在为 `zmd` 补齐**无侵入的本地文档审阅闭环**，同时坚守 `zmd` 核心原则：

1. **优先“阅读 + 一键复制”**：阅读设计文档 → 划词/按行评论 → 一键复制结构化 Markdown 反馈（OSC 52 穿透 SSH/tmux）→ 切到隔壁 pane 粘贴给 AI → AI 改完文档后 `zmd` 通过 `LiveReload` 自动刷新并标出变动评论。
2. **零侵入原文件**：绝不向原 `.md` 文件插入 CriticMarkup 或 HTML 注释，不污染 `git diff`，不破坏行号与渲染。
3. **不依赖 AI 维护状态**：评论是否过期由 `zmd` 本地自动检测，是否解决由人确认，与任何 AI Agent 零耦合。
4. **内置多行编辑器，不割裂体验**：拒绝每次写评论都跳出到 `$EDITOR`；提供上限 5,000 字符、原生 CJK 软折行、硬件光标精准跟随、零新重型依赖（不引入 `ratatui`）的内置编辑器，同时保留 `Ctrl-g` 逃生舱。
5. **全图标预设兼容**：所有新增 UI 徽标严格经 `IconSet` 路由，保持 `--icons nerd | unicode | ascii` 完整降级与单格宽度校验。

---

## 2. 用户交互与零冲突键位设计

> 键位决议：Normal 模式原先绑定的 `c`（代码复制提示）使用频率较低，直接释放给评论功能（无需引入 leader key），代码复制提示移至 `gy`。

### 2.1 阅读与审阅键位（Normal / Visual 模式）

| 模式 | 快捷键 | 行为 | 说明 |
| :--- | :--- | :--- | :--- |
| **Visual** (`v`/`V`) | `c` | 对当前**精准划选文本 / 多行选区**创建评论 | 最核心入口，支持行内划词与跨行选区 |
| **Normal** | `c` | 对当前行/所在块创建评论（若当前行已有评论则打开编辑） | 直接按 `c` 评论，零前缀负担 |
| **Normal** | `gr` | 打开**审阅评论总览 Picker** | 查看/过滤/跳转/解决/删除/导出全部评论 |
| **Normal** | `gY` | **一键复制**全部未解决（`open`）评论为结构化 Markdown | 走 OSC 52 / 系统剪贴板，状态栏提示条数 |
| **Normal** | `]c` / `[c` | 跳转到下一条 / 上一条评论（跳过 `resolved`） | 与 `]h`/`[h` 标题跳转对称 |
| **Normal** | `zr` | 切换行内评论卡片全局展开 / 折叠 | 不想干扰纯净阅读时一键收起 |
| **Normal** | `gy` | 原代码/图表复制提示（Copy Hints） | 从原 `c` 迁出 |
| **Visual** (`v`/`V`) | `D`（*RFC 预留*） | 一键标记选区为 `[delete]` 快捷批注（免输入正文） | 后续扩展，见 §8 |

### 2.2 评论总览 Picker（`gr`）内键位
- `j/k`、`Up/Down`、`Ctrl-n/Ctrl-p`：上下选择评论
- `Enter`：跳转到文档对应位置并展开该条评论
- `e`：直接编辑选中评论
- `x`：切换 `open`/`outdated` ↔ `resolved` 状态
- `d`：删除该条评论
- `X`：批量将所有 `outdated` 标为 `resolved`
- `y`：复制当前未解决评论（同 `gY`）
- `Tab`：切换过滤范围（`Active (open + outdated)` → `All` → `Resolved`）
- `Esc`：关闭 Picker

---

## 3. 数据模型、复合锚定与状态机

### 3.1 `ReviewComment` 数据结构

```rust
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CommentKind {
    #[default]
    Comment,    // 普通评论（默认，导出时不强制加前缀）
    Issue,      // [issue] 必须修改的问题
    Suggestion, // [suggestion] 改进建议
    Question,   // [question] 需要确认的疑问
    Nit,        // [nit] 细节/措辞微调
    Delete,     // [delete] 建议删除该段（快捷批注预留）
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CommentStatus {
    #[default]
    Open,       // 待处理：锚定原文仍存在且未变化
    Outdated,   // 原文已变更：LiveReload/重开时发现原文被改写，待人工确认
    Resolved,   // 已解决：由用户显式标记
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CommentAnchor {
    /// 所属章节标题键（复用现有 document::HeadingKey）
    pub section: Option<HeadingKey>,
    /// 标题面包屑快照（仅用于导出给 AI 展示上下文）
    pub section_trail: Vec<String>,
    /// 创建/最近重定位时的源码行号范围（1-based, inclusive）
    pub source_start: usize,
    pub source_end: usize,
    /// 行内字符级划选时在逻辑文本中的字节范围（用于渲染高亮）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub byte_range: Option<(usize, usize)>,
    /// 被选中的原文摘录（截断上限 600 chars，用于抗漂移重定位与导出引用）
    pub quote: String,
    /// 选区前/后各最多 48 chars 的上下文（用于同一段出现重复词时消歧）
    pub prefix_ctx: String,
    pub suffix_ctx: String,
    /// quote 的 SHA-256 短哈希（前 16 hex）
    pub quote_hash: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReviewComment {
    pub id: String,          // 8-char 短随机/递增 ID（如 "r1a2b3c4"）
    pub kind: CommentKind,
    pub status: CommentStatus,
    pub anchor: CommentAnchor,
    pub body: String,        // 评论正文，上限 5,000 chars
    pub created_at: u64,     // epoch ms
    pub updated_at: u64,     // epoch ms
}
```

### 3.2 抗漂移重定位算法（文档加载 & `LiveReload` 触发）

AI 修订文档后行号经常整体偏移。每次 `Document` 重建时，对每条非 `Resolved` 评论执行三级重定位：

1. **Level 1 — 同章节精确匹配**：
   - 在 `anchor.section` 对应的源码行范围内搜索 `anchor.quote`（标准化空白后匹配）。
   - 若命中多处，比较 `prefix_ctx` + `suffix_ctx` 的最长公共前后缀得分选最佳匹配。
   - 命中 → 更新 `source_start..=source_end` 与 `byte_range`，状态保持 **`Open`**。
2. **Level 2 — 全文唯一匹配**：
   - 若章节标题被改名或段落被移到其他节，在全文搜索 `anchor.quote` + 上下文消歧。
   - 命中 → 更新 `section`、`source_start..=source_end`，状态保持 **`Open`**。
3. **Level 3 — 原文已变更（判定为 `Outdated`）**：
   - `quote` 在全文中已找不到（说明 AI 修改或删除了被评论的原文）。
   - 通过 `Document::resolve(&Anchor { section, source: source_start })` 挂靠到最接近的源码行，**自动将状态置为 `Outdated`**（保留原 `quote` 供用户对比查看）。

### 3.3 状态转换规则

```mermaid
stateDiagram-v2
    [*] --> Open: 用户创建评论 (v+c / gc)
    Open --> Outdated: LiveReload/重开检测到 quote 原文已变更 (自动)
    Outdated --> Open: 文档回滚/撤销后原文恢复匹配 (自动)
    Open --> Resolved: 用户手动标记解决 (x)
    Outdated --> Resolved: 用户确认已改好 (x / 批量 X)
    Resolved --> Open: 用户重新打开 (x)
```

> **核心原则**：AI 不需要接触 `zmd` 状态文件；`Outdated` 永远只是“提示 AI 动过这里”，最终 `Resolved` 裁决权归人所有。

---

## 4. 内置多行评论编辑器设计（模式 B）

### 4.1 架构与约束
- **独立模块**：`src/app/editor.rs`（纯 Rust，零新外部依赖，约 450–650 行），完全不引入 `ratatui`。
- **字符上限**：`MAX_COMMENT_CHARS = 5_000`（按 Unicode scalar / grapheme 计，超限时状态提示并拒绝继续插入）。
- **底层数据结构**：
  ```rust
  pub struct CommentEditor {
      pub text: String,              // UTF-8 原文（\n 换行）
      pub cursor: usize,             // 始终位于 text 的 grapheme cluster 字节边界
      pub preferred_col: Option<usize>, // 上下移动时的视觉列记忆（curswant）
      pub mode: EditorMode,          // Emacs | Vim(VimMode)
      pub visual_anchor: Option<(usize, bool)>, // (byte_offset, linewise)
      pub kill_ring: String,         // Emacs C-k/C-u/C-w 与 Vim d/y 共享剪贴缓冲
      pub undo_stack: Vec<Snapshot>, // 上限 64 步快照 (text, cursor)
      pub redo_stack: Vec<Snapshot>,
      pub pending_op: Option<VimPending>, // Vim 等待动作/目标字符状态 (d/c/y/f/t/r/g)
      pub last_find: Option<(char, bool, bool)>, // Vim ; / , 重复行内查找
      pub last_edit: Option<EditRepeat>, // Vim . 重复上次编辑（可选）
      pub scroll_top: usize,         // 软折行后的视口首行
  }
  ```
- **软折行与真实硬件光标**：
  - 按浮层内容宽度使用 `unicode-segmentation` + `unicode-width` 实时计算视觉行（支持 CJK 宽字符、Tab、软折行与垂直滚动），返回精确的 `(cursor_x, cursor_y)` 交给 `Terminal` 渲染硬件光标，确保中文输入法 IME 候选框精准跟随。
- **配置项（`src/config.rs`）**：
  ```rust
  choices!(CommentEditorMode, Emacs, Vim);
  // Config 新增字段：
  pub comment_editor_mode: CommentEditorMode, // 默认 Emacs（无模态）
  ```
- **事件层前置小改造（`src/app/mod.rs` & `src/terminal.rs`）**：
  1. `event_key` 拆分 `KeyCode::Delete => "Delete"`（不再与 `Backspace` 合并）与 `KeyCode::End => "End"`（阅读器 Normal 模式再把 `"End"` 映射到 `"G"`）；
  2. 透传修饰键组合：`Alt-Enter`、`Shift-Enter`、`Alt-Backspace`、`Alt-Delete`、`Ctrl-Left`/`Ctrl-Right`、`Alt-Left`/`Alt-Right`、`Ctrl-/`、`Ctrl-_`、`Ctrl-Space`；
  3. 在 `Terminal` 进入/退出 raw mode 时启停 `EnableBracketedPaste` / `DisableBracketedPaste`，将 `Event::Paste(text)` 直接批量写入 `CommentEditor`（单次 Undo 节点，不触发快捷键误动作）。

---

### 4.2 键位表 1：Emacs / Bash 模式（默认，无模态）

默认打开评论框即处于输入态，`Esc` **一次直接关闭**（若有未保存改动，状态栏提示再按 `Esc` 丢弃或直接确认，防止误丢长评）。

| 分类 | 快捷键 | 行为 |
| :--- | :--- | :--- |
| **提交 / 退出** | `Ctrl-s` / `Alt-Enter` | 保存评论并关闭浮层 |
| | `Enter` / `Ctrl-j` | 插入换行 |
| | `Esc` | 取消并关闭（未修改直接关；已修改按两次 `Esc` 或 `Ctrl-c` 丢弃） |
| | `Ctrl-g` | **逃生舱**：将当前草稿交给 `$EDITOR` 编辑，保存退出后自动回填 |
| | `Alt-1`..`Alt-5` / `Ctrl-t`? | 切换评论类型标签（`Comment`/`Issue`/`Suggestion`/`Question`/`Nit`）*(注：`Ctrl-t` 留给 Emacs 交换字符，切标签改用 `Alt-1..5` 或 `Tab` 焦点切换)* |
| **字符 / 行移动** | `Ctrl-f` / `Right` | 向右移动一个 grapheme（行尾跨到下一行首） |
| | `Ctrl-b` / `Left` | 向左移动一个 grapheme（行首跨到上一行尾） |
| | `Ctrl-n` / `Down` | 向下移动一行（保留 `preferred_col`） |
| | `Ctrl-p` / `Up` | 向上移动一行（保留 `preferred_col`） |
| | `Ctrl-a` / `Home` | 移到当前逻辑行首 |
| | `Ctrl-e` / `End` | 移到当前逻辑行尾 |
| | `Alt-f` / `Ctrl-Right` / `Alt-Right` | 向前跳到下一个词尾（支持中英文分词边界） |
| | `Alt-b` / `Ctrl-Left` / `Alt-Left` | 向后跳到上一个词首 |
| | `Alt-<` / `PageUp` | 移到全文开头 / 向上翻页 |
| | `Alt->` / `PageDown` | 移到全文末尾 / 向下翻页 |
| **删除与 Kill Ring** | `Backspace` / `Ctrl-h` | 向左删除一个 grapheme |
| | `Delete` / `Ctrl-d` | 向右删除一个 grapheme |
| | `Ctrl-k` | 删除光标至当前行尾（行尾则删换行符），存入 `kill_ring` |
| | `Ctrl-u` | 删除当前行首至光标，存入 `kill_ring` |
| | `Ctrl-w` / `Alt-Backspace` | 向左删除一个词，存入 `kill_ring` |
| | `Alt-d` / `Alt-Delete` | 向右删除一个词，存入 `kill_ring` |
| | `Ctrl-y` | 从 `kill_ring` 粘贴（Yank）到光标处 |
| **便捷编辑** | `Ctrl-t` | 交换光标前后的两个字符（Transpose chars） |
| | `Ctrl-o` | 在光标后插入新行但光标保持原位（Open line） |
| | `Alt-u` / `Alt-l` / `Alt-c` | 当前词转大写 / 小写 / 首字母大写 |
| **撤销 / 重做** | `Ctrl-_` / `Ctrl-/` / `Ctrl-z` | Undo 撤销 |
| | `Alt-z` / `Ctrl-r` | Redo 重做 |

---

### 4.3 键位表 2：Vim 模式（`comment_editor_mode = "vim"`）

打开评论框默认进入 **Insert 态**（开框即打字），按 `Esc` 切入 **Normal 态**；在 Normal 态下再按 `Esc` 或 `q` 退出浮层。

#### A. Insert 态
- 普通字符输入、`Enter` 换行、`Backspace`/`Delete`、方向键、Bracketed Paste；
- 顺手保留核心 Readline/Emacs 编辑快捷键（对齐 Neovim `vim-rsi` 习惯）：`Ctrl-a`/`Ctrl-e`/`Ctrl-f`/`Ctrl-b`/`Ctrl-n`/`Ctrl-p`/`Ctrl-w`/`Ctrl-u`/`Ctrl-k`/`Ctrl-h`/`Ctrl-d`；
- `Ctrl-s` / `Alt-Enter`：直接保存提交；
- `Ctrl-g`：逃生舱切 `$EDITOR`；
- `Esc` / `Ctrl-[`：退出到 **Normal 态**。

#### B. Normal 态（完整高频子集）

| 分类 | 快捷键 | 行为 |
| :--- | :--- | :--- |
| **基本移动** | `h` / `j` / `k` / `l` | 左 / 下 / 上 / 右（支持数字前缀如 `3j`、`5w`） |
| | `gj` / `gk` | 按软折行视觉行上下移动 |
| | `0` / `^` / `$` | 行首 / 首个非空字符 / 行尾 |
| | `w` / `W` / `b` / `B` / `e` / `E` | 按词（小词 / 空白分隔大词）前后跳转 |
| | `gg` / `G` | 全文首行 / 末行 |
| | `f{c}` / `F{c}` / `t{c}` / `T{c}` | 当前行正向/反向查找字符（落在上 / 落在前） |
| | `;` / `,` | 正向 / 反向重复上次行内字符查找 |
| | `%` | 在配对括号 `()` `[]` `{}` 间跳转 |
| **进入 Insert** | `i` / `I` | 光标前插入 / 行首非空前插入 |
| | `a` / `A` | 光标后追加 / 行尾追加 |
| | `o` / `O` | 下方开新行插入 / 上方开新行插入 |
| | `s` / `S` | 删除当前字符并插入 / 删除整行并插入 |
| **单键编辑** | `x` / `X` | 删除光标处字符 / 光标前字符 |
| | `r{c}` | 用 `{c}` 替换光标处单字符 |
| | `J` | 将下一行合并到当前行（中间补空格） |
| | `~` | 翻转光标处字符大小写 |
| | `p` / `P` | 在光标后/下行粘贴 / 在光标前/上行粘贴（`kill_ring`） |
| **操作符 + 动作/文本对象** | `d{motion}` / `c{motion}` / `y{motion}` | 删除 / 修改（删并进 Insert）/ 复制；支持 `w/W/b/e/$/0/^/f/t/j/k` |
| | `dd` / `cc` / `yy` | 删除整行 / 修改整行 / 复制整行 |
| | `D` / `C` / `Y` | 删至行尾 / 改至行尾 / 复制至行尾 |
| | `iw`/`aw`、`iW`/`aW`、`i"`/`a"`、`i'`/`a'`、`i(`/`a(`、`i[`/`a[`、`i{`/`a{` | 配合 `d`/`c`/`y`/`v` 使用的文本对象 |
| **Visual 态** | `v` / `V` | 进入字符级 / 行级 Visual 选区；选区内支持 `d`/`c`/`y`/`x`/`~`/`Esc` |
| **撤销 / 提交 / 退出** | `u` / `Ctrl-r` | Undo / Redo |
| | `Ctrl-s` / `Enter`（可选或 `ZZ`） | 保存评论并关闭浮层 |
| | `Ctrl-g` | 逃生舱切 `$EDITOR` |
| | `Esc` / `q` / `ZQ` | 取消并关闭浮层（有改动时防误丢确认） |

---

## 5. TUI 视觉呈现与图标规范

严格遵循 [docs/specs/VISUAL_SYSTEM.md](specs/VISUAL_SYSTEM.md) 约束：

1. **新增语义图标槽（`src/icons.rs`）**：
   - 审阅徽标（Gutter / Picker 标题）：Nerd 经 TTF `cmap` 校验后选定（如 `md-comment_text_outline` / `md-comment_edit_outline`），Unicode 回退 `✎`/`◈`，ASCII 回退 `C` / `*`。
   - 状态微标：`open`（主题 `semantic.info` 或 `semantic.warning`）、`outdated`（主题 `semantic.warning` + `~`）、`resolved`（`base.muted` + `✓`/`v`）。
2. **正文标记**：
   - 有评论的行在左侧 gutter 显示评论徽标（多条时标计数）；
   - 字符级划选评论对应的原文使用柔和背景高亮（复用 `Surface::Highlight` 或独立评论高亮 token，保持 WCAG ≥ 4.5:1）。
3. **行内评论卡片（Inline Thread）**：
   - 在锚定段落/行下方渲染轻量缩进卡片（左竖轨 `▎` + `[kind] status` 顶栏 + 折行评论正文），不干扰代码复制与 `y` yank 语义；支持 `zr` 全局折叠为单行摘要或隐藏。
4. **评论编辑浮层（极简克制原则）**：
   - 标题栏只用审阅图标（如 `󱋄`）+ 行号（如 `L42`）+ 非默认标签，不写冗长的 `"Comment"` 文字；
   - 不展示 Emacs/Vim 快捷键列表；
   - 字符上限计数平时完全隐藏，**仅在接近 5,000 上限（`≥ 4,500` 字）时才在右上角轻提示**；
   - 默认 `emacs` 模式不显示模式徽标；仅在 `vim` 模式下显示极简 `INSERT` / `NORMAL` / `VISUAL`。
   ```text
   ┌─ 󱋄 L42-L45 · issue ──────────────────────────────────────┐
   │ > The worker writes directly to the shared buffer without │
   ├───────────────────────────────────────────────────────────┤
   │ 这里在多线程 live reload 时会有数据竞争，建议改成          │
   │ channel 投递。█                                           │
   │                                                           │
   ├─ Ctrl-s Save  Esc Close ──────────────────────────────────┤
   └───────────────────────────────────────────────────────────┘
   ```

---

## 6. 面向 AI Agent 的导出格式

按下 `gY` 一键复制时，收集当前文档所有 `status == Open` 的评论（按 `source_start` 升序排列），编译为 LLM 最易精准解析的 Markdown：

```markdown
# Review Feedback: docs/design.md

1. **[issue]** `Architecture > Sync Engine` (L42-L45)
   > The worker writes directly to the shared buffer without locking.

   这里在多线程 live reload 时会有数据竞争，建议改成 channel 投递。

2. **[suggestion]** `API Surface` (L88)
   > `fn open(path: String)`

   建议改成 `impl AsRef<Path>`。
```

- 无 `Open` 评论但存在 `Outdated` 评论时，状态栏提示 `0 open comments (N outdated — open gr to inspect)`。
- 走 `zmd` 现有 `Clipboard`（OSC 52 / 系统剪贴板），在 SSH + tmux 环境下可直接切 pane 粘贴给 AI。

---

## 7. 状态存储重构（告别单文件 `positions.json`）

### 7.1 方案对比：SHA-256 分片 vs Neovim `%`-编码目录

| 维度 | 方案 A：SHA-256 分片目录（**推荐**） | 方案 B：Neovim `%`-编码路径 |
| :--- | :--- | :--- |
| **路径长度上限** | 固定 64 hex 字符，永不触碰 `NAME_MAX` (255B) | 深层嵌套项目路径（含中文/monorepo）极易超 255B 报错 |
| **跨平台/特殊字符** | 纯 `[0-9a-f]`，零转义问题 | 需处理 `%`、`\`、`:`、非 UTF-8 `OsStr` |
| **已有代码复用** | `src/navigation.rs` 已有 `document_key(path)` = SHA-256 | 需重新实现编解码 |
| **人类可读性** | 文件名不可直读，但可在 JSON 顶层存 `"path": "/abs/path.md"` 字段，`rg` 一搜即得 | 目录名可直接看出路径，但长路径很乱 |

**推荐目录布局**（位于 `$XDG_STATE_HOME/zmd/`，默认 `~/.local/state/zmd/`）：

```text
~/.local/state/zmd/
├── docs/
│   └── <sha256[0..2]>/
│       └── <sha256>/
│           ├── position.json   # 仅该文档的 Position（含 path 供排错）
│           ├── reviews.json    # 仅该文档的 Vec<ReviewComment>（无评论时不创建）
│           └── .lock           # 单文档粒度的 flock，消除全局锁竞争
└── positions.json.migrated     # 旧文件迁移后重命名备份（后续版本删除迁移逻辑）
```

**收益**：
- 每次打开/保存只读写 **1 个 ~500B 的小文件**，彻底消除单大 JSON 的反序列化/全量重写压力；
- `position.json` 与 `reviews.json` 拆开，普通阅读不触发评论文件 I/O，评论读写不影响位置记录；
- 多开 `zmd` 实例阅读不同文档时锁完全隔离，零阻塞。

### 7.2 轻量旧 `positions.json` 一次性迁移 Snippet（后续版本可删）

放在 `src/navigation.rs` 初始化 `StateStore` 时调用一次，代码极短、幂等、失败不影响正常启动：

```rust
/// Temporary one-shot migration from legacy single-file `positions.json`
/// to per-document `docs/<xx>/<sha256>/position.json`. Remove in a future release.
fn migrate_legacy_positions(state_dir: &Path) {
    let legacy = state_dir.join("positions.json");
    let Ok(bytes) = read_regular_bytes(&legacy, MAX_DOCUMENT_BYTES) else {
        return;
    };
    let Ok(map) = serde_json::from_slice::<HashMap<String, Position>>(&bytes) else {
        return;
    };
    for (key, pos) in map {
        if key.len() < 4 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let doc_dir = state_dir.join("docs").join(&key[..2]).join(&key);
        let target = doc_dir.join("position.json");
        if target.exists() {
            continue; // 新分片已存在则不覆盖
        }
        if fs::create_dir_all(&doc_dir).is_ok() {
            let _ = write_atomic(&target, &doc_dir, |file| serde_json::to_writer(file, &pos));
        }
    }
    let _ = fs::remove_file(&legacy);
}
```

---

## 8. 后续扩展预留（暂不阻塞主线）

- **快捷批注（Quick Annotations）**：Visual 选区按 `D` 直接生成 `[delete]` 批注；按 `R` 预填原文进入编辑框生成 `[replace]` 建议。
- **CLI / Hook 集成**：
  - `zmd --review <file>` / `--gate`：退出时将裁决 + 结构化评论输出到 `stdout`（JSON / Markdown）并返回约定退出码（`0` approve / `2` request changes），直接挂入 Claude Code / Codex Hook；
  - `zmd --export-reviews <file>`：无头模式直接导出当前未解决评论。

---

## 9. 分阶段实施计划与验收标准

- **Phase 1 — 状态存储重构与迁移**
  - 引入 `StateStore`（`docs/<xx>/<sha256>/position.json` + `reviews.json`）+ `migrate_legacy_positions`；
  - 单元测试覆盖：旧 `positions.json` 自动迁移、幂等性、并发单文档锁、损坏恢复。
- **Phase 2 — 内置多行编辑器（`src/app/editor.rs`）**
  - 完成 `event_key` 修饰键增强 + Bracketed Paste；
  - 实现 `CommentEditor`（Emacs 无模态默认 + Vim 完整模态、`MAX_COMMENT_CHARS = 5000`、CJK 软折行与硬件光标、Undo/Redo、`Ctrl-g` 切 `$EDITOR`）；
  - 单元测试全量覆盖 Emacs & Vim 键位表、CJK 宽字符边界、5000 字上限与撤销栈。
- **Phase 3 — 审阅闭环与 UI 呈现**
  - 实现 `ReviewComment`、三级抗漂移重定位 + `LiveReload` 自动标记 `Outdated`；
  - 实现 Visual `c` / Normal `gc` / `gr` Picker / `]c` `[c` / `gY` 一键复制 / 行内评论卡片 / Gutter 微标与选区高亮；
  - 新增 `IconSet` 审阅槽位并验证 `--icons nerd | unicode | ascii` 全量宽度与对比度。
- **Phase 4 — 端到端验证**
  - `cargo test`（含新增 PTY 测试验证多行输入、Bracketed Paste、OSC 52 导出）；
  - `tools/ui_review.py suite` + 2× HiDPI PNG 肉眼复查深/浅主题下的评论浮层、行内卡片、Gutter 徽标与 `gr` Picker。

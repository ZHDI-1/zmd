# `zmd` 架构与工程实现文档（Architecture & Implementation Guide）

## 当前实现与阅读入口

启动参数和配置由 [main.rs](../src/main.rs) 与 [config.rs](../src/config.rs) 解析。使用方式、键位和 TOML 示例见 [zmd(1)](../man/zmd.1)。本文开头描述本轮集成实现，后半保留历史方案供溯源。

```mermaid
flowchart LR
    A[Document 与 FoldState] --> B[build_inner]
    B --> C[页面几何与可见块间距]
    C --> D[块测量或缓存复用]
    D --> E[列表间距与复制位置]
    E --> F[正文行]
    E --> G[流式纯文本]
    F --> H[Viewport 与 DisplayList]
    I[评论卡片与图例占位] --> H
    H --> J[ui::frame]
    J --> K[paint 与 terminal]
```

### 从输入到一屏

[App](../src/app/mod.rs) 负责输入分发和状态转换。DocumentState 保存重载、书签、渲染输入和两类缓存，ViewportState 保存平移、期望列、侧栏和图边开关，UiState 保存命令前缀和未完成的操作。公开的 doc、folds、lines、cursor、top 继续由 App 持有。换行后用 [SourceLine 和 TextByte](../src/app/position.rs) 找回语义位置，表格同时记录字段。图中的同一源码行可能对应几十个画布行，[CanvasAnchor](../src/app/trace.rs) 因此还保存画布位置及命中标签的端点。

[PageGeometry](../src/layout/geometry.rs) 计算正文和外扩区域，右侧评论轨只压缩可能侵入它的区域。[SpacingRule](../src/layout/spacing.rs) 根据相邻可见块生成间距，列表等到子项行数已知后再处理。[折行](../src/text/wrapping.rs) 复用字素与断点，普通正文、均衡表头、字面评论分别选择策略。[宽度分配](../src/text/widths.rs) 支持按权重分配和按测量结果逐列增长。

[LayoutCache](../src/layout/cache.rs) 复用块内行，在使用时重新分配复制逻辑编号。折叠标志、源码视图、块内容、标题层级和布局参数参与复用判断。相邻间距、剧透遮罩及空行光标在缓存外处理。临时调整宽度先绕过缓存，回到原宽度仍能复用。上限为 16384 个块、估算载荷 32 MiB。渲染仍遍历可见块并构造连续的行数组，缓存节省重复测量，无法保证整次重排只与变动块数成正比。无头、源码放大和独立放大路径不填充缓存。

[Viewport](../src/app/viewport.rs) 将文档行和内联附件映射为屏幕行。滚动、硬件光标、提示和鼠标命中共享投影，不能用简单的行号相减代替。正文搜索和复制看不到评论虚拟行。[图布局](../src/diagram/graph_layout.rs) 在绘制时记录折线、徽标与节点坐标，[trace](../src/app/trace.rs) 按当前光标和可见范围选择相关边。[ui](../src/app/ui.rs) 合成行，[paint](../src/app/ui/paint.rs) 编码样式和链接，最终由 [terminal](../src/terminal.rs) 输出。可选的 [Kitty 公式预览](MATH_PREVIEW.md) 独立于文本行。

### 验证入口

- [等价性测试](../tests/layout_equivalence.rs) 在缩进阈值两侧比较收集与流式输出，在同一批按键、缩放和重载后比较缓存开关两条路径。
- [块缓存差分](../tests/layout_cache.rs) 核对字节、链接、样式和折叠。[图边测试](../tests/diagram_trace.rs) 核对路径与画布坐标。
- 运行 `cargo run --release --example layout_bench -- off` 和 `cargo run --release --example layout_bench -- on`。首轮单列，后续比较相同操作的中位数。计时覆盖同步 App 操作，不含终端绘制。搜索若未触发布局，计数器表示最近一次布局。

---

## 历史附录 · 初版架构设想

以下保留设计时的命名、依赖和伪代码。实际实现使用 crossterm 和自有字符网格，未采用下文的 Ratatui 方案。旧坐标公式未计入内联附件，当前实现见上文。

## 1. 总体架构与数据流

`zmd` 采用严格分层的 **单向不可变渲染管线**，彻底解耦「文档语义」、「折叠/交互状态」、「宽度感知布局」与「终端帧绘制」：

```mermaid
flowchart TD
    A["Input Layer<br/>File / Stdin / Parent-Dir notify Watcher"] --> B["Parser Layer<br/>comrak AST + Frontmatter + Callout + SourcePos"]
    B --> C["Document Model (IR)<br/>SectionTree + HeadingKey + FoldNodes + Links + Footnotes"]
    C --> D["State Layer<br/>FoldState + CursorState + VisualSelection + SearchState + NavHistory"]
    C --> E["Layout Engine (Width-Aware & Block-Cached)"]
    D --> E
    E --> F["VisualDocument<br/>Vec&lt;VisualLine&gt; + SourceLineMap + CopyLine + HyperlinkSpans + Osc66Runs"]
    F --> G["Ratatui Viewport Renderer<br/>CSI 2026 Sync Output + Hardware Cursor Sync + Sticky Bar + Overlays"]
```

### 关键架构不变量（Invariants）
1. **1 `VisualLine` == 1 终端物理行**（除 OSC 66 标题占 2 行，由 `VisualLine::Osc66Row` 显式占位成 2 条连续行）：视口渲染永远是 O(viewport_height) 的切片索引，绝不调用 `ratatui::widgets::Paragraph::wrap`。
2. **显示文本与控制序列彻底分离**：`VisualLine` 的 `Span` 中永远只含纯可见文本，OSC 8 链接、OSC 66 元数据、剪贴板 `CopyLine` 溯源全部作为出带（Out-of-band）元数据平行存储，保证宽度计算 100% 精确。
3. **语义色与渲染解耦**：Parser / Document IR 不存储具体 RGB 颜色，只存 `SemanticStyle` 枚举；切换主题无需重解析文件，仅重新映射样式。
4. **文档行号全程使用 `usize`**：彻底规避 `u16` 溢出（长文档 > 65,535 行）。

---

## 2. 推荐 Crate 依赖与模块划分

### 2.1 `Cargo.toml` 核心依赖
```toml
[dependencies]
# 解析
comrak = "0.36"                # 100% GFM + Frontmatter + Alerts + Footnotes + Math + Wikilinks + sourcepos
# TUI 与终端
ratatui = { version = "0.30", default-features = false, features = ["crossterm"] }
crossterm = { version = "0.29", features = ["use-dev-tty"] }
# CJK 与宽度
unicode-width = "0.2"
unicode-segmentation = "1"
# 语法高亮
syntect = { version = "5.2", default-features = false, features = ["default-fancy"] }
two-face = { version = "0.4", default-features = false, features = ["syntect-default-fancy"] }
# 文件监听、CLI、配置、搜索、剪贴板编码
notify = "8"
clap = { version = "4", features = ["derive"] }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
toml = "0.8"
dirs = "6"
sha2 = "0.10"
base64 = "0.22"
regex = "1"
ignore = "0.4"                 # .gitignore 感知目录搜索
libc = "0.2"                   # 原始 termios 用于 OSC 11 / OSC 66 CPR 探测
```
> 明确**不引入** `ratatui-image`、`image`、`resvg`、`reqwest`，保持单一轻量静态二进制与极速冷启动。

### 2.2 源码目录结构
```text
src/
├── main.rs                    # CLI 解析、stdin/文件入口、终端探测与事件循环启动
├── cli.rs                     # clap 参数定义
├── config.rs                  # ~/.config/zmd/config.toml 加载与默认值
├── terminal/
│   ├── mod.rs                 # TerminalCapabilities (OSC 66 / OSC 11 / OSC 8 / tmux / screen)
│   ├── probe.rs               # 原始 termios 启动前探测：OSC 11 + DA1、OSC 66 CPR 探测
│   ├── osc52.rs               # OSC 52 剪贴板（tmux DCS passthrough + screen 分片 + 本地工具双发）
│   ├── osc66.rs               # OSC 66 序列编码、CJK 单字分块、缩放宽度公式与安全降级
│   └── sync_output.rs         # CSI ?2026h / CSI ?2026l 帧同步输出封装
├── parser/
│   ├── mod.rs                 # comrak AST -> Document IR 转换（含深度/DoS 防护）
│   ├── frontmatter.rs         # YAML / TOML Frontmatter 解析为有序 KV 列表
│   ├── callout.rs             # GFM 5 种 + Obsidian 22 种 Callout 识别与折叠标志解析
│   └── links.rs               # 锚点 slugger、相对路径、wikilink、代码行引用 (file:L10) 解析
├── doc/
│   ├── mod.rs                 # Document, Block, Inline, Table, SectionTree, HeadingKey
│   ├── fold.rs                # 统一 FoldId / FoldState（标题子树 + <details> + Callout）
│   └── source_map.rs          # 字节偏移 <-> 1-based 源码行号映射
├── layout/
│   ├── mod.rs                 # LayoutEngine、三层宽度模型、块级缓存 (BlockCache)
│   ├── width.rs               # Grapheme 宽度测量（ASCII 快路径 + \u{FF9E}/\u{FF9F} 修正）
│   ├── wrap.rs                # CJK 逐字断行 + Kinsoku 避头尾 + 盘古之白 + URL 保护 + 前缀续行
│   ├── table.rs               # 三层列分类 + 数字列保护 + 二分收缩 + 自适应分隔线 + KV 卡片模式
│   ├── code.rs                # syntect/two-face 缓存高亮 + diff 背景渲染 + 无右边框布局
│   ├── math.rs                # 纯 Rust 2D Baseline LaTeX 数学布局引擎
│   ├── mermaid/
│   │   ├── mod.rs             # Mermaid 调度器与源码降级
│   │   ├── canvas.rs          # 2D 字符画布 + 语义 Role::{Node, Edge, Text}
│   │   ├── flowchart.rs       # Sugiyama 分层布局 + 正交通道路由（含 state/class/er）
│   │   └── sequence.rs        # 时序图参与者/消息/alt/loop 布局
│   ├── copy.rs                # CopyLine 溯源、软折行重组、GFM 表格重建
│   └── visual_doc.rs          # VisualDocument, VisualLine, VisualSpan, LineMeta
├── theme/
│   ├── mod.rs                 # SemanticStyle, ThemePalette, WCAG 对比度校验
│   └── builtin.rs             # Gruvbox Light/Dark, Catppuccin Latte/Mocha, Paper, Sepia, Terminal
├── navigation.rs              # 位置与评论按文档分片持久化，迁移旧位置文件，监听重载
├── review.rs                  # 选区锚定、重定位、状态与 Markdown 导出
├── app/
│   ├── mod.rs                 # App 状态机、事件分发、渲染调度
│   ├── cursor.rs              # 光标移动、scrolloff、硬件光标坐标同步、Visual 选区
│   ├── search.rs              # 增量搜索、正则/子串、标点归一化、滚动条刻度计算
│   ├── toc.rs                 # TOC 树过滤、弹窗/侧边栏切换、scrollspy
│   ├── nav.rs                 # 跳转历史栈 (Ctrl-O/I)、书签 (m/')、链接/脚注提示 (f)
│   ├── editor.rs              # 多行评论编辑器和撤销栈
│   └── review.rs              # 审阅选择器、评论跳转和卡片布局
└── ui/
    ├── mod.rs                 # Ratatui 根视图拼装（Sticky Bar + 正文 + Scrollbar + 状态栏）
    ├── document_view.rs       # 正文视口切片绘制、OSC 66 Cell Skip 写入、Visual 选区高亮
    ├── overlays.rs            # TOC 弹窗、脚注浮窗、Link/Code Hint 标签、RawCode、帮助弹窗
    └── table_zoom.rs          # 超宽表格聚焦横向滚动视图
```

---

## 3. 核心数据结构设计

### 3.1 文档语义树与统一折叠模型 (`doc/`)
```rust
/// 唯一标识重名标题，确保热重载后折叠/书签状态不丢失
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HeadingKey {
    pub title: String,
    pub occurrence: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FoldTarget {
    Heading(usize),     // SectionId
    Details(usize),     // DetailsId
    Callout(usize),     // CalloutId
    Frontmatter,
}

pub struct Section {
    pub id: usize,
    pub level: u8,                  // 1..=6
    pub key: HeadingKey,
    pub slug: String,
    pub source_line: usize,         // 1-based，用于 $EDITOR +line
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub blocks: Vec<BlockId>,       // 直属该标题下的块（不含子标题）
}

pub struct FoldState {
    pub collapsed: HashSet<FoldTarget>,
    pub persisted_headings: HashSet<HeadingKey>, // 重载后按 HeadingKey 恢复
}
```
- **折叠求值**：Layout 前先对 `SectionTree` 做一次线性遍历，跳过所有祖先在 `collapsed` 中的块，并在折叠头行注入折叠统计摘要（`folded_sections`, `folded_lines`）。这样光标移动、搜索、TOC 同步和行号映射天然与折叠态一致。

### 3.2 视觉行与出带元数据 (`layout/visual_doc.rs`)
```rust
pub struct VisualLine {
    pub spans: Vec<VisualSpan>,             // 纯可见文本 + 语义/解析样式，绝不含 ANSI 转义
    pub bg: Option<Color>,                  // 仅当 Some 时才右侧填充背景，否则绝不右补空格
    pub osc66: Option<Osc66LineSpec>,       // 若为 OSC 66 2 行标题的首行/次行
    pub meta: LineMeta,
}

pub struct LineMeta {
    pub source_line: usize,                 // 对应的原始 Markdown 行号
    pub section_id: Option<usize>,          // 所属章节（用于 Sticky Breadcrumb & Focus Mode）
    pub fold_owner: Option<FoldTarget>,     // 光标落在此行按 za 时操作的折叠块
    pub block_kind: BlockKind,              // Heading / Paragraph / Code(id) / Table(id) / Mermaid(id) / Math(id)
    pub content_start_col: u16,             // 有效正文起始列（硬件光标默认落点，跳过居中留白与 Org 竖线）
    pub copy: CopyLineMeta,                 // 逻辑行 Arc<str>、单元格坐标、是否省略等
    pub links: Vec<HyperlinkSpan>,          // 出带链接范围（用于 OSC 8 & Enter/f 跳转）
}
```

### 3.3 光标与选区模型 (`app/cursor.rs`)
```rust
pub enum Mode {
    Normal,
    VisualChar { anchor: CursorPos },
    VisualLine { anchor_row: usize },
    Search { forward: bool, query: String },
    TocPopup,
    LinkHints,
    CodeCopyHints,
    FootnotePopup(usize),
    TableZoom { table_id: usize, scroll_x: usize, scroll_y: usize },
    RawCode { code_id: usize, scroll_y: usize, scroll_x: usize, show_line_numbers: bool },
    Help,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CursorPos {
    pub row: usize,   // VisualDocument 中的视觉行索引 (0..lines.len())
    pub col: usize,   // 当前视觉行中的显示列偏移（Normal 模式下吸附到 content_start_col 或记忆列）
}
```
- **硬件光标同步**：每帧 `Ratatui` 渲染完毕后，在 `Normal` / `VisualChar` / `VisualLine` 模式下调用 `frame.set_cursor_position((screen_x, screen_y))`：
  - `screen_y = viewport.y + (cursor.row - scroll_top)`
  - `screen_x = viewport.x + cursor.col`（Normal 模式落在 `meta.content_start_col`）
  - 这样在 tmux 中随时按下 `prefix [`，tmux copy-mode 的初始光标会精确停在用户正在阅读的那一行正文起点！

---

## 4. 核心算法与关键实现细节

### 4.1 宽度计算与 CJK 断行引擎 (`layout/width.rs`, `layout/wrap.rs`)
1. **快速精准宽度**：
   - ASCII 快路径：扫描字节 `0x20..=0x7e` 直接 `+1`。
   - 非 ASCII 路径：按 `unicode_segmentation::UnicodeSegmentation::graphemes(s, true)` 切分，使用 `unicode_width` 计算每个 grapheme 宽度，并对半角片假名浊音符 `\u{FF9E}` / `\u{FF9F}` 补偿 `+1`（借鉴 `codex` & `treemd`）。
2. **中英混排 Token 化（融合 `pi-tui` + `codex`）**：
   - 将内联 `StyledSpan` 流切分为 `WrapToken`：
     - 连续 ASCII 单词/URL 保持为单个不可拆分 token（URL 仅在超宽时于 `/ ? & = _ - .` 后软断）。
     - **每个 CJK（Han / Hiragana / Katakana / Hangul / Bopomofo）grapheme 单独作为一个可断点 token**。
     - **Kinsoku 避头尾禁则**：行首禁则标点（`。，、；：？！）】》」”’…—`）与前一个 token 绑定不可拆开；行尾禁则标点（`（【《「“‘`）与后一个 token 绑定。
     - **虚拟盘古之白**（开关启用时）：若前 token 为 CJK 且后 token 为 ASCII 字母/数字（或反之），在两者之间注入宽度为 1 的虚拟 `VirtualSpace`（`CopyLine` 标记为 `omit`，复制时自动去除）。
3. **前缀与续行烘焙**：
   - 每个块计算 `(first_prefix, cont_prefix)`：
     - `org_prefix`：根据当前 `section.level` 生成 `[(level - 1) * indent]`，每级带低对比度 `│ `。
     - 叠加引用/Callout 前缀（`▋ `）与列表前缀（首行 `● ` / `10. `，续行等宽空格）。
   - `effective_width = block_budget.saturating_sub(prefix_width)`。
   - 折行后的每一条视觉行都直接拼接 `first_prefix`（第 0 行）或 `cont_prefix`（续行），**保证 100% 对齐，绝不顶回第 0 列**。

### 4.2 三层策略表格引擎 (`layout/table.rs`)
1. **预算扩展**：表格预算 `table_budget = (viewport_width - org_indent).min(max_table_width)`，允许宽表突破正文 `measure`。
2. **列分类与最小宽度**：
   - 扫描每列所有单元格，按 CJK 友好规则计算 `natural_width` 和 `min_token_width`（**关键修正**：CJK 字符最小不可分宽度为 2，绝不把整句中文当成单字词）。
   - 识别 **Numeric 列**（≥80% 单元格为数字/货币/百分比，固定最小宽度防数字折断）、**Compact 列**（短状态/ID）、**Narrative 列**（长文）、**TokenHeavy 列**（长 URL/路径/哈希）。
3. **二分列宽收缩**：
   - 若总自然宽度 ≤ 可用宽度，直接采用自然宽度。
   - 否则按 `TokenHeavy → Narrative → Compact` 顺序二分搜索列宽上限，将多余宽度均匀回填给仍未达自然宽度的列。
4. **窄屏自动降级（Key-Value 卡片模式）**：
   - 当每列不足 3 字符，或 `Compact`/`Numeric` 列被迫断词、或 ≥1/3 行折出 ≥5 行时，自动切换为 `Header  Value`（或极窄屏堆叠 `Header\n  Value`）卡片模式（用户也可按快捷键在网格/卡片/Table Zoom 间强制切换）。
5. **行分隔与对齐指示符**：
   - 表头下分隔线用 `━` 标出列对齐（`Left`: `━──`, `Right`: `──━`, `Center`: `━─━`）。
   - 数据行间按 `table_row_sep = always | adaptive | none` 绘制 `├┼┤` / `├╌┼╌┤`，奇数行施加主题柔和斑马纹。

### 4.3 OSC 66 自动探测与渲染 (`terminal/probe.rs`, `terminal/osc66.rs`)
1. **启动探测（raw mode 前一次性执行，总超时 ≤ 300ms）**：
   - 同一批写入并读取，减少 SSH RTT：
     - **OSC 11 背景色探测** + **OSC 66 CPR 探测** + **DA1 (`\x1b[c`) / DSR (`\x1b[5n`) 哨兵**：
       ```text
       \x1b]11;?\x07\x1b[6n\x1b]66;w=2; \x07\x1b[6n\x1b]66;s=2; \x07\x1b[6n\x1b[c
       ```
   - 解析 3 组 CPR `(x1, y1)`, `(x2, y2)`, `(x3, y3)`：当且仅当 **`x2 == x1 + 2 && x3 == x2 + 2`** 时判定支持 `OSC 66`（不论是否在 `$TMUX` 中，从而原生支持用户的魔改 tmux！）。
   - 探测完成后短暂 drain 迟到字节，防止污染首个按键事件。
2. **OSC 66 标题排版与安全写入**：
   - 标题缩放表（`s=2`，占 2 物理行）：H1 `(7,7)`、H2 `(5,6)`、H3 `(3,4)`、H4 `(2,3)`、H5 `(3,5)`、H6 `(1,3)`（可配置仅 H1–H3 启用 OSC 66，H4–H6 保持 1 行紧凑）。
   - 有效折行宽度：`scaled_width = (available_width / 2) * d / n`。
   - **CJK 单字分块**：按 `unicode_width` 切分 chunk，宽字符（`w > 1`）独立成块，发送 `\x1b]66;s=2:n={n}:d={d}:w={w};{chunk}\x1b\\`。
   - **修复 `mdfried` 的两大缺陷**：
     1. 写入 Ratatui Buffer 时在首格写入完整转义序列并将剩余 `width × 2` 格子标记 `skip = true`，**不关闭或立即恢复 DECAWM (`\x1b[?7h`)**；
     2. 渲染视口切片时，若 2 行 OSC 66 标题只有 1 行在视口内（上下边缘半裁切），**自动降级渲染该标题的 1 行普通样式文本**，绝不空白消失！

### 4.4 块级缓存与热重载保位 (`layout/mod.rs`, `app/watch.rs`)
- **两级缓存**：
  1. `HighlightCache: HashMap<(String, u64), Vec<StyledLine>>`：以 `(lang, code_hash)` 缓存 `syntect` 结果，resize 和非本块修改时 0 开销。
  2. `BlockLayoutCache: HashMap<(BlockId, usize, LayoutFlags), Vec<VisualLine>>`：以 `(block_id, width, flags)` 缓存布局行，折叠/展开或单块更新时其余块直接克隆复用。
- **热重载锚点保位**：
  - `notify` 监听文件父目录 + 120ms 防抖 + SHA-256 去重。
  - 重载前记录光标锚点 `(Option<HeadingKey>, relative_line_in_section, source_line)`。
  - 重载后先按 `HeadingKey` 恢复 `FoldState`，再优先按 `(HeadingKey, relative_line)` 定位光标，若标题改名则按最近的 `source_line` 定位，视口相对偏移保持不变。

### 4.5 剪贴板与同步输出 (`terminal/osc52.rs`, `terminal/sync_output.rs`)
- **OSC 52 投递**：
  - Base64 编码后检查长度（xterm/tmux 安全上限 74,994 字节）。
  - 检测到 `$TMUX`：自动包装 `\x1bPtmux;\x1b\x1b]52;c;<b64>\x07\x1b\\`（内部 ESC 双写）。
  - 检测到 `$STY`（GNU screen）：按 76 字节分片包装 DCS。
  - 同时可选尝试本地原生剪贴板工具（非 SSH 时），并在状态栏显示 `Copied 142 bytes via OSC 52 (tmux)`。
- **零闪烁帧输出**：每次 `terminal.draw(...)` 前后向 stdout 写入 `\x1b[?2026h` 与 `\x1b[?2026l`。

---

## 5. 测试与验证体系

1. **单元测试（纯函数确定性验证）**：
   - `wrap.rs`：中英混排、避头尾禁则、虚拟盘古之白、ZWJ Emoji、`\u{FF9E}`、URL 不误断、多层 Org 缩进 + 引用 + 列表嵌套续行对齐。
   - `table.rs`：三层列分类、数字列保护、CJK 单元格不提前转置、二分缩放收敛、KV 卡片降级、GFM 表格复制重建。
   - `fold.rs`：标题子树折叠、重名标题 `HeadingKey` 重载保态、`<details>` 与 Callout 嵌套折叠。
   - `math.rs` & `mermaid/`：叠式分式/矩阵 baseline 对齐、5 类 Mermaid 图画布边界与源码降级。
   - `osc52.rs` & `osc66.rs`：tmux DCS 转义、CJK 单字 OSC 66 chunk 计算、半裁切降级。
2. **快照测试（Snapshot Tests）**：
   - 在 60 / 80 / 100 / 140 列四种典型 tmux 分屏宽度下，对综合中文+英文+表格+代码+Callout+Mermaid+Math 测试文档做视觉行布局快照回归。
3. **实机终端冒烟测试**：
   - 在真实 tmux 分屏 + SSH 环境下验证：原生鼠标划词无右边框污染、光标跟随 + `prefix [` copy-mode 直接定位、Vim `v`/`V`/`y` 复制回本地剪贴板、Gruvbox Light 浅色主题对比度、OSC 66 自动探测与降级。

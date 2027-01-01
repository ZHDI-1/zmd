# 排版引擎与相关子系统 — 设计、架构与实现总览

> 本文记录重构前的实现与设计动机。当前模块、缓存边界和显示行模型见 [架构入口](ARCHITECTURE.md)。旧行号仅用于定位历史版本。

> **范围**：基于 `zmd` (`v0.1.1`) 当前 `src/` 实际代码的现状技术文档。
> **说明**：[`docs/ARCHITECTURE.md`](ARCHITECTURE.md) 是一份已过时的实现前 v0 蓝图（其中仍描述了 `ratatui`、`src/parser/`、`src/doc/` 和 `BlockCache`）。当前生产代码是一个**纯 `crossterm` 自定义单元格行渲染器**，完全不依赖 `ratatui`。

---

## 1. 顶层架构与端到端流水线

`zmd` 通过一条确定性、以函数式变换为主的流水线完成 Markdown 渲染：

1. **解析与降级（`src/document.rs`）**：Markdown 源码 → `comrak` AST + 预处理（prepass）→ 扁平化、带索引的 `Document` IR（`blocks`、`sections`、`folds`、`footnotes`）。
2. **文本塑形与折行（`src/text.rs`）**：行内 `Span` → 显示 `Glyph`（字素簇、CJK 宽度、中英文盘古空格、双向控制字符净化、字节精确的 `CopyBytes`）→ 遵循避头尾（Kinsoku）规则的折行 `Vec<Glyph>`。
3. **排版引擎（`src/layout/`）**：`Document` + `FoldState` + `LayoutOptions` + `width` → 扁平 `Vec<Line>`（交互模式）或流式 `Line`（无头 `--plain` / 非 TTY 模式）。专用子引擎分别处理表格（`table.rs`）、语法高亮代码（`code.rs`）、二维 LaTeX 数学公式（`math.rs`）和 Mermaid v11 图表（`diagram/`）。
4. **交互视口与子系统（`src/app/`）**：`App` 持有 `Vec<Line>`，计算视口保留区（侧边栏、宽屏评论轨道），驱动光标/选区（`motion.rs`）、搜索（`search.rs`）、链接（`links.rs`）与评论锚定（`review.rs`）。
5. **帧合成与终端输出（`src/app/ui.rs`、`src/terminal.rs`）**：将可见 `Line` + 渲染期**虚拟行**（窄屏内联评论卡片）+ 外框组件（顶栏、底栏、侧边栏、滚动条、宽屏右侧评论轨、弹窗）合成为包含原始 ANSI SGR、OSC 8 超链接与 OSC 66 缩放标题的 `Vec<Row>`，再通过 `crossterm` 差分刷屏。

```mermaid
flowchart TD
    MD["Markdown 源码 (UTF-8)"] --> Pre["document/prepass.rs + html_lower.rs"]
    Pre --> Doc["Document IR (blocks, sections, folds, footnotes)"]

    Doc --> LayoutEntry{"layout::build() vs layout::stream()"}
    Config["Config + Palette + IconSet + FoldState"] --> LayoutEntry

    subgraph LayoutEngine["src/layout/ (~4.5k LOC)"]
        LayoutEntry --> Folds["传递折叠可见性计算"]
        Folds --> Gap["块间间距与 H2 微横线 (build_inner)"]
        Gap --> Ctx["Layout::context() (边距、缩进、前缀)"]
        Ctx --> Dispatch["Layout::block() 分发"]
        Dispatch --> TextWrap["text::glyphs() & text::wrap()"]
        Dispatch --> Table["layout/table.rs (三类列宽 + 自动卡片)"]
        Dispatch --> Code["layout/code.rs (HighlightCache + ANSI)"]
        Dispatch --> Math["math.rs (2D LaTeX)"]
        Dispatch --> Diagram["diagram/ (Mermaid v11)"]
        TextWrap & Table & Code & Math & Diagram --> Post["后处理: list_spacing, blank_cursors, mask_spoilers"]
    end

    Post -->|"stream()"| Plain["纯文本 / ANSI stdout (--headless)"]
    Post -->|"build()"| Lines["App.lines: Vec&lt;Line&gt;"]

    subgraph AppSubsystems["src/app/ (~9.5k LOC)"]
        Lines --> Motion["motion.rs (光标、选区、文本对象)"]
        Lines --> Search["search.rs (SearchRow + 折叠展开缓存)"]
        Lines --> Links["links.rs (OSC 8、跳转提示、预览)"]
        Lines --> Review["review.rs (CommentAnchor、内联框架)"]
        Lines --> Viewport["app/mod.rs (top、pan、侧边栏、轨道保留区)"]
    end

    Viewport & Motion & Search & Links & Review --> UI["app/ui.rs::frame() (行 + 虚拟行 + 轨道 + 外框)"]
    UI --> Rows["Vec&lt;terminal::Row&gt; (SGR + OSC 8 + OSC 66)"]
    Rows --> Term["terminal.rs (crossterm 差分刷屏)"]
```

### 模块规模与职责映射

| 模块 | 代码行数 | 核心职责 |
| --- | ---: | --- |
| `src/document.rs`（含 `prepass.rs`、`html_lower.rs`） | ~2,037+ | `comrak` AST 降级、frontmatter、`<details>`、callout、TeX 保护、`Document` IR |
| `src/text.rs`（含 `char_tables.rs`） | ~654+ | `Span` → `Glyph`、字素宽度、盘古空格、Kinsoku 折行、URL 保护、`CopyBytes` |
| `src/layout/mod.rs` | 2,519 | `build`/`stream`、折叠求值、几何计算（`Layout::context`、`BlockFrame`）、间距、块分发、后处理 |
| `src/layout/table.rs` | 1,412 | 三类列宽求解器、二分压缩、Booktabs/Minimal/Box 网格、自动卡片（`CardReason`）、TSV/CSV/MD 复制 |
| `src/layout/code.rs` | 578 | `HighlightCache`（`syntect` + `two-face`）、diff 行着色、ANSI SGR 解析与净化 |
| `src/math.rs` | ~1,800 | 二维基线对齐 LaTeX 渲染器（`\frac`、`\sqrt`、矩阵、上下标） |
| `src/diagram/` | — | Mermaid v11 解析器 + Sugiyama/网格/时序/状态/饼图/ER 纯文本画布渲染器 |
| `src/icons.rs` & `src/theme.rs` | ~1,800 | 经验证的 Nerd Font / Unicode / ASCII `IconSet` 与 `Palette` 语义 `Role`/`Surface` 令牌 |
| `src/app/mod.rs` | 3,103 | `App` 核心大对象：事件循环、视口计算、`rebuild`/`relayout`、滚动/平移、按键分发、持久化 |
| `src/app/ui.rs` | 2,523 | `frame()` 合成器：ANSI 绘制、光标槽、宽屏评论轨、窄屏虚拟行、外框、弹窗叠加 |
| `src/app/editor.rs` | 1,905 | 内置 Emacs/Vim 评论编辑器组件 |
| `src/app/links.rs` | 994 | 链接聚焦、提示标签、外部打开、悬停预览 |
| `src/app/motion.rs` | 734 | `Cursor`、`Selection`、词/字串移动、文本对象、复制范围提取 |
| `src/app/review.rs` | 690 | `CommentAnchor` 定位、评论轨道/内联框架辅助、导出 |
| `src/app/search.rs` | 549 | 逻辑单元 `SearchRow`、正则/字面/源码搜索、折叠文档的展开排版缓存 |
| `src/terminal.rs` | — | `Row`、`Capabilities`、`ColorMode`、`crossterm` 差分刷屏 |

---

## 2. 核心数据结构与所有权

### 2.1 文档中间表示 `Document`（`src/document.rs`）
`Document` 解析后即不可变（仅在文件重载或切换文档时整体替换）：
- `blocks: Vec<Block>` — 按文档顺序排列的扁平可渲染块列表。
  - 每个 `Block` 携带：`kind: Kind`（Prose、Heading、Code、Table、Math、Diagram、Image、Rule、Frontmatter、Details、CalloutTitle、Footnote 等）、`source: usize`（1-based Markdown 源码行号）、`section: Option<SectionId>`、`fold: Option<FoldId>`（本块拥有/可切换的折叠）、`owner: Option<FoldId>`（可隐藏本块的外层折叠）、`prefixes: Vec<Prefix>`（嵌套栈：`Quote`、`Callout(slot)`、`Description`、`List(marker)`、`Bullet { depth, shown }`、`Task { state, shown }`）、`container_path: Vec<ContainerId>`（外层引用/callout/列表容器标识，用于块间空行裁剪）、`list_path: Vec<(usize, usize)>`（`(list_id, item_idx)` 祖先链，供 `apply_list_spacing` 使用），以及 `tight: bool`。
- `sections: Vec<Section>` — 标题层级表（`level`、`title`、`source`、`block`、`fold`、`parent`）。
- `folds: Vec<Fold>` — 可折叠区域（`key: FoldKey`、`kind: FoldKind`、`parent: Option<FoldId>`、`lines: RangeInclusive<usize>`、`sections: usize`、`closed: bool`）。
- `source: String`、`starts: Vec<usize>` — 原始 UTF-8 文本与各行起始字节偏移，用于源码行查询与 `raw:` 搜索。

### 2.2 文本与字素层（`src/text.rs`）
- `Span`：逻辑行内片段（`text`、`style: Style`、`target: Option<Target>`、`spoiler: Option<SpoilerId>` 等）。
- `Glyph`：最小渲染字素簇：
  - `text` + 缓存的终端显示宽度 `width`（通过 `unicode-width` 计算为 `0`、`1` 或 `2` 格，叠加 Nerd Font PUA 覆写）。
  - `style: Style`（语义 `Role`、粗体/斜体/下划线/删除线/暗化，以及语法高亮或 ANSI 代码块带来的真彩色覆写）。
  - `target: Option<Target>`（带外超链接/锚点/脚注目标，不占用显示宽度）。
  - `copy: CopyBytes` — 将显示字素映射回精确的逻辑字节区间（`Range<usize>`），保证盘古空格、软连字符或装饰图标在复制时不会产生多余字符。
- `text::glyphs()` 将 `&[Span]` 转换为 `(Vec<Glyph>, String)`（字素序列 + 规范逻辑文本）。
- `text::wrap()` 使用 Kinsoku 断行规则（`char_tables.rs`）与 URL 保护，将 `&[Glyph]` 按目标单元格宽度折行。

### 2.3 排版输出与工作状态（`src/layout/mod.rs`）
- **`Line`** — 排版、移动、搜索、评论与 UI 共同使用的通用视觉行单元：
  - **水平几何**：`x: usize`（文档坐标系中的左边距）、`width: usize`（行正文宽度预算）、`cursor_x: Option<usize>`（空行上下文光标列）。
  - **前缀与容器轨道**：`prefix: Vec<Glyph>`（缩进/引用/callout/列表符号字素）、`prefix_surfaces: Vec<Option<Surface>>`（逐前缀字素的背景填充）、`container_ends: Vec<(usize, Option<Surface>)>`（每个外层容器在 `prefix` 中的截断位置，供 `trim_blank_to_containers` 使用）。
  - **正文内容**：`content: Vec<Glyph>`（可选择、可搜索的正文字素）。
  - **反向索引**：`source: usize`（1-based 源码行号）、`block: Option<BlockId>`、`section: Option<SectionId>`、`fold: Option<FoldId>`。
  - **视觉元数据**：`surface: Option<Surface>`（整行背景底色，如代码块/callout/表格）、`table_cards: bool`（标记表格自动卡片行）、`large: Option<LargeHeading>`（H1/H2 的 OSC 66 Kitty 缩放标题元数据）、`copy: CopyLine`（`Text { logical, text }` 用于还原折行段落，`Table` 用于语义 TSV/CSV/MD 复制，或 `Raw`）。
- **`LineContext`** — 传入 `Layout::block()` 的单块排版上下文：
  - 包含 `x`、`width`、`source`、`block`、`section`、`fold`、`first`、`continuation`、`first_surfaces`、`cont_surfaces`、`container_ends`、`surface`、`quoted`。
- **`BlockFrame`** — `v0.1.1` 新抽离的共享框架结构体（`x`、`width`、`section_indent`），由 `section_body_frame()` 返回。目前仅被窄屏内联评论卡片使用，**尚未与 `Layout::context()` 统一**。
- **`Layout<'a>` 与 `LineStream<'a>`**：
  - `Layout` 持有 `options: LayoutOptions`、`icons: &'a IconSet`、`lines: Vec<Line>`、`logical: usize`（单调递增的逻辑段落编号）、`stream: Option<LineStream<'a>>`。
  - 当 `stream` 为 `Some` 时，`build_inner` 按块或按顶层列表组增量回调输出，不在内存中累积完整 `Vec<Line>`。

### 2.4 终端帧输出（`src/terminal.rs`）
- **`Row`**：代表一个终端屏幕行，包含 `text: String`（预编码的 ANSI 转义序列 + UTF-8 文本）以及可选的 OSC 66 缩放元数据 `scaled`。
- `ui::frame(app)` 返回 `(Vec<Row>, (cursor_x, cursor_y))`。

---

## 3. 坐标系与空间模型

`zmd` 目前隐式存在 **6 套独立坐标系**，但全部使用裸 `usize`（尚未引入强类型 newtype）：

| # | 坐标系 | 原点与单位 | 存储位置 | 转换方式 |
| --- | --- | --- | --- | --- |
| 1 | **源码行（Source Line）** | 1-based Markdown 行号 | `Block.source`、`Line.source`、`CommentAnchor.source_line` | `layout::closest()`、`Document::resolve()` |
| 2 | **逻辑字节（Logical Byte）** | 逻辑段落内的 UTF-8 字节偏移（`CopyLine::Text.logical`） | `Glyph.copy`（`CopyBytes`）、`Position.text_byte`、`SearchMatch` | `App::wrapped_row()`、`motion::yank_text()` |
| 3 | **视觉行（Visual Row, `row`）** | `App.lines: Vec<Line>` 的 0-based 索引 | `Cursor.row`、`App.top`、`Selection` | `App::rebuild()`、`layout::build()` |
| 4 | **屏幕 Y（Screen Y, `screen_y`）** | 文档视口内的 0-based 终端行（`0..body_height`） | 在 `ui::frame()` 与 `App::ensure_visible()` 中临时计算 | `row - app.top` **+ 累计窄屏内联评论虚拟行数** |
| 5 | **内容列（Content Col, `col`）** | `line.content` 内的 0-based 单元格偏移（未平移，不含 `line.x` 和 `prefix`） | `Cursor.col`、`App.curswant`、`Selection` | `motion.rs`、`App::fix_column()` |
| 6 | **屏幕 X（Screen X, `screen_x`）** | 0-based 终端列（`0..app.width`） | 在 `ui::line()`、`ui::marker()`、`review_rail_rect()` 中计算 | `sidebar_width + line.x + prefix_w + col - pan` |

### 水平几何模型

在文档窗格内（`doc_width = app.width_for_document()`，已扣除 `sidebar_width` 与 `review_rail_reserve`）：
1. `document_margins(doc_width, config)` 计算左右留白与可读正文宽 `body`（`config.measure` 截断至 `doc_width`，`Alignment::Full` 时占满）。
2. `document_x(doc_width, body, alignment)` 决定文档整体起始列（居中 / 居左 / 铺满）。
3. **章节缩进（`config.section_indent`，当 `body >= 40` 默认开启）**：
   - 标题（`H1`–`H6`）保持**凸出对齐**在 `document_x`。
   - 章节正文块（段落、列表、代码、表格、图表、内联评论卡）额外缩进 `section_indent_width(section_level)`（标题下缩进 `2` 格）。
   - 开启 `config.org_indent` 时改为绘制多级竖向引导线。
4. **宽块与水平平移**：
   - 宽表格、代码块、数学公式、Mermaid 图表可向右借用留白（最多至 `doc_width`）；仍超出时发生水平溢出。
   - `App.block_overflow: HashMap<BlockId, usize>` 记录各块溢出宽度，`App.pan: HashMap<BlockId, usize>` 记录逐块水平滚动量（`zh`/`zl` 或 `h`/`l` 自动平移）。
5. **光标槽（`ui::marker`）**：
   - 绘制在正文/前缀左侧固定列（通常为 `line.x.saturating_sub(2)` 或 `0`），空行使用 `line.cursor_x`（`A2` 上下文光标）。

---

## 4. 排版引擎流水线详解（`src/layout/`）

### 阶段 1：入口与折叠可见性（`build_inner`，`src/layout/mod.rs:344`）
- `layout::build()` 构造 `stream: None` 的 `Layout`，返回完整 `Vec<Line>`。
- `layout::stream()` 构造 `stream: Some(LineStream)` 的 `Layout`，按块（或按顶层列表组，以便 `apply_list_spacing` 看到相邻兄弟项）增量写出。
- **传递折叠表**：预先遍历 `doc.folds` 计算 `unavailable: Vec<bool>`。若折叠在 `FoldState` 中被覆盖为关闭，或默认关闭（`Frontmatter::Closed` / `fold.closed`），或其父折叠不可用，则标记为不可用。
- 凡 `owner` 折叠不可用的块直接跳过。

### 阶段 2：块间间距与 H2 微横线（`build_inner`，`src/layout/mod.rs:396–545`）
在前一个已输出块与当前块之间，通过一段大型 `if/else` 阶梯计算：
- `gap: usize`（`0`、`1` 或 `2` 行空行），取决于：
  - 间距档位 `Spacing`（`Compact` / `Balanced` / `Airy`）；
  - 标题层级切换（如 H1/H2 前留更多呼吸感，连续标题之间零空行）；
  - 紧密 vs 松散列表项（`block.tight`、共享 `list_path`）；
  - 共享 `container_path`（引用/callout 内部的空行需保留左侧连续轨道）。
- **H2 微横线**：按配置在 H2 下方插入 `▔` 微细分隔线。
- **容器前缀裁剪（`trim_blank_to_containers`）**：在引用/callout 内部的块间空行上，将 `prefix`、`prefix_surfaces` 和 `container_ends` 截断到 `shared_containers`，既保持竖轨不断裂，又避免残留列表符号或底色泄漏。

### 阶段 3：单块几何框架与前缀构建（`Layout::context`，`src/layout/mod.rs:845–1115`）
对每个可见块：
1. 计算 `document_margins` → `body` → `x`（`document_x`）与 `section_indent_width`。
2. 遍历生成首行前缀 `first`、续行前缀 `continuation`（及对应底色数组与 `container_ends`）：
   - `org_indent` 竖向层级引导线（若启用）；
   - `block.prefixes`（`Quote`、`Callout`、`Description`、`List`、`Bullet`、`Task`），在 `section_indent && !org_indent && budget >= 40` 时为列表追加 2 格缩进；
   - 当 `used + width + 2 > budget` 时停止追加前缀，确保极窄窗口下优雅降级。
3. 返回携带剩余正文宽度预算的 `LineContext`。

### 阶段 4：块类型分发与专用子引擎（`Layout::block`，`src/layout/mod.rs:1117+`）
- **折叠徽章**：若 `block.fold` 已折叠，拼接 `+{lines} lines · {sections} sections`（使用 `icons.typo.mid_dot`）。
- **`Kind::Prose` / `Kind::Heading`**：经 `text::glyphs()` 与 `text::wrap()` 生成带 `CopyLine::Text { logical, text }` 的 `Line`。终端支持时，H1/H2 附加 `LargeHeading`（OSC 66）。
- **`Kind::Code`（`src/layout/code.rs`）**：
  - 使用 `HighlightCache`（`syntect` + `two-face` 词法集，按 `(lang, theme, code_hash)` 缓存）。
  - 自动识别 diff 块（`+`/`-`/`@@`）并施加行级 diff 底色。
  - 支持 `ansi` / 终端输出块的 SGR 解析与安全净化。
  - 支持折行（`W`）、源码模式（`R`）与行号（`#`）。
- **`Kind::Table`（`src/layout/table.rs`）**：
  - **三类列宽分析**：将列归类为 `Compact`（数字/短键/徽章）、`Medium`、`Prose`（长文本），计算自然宽与最小宽。
  - **折行统计二分压缩**：当总宽超出预算时，优先压缩 `Prose`（其次 `Medium`）列，在保住紧凑列不被打碎的前提下最小化总折行高度。
  - **自动卡片降级（`CardReason`）**：若压缩后仍不可读（过窄、严重折行，或手动按 `T` 切换），自动切换为纵向键值卡片并附带 C2 说明行，标记 `table_cards = true`。
  - **网格绘制**：支持 `Booktabs`、`Minimal`、`Box` 边框风格（`zB`）及可选行分隔线（`zS`）。
  - **语义复制**：附加 `CopyLine::Table`，无论是否折行或卡片化，`yt`/`yc` 始终复制干净的 TSV/CSV/Markdown。
- **`Kind::Math`（`src/math.rs`）**：二维基线盒模型排布行间/行内 LaTeX 并转为 `Line`。
- **`Kind::Diagram`（`src/diagram/`）**：Mermaid v11 流程图、时序图、状态图、ER 图、饼图等纯文本画布渲染为带样式的 `Line`。

### 阶段 5：后处理流水线（`src/layout/mod.rs:634–775`）
1. **`apply_list_spacing(doc, lines, mode)`**：
   - `Source`：空操作，严格遵循 Markdown 源码空行。
   - `Structural`（默认）：统计每个 `(list_id, item_idx)` 包含的不同 `BlockId` 数量；任何复合列表项（≥ 2 个块，如嵌套列表/代码块/多段落）在结束时与下一个兄弟项之间插入 1 个空行，并通过 `trim_blank_to_containers` 裁剪前缀。
   - `Wrapped`：凡折行 ≥ 2 视觉行的列表项前后插入 1 个空行。
   - *注*：`build()` 中在全部行生成后运行一次；`stream()` 中按顶层列表组运行。
2. **`assign_blank_cursors(lines, default_x)`**：
   - 正反向扫描最近非空行的正文起始列（`prev_cols` / `next_cols`），为空行写入 `line.cursor_x`（`A2` 上下文光标），避免 `j`/`k` 经过空行时光标跳回第 0 列。
3. **`mask_spoilers(lines, revealed_spoilers)`**：
   - 将未展开剧透（spoiler）对应的字素替换为等宽遮罩字符。

---

## 5. 相关子系统与耦合关系（`src/app/`）

### 5.1 视口、动态重排与滚动（`src/app/mod.rs`）
- `App` 是中心状态容器（约 70 个字段，3,103 行）。
- **文档可用宽度（`width_for_document`，第 500 行）**：
  ```text
  doc_width = app.width - sidebar_width() - review_rail_reserve()
  ```
- **宽屏评论轨道“零重排优先”逻辑（`review_rail_reserve` / `review_rail_rect`，第 514–588 行）**：
  - 调用 `layout::document_margins(avail, &config)` 与 `layout::document_x(...)` 计算正文右侧的自然留白。
  - 若自然留白已足够放下 `BREATH_GAP + rail_width + RIGHT_PAD`，则 `review_rail_reserve()` 返回 `0`（**正文完全不重排**）。
  - 否则若总宽仍满足宽轨阈值，仅扣除最小缺口 `needed - natural_right`，让正文温和收窄。
  - 低于宽轨阈值时 `review_rail_rect()` 返回 `None`，自动降级为**窄屏内联虚拟行**模式。
- **全量重建（`rebuild()` / `relayout()`，第 656–700 行）**：
  - 从头调用 `layout::build(&self.doc, ...)` 重排整篇文档。
  - 扫描全部 `self.lines` 重算 `block_overflow`。
  - 通过 `(source, text_byte)` 锚点恢复光标位置（`reposition_place`）。
- **滚动补偿（`ensure_visible()`，第 902–922 行）**：
  - 必须逐行调用 `self.inline_extra_rows_after(row)` 累加窄屏内联评论卡片占用的虚拟行高度，确保光标及展开卡片不会滚出屏底。

### 5.2 帧合成器与虚拟行（`src/app/ui.rs`）
- `ui::frame(app)`（第 1998 行）逐行拼装终端帧：
  1. 可选顶栏（1 行）。
  2. 文档正文区（`body_height` 行）：
     - 从 `app.top` 开始遍历 `visual_row`。
     - 通过 `ui::line()` 渲染每条 `Line`（驱动 `Ink` SGR 状态机、`marker()` 光标槽、搜索高亮、可视选区反色、链接聚焦与提示、水平 `pan` 裁剪以及 OSC 8 / OSC 66 序列）。
     - **虚拟行注入**：渲染完某条 `visual_row` 后，若窄屏内联评论模式激活且该行有展开/编辑中的评论，`ui::frame()` 立即注入 N 条合成 `Row`（上空行、微横线、评论/编辑区、下空行），并通过 `layout::section_body_frame()` 对齐正文。
     - **宽屏右轨叠加**：若 `app.review_rail_rect()` 为 `Some((rail_x, rail_w))`，将评论轨道单元格叠加绘制到已渲染文档行的右侧。
     - **侧边栏与滚动条**：前置大纲侧边栏（若开启）并追加右边缘滚动条。
  3. 可选底栏 / 状态栏 / 命令提示行（1 行）。
  4. 模态弹窗（帮助、大纲、文件选择、链接预览、评论列表等）覆盖绘制在 `Vec<Row>` 上。

### 5.3 `Vec<Line>` 的其他消费者
- **`motion.rs`（734 行）**：直接操作 `&[Line]` 与 `Line.content: Vec<Glyph>`，实现 Vim 移动（`w/W/b/B/e/E/ge`、`0/^/$/g_`、`f/F/t/T/%`、`{/}`）、文本对象（`iw/aw/ip/i"/i(`）以及基于 `CopyLine` + `CopyBytes` 的选区复制。
- **`search.rs`（549 行）**：按 `CopyLine::Text.logical` 将跨软折行的 `Line` 归组为逻辑 `SearchRow` 以支持跨行匹配；当文档存在已关闭折叠时，`Prompt` 会额外缓存一份**全展开的完整 `layout::build()`** 用来搜索隐藏内容。
- **`review.rs`（690 行）**：将持久化的 `CommentAnchor`（源码行 + 引用上下文 + 标题路径）重新定位到当前 `App.lines` 的 `visual_row`，并提供 `narrow_inline_frame()`（复用 `layout::section_body_frame()`）和 `inline_extra_rows_after()`（同时被 `App::ensure_visible()` 与 `ui::frame()` 调用）。

---

## 6. 当前架构痛点与扩展瓶颈

以下 6 个结构性问题在近期功能迭代（尤其是 `v0.1.1` 文档评审功能）中暴露最明显，也是后续演进的主要阻力：

### 1. 缺少块级增量排版缓存
- **位置**：`App::rebuild()`（`src/app/mod.rs:656`）、`layout::build()`（`src/layout/mod.rs:285`）。
- **问题**：每次切换折叠、缩放窗口、开关侧边栏、评论轨道触发重排或展开剧透，都会从块 0 到块 N **全量重排**整条 `Vec<Line>`。目前只有语法高亮有缓存（`HighlightCache`），表格求解、Mermaid 图表、LaTeX 公式与文本折行全部重复计算。
- **影响**：交互延迟随文档长度线性增长；局部状态变化引起全局冗余计算。

### 2. 几何计算分散（缺乏单一事实来源）
- **位置**：`Layout::context()`（`src/layout/mod.rs:845`）、`section_body_frame()`（`src/layout/mod.rs:300`）、`App::review_rail_reserve()` / `review_rail_rect()`（`src/app/mod.rs:514–588`）、`ui::line()` / `ui::marker()`（`src/app/ui.rs`）。
- **问题**：`document_margins`、`body`、`document_x`、`section_indent_width` 以及光标槽 X 偏移在 4 处以上各自重复计算。`v0.1.1` 为内联评论卡片抽出了 `BlockFrame`（`section_body_frame`），但 `Layout::context()` 本身仍保留着内联算式。
- **影响**：新增 UI 元素（内联卡片、侧轨、标注）极易与正文/代码块出现 1–2 格对齐偏差（`v0.1.1` 迭代中已实际踩坑）。

### 3. 间距引擎耦合且虚拟行模型割裂
- **位置**：`build_inner()`（`src/layout/mod.rs:396–545`）、`apply_list_spacing()`（`src/layout/mod.rs:696`）、`App::ensure_visible()`（`src/app/mod.rs:902`）、`ui::frame()`（`src/app/ui.rs:1998`）。
- **问题**：
  - 块间空行、H2 微横线、容器裁剪和列表间距分散在 `build_inner` 的命令式 `if/else` 阶梯与独立的后处理 pass 中。
  - **内联附加内容**（窄屏评论卡片）不属于排版模型，而是在 `ui::frame()` 中临时注入虚拟行，迫使 `App::ensure_visible()` 重复计算高度（`inline_extra_rows_after`），并打破了 `visual_row` 与 `screen_y` 的 1:1 映射。
- **影响**：未来任何内联扩展（行内诊断、diff 块、图片占位、悬停卡片、脚注原地展开）都不得不分别侵入 `ui::frame()` 和 `ensure_visible()`。

### 4. 无类型坐标系与过载的 `Line` 结构
- **位置**：`Line`（`src/layout/mod.rs`）、`Cursor`（`src/app/motion.rs`）、`ui.rs`、`review.rs`。
- **问题**：6 套坐标系全为裸 `usize`；`Line` 同时混杂了几何位置（`x`、`width`、`cursor_x`）、前缀渲染（`prefix`、`prefix_surfaces`、`container_ends`）、语义反查（`source`、`block`、`section`、`fold`）、复制语义（`copy`）和终端协议提示（`large: Option<LargeHeading>`）。
- **影响**：修改渲染或导航逻辑心智负担重，跨坐标系误用无法在编译期捕获。

### 5. `App`（3.1k 行）与 `ui.rs`（2.5k 行）紧耦合
- **位置**：`src/app/mod.rs`、`src/app/ui.rs`。
- **问题**：`App` 混杂了文档状态、视口/滚动几何、分栏布局（侧边栏 + 文档 + 右轨）、按键状态机、弹窗栈和持久化；`ui.rs` 直接访问 `App` 私有字段，在拼装 ANSI 字符串的同时兼做布局计算（轨道裁剪、虚拟行折行、弹窗尺寸）。
- **影响**：难以在不构造完整 `App` 的情况下对视口/合成器做单元测试；难以扩展多窗格或分屏视图（如 diff 视图、大纲与评论轨并存）。

### 6. 流式输出与内存模式的双路径复杂度
- **位置**：`build_inner`（`src/layout/mod.rs:344–600`）、`LineStream`。
- **问题**：`layout::build()` 与 `layout::stream()` 通过 `Option<LineStream>` 标志位共用 `build_inner`（`stream_block`、`trailing_blanks`、`last_cards`），为了兼容 `apply_list_spacing` 需要对列表组做特殊缓冲，而 `assign_blank_cursors` 仅在内存模式下运行。
- **影响**：交互 TUI 与 `--headless` 输出存在细微行为分叉；每加一个排版后处理都要同时维护两套缓冲生命周期。

---

## 7. 候选重构方向（供下一步设计讨论）

在编写正式 RFC 或改动生产代码之前，建议优先评估并排序以下 4 个重构轴线：

1. **统一几何与声明式间距求解器（`PageGeometry` + `BlockFrame` + `SpacingRule`）**：
   - 每次视口宽度变化仅计算一次 `PageGeometry`，让 `BlockFrame` 成为 `Layout::context()`、`ui::line()`、`ui::marker()` 及所有侧轨/内联卡片的**唯一几何事实来源**。
   - 用声明式 `SpacingRule` 规则表 `(prev_block, curr_block, profile) -> GapSpec` 替代 `build_inner` 中的巨型 `if/else` 阶梯。
2. **块级排版 IR 与增量缓存（`BlockLayout` + `LayoutCache`）**：
   - 将每个 `Block` 独立排版为自包含的 `BlockLayout`，按 `(BlockId, width, style_epoch, fold_state)` 缓存。
   - 通过块偏移索引增量组装视图，使折叠切换、剧透展开、局部重排只重新测量受影响的块。
3. **一等视口、窗格与虚拟行合成层（`Viewport` / `PaneLayout` / `DisplayRow`）**：
   - 抽离独立的 `Viewport` / `PaneLayout`（侧边栏 + 文档区 + 邻近右侧轨）以及 `DisplayRow` / `InlineAttachment` 抽象，让 `ui::frame()` 与 `ensure_visible()` 共用**同一套**行映射模型，彻底消除重复高度计算并为后续内联组件铺路。
4. **强类型坐标系与 `App` / `ui` 边界拆分**：
   - 在子系统边界引入轻量 newtype（`SourceLine`、`VisualRow`、`ScreenRow`、`DocCol`、`ScreenCol`）。
   - 将 `App` 拆分为 `DocumentState`、`ViewportState`、`UiState`，并将 `ui` 的布局合成与 ANSI/OSC 字节流序列化解耦。

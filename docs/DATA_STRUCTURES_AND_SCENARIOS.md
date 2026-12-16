# `zmd` 核心数据结构关系与真实场景状态推演

> **定位**：面向零排版引擎背景的实战参考文档。结合 `zmd` (`v0.1.1`) 真实 Rust 结构体字段，用 **6 个日常真实场景** 还原“数据在内存里长什么样、互相用什么键连起来、用户按键后状态如何变化”。
> 配合总览文档 [`docs/LAYOUT_ENGINE_OVERVIEW.md`](LAYOUT_ENGINE_OVERVIEW.md) 阅读效果最佳。

---

## 1. 先抓住唯一的核心设计原则

`zmd` 整个数据模型里**几乎没有树形指针或相互借用的 Rust 引用**，而是：

> **4 层扁平数组（`Vec`） + `usize` 下标 ID 互指 + 少量 `HashMap` 侧挂状态**

每一层的“变化频率”完全不同，决定了为什么必须分层：

| 层级 | 核心容器 | 重建频率 | 决定它内容的变量 |
| :--- | :--- | :--- | :--- |
| **层 1：文档 IR** | `Document` (`blocks`, `sections`, `folds`) | **极低**：仅打开文件 / 文件热重载时 | Markdown 源码文本（**完全无关终端宽窄**） |
| **层 2：排版结果** | `App.lines: Vec<Line>` | **中等**：改窗口宽、切折叠、开关侧边栏/轨道、换间距 | `Document` + 宽度 + `Config` + `FoldState` |
| **层 3：交互状态** | `App` 里的 `cursor`/`top`/`pan`/`reviews`/`query`/`overlay` | **高频**：每次按键（`j/k/h/l/v///c`） | 用户实时操作 |
| **层 4：终端帧** | `Vec<terminal::Row>` | **极高**：每帧渲染临时生成，画完即丢 | `App.lines[top..]` + 层 3 状态 |

---

## 2. 全景数据结构关系图

```mermaid
flowchart TD
    subgraph AppRoot["App (src/app/mod.rs:174)"]
        App["App (~70 字段大总管)"]
    end

    subgraph L1["层 1: 文档 IR (src/document.rs)"]
        Doc["Document"]
        Block["blocks: Vec&lt;Block&gt; (下标 = BlockId)"]
        Kind["Kind: Prose / Heading / Code / Table / Math / Diagram / Summary"]
        Span["Span (text, style, target, spoiler, media)"]
        Section["sections: Vec&lt;Section&gt; (下标 = SectionId)"]
        Fold["folds: Vec&lt;Fold&gt; (下标 = FoldId)"]

        Doc --> Block
        Doc --> Section
        Doc --> Fold
        Block --> Kind
        Kind --> Span
        Block -.->|"section: Option&lt;SectionId&gt;"| Section
        Block -.->|"owner / fold: Option&lt;FoldId&gt;"| Fold
        Section -.->|"fold: FoldId, parent: Option&lt;SectionId&gt;"| Fold
        Fold -.->|"block: BlockId, parent: Option&lt;FoldId&gt;"| Block
    end

    subgraph L2["层 2: 排版结果 (src/layout/mod.rs & src/text.rs)"]
        Line["App.lines: Vec&lt;Line&gt; (下标 = 视觉行 row)"]
        Glyph["Glyph (text: GlyphText, width, style, copy, metadata)"]
        CopyLine["CopyLine (None / Text / Table / Snippet)"]
        LineCtx["LineContext (单块排版临时工作台)"]
        BlockFrame["BlockFrame (x, width, space_above, space_below)"]
        HLCache["HighlightCache (语法高亮 LRU 缓存)"]

        Line -->|"prefix & content: Vec&lt;Glyph&gt;"| Glyph
        Line -->|"copy"| CopyLine
        Line -.->|"block / section / fold (usize ID)"| Block
        LineCtx -->|"吐出 1..N 条"| Line
    end

    subgraph L3["层 3: 交互与业务状态 (src/app/ & src/review.rs)"]
        Folds["FoldState (HashMap: HeadingKey -> bool)"]
        Cursor["Cursor (row, col) + top: usize"]
        Visual["visual: Option&lt;(Cursor, linewise)&gt;"]
        Pan["pan / block_overflow (HashMap: BlockId -> usize)"]
        Query["search::Query (hits, row_units, unit_hits)"]
        Review["ReviewComment + CommentAnchor (source_start..end, byte_range, quote)"]
        Overlay["Overlay (Prompt / Comment / Reviews / Hint / Preview / Help)"]

        Cursor -.->|"row 索引 App.lines[row]"| Line
        Pan -.->|"BlockId"| Block
        Query -.->|"Unit(block, logical, ordinal)"| Line
        Review -.->|"运行时经 anchor_visual_row() 映射"| Line
    end

    subgraph L4["层 4: 终端帧 (src/app/ui.rs & src/terminal.rs)"]
        Row["Vec&lt;terminal::Row&gt; (clear, base, scaled, pair)"]
    end

    App --> Doc
    App --> Line
    App --> HLCache
    App --> L3

    Doc -->|"layout::build()"| LineCtx
    Folds -->|"构建 unavailable[] 跳过隐藏块"| LineCtx
    HLCache -->|"缓存 StyledLines"| LineCtx

    Line -->|"ui::frame() 投影 app.lines[top..]"| Row
    L3 -->|"叠加光标/选区/搜索高亮/宽屏右轨/弹窗"| Row
    BlockFrame -.->|"ui::frame() 与 ensure_visible() 各自算窄屏评论虚拟行"| Row
```

---

## 3. 核心连接键速查表（“谁用什么键找到谁？”）

看懂这张表，代码里 90% 的 `usize` 就不再神秘：

| 出发结构体与字段 | 目标数据 | 连接方式 | 存在原因 / 典型用途 |
| :--- | :--- | :--- | :--- |
| `Block.section: Option<SectionId>` | `doc.sections[id]` | 数组下标 | 查当前块属于几级标题下，决定 `section_indent`（缩进几格）和 `org_indent` 竖线数量 |
| `Block.owner: Option<FoldId>` | `doc.folds[id]` | 数组下标 | 判断当前块是不是被某个外层折叠包住；外层一关，排版时直接跳过 |
| `Block.fold: Option<FoldId>` | `doc.folds[id]` | 数组下标 | 当前块自己是“折叠头”（标题 / `<details>` / callout / frontmatter），按 `Tab` 开关的就是它 |
| `Fold.key: HeadingKey` | `FoldState.0[&key]` | HashMap 键 | `{ title, occurrence }`，比 `FoldId` 更抗编辑漂移，用来持久化折叠状态到磁盘 |
| `Line.block: Option<BlockId>` | `doc.blocks[id]` | 数组下标 | 视觉行反查源块：查 `pan[id]`、`block_overflow[id]`、原表格 `Table` 或代码原文 |
| `Line.copy: CopyLine::Text { logical, text, bytes }` | 同一段落的多条折行 `Line` | 共享 `logical` ID + `Arc<str>` | 把软折行还原回逻辑段落，让跨行搜索和复制不断词 |
| `Glyph.copy: Option<CopyBytes>` | `CopyLine::Text.text[start..end]` | 字节切片区间 | 精确标注每个视觉字素对应逻辑文本的哪几个字节；盘古空格/图标为 `None`，复制自动剔除 |
| `Cursor { row, col }` | `app.lines[row].content` | 行下标 + 显示列宽 | 光标永远落在 `Line.content` 坐标系（不含 `line.x` 和 `prefix`，也不含横向 `pan`） |
| `CommentAnchor` | `app.lines` 某一行 | 3 级动态反查 | 磁盘持久化不能存 `row`（改窗口宽度就变），存 `source_start..end` + `byte_range` + `quote`，运行时现找 |

---

## 4. 六个真实场景：数据结构在内存里的真实长相与状态演进

下面用 **6 个日常一定会遇到的场景**，展示各结构体里的具体字段值是怎么一步步流转的。

---

### 场景 1：中英文混排 + 粗体 + 链接 + 软折行 + 精准复制

**用户输入 Markdown**（源码第 12 行，假设当前留给正文的预算宽度 `limit = 16` 格）：
```markdown
安装**zmd**请看[文档](https://example.com)。
```

#### ① 层 1（`Document` 里的 `Block`）
`comrak` 解析完，源码第 12 行变成 1 个 `Block`（[document.rs:221](file:///Users/zhdi/dev/zmd/src/document.rs#L221)）：
```text
doc.blocks[5] = Block {
    source: 12,
    section: Some(1),          // 位于第 1 个章节下
    owner: Some(1),            // 属于第 1 个折叠区（如果该章节折叠，整块隐藏）
    fold: None,
    prefixes: [],
    kind: Kind::Prose([
        Span { text: "安装", style: Normal,           target: None },
        Span { text: "zmd",  style: Bold,             target: None },
        Span { text: "请看", style: Normal,           target: None },
        Span { text: "文档", style: Role::Link,       target: Some(Target::Link("https://example.com")), link_id: Some(0) },
        Span { text: "。",   style: Normal,           target: None },
    ]),
}
```

#### ② 文本塑形（`text::glyphs()`，[text.rs:357](file:///Users/zhdi/dev/zmd/src/text.rs#L357)）
开启中英文盘古空格（`pangu = true`）后，拆出 11 个 `Glyph` 并同步构建一份规范逻辑串 `logical_text = "安装zmd请看文档。"`（注意逻辑串里**没有**盘古空格）：

```text
索引  text    width  kind          copy(字节区间)   metadata
 0   "安"      2     Text          Some(0..3)       None
 1   "装"      2     Text          Some(3..6)       None
 2   " "       1     VirtualSpace  None             None   <-- 自动插的盘古空格！不占逻辑字节
 3   "z"       1     Text (Bold)   Some(6..7)       None
 4   "m"       1     Text (Bold)   Some(7..8)       None
 5   "d"       1     Text (Bold)   Some(8..9)       None
 6   " "       1     VirtualSpace  None             None   <-- 自动插的盘古空格！
 7   "请"      2     Text          Some(9..12)      None
 8   "看"      2     Text          Some(12..15)     None
 9   "文"      2     Text (Link)   Some(15..18)     Some(Arc{ target: Link("https://..."), link_id: Some(0) })
10   "档"      2     Text (Link)   Some(18..21)     Some(Arc{ target: Link("https://..."), link_id: Some(0) })
11   "。"      2     Text          Some(21..24)     None
```
> **细节亮点**：
> - `GlyphText` 内部用 `[u8; 15]` 内联存储（[text.rs:95](file:///Users/zhdi/dev/zmd/src/text.rs#L95)），中英文单字和常见 emoji **零堆分配**。
> - 普通字素的 `metadata` 是 `None`，只有带链接/剧透的字素（索引 9、10）才共享同一个 `Arc<GlyphMetadata>`，极大压低大文档内存占用。

#### ③ 折行落盘成层 2（`text::wrap(glyphs, 16)` → `Vec<Line>`）
总宽度 = `2+2+1+1+1+1+1+2+2+2+2+2 = 19 > 16`。
第 0..8 项累计宽 `13` 格，加上 `"文"` 变成 `15` 格，但 `"档"` 加进来变 `17 > 16`，而且 `"。"` 受 Kinsoku 避头尾规则约束不能放行首，最终切为 2 条 `Line`（共享同一个 `logical = 4` 和同一份 `Arc<str>`）：

```text
app.lines[20] = Line {
    x: 12, width: 16, source: 12, block: Some(5), section: Some(1),
    content: ["安","装"," ","z","m","d"," ","请","看"],   // 宽 13
    copy: CopyLine::Text { logical: 4, text: Arc("安装zmd请看文档。"), bytes: 0..15 },
}
app.lines[21] = Line {
    x: 12, width: 16, source: 12, block: Some(5), section: Some(1),
    content: ["文","档","。"],                            // 宽 6
    copy: CopyLine::Text { logical: 4, text: Arc("安装zmd请看文档。"), bytes: 15..24 },
}
```
- **你按 `v` 跨两行选了 `"请看文档"` 再按 `y`**：`motion.rs` 只需读取起止 `Glyph` 的 `copy`（`9..12` 到 `18..21`），直接切 `CopyLine::Text.text[9..21]` → 得到干净的 `"请看文档"`，既不会把软折行变成换行符 `\n`，也不会把盘古空格复制进去！
- **你把光标停在 `"文"` 上按 `Enter`**：`Line::target(col)` 查到索引 0 的 `metadata.target` → `Target::Link("https://example.com")` → 触发打开链接。

---

### 场景 2：嵌套容器（Callout + 列表 + 多段落）的前缀与空行裁剪

**用户输入 Markdown**：
```markdown
> [!NOTE] 架构提醒
> - 第一点
>
>   第一点的补充段落
> - 第二点
```

这里最容易出视觉破损的地方是：**列表项之间的空行，左边既要保留 Callout 的彩色竖轨 `┃` 和底色，又不能把圆点 `•` 或多出来的空白带进空行里**。看数据结构是怎么配合的：

#### ① `Document` 里的 `Block` 元数据
```text
Block 0 (Callout 标题):
  kind: Kind::Summary { title: "架构提醒", callout: Some(Note) }
  prefixes:       [Callout(1)]
  container_path: [10]                  // 容器 #10 = 这个 Callout
  list_path:      []

Block 1 ("第一点"):
  prefixes:       [Callout(1), Bullet { depth: 0, shown: true }]
  container_path: [10]
  list_path:      [(1, 0)]              // 列表 #1，第 0 项

Block 2 ("第一点的补充段落"):
  prefixes:       [Callout(1), Bullet { depth: 0, shown: false }]   // 同项第二段，不画圆点只占缩进
  container_path: [10]
  list_path:      [(1, 0)]              // 同样属于 (列表 #1, 第 0 项) -> 后面会被判为“复合项”

Block 3 ("第二点"):
  prefixes:       [Callout(1), Bullet { depth: 0, shown: true }]
  container_path: [10]
  list_path:      [(1, 1)]              // 列表 #1，第 1 项
```

#### ② `Layout::context()` 产出的 `LineContext`（[layout/mod.rs:845-1115](file:///Users/zhdi/dev/zmd/src/layout/mod.rs#L845-L1115)）
排到 Block 1 时，`LineContext` 同时建好首行前缀、续行前缀，并记下每个**容器前缀在 `prefix` 数组里的截断下标 `container_ends`**：
```text
LineContext (for Block 1):
  first:           ["┃", " ", " ", " ",  " ", " ",  "•", " "]    // len = 8
  continuation:    ["┃", " ", " ", " ",  " ", " ",  " ", " "]    // len = 8
  first_surfaces:  [Callout(1) × 8]
  container_ends:  [(4, Some(Surface::Callout(1)))]              // 容器 #10 在第 4 个字素结束
  surface:         Some(Surface::Callout(1))
```

#### ③ 块间空行 & `apply_list_spacing()` 后处理（[layout/mod.rs:603-774](file:///Users/zhdi/dev/zmd/src/layout/mod.rs#L603-L774)）
1. Block 2（属于 `(1, 0)`）之后接 Block 3（属于 `(1, 1)`）。
2. `apply_list_spacing` 扫描发现 `(1, 0)` 包含 **2 个不同的 `BlockId`**（Block 1 和 Block 2），判定为**复合列表项**，在 Block 2 和 Block 3 之间自动插入 1 条空行。
3. 对比两者的 `container_path`：`[10]` 与 `[10]` 有 `shared = 1` 个共享容器。
4. 调用 `trim_blank_to_containers(&mut blank, 1)`：
   - 查 `container_ends[0] = (4, Some(Callout(1)))`，把 `blank.prefix` 截断到前 4 个字素，再弹掉尾部纯空格 → 剩下 `["┃"]`；
   - 保留 `blank.surface = Some(Callout(1))` 和 `blank.width`；
   - 效果：空行上有完整连贯的 `┃` 竖轨和整行 Callout 淡底色，且没有任何残留列表符号！

---

### 场景 3：折叠标题（`Tab`）与跨折叠搜索（`/`）

假设文档有：
- `Fold 0`：`## 第一章`（`key = { title: "第一章", occurrence: 0 }`, `parent = None`）
  - `Fold 1`：`### 1.1 细节`（`parent = Some(0)`），里面包含一段含 `"foobar"` 的文字（`Block 7`，`owner = Some(1)`）。

#### ① 按下 `Tab` 折叠 `## 第一章`
1. `App.folds.set(&doc.folds[0], true)` → 写入 `FoldState.0[HeadingKey("第一章", 0)] = true`。
2. 调 `App::rebuild()` → `layout::build()`：
   - 先算传递关闭数组 `unavailable: Vec<bool>`：
     - `unavailable[0] = true`（`Fold 0` 关闭）
     - `unavailable[1] = true`（因为 `Fold 1.parent == Some(0)`）
   - 遍历 `doc.blocks`：
     - 遇到 `Block 0`（`## 第一章` 自身，`fold = Some(0)`, `owner = None`）：**渲染**，并在行尾挂上折叠徽章 `+24 lines · 1 section`。
     - 遇到 `Block 1..9`（`owner = Some(0)` 或 `Some(1)`）：因为 `unavailable[owner] == true`，**直接跳过**！
   - **现状瓶颈就在这里**：哪怕只折了最后 1 章，前面完全没动过的 `Block 0..N` 全部被重排了一遍。

#### ② 折叠状态下按 `/` 搜索 `"foobar"`（[app/search.rs:14-81](file:///Users/zhdi/dev/zmd/src/app/search.rs#L14-L81)）
用户想搜出藏在折叠里的 `"foobar"`，但 `app.lines` 里根本没有 `Block 7`！看看 `Prompt` 和 `search::Query` 怎么解决这个难题：
1. `App.overlay = Some(Overlay::Prompt(prompt))`。
2. `prompt.expanded_search_lines` 检测到当前有折叠关闭，**临时再跑一遍全展开（`FoldState::default()`）的 `layout::build()`**，缓存一整份完整 `Vec<Line>`。
3. **关键难题**：全展开版 `Line` 的全局行号 `row` 和全局段落号 `CopyLine::Text.logical` 都和当前可见的 `app.lines` 不一样！怎么把命中的位置映射回可见行？
4. 答案是 **`search::Unit`**（[app/search.rs:14](file:///Users/zhdi/dev/zmd/src/app/search.rs#L14)）：
   ```rust
   struct Unit {
       block: Option<usize>, // BlockId（永远稳定！）
       logical: bool,        // 是否逻辑文本行
       ordinal: usize,       // 该 Block 内部的第几个单元（永远稳定！）
   }
   ```
   - `Query.hits` 存 `Match { source, unit: Some(Unit { block: Some(7), logical: true, ordinal: 0 }), bytes: 10..16 }`。
   - 用户确认跳到这个命中项时，`Prompt` 把 `Fold 0`、`Fold 1` 临时展开（把原状态记进 `prompt.temp_unfolded` 以便按 `Esc` 还原），触发 `rebuild()` 后，用同一个 `Unit` 在 `Query.row_units` 里瞬间精准定位到新生成的视觉行！

---

### 场景 4：宽表格的列宽求解、自动卡片降级、横向平移（`pan`）与语义复制

**用户输入**：一张 5 列宽表格（`Block 12`，`Kind::Table(table)`），包含 `ID`（纯数字）、`状态`（短标签）和 3 列长说明文字。

#### ① 列分类与决策（[layout/table.rs:11-86](file:///Users/zhdi/dev/zmd/src/layout/table.rs#L11-L86)）
`table::analyze()` 给每列生成一个 `Column` 摘要：
```text
col 0 ("ID"):    Column { class: Numeric,    natural: 4,  minimum: 4,  min_glyph: 4  }
col 1 ("状态"):  Column { class: Compact,    natural: 6,  minimum: 6,  min_glyph: 4  }
col 2 ("说明A"): Column { class: Narrative,  natural: 38, minimum: 14, min_glyph: 2  }
col 3 ("说明B"): Column { class: Narrative,  natural: 42, minimum: 14, min_glyph: 2  }
col 4 ("命令"):  Column { class: TokenHeavy, natural: 26, minimum: 18, min_glyph: 10 }
```
- **宽窗口（例如 140 列）**：`GridGeometry` 选 `Booktabs` + 3 格列距；总自然宽 `<= 140`，直接渲染清爽表格。
- **中等窗口（例如 90 列）**：总宽超预算 → 二分压缩优先压 `Narrative` 列（说明 A/B 折行），保住 `Numeric` / `Compact` 不被拆碎。如果表内包含不可折断的长 token 导致仍然比 90 列宽出 15 格：
  - `Line::horizontal_overflow()` 返回 `15`；
  - `App::rebuild()` 扫描所有 `self.lines`，写入 **`app.block_overflow[12] = 15`**；
  - 用户按 `zl` 时，只更新 **`app.pan[12] = 4`**（**不用重新排版！**），`ui::line()` 绘制 `block == Some(12)` 的行时跳过前 4 列即可。
- **窄窗口（例如 60 列）**：压缩后发现 3 列长文挤成竖条不可读 → 判定触发 `CardReason::DenseProse { cols: 3 }`（或 `CardReason::Narrow`），自动切换成纵向卡片，并在生成的每条 `Line` 上打标 `table_cards: true`。

#### ② 为什么变成卡片后按 `yt`（复制 TSV）依然是完整表格？
因为无论表格画成网格还是纵向卡片，每一条数据行 `Line` 上都挂着：
```rust
line.copy = CopyLine::Table { id: 12, row: 3 }
```
按 `yt` 时，直接通过 `id = 12` 回到层 1 的 `doc.blocks[12]`，读出原始 `Table.markdown: Vec<Vec<String>>`，拼出干净的 TSV / CSV / Markdown（暂存在 `App.pending_y: Option<TableYank>` 供连按选择），完全不受屏幕折行或卡片化的影响！

---

### 场景 5：文档评论在宽屏右轨 vs 窄屏内联虚拟行中的状态差异

假设用户在第 47 行（`app.lines[62]`，属于 `section = Some(2)`）按 `c` 打开评论编辑器。

#### ① 持久化数据与运行时定位（[review.rs:73-103](file:///Users/zhdi/dev/zmd/src/review.rs#L73-L103)、[app/review.rs:144-174](file:///Users/zhdi/dev/zmd/src/app/review.rs#L144-L174)）
磁盘 `docs/<xx>/<sha256>/reviews.json` 加载进 `app.reviews: Vec<ReviewComment>`：
```text
ReviewComment {
    id: "r_01...",
    kind: CommentKind::Comment,
    status: CommentStatus::Open,
    anchor: CommentAnchor {
        section: Some(HeadingKey { title: "性能分析", occurrence: 0 }),
        source_start: 47, source_end: 47,
        byte_range: Some((0, 36)),
        quote: "目前每次折叠都会全量重建 Vec<Line>",
        prefix_ctx: "...",
    },
    body: "这里应该先拆 BlockLayout 缓存",
}
```
同时编辑器打开时：`app.overlay = Some(Overlay::Comment(CommentModal { editing_id: Some("r_01..."), anchor, editor }))`。

每当渲染或算滚动需要知道“这条评论挂在哪一行”时，调 `anchor_visual_row(&anchor)` 按 3 级回退查找 `app.lines` 下标：
1. 用 `(source_start, byte_range.0)` 精确匹配折行后的那条 `Line`；
2. 退而求其次，在 `source_start..=source_end` 里找包含 `quote` 前 24 字的行；
3. 最终兜底 `layout::closest(&self.lines, source_start)`。

#### ② 两种屏幕宽度下的完全不同路径（**最直观暴露现状耦合的地方**）

| 维度 | 宽屏模式（`review_rail_rect() == Some((rail_x, rail_w))`） | 窄屏模式（`review_rail_rect() == None`） |
| :--- | :--- | :--- |
| **是否重排正文** | 先看自然右边距够不够 `BREATH_GAP + rail_w + RIGHT_PAD`；**够则 `review_rail_reserve() == 0`（零重排）**，不够才只扣最小缺口并 `rebuild()` | 不扣右栏宽，正文占满宽度 |
| **是否改变 `App.lines`** | 不变 | **也不变！**（评论卡片不在 `app.lines` 里） |
| **卡片画在哪** | `ui::frame()` 把评论轨叠加画在已生成的 `Vec<Row>` 右侧 `[rail_x .. rail_x+rail_w]` | `ui::frame()` 画完 `app.lines[62]` 后，**当场额外塞入 N 条合成 `Row`**（上空行 + 顶线 + 编辑区 + 提示行 + 下空行） |
| **几何对齐谁来算** | `App::review_rail_rect()` 自己调 `document_margins` + `document_x` | `narrow_inline_frame(62)` 调 `layout::section_body_frame()` 返回 `BlockFrame` |
| **滚动怎么防裁切** | 屏幕行和 `app.lines` 仍是 1:1 | 1:1 关系被打破！`App::ensure_visible()` 必须逐行调 `inline_extra_rows_after(row)` 重新把卡片高度加回来 |

> **关键观察**：对比这两列就能秒懂，为什么文档说“层 2 (`Vec<Line>`) 和层 4 (`Vec<Row>`) 之间缺一个**一等视口/虚拟行合成层**”——只要 `ui::frame()` 和 `ensure_visible()` 各自算一遍虚拟行高度，任何新的内联元素都会把这套双份逻辑再复制一次。

---

### 场景 6：跨空行移动光标（`j/k`）、热重载与位置持久化

#### ① 为什么按 `j` 经过空行时光标不会猛跳回最左边？
看 `Line.cursor_x: Option<usize>`（[layout/mod.rs:634-688](file:///Users/zhdi/dev/zmd/src/layout/mod.rs#L634-L688)）：
- `layout::build()` 结束后，后处理 `assign_blank_cursors()` 对 `Vec<Line>` 做一次正扫 + 一次反扫，算出每个空行上方最近正文列 `prev_cols[i]` 和下方最近正文列 `next_cols[i]`。
- 取 `prev.min(next)` 写入该空行的 `cursor_x`（例如列表里两个缩进 14 格的段落中间的空行，`cursor_x = Some(14)`）。
- `ui::marker()` 画光标槽时，正文行看 `line.x`，空行看 `line.cursor_x`，所以视觉上光标垂直平滑下落，不会左右抖动。

#### ② 为什么关闭再打开文件 / 改了窗口宽度，光标还能停在同一个字上？
`Cursor { row: 62, col: 8 }` 绑定的是**当前窗口宽度**，一旦把终端从 120 列缩到 80 列，原本第 62 行可能变成第 95 行。
所以 `App` 用两套结构区分“瞬时位置”与“可恢复位置”（[app/mod.rs:108-130](file:///Users/zhdi/dev/zmd/src/app/mod.rs#L108-L130)）：
- **瞬时态**：`Cursor { row, col }` + `top: usize`（每帧用，极快）。
- **稳定锚点（`Location` / `Position`）**：
  ```text
  Location {
      anchor: Anchor {
          heading: Some(HeadingKey { title: "架构", occurrence: 0 }),
          relative: 12,      // 距离该标题往下第 12 源码行
          source: 47,        // 绝对源码行
          context: "目前每次折叠都会...",
      },
      text_byte: Some(15),   // 逻辑段内的精确字节偏移（来自 Glyph.copy！）
  }
  ```
- 窗口 resize 或文件热重载时：
  1. 先把当前 `Cursor` 拍成 `Place { location, ... }`；
  2. 重新 `Document::parse`（若重载）+ `App::rebuild()`；
  3. 调 `reposition_place()`：先用 `doc.resolve(&anchor)` 找回新源码行号，再用 `wrapped_row(source, text_byte)` 遍历该行对应的多条折行 `Line`，找到 `glyph.copy_range().contains(&15)` 的那一格，把 `Cursor { row, col }` 精准还原到**同一个汉字**上！

---

## 5. 从真实场景反推：现状数据结构的 4 个重构发力点

把上面 6 个场景里反复撞到的痛点汇总成一张对照表，后续决定重构范围时可以直接按表点菜：

| 场景里看到的现象 | 根源数据结构缺陷 | 对应重构方向 |
| :--- | :--- | :--- |
| 场景 3：折一个标题，全篇 5,000 行全部重排；搜折叠内容要整篇再排一份 | `Vec<Block>` 一步拍平到 `Vec<Line>`，缺少中间块级产物 | **引入 `BlockLayout` + `LayoutCache`**（按块缓存排版行与高度，增量拼接） |
| 场景 5：宽轨、窄屏卡片、`LineContext`、光标槽各自算 `document_x` / `section_indent` | `BlockFrame` 和 `LineContext` 分裂，无全局 `PageGeometry` | **统一 `PageGeometry` + `BlockFrame`** 作为排版、轨道、内联卡与光标的唯一几何来源 |
| 场景 5：窄屏评论虚拟行在 `ui::frame()` 塞入，又在 `ensure_visible()` 重复算高 | `App.lines` 与终端屏幕行之间缺少“显示行投影层” | **建立 `Viewport` / `DisplayList`（含 `InlineAttachment`）**，画图与滚动共用同一映射 |
| 场景 1–6：6 套 `usize` 坐标混用，`App` 70 个字段与 `ui.rs` 互相直读 | 裸 `usize` 无类型区分，`App` 职责过载 | **轻量化坐标 newtype** + 拆分 `DocumentState` / `ViewportState` / `UiState` |

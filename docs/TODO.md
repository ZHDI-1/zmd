# 排版与交互迭代记录

## 本轮已实现

- 页面与块几何、间距规则、折行策略、弹性宽度、块缓存和显示行投影见 [架构入口](ARCHITECTURE.md)。
- Mermaid 连线与编号悬浮注释、节点路径点亮、图例切换、时序图行号与右侧自调用、可选标签分号兼容见 [功能说明](FEATURES.md)。
- 标题标记、Unicode 图标、侧栏、选择器、F1、代码溢出、目录级别、块居中、折行与表格位置恢复已接入。文档审阅见 [RFC](RFC_DOCUMENT_REVIEW.md)，公式见 [字体和预览](MATH_PREVIEW.md)。
- [zmd(1)](../man/zmd.1) 包含功能、示例、键位、参数及配置。使用 `zmd --man | man -l -` 查看。

## 历史候选与原始问题

以下保留原始现象和取舍，复查时以当前实现与回归为准。

## 1. 设计选项

### 1.1 H5 / H6 标题前缀图标可见度提升
- **现状问题**：当前 4 套 `HeadingMarkers` 预设（`square` / `rounded` / `diamond` / `circle`）的 H5、H6 均使用 `·`（`U+00B7`），在正文及柔和标题配色下过小过细、几乎不可见，且 H5 与 H6 之间无区分度。
- **已验证候选（均已在 `JetBrainsMono NF Mono` + `Symbols NF Mono` 校验字形存在、`wcwidth == 1`，且通过 2× HiDPI 深/浅色对比图复查）**：
  - **短横线家族（无列表冲突、存在感强）**：
    - `━` / `─`（`U+2501` / `U+2500`）
    - `󱘹` / `󰍴`（`md-minus_thick` / `md-minus`，Nerd 圆角版）
    - `╍` / `╌`（`U+254D` / `U+254C`，双段虚线轻量化版）
  - **小方块阶梯（与默认 `square` `■ □` 同族）**：
    - `▪` / `▫`（`U+25AA` / `U+25AB`）
  - **书刊 / 排版引导符**：
    - `»` / `›`（`U+00BB` / `U+203A`）
    - `§` / `¶`（`U+00A7` / `U+00B6`）
  - **竖虚线 / 细竖条（延续 H1 `▌` → H2 `▎`）**：
    - `┇` / `┆`（`U+2507` / `U+2506`）或更轻的 `┆` / `┊`（`U+2506` / `U+250A`）
    - `▏` / `─`（`U+258F` / `U+2500`）
  - **Nerd Font 实心/空心小图标**：
    - 标签：`󰌕` / `󰌖`（`md-label` / `md-label_outline`）
    - 小三角：`󰐊` / `󰼛`（`md-play` / `md-play_outline`）
    - 四角星 / 三角星：`󰫢` / `󰫣`（`md-star_four_points`）、`󰫤` / `󰫥`（`md-star_three_points`）
    - 三点竖/横：`󰇙` / `󰇘`（`md-dots_vertical` / `md-dots_horizontal`）
    - 射线节点：`󰑂` / `󰑅`（`md-ray_start` / `md-ray_vertex`）
- **已实测排除**：`󰨓`/`󰨕`（`md-square_medium`/`small`）、`󰧟`/``（`md`/`cod-circle_small`）字形过小或实心反比空心小；`󰍟`/`󰨃`（`md-menu_right`）实空大小倒挂；`󰋘`/`󰋙`（六边形）、`󰐾`/`󰐽`（同心圆）、`󰃀`/`󰃃`（书签）偏重易压过 H3/H4。
- **待确认**：选定具体符号组合，并确认 4 套 `HeadingMarkers` 预设是统一替换还是按预设各自配对。

### 1.2 行内数学 Plane-1 字符（`U+1D400..U+1D7FF`）策略
- `JetBrainsMono NF Mono` 与 `LXGW Neo ZhiSong Screen` 均不包含 Unicode Plane-1 数学字母区（如 `𝛁`、`𝟙`、`𝒩`；普通 BMP 符号如 `∇` `U+2207` 正常）。
- **待确认**：采用用户配置数学字体 fallback、可选保守 BMP/ASCII 降级，或留待 Kitty Graphics Protocol 专题统一解决。

### 1.3 LaTeX + Kitty Graphics Protocol 调研 RFC
- 调研 RFC 已完稿但暂未拍板落地；需评估如何在完全不破坏 `zmd` 默认纯文本 / SSH + tmux 哲学的前提下提供可选的高保真公式渲染。

### 1.4 文档审阅与行内评论（AI Agent Review Workflow）
- 详细设计见 [RFC_DOCUMENT_REVIEW.md](RFC_DOCUMENT_REVIEW.md)（核心流程已实现）：包含划词评论、复合锚定与 `open`/`outdated`/`resolved` 状态机、内置多行编辑器（模式 B：`emacs` 默认 + 可选 `vim` 模态）、一键复制结构化反馈，以及 `positions.json` → `docs/<xx>/<sha256>/` 分片存储重构。

### 1.5 快捷键治理
---

## 2. 原始需求

### 2.1 侧栏 / 浮层弹窗 / `F1` 帮助面板打磨
（原 [UI_REVIEW_HANDOFF.md](UI_REVIEW_HANDOFF.md) 3.2 节；选中行 `▎` 导轨已完成，其余项待推进）
- [x] 侧栏 `Outline` 顶部增加轻底色 / 极细分隔线。
- [x] 浮层选择器（`t` / `r` / `gl` / `gb`）：过滤词命中字符高亮 + 右对齐轻量行号 / 目标类型元信息。
- [x] `F1` 快捷键面板按 **Navigation / Folding / Search & Links / Copy & View** 分组排版。
- [x] 代码块不折行（`code_wrap = false`）时，在右侧边缘显示截断溢出微标。

### 2.2 `Icons::Unicode` 预设系统性精调
- 针对未安装 Nerd Font 的终端，对 `Icons::Unicode` 图标集做一次与 `Icons::Nerd` 对齐的视觉精调与实机截图验证。

### 2.3 光标对齐与 Vim 键位移动统一治理
- 统一排查并治理阅读模式下光标列位、缩进块对齐与各类 Vim 移动键位的边界小问题，确保视觉行、折行与特殊块上的光标行为完全一致。

### 2.4 按照不同级别标题在 Toc 里筛选

### 2.5 Mermaid `sequenceDiagram` 小问题修复
- [x] **最右泳道自调用宽度分配 Bug**：[src/diagram/sequence.rs:1550](../src/diagram/sequence.rs#L1550) 将最右侧参与者自调用（如 `T3->>T3`）的宽度需求错加到了左侧间隙 `desired[left]` 而非右侧 `desired[count]`，导致实际向右绘自环时被压成 ~12 列窄条；修复时顺带治理表头宽度上限导致的单字孤行折行（如 25 列标题超 24 列上限把单字折到第二行）。
- [x] **`sequenceDiagram` 报错行号偏移**：预处理滤除空行导致 `unsupported sequenceDiagram syntax at line N` 行号偏小、误指向无关行，需保留原始源码行号映射。
- [x] **消息正文分号 `;` 宽容处理（可选）**：对 `A->>B: ...; ...` 中包含 C/Rust 代码分号的场景，若分号右侧本身不是合法 Mermaid 语句，优先将 `;` 保留为消息正文（同时兼容标准 `&#59;`）。

### 2.6 抽象通用纯文本排版、拆行与弹性宽度原语（跨模块基础设施）
- **背景痛点**：目前正文折行（[src/text.rs](../src/text.rs) 禁则/盘古/URL）、表格单元格拆行与列宽求解（[src/layout/table.rs](../src/layout/table.rs)）、Mermaid 节点/边/时序图折行（[src/diagram/mod.rs](../src/diagram/mod.rs)、[src/diagram/sequence.rs](../src/diagram/sequence.rs)）以及弹窗/评论折行各写一套，导致小模块反复出现孤字折行、中英混排断词粗糙、代码标识硬切、列/泳道空间分配失衡等问题。
- **抽象目标（供现有与未来所有小模块复用）**：
  - [x] **统一拆行引擎**：把 `text::wrap`、表格单元格拆行、标签/表头拆行收敛到统一的可配置原语（支持 grapheme 宽度、CJK 禁则、标识符/URL 安全断点、防孤字/均衡拆行 balanced wrapping、最大行数 + 省略截断）。
  - [x] **统一一维弹性宽度分配器**：提炼类似表格列宽求解的 `min / preferred / max + weight` 分配算法，同时复用于表格列、时序图泳道与间隙、图例面板、多列卡片及后续新增的 TUI 小模块。
  - [x] 结合主线排版引擎重构一并推进，避免后续新功能继续复制粘贴 `wrap_str` / 手写宽度算术。

### 2.7 修复宽屏评论右轨与外扩 Code / Table / Mermaid 块重叠
- [x] **现象与根因**：在 [src/app/mod.rs:517-590](../src/app/mod.rs#L517-L590) 中，`review_rail_rect()` 将评论右轨固定锚定在正文右缘外侧 `prose_right + 4`；但零重排分支下 `review_rail_reserve()` 返回 `0`，且即使预留了宽度，外扩的宽代码块（`code` breakout）、宽表格（`table` breakout）与居中宽图（`mermaid` / `math`）仍按 `doc_pane` 总宽向外突破 `prose_right`，导致右半部分直接与评论右轨重叠。
- [x] **修复方向**：让外扩块的右边界上限受评论轨左边界 `rail_x - GAP` 约束（或在评论轨开启且存在宽块时，把右轨推到视口右侧边缘 / 收紧宽块外扩预算），确保评论卡片与任何外扩 `code` / `table` / `mermaid` 块永不重叠。

### 2.8 支持快捷键垂直居中整个 Table / Mermaid / Code 块
- [x] **目标体验**：当前已有 Vim 级光标行对齐（`zt` / `zz` / `zb`），但阅读较大的 `table`、`mermaid` 或 `code` 块时，希望按一个快捷键直接将**光标所在的整个块**（整块高度 `block_start..=block_end`）在视口中**垂直居中**（若块高超过视口高度，则合理对齐块顶，避免标题/图头被裁掉）。
- [x] **设计待定**：结合 `1.5 快捷键治理` 敲定无冲突键位（如 `z` 前缀扩展或块导航族键位），并在 `F1` 帮助面板同步收录。

### 2.9 Mermaid 大图 `[N]` 视口 Overlay 与光标路径点亮（Polish）
- [x] **排版源头减量**：跨层长边横臂净空足够放得下的短注释直接内嵌到横臂上，减少 `[N]` 徽标数量。
- [x] **视口感知 Edge Overlay（可开关）**：
  - 在 `Diagram` 布局结果中保留边几何、徽标坐标、简化节点短名与完整注释元数据；
  - 仅展示当前终端视口 `top..top+height` 内可见的 `[N]` 注释（宽屏优先贴右侧自然留白轨实现零遮挡，窄屏降级状态栏上方 4–5 行紧凑 Dock）；交互模式下可收起画布底部的静态 `Edges` 尾巴（`--plain` 无头输出仍保留完整 `Edges`）；
  - 当图中出现非显而易见的标准符号（ER 基数、UML 关系、`╔══╗` 折叠组、State 并发虚线框）时，在面板底部按需附带 1 行紧凑符号释义（不为普通 Flowchart 强行编造实虚线业务含义）。
- [x] **光标悬停路径点亮（Path Tracing）**：
  - 依托 Scheme A 硬件光标：光标停留在 `[N]` 或某条边的任意走线格子上时，用主题 Accent 色实时点亮该边完整折线路径及两端节点（其余无关线条轻柔变暗），并在 Overlay 中置顶高亮该条注释；
  - 光标停留在节点框上时，高亮该节点的全部入边/出边并过滤展示相关注释。

---

## 3. 代码审查顺带记录的小改进（Low Priority / Non-Blocking）

来自 PR #7–#12 审查时发现的轻微边界项，不影响当前主流程：
- [x] **跳表历史（`Ctrl-O` / `Ctrl-I`）消费 `Location.text_byte`**：`Location` 已保存 `text_byte`（用于重开折行段落恢复），跳表回跳时也可同步恢复折行内列位。
- [x] **Auto-Cards 卡片视图同源码行光标恢复**：窄屏卡片视图下同一 Markdown 表格行会拆出多个 `CopyLine::Text` 字段，若需精确恢复到特定卡片字段，需在持久化锚点中区分字段/逻辑单元。
- [x] **`fill_missing_source_lines` 防御性取最大值**：[src/document.rs](../src/document.rs) 中继承前驱兄弟行号时，`data.sourcepos.end.line.max(data.sourcepos.start.line)` 可防止异常 AST 节点出现 `start.line > 0` 但 `end.line == 0` 的极端情况。

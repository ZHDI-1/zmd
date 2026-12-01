# zmd Pending TODO & Open Decisions

集中记录已讨论但尚未最终拍板或尚未落地的 UI 打磨、交互细节与技术改进项。

---

## 1. 待拍板（Open Decisions）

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
- 详细设计见 [RFC_DOCUMENT_REVIEW.md](RFC_DOCUMENT_REVIEW.md)（Draft 待拍板）：包含划词评论、复合锚定与 `open`/`outdated`/`resolved` 状态机、内置多行编辑器（模式 B：`emacs` 默认 + 可选 `vim` 模态）、一键复制结构化反馈，以及 `positions.json` → `docs/<xx>/<sha256>/` 分片存储重构。

### 1.5 快捷键治理
---

## 2. 待实现（Pending Implementation）

### 2.1 侧栏 / 浮层弹窗 / `F1` 帮助面板打磨
（原 [UI_REVIEW_HANDOFF.md](UI_REVIEW_HANDOFF.md) 3.2 节；选中行 `▎` 导轨已完成，其余项待推进）
- [ ] 侧栏 `Outline` 顶部增加轻底色 / 极细分隔线。
- [ ] 浮层选择器（`t` / `r` / `gl` / `gb`）：过滤词命中字符高亮 + 右对齐轻量行号 / 目标类型元信息。
- [ ] `F1` 快捷键面板按 **Navigation / Folding / Search & Links / Copy & View** 分组排版。
- [ ] 代码块不折行（`code_wrap = false`）时，在右侧边缘显示截断溢出微标。

### 2.2 `Icons::Unicode` 预设系统性精调
- 针对未安装 Nerd Font 的终端，对 `Icons::Unicode` 图标集做一次与 `Icons::Nerd` 对齐的视觉精调与实机截图验证。

### 2.3 光标对齐与 Vim 键位移动统一治理
- 统一排查并治理阅读模式下光标列位、缩进块对齐与各类 Vim 移动键位的边界小问题，确保视觉行、折行与特殊块上的光标行为完全一致。

### 2.3 按照不同级别标题在Toc里筛选

---

## 3. 代码审查顺带记录的小改进（Low Priority / Non-Blocking）

来自 PR #7–#12 审查时发现的轻微边界项，不影响当前主流程：
- [ ] **跳表历史（`Ctrl-O` / `Ctrl-I`）消费 `Location.text_byte`**：`Location` 已保存 `text_byte`（用于重开折行段落恢复），跳表回跳时也可同步恢复折行内列位。
- [ ] **Auto-Cards 卡片视图同源码行光标恢复**：窄屏卡片视图下同一 Markdown 表格行会拆出多个 `CopyLine::Text` 字段，若需精确恢复到特定卡片字段，需在持久化锚点中区分字段/逻辑单元。
- [ ] **`fill_missing_source_lines` 防御性取最大值**：[src/document.rs](../src/document.rs) 中继承前驱兄弟行号时，`data.sourcepos.end.line.max(data.sourcepos.start.line)` 可防止异常 AST 节点出现 `start.line > 0` 但 `end.line == 0` 的极端情况。

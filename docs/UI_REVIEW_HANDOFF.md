# zmd UI Improve Handoff Guide (macOS Local Session)

本文档用于在 macOS 本地新开 `agy` session 时**零损耗无缝接手** `zmd` 的全面 UI 打磨工作（无需迁移 Linux 旧会话数据库）。

---

## 1. 当前基线状态（已完成并验收）

- **核心能力底座（已推送至 `origin/main`）**：
  - 全量 Mermaid v11.17.2 纯文本渲染、扩展 LaTeX 数学引擎、语义 HTML / 富脚注 / 扩展任务 / AnchorIndex、源码直读 & Neovim `+line` 跳转 & 反链 & 统一搜索、Booktabs/Minimal/Box 表格 + Auto-Cards C2、信号/panic 安全恢复与 256 色 / `NO_COLOR`。
  - 全景测试样本文件：[docs/UI_SPECIMEN.md](UI_SPECIMEN.md)（一次性展示正文全部特殊符号与交互式 UI Chrome）。
- **本轮已落地**：
  - **Nerd Font 默认化**：`Config::default().icons` 已从 `Unicode` 提升为 **`Icons::Nerd`**，新增 `--icons <nerd|unicode|ascii>` CLI 参数（[src/config.rs](../src/config.rs)、[src/main.rs](../src/main.rs)），`Unicode` / `Ascii` 保留为可选回退。
  - **已彻底移除历史 `Classic` 阅读风格**：清理了 `ReadingStyle` 枚举、`reading_style` 配置项、`Surface::Heading`、`Line::cap` 及全部 13 处 `clean/classic` 分支，全仓统一收敛到 Clean 排版体系，后续 UI 打磨零历史包袱。
  - **UI 评审套件升级**：[tools/ui_review.py](../tools/ui_review.py) 已集成 **Mono Nerd Font（默认）+ Normal Nerd Font（`--font normal`）+ 霞鹜新致宋屏幕阅读版（`LXGW Neo ZhiSong Screen`）** 字体栈，并内置 `librsvg + cairo` / `rsvg-convert` 2× HiDPI PNG 自动光栅化。
  - **可复现字体与评审图脚本**：
    - [tools/install_nerdfonts.sh](../tools/install_nerdfonts.sh)（自动识别 macOS `~/Library/Fonts` 与 Linux `~/.local/share/fonts/NerdFonts`）
    - [tools/render_review_sheets.py](../tools/render_review_sheets.py)（一键重出 3 张 2× HiDPI 评审对比图）
  - **最新回归基准**：`cargo test` 116/116（0 警告）；`tools/ui_review.py suite` 44/44 真终端 PNG 帧 + 2,583/2,583 纯文本宽幅扫描 0 失败。

---

## 2. macOS 本地 1 分钟初始化

```bash
# 1) 安装依赖（librsvg 会提供 rsvg-convert，ui_review.py 自动调用它输出 2x HiDPI PNG）
brew install tmux librsvg

# 2) 安装全套 11 个字体到 ~/Library/Fonts：
#    JetBrainsMono Nerd Font (Mono + Normal ×4)、Symbols Nerd Font (Mono + Normal)、LXGWNeoZhiSongScreen.ttf
bash tools/install_nerdfonts.sh

# 3) 安装 Python 宽度库并自检字体与 PNG 光栅化
python3 -m venv target/ui-review-env
target/ui-review-env/bin/python -m pip install 'wcwidth>=0.6'
target/ui-review-env/bin/python tools/ui_review.py check-fonts

# 4) 一键生成 3 张 UI 评审对比图并直接用 macOS Preview 打开审阅
target/ui-review-env/bin/python tools/render_review_sheets.py
open target/ui-lab/review-sheets/sheet-*.png

# 5) 编译并随时抓取 UI_SPECIMEN.md 单帧验证
cargo build --release
target/ui-review-env/bin/python tools/ui_review.py capture docs/UI_SPECIMEN.md --size 110x36 --theme catppuccin-mocha
open target/ui-lab/capture/capture.png
```

---

## 3. UI Improve 各模块状态与待决策清单

### 2.1 全主题配色体系化重构（已完成并验收）
- **视觉对比图**：`target/ui-lab/review-sheets/sheet-a-themes-audit.png`
- **已落地（[src/theme.rs](../src/theme.rs)）**：
  - 将 `Palette` 拆分为 **3 组正交 Token**（`base` / `headings: [Color; 6]` / `semantic: { danger, info, success, important, warning, quote, inline_code }`），`Surface::Delete`/`Insert`/`Highlight` 全部跟随主题色系。
  - `gruvbox-light` 采用 **G2 精调**：`warning = #9c4300`（5.2:1）、`quote = #5c534a`（6.0:1 暖炭灰，彻底与 `warning` 拉开）、`inline_code = #af3a03`；其余 5 套 RGB 主题与 `Theme::Terminal` 全量精调并通过全表面 WCAG ≥ 4.5:1 守卫。

### 2.2 & 3.1 全仓图标插件化 `IconSet` 与 Nerd Font 优先方案（已完成并验收）
- **可扩展架构（[src/icons.rs](../src/icons.rs)、[src/diagram/glyphs.rs](../src/diagram/glyphs.rs)、[src/char_tables.rs](../src/char_tables.rs)）**：
  - 抽象 `IconPack` / `DiagramPack` trait + `IconSet`（内置预设零堆分配 `Cow::Borrowed`）+ `IconOverrides` / `DiagramOverrides` 覆写层（带单格宽度校验），结构框线/竖轨/微线/遮罩/排版标点（`BoxGlyphs`/`RailGlyphs`/`TypoGlyphs`）与 Mermaid 图表符号（`DiagramGlyphs`）全部纳入，`--icons ascii` 实现正文与全量 Mermaid v11 图表的 100% 纯 7-bit ASCII 降级；解析/避头尾/括号/HTML 实体字符表统一收敛至 [src/char_tables.rs](../src/char_tables.rs)。
  - **任务列表 7 态**：AST 解耦为语义 `Prefix::Task { state, shown }`（保留自定义标记续段缩进宽度），落地统一轻框线 Material 方案（`󰄱 󰱒 󰅘 󰪡 󰘥 󰓎 `）并带语义配色。
  - **无序列表 4 级（B1 跨字体零回退）**：AST 解耦为语义 `Prefix::Bullet { depth, shown }`，Nerd 模式落地 `  󰨐 󱓜`（消除 `◇` 在 `GoogleSansCode NF` / `CodeNewRoman NF` 缺字回退 2 格 CJK 撞字）。
  - **Mermaid 符号集（全案推荐默认 A1/S1/E1/I1/M1/Q1a）**：完成 `src/diagram/` 7 处语义枚举解耦（`EdgeHead`/`NodeBadge`/`RelArrow`/`TreeMarker`/`LaneCell` 等）与 155 字符跨字体治理，实现 `Nerd → Unicode → Ascii` 三级平滑回退。
  - **纯正 Vim 光标移动（方案 A）**：解除 `can_pan()` 对 `h`/`l` 的无条件劫持，全块类型（含 Mermaid 画布）支持逐字自由移动 + 越界自动水平平移 + `zh`/`zl` 显式平移 + `curswant` 列记忆 + Mermaid 空行对齐。
  - **正文与 Chrome（候选 A 精修版 + W1）**：Auto-Cards `󰓫`（消除 `▤` 撞字）、图片 `󰋩` / 嵌入 `󰈙`、链接按类型细分（`󰏌` 外链 / `󱀫` 源码 / `󰈙` 文档 / `󰌹` 锚点）、Frontmatter `󰅩`、LaTeX `󰒠` / Mermaid `󰒪`、Code `󰅴` / Diff ``、代码折行续行符 `󰘍`（W1，替代在部分 NF 缺失的 `↪`）、`RuleStyle::Diamond` 中心菱形 `󰜌`、滚动条搜索刻度 `▪`、弹窗/侧栏标题加图标而底栏保持克制；脚注 (`¹`) 与 Spoiler (`░░░`) 正文保持零噪声，仅在悬停/预览/顶栏交互层显示 `󰃀` / `󰛑`。
  - `Unicode` 图标集精调留待后续专题；**LaTeX + Kitty Graphics Protocol** 调研 RFC 已完稿（待后续审阅拍板，暂不落地）。

### 2.3 折叠符 / 选中符 / H1–H6 标题前缀预设（已完成并验收）
- **折叠符（C 方案）**：Material 尖括号 `󰅂` / `󰅀`（统一覆盖标题、代码/图表、`<details>`、Callout、Frontmatter、复合列表与侧栏折叠态）。
- **选中行解耦**：侧栏 `Outline` 与所有浮层选择器选中行统一改用左对齐竖轨 **`▎`**，彻底解耦折叠/选中/H4/延期任务。
- **H1–H6 标题前缀 4 套精调预设（`heading_markers` / `--heading-markers`）**：
  - `square`（默认）：`▌ ▎ ■ □ · ·`
  - `rounded`：`▌ ▎ 󱓻 󱓼 · ·`（Unicode 自动回退 `■ □`）
  - `diamond`（D1）：`▌ ▎ 󰜋 󰜌 · ·`（Unicode 自动回退 `◆ ◇`）
  - `circle`：`▌ ▎ ● ○ · ·`

---

### 3.2 侧栏 / 浮层弹窗 / `F1` 帮助面板打磨（Pending — 已归档至 [docs/TODO.md](TODO.md)）
待后续在 macOS 本地结合实时 PNG 复查推进（完整待办与待拍板项见 [docs/TODO.md](TODO.md)，包含 H5/H6 图标升级选型、`Unicode` 图标集精调、LaTeX/Kitty RFC 等）：
- 侧栏 `Outline` 顶部增加轻底色/极细分隔（选中行 `▎` 导轨已在 2.3 完成）；
- 浮层选择器（`t` / `r` / `gl` / `gb`）：过滤词命中字符高亮 + 右对齐轻量行号/目标类型元信息；
- `F1` 快捷键面板按 **Navigation / Folding / Search & Links / Copy & View** 分组；
- 代码块不折行（`code_wrap = false`）右侧截断溢出微标。

### 3.3 行内数学 Plane-1 字符（Deferred — 后续专题讨论）
- `JetBrainsMono NF Mono` + `LXGW Neo ZhiSong Screen` 均不包含 Unicode Plane-1 数学字母区（`U+1D400..U+1D7FF`，如 `𝛁` / `𝟙` / `𝒩`），普通 `∇` (`U+2207`) 正常。
- 后续再单独讨论是走用户配置数学字体 fallback、可选保守 ASCII/BMP 降级，还是未来独立调研 Kitty Image Protocol 渲染。

---

## 4. 不可破坏的核心约束

1. **保持 `zmd` 现有排版规则不变**（Clean 模式间距、阶梯缩进、Booktabs/Auto-Cards 规则、零图像协议纯文本哲学）。
2. **所有图标集中通过 `Icons`（`Nerd` 默认 / `Unicode` / `Ascii`）路由**，且每个 Nerd Font 图标必须经 TTF `cmap` 与 `zmd::text::width == 1` 双重校验。
3. **对比度与输出守卫**：所有主题必须通过 `built_in_palettes_guard_normal_and_muted_contrast`（WCAG ≥ 4.5:1）；`--headless` 必须零 ANSI、零超宽、零行尾空格；每次改动后同时用 `cargo test` + `tools/ui_review.py suite` + 实拍 PNG 肉眼复查验收。

---

## 5. 新 Session 开场提示词（复制到 macOS `agy` 即可）

> 请先阅读 `docs/UI_REVIEW_HANDOFF.md`，我们已经完成了 macOS 本地字体和评审图初始化（3 张图在 `target/ui-lab/review-sheets/`）。我现在先就 2.1（全主题配色）、2.2/3.1（全量 Nerd Font 图标）和 2.3（折叠/选中/H4 方案）做最终拍板，然后请你逐项落地并用 `tools/ui_review.py` 生成真终端 PNG 对比复查。

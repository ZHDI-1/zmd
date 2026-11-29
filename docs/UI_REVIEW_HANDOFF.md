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

### 2.1 全主题配色体系化重构（待 Review & 拍板）
- **视觉对比图**：`target/ui-lab/review-sheets/sheet-a-themes-audit.png`
- **根因诊断（[src/theme.rs](../src/theme.rs)）**：
  - 当前只有扁平的 `accents: [Color; 6]`，导致 **`Heading(1)` 与 `Callout(0)`（Danger/Caution/Failure/Bug）共用 `accents[0]`**：
    - `gruvbox-light` 是目前唯一系统精调过的主题（`accents[0] = #9d0006` 恰好两用）。
    - `gruvbox-dark` 的 Danger/Bug 错成黄色 `#fabd2f`；`catppuccin-mocha` 与 `catppuccin-latte` 错成紫色；`paper` 错成藏青 `#253d79`（与 Info 撞色）；`sepia` 偏暗褐且 Quote 偏绿。
  - `Role::Code` 与 `Callout(4)`（Warning）共用 `accents[4]`。
  - `Surface::Delete` 与 `Surface::Highlight` 硬编码魔数色值（`0xa32124` / `0xe46b72` / `0xe3aa38`），未跟随各主题色系。
- **体系化重构方向**：
  - 将 `Palette` 拆分为 **3 组正交 Token**：
    1. `base`: `bg`, `text`, `muted`, `guide`, `code`, `zebra`
    2. `headings: [Color; 6]`: 保留各主题 H1–H6 阅读层级梯度
    3. `semantic`: `danger`, `info`, `success`, `important`, `warning`, `quote`, `inline_code`
  - 全部 6 套 RGB 主题逐一精调并通过 WCAG ≥ 4.5:1 守卫测试（[tests/reader.rs](../tests/reader.rs) 中 `built_in_palettes_guard_normal_and_muted_contrast`），同时保持 `Theme::Terminal` 16 色兼容。
- **初版精调色表（见 `sheet-a-themes-audit.png`，可继续微调）**：

| 主题 | `danger` | `info` | `success` | `important` | `warning` | `quote` | `inline_code` |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| `gruvbox-light` | `#9d0006` | `#076678` | `#386c4d` | `#8f3f71` | `#9c4f0b` | `#5a6310` | `#af3a03` |
| `gruvbox-dark` | `#fc6553` | `#83a598` | `#b8bb26` | `#d3869b` | `#fabd2f` | `#8ec07c` | `#fe8019` |
| `catppuccin-mocha` | `#f38ba8` | `#89b4fa` | `#a6e3a1` | `#cba6f7` | `#f9e2af` | `#94e2d5` | `#fab387` |
| `catppuccin-latte` | `#b51738` | `#175591` | `#255b3a` | `#6c36a7` | `#9a5204` | `#2e575f` | `#a14312` |
| `paper` | `#b42318` | `#185a81` | `#265c53` | `#793b70` | `#9a4a06` | `#4b5563` | `#84320c` |
| `sepia` | `#9e2320` | `#254f62` | `#2f5d40` | `#753955` | `#8a4b08` | `#5b5548` | `#793a0e` |

---

### 2.2 & 3.1 全仓图标/符号扫描与 Nerd Font 优先方案（待用户 Review 选型）
- **视觉对比图**：`target/ui-lab/review-sheets/sheet-c-icons-inventory.png`
- **TTF `cmap` 实测高危字符（共 5 个，在 `JetBrainsMono NF Mono` 中缺失，会回退到 2 格 CJK 字体导致宽度=1 但绘制=2 格碰撞文字）**：
  - `☐` (`U+2610`)、`☑` (`U+2611`)、`◒` (`U+25D2`) → 任务列表（[src/document.rs](../src/document.rs#L1256-L1262)）
  - `▤` (`U+25A4`) → Auto-Cards C2 顶栏（[src/layout/table.rs](../src/layout/table.rs#L1037)），实拍直接盖住紧随的全角标点
  - `★` (`U+2605`) → `--icons unicode` 模式下的 Tip/Hint Callout（[src/document.rs](../src/document.rs#L137)）
- **全部候选码点均已通过 `SymbolsNerdFontMono-Regular.ttf` 的 `post` 表 + `cmap` 校验（严格 `w=1`）**：
  - **任务列表 7 态**（目前 7 种字符来自不同字体大小不齐 + 碰撞）：
    - 方案 1（经典 Material）：`󰄱` (`U+F0131`) / `󰄲` (`U+F0132`) / `󰅖` (`U+F0156`) / `󰔟` (`U+F051F`) / `󰘥` (`U+F0625`) / `󰀪` (`U+F002A`) / `󰁔` (`U+F0054`)
    - 方案 2（统一轻框线 Material，推荐）：`󰄱` (`U+F0131`) / `󰱒` (`U+F0C52`) / `󰅘` (`U+F0158`) / `󰪡` (`U+F0AA1` `circle_slice_4`) / `󰘥` (`U+F0625`) / `󰓎` (`U+F04CE`) / `` (`U+0EA9C`)
  - **Auto-Cards 顶栏**（必换）：`󰓫` (`U+F04EB` `md-table`) vs `` (`U+0EBB7` `cod-table`) vs `󰭸` (`U+F0B78` `card_text_outline`)
  - **媒体/嵌入占位**（[src/document.rs](../src/document.rs#L1730)）：`[IMG]` → `󰋩` (`U+F02E9`) / `󰋩 IMG` / `󰈟` (`U+F021F`)；`[EMBED]` → `󰈙` (`U+F0219`) / `󰌹` (`U+F0339`) / `󰈙 EMBED`
  - **链接方向/类型**（[src/app/links.rs](../src/app/links.rs#L647)）：按类型细分（`󰏌` 外链 / `󱀫` 源码 / `󰌹` 锚点）vs 保留极简 `→`
  - **代码折行续行符**（[src/layout/mod.rs](../src/layout/mod.rs#L2103)）：建议保留原生 `↪`（或 `󰌑` / ``）；可另补 `code_wrap = false` 时的右侧截断溢出微标 `…`/`›`
  - **Frontmatter / Code / Diff / LaTeX / Mermaid 顶栏**：决定保持刊物极简纯文字，还是加轻图标（`󰅩`/``、`󰅴`/``、`󰒠`/`󰡱`、`󰒪`/`󱦜`）
  - **15 组 Callout**：当前 Nerd Font 图标均已 100% 原生 1 格且语义清晰，保持即可
  - **结构文法字符（严格保留不变）**：`▌ ▎ ▏ ┃ │ ─ ━ ┄ ╭╮╰╯ ●○◆◇ · › ░ ▔` 全部原生存在于 `JetBrainsMono NF Mono`

---

### 2.3 折叠符 / 选中符 / H4 前缀多套方案（待用户视觉选型）
- **视觉对比图**：`target/ui-lab/review-sheets/sheet-b-fold-candidates.png`（含 Catppuccin Mocha + Paper 双对照）
- **现状痛点**：收起态 `▶`（[src/layout/mod.rs](../src/layout/mod.rs#L1018) 等多处）比展开态 `▾` 大 4 倍；`▸` 在 JetBrainsMono NF 中极小，且混用于 H4、侧栏/弹窗选中行、延期任务三处。
- **7 套折叠 & 选中候选**：
  - **A. Octicons 尖括号**：`` (`U+F460`) / `` (`U+F47C`)
  - **B. Codicons 纤细尖括号**：`` (`U+EAB6`) / `` (`U+EAB4`)（VS Code 纤细现代感）
  - **C. Material 尖括号**：`󰅂` (`U+F0142`) / `󰅀` (`U+F0140`)（与 Callout 同源）
  - **D. Material 对称小三角**：`󰍟` (`U+F035F`) / `󰍝` (`U+F035D`)
  - **E. FA 纤细折角**：`` (`U+F105`) / `` (`U+F107`)
  - **F. FA 实心小三角**：`` (`U+F0DA`) / `` (`U+F0D7`)（实心三角最均衡配对）
  - **G. 轻框折角 + 选行竖轨**：折叠 `󰧛` / `󰧗`（`U+F09DB` / `U+F09D7`），弹窗/侧栏选中行改用 `▎` 竖条彻底解耦
- **H1–H6 前缀梯度候选（保持 H1 `▌` / H2 `▎` 与现有 Clean 排版规则不变）**：
  - 几何配对：`▌` `▎` `▪` `▫` `·` `·`（实方→空方→点，不与折叠符冲突）
  - 方 + 尖括号：`▌` `▎` `▪` ``/`` `·` `·`
  - 菱 + 空菱：`▌` `▎` `◆` `◇` `·` `·`

---

### 3.2 侧栏 / 浮层弹窗 / `F1` 帮助面板打磨（Pending — macOS 本地推进）
待 2.1 / 2.2 / 2.3 定案后，在 macOS 本地结合实时 PNG 复查再推进：
- 侧栏 `Outline` 顶部增加轻底色/极细分隔，选中行用清晰导轨替代微小 `▸`；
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

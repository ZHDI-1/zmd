---
title: zmd UI 视觉与符号全景样本 (Visual Specimen)
version: 0.1.0
tags: [typography, unicode, ui-polish, terminal]
hint: 光标停在顶栏按 za 可看折叠态；按 T/t/gl/f/c/F1/C 可现场体验所有 Chrome 组件
---

# zmd 视觉符号与 UI 全景样本 {#top}

一份文件一次性预览 `zmd` 正文内的**全部特殊 Unicode 符号**与**全部交互式 Chrome 组件**。建议先正常浏览，再顺手按 `C` 切主题、`T` 开侧栏、`zB`/`zS`/`zK` 切表格与卡片样式、`zi`/`zI`/`z-` 切缩进与微线。

## 1. 标题层级与微线（H1 – H6）

上方应可见 H2 的 1/8 高度顶部微线（`▔`）；H1 下方为通栏细线（`─`）。

### H3 三级标题：实心方块（`■`）与阶梯缩进

H3 正文段落，观察 Clean 模式下的留白节奏与左缘光标签 `▏` 的相对位置。

#### H4 四级标题：空心方块（`□`）

H4 正文段落，用于对比 H3 `■` 与 H4 `□` 的视觉重量梯度（支持 `--heading-markers square|rounded|diamond|circle`）。

##### H5 五级标题：实心小方块（`▪`）

H5 正文段落，适合短小注解节。

###### H6 六级标题：空心小方块（`▫` Muted Italic）

H6 正文段落，用于对比最弱层级的标题视觉。

---

## 2. 列表、定义列表与任务复选框全态

### 2.1 四级无序列表循环（` →  → 󰨐 → 󱓜`）与有序列表

- 第一层实心圆（``）
  - 第二层空心圆（``）
    - 第三层实心菱（`󰨐`）
      - 第四层空心菱（`󱓜`）
        - 第五层回到实心圆（``）
1. 有序列表第一项
2. 有序列表第二项（含复合子块，可按 `za` 折叠）

   这是第二项的续段，用于观察结构化列表间距。

### 2.2 定义列表（Description List）

**Booktabs**
: 学术出版物风格的极简三线表，无外竖框，用横线与对齐指示短横表达结构。

**Auto-Cards**
: 当单元格文本在当前宽度下过挤时，自动将宽表转换为纵向阅读卡片，并在 C2 顶栏保留主列标题与列数信息。

### 2.3 任务列表全态（标准 + 扩展 7 种状态）

- [ ] 待办任务（`󰄱`）
- [x] 已完成任务（`󰱒`）
- [-] 已取消任务（`󰅘`）
- [/] 进行中任务（`󰪡`）
- [?] 待确认问题（`󰘥`）
- [!] 高优重要项（`󰓎`）
- [>] 已延期 / 转交（``）
- [~] 其它自定义字符回退（`[~]`）

---

## 3. 折叠块、引用与全部 27 种 Callout 图标

<details>
<summary>默认折叠的 <strong>Details</strong> 块（按 <code>Tab</code> 或 <code>za</code> 展开看内部）</summary>

展开后应看到 `󰅀` 指示符与左侧 `▎` 引用导轨，以及正常的块级排版。

- 子列表项 A
- 子列表项 B

</details>

<details open>
<summary>默认展开的 <strong>Details</strong>（观察 <code>󰅀</code> 与收起态 <code>󰅂 ··· +N lines</code> 对比）</summary>

这里演示 `<details open>` 展开态与可嵌套段落。

</details>

> 普通单层引用块（Clean 导轨 `▎`，斜体正文）。
>
> > 嵌套第二层引用块，观察双导轨间距与呼吸感。

### 3.1 按语义色槽归类的代表性 Callout（覆盖全部独立图标）

> [!NOTE] **Note** `󰎚` · 蓝色槽位（富标题 + `inline code` 演示）
> 展示加粗标题、行内代码与 `┃   ` 粗导轨。

> [!INFO] Info (`󰋽`)

> [!ABSTRACT] Abstract / Summary / TLDR (`󰨸`)

> [!TODO] Todo (`󰄱`)

> [!TIP]+ Tip / Hint (`󰌶`) · 绿色槽位
> 点击标题按 `za` 可折叠为 `󰅂` 胶囊。

> [!SUCCESS] Success / Check / Done (`󰄬`)

> [!IMPORTANT] Important (`󰓎`) · 紫色槽位

> [!EXAMPLE] Example (`󰉹`)

> [!WARNING] Warning / Attention (`󰀪`) · 橙/黄色槽位

> [!QUESTION] Question / Help / FAQ (`󰘥`)

> [!CAUTION] Caution / Danger (`󰳦` / `󱐋`) · 红色槽位

> [!FAILURE] Failure / Fail / Missing / Error (`󰅖`)

> [!BUG] Bug (`󰃤` 红色槽位)

> [!QUOTE] Quote / Cite (`󱆨`) · 灰/绿青槽位

> [!TIP]- 默认折叠的 Obsidian Callout（`[!TIP]-`，初始展示 `󰅂 ··· +N lines`）
> 展开后可见隐藏正文内容。

:::note Fenced Div 语法（`:::note`）
使用 Docusaurus / VitePress 风格围栏容器渲染为原生 Callout。
:::

---

## 4. 行内语法、Spoiler、脚注、链接与占位标签

- **基础强调**：**加粗 Bold**、*斜体 Italic*、~~删除线 Strike~~、<u>下划线 Underline</u>、`inline_code()`
- **高亮与按键**：==双等号高亮== 与 <mark>HTML mark</mark>，快捷键 <kbd>Ctrl</kbd> + <kbd>O</kbd> 跳转返回，缩写 <abbr title="Terminal User Interface">TUI</abbr>（光标移上可看底栏提示与 `K` 预览）
- **上下标与短代码**：水分子 H<sub>2</sub>O、复杂度 O(n<sup>2</sup>)、短代码 :rocket: :sparkles: :warning: :white_check_mark:
- **Spoiler 遮罩**：答案是 ||`zmd` 使用 56 字节零堆分配内联 `Glyph`（按 Enter 或 gs 切换显示/隐藏）||，旁边还有第二段 ||按第二次 Enter 可重新遮住||。
- **脚注上标与富脚注**：普通短脚注[^1] 与包含代码/列表/表格/链接的富脚注[^rich]（光标移上自动在底栏预览，按 `Enter` 打开完整富脚注视图，按 `K` 看底部浮窗）。
- **图片与嵌入占位**：![终端架构图](docs/assets/arch.png) 与 ![[UI_LAB]]
- **链接跳转测试**（光标悬停自动在底栏显示 `→ 目标`，按 `f` 看字母徽章，`gl` 开全文链接选择器，`]`+`l` / `[`+`l` 跳转）：
  - 页内锚点：[回到顶部](#top) · [跳转到公式 Eq.1](#eq:attn)
  - 源码直读 / Neovim `+line` 链接：[查看 Header 实现 `src/app/ui.rs#L615-L645`](file:///home/zhdi/build_part/zmd/src/app/ui.rs#L615-L645)
  - 外部带标题链接：[CommonMark 0.31.2](https://spec.commonmark.org/0.31.2/ "CommonMark 规范文档")

[^1]: 这是一条简短单行脚注，悬停在 `¹` 上时会在底栏自动摘要展示。

[^rich]: **富文本脚注示例**（按 `Enter` 进入完整渲染视图，`Esc` / `Ctrl-O` 返回）：

    - 支持多段落、嵌套列表与 [可点击链接](#top)
    - 支持完整语法高亮代码块：

    ```rust
    pub fn render_badge(label: &str) -> String {
        format!("▸ {label}")
    }
    ```

    | 字段 | 状态 |
    | --- | ---: |
    | 富脚注布局 | 已支持 |
    | 精确回跳 | 100% |

---

## 5. 表格双态（Grid 三态边框 + Auto-Cards & C2 顶栏）

### 5.1 紧凑数值表（默认 Grid；`zB` 切 Booktabs / Minimal / Box，`zS` 切行线，`T` 切卡片）

| 组件 | 符号示例 | 左对齐 | 居中对齐 | 右对齐数值 |
| :--- | :---: | :--- | :---: | ---: |
| Header | `› · …` | 顶栏面包屑 | `Surface::Chrome` | 1 行 |
| Table | `─ ━ ┄ │` | 三线/极简/圆角 | `Booktabs` | 3 态 |
| Card | `󰓫 ━ ─ ┄` | C2 内缩顶栏 | `Auto-Cards` | 2 态 |
| Scrollbar | `▏ ▪` | 最右 1 列 | 按需显隐 | 3 行胶囊 |

### 5.2 高密度多列宽表（自动触发 Auto-Cards + C2 顶栏 `󰓫`；`zK` 切 Rule / Bands）

| 能力维度 | 视觉载体与符号 | 交互手势 | 现状痛点观察 | 可打磨方向 | 兼容性约束 |
| :--- | :--- | :--- | :--- | :--- | :--- |
| 符号家族统一性 | 块状 `▌▎`、几何 `■□󰨐󱓜`、框线 `─━┄│╭╮╰╯` | 正常浏览观察视觉重量梯度与灰度节奏 | 已全量收拢至插件化 `IconSet`，跨字体 1 格零碰撞 | 后续补充 `Unicode` 精调集与自定义覆写槽 | 纯文本无图像协议，WCAG ≥ 4.5:1，兼容 256 色与 `NO_COLOR` |
| 浮层弹窗与导航 | 圆角浮窗 `╭─╮│╰─╯` + `▎` 选中行 + `/ Type to filter` | `t` 大纲、`r` 文件、`gl` 链接、`gb` 反链、`F1` 帮助、`K` 预览 | 过滤词尚未高亮命中字符，右侧缺少行号/类型辅助列，帮助表缺少分组 | 命中字符高亮 + 右对齐轻量元信息 + 分组标题 | 小屏自动保护不吞键，过滤输入实时响应，零常驻噪音 |
| 隔离阅读视图 | 顶底栏 `Surface::Chrome`、`Zoom`/`Footnote`/`SourceFile` | `T` 侧栏、`Enter` 缩放图表或看富脚注/源码、`R` 裸代码、`C` 换主题 | 顶底栏模式标签偏平面、侧栏缺层级引导线、空文档提示偏单薄 | 优化模式徽章层次、侧栏层级微线、代码块/Spoiler/按键帽质感 | 严格保持 Clean 排版规则、SSH / tmux 兼容与精确原位返回 |

---

## 6. 代码块（`title` / `hl_lines` / `diff` / 折行 `󰘍`）

```rust title="src/app/ui.rs" hl_lines={2,4-5}
fn cursor_rail(clean: bool) -> &'static str {
    // 观察这一行（L2）和下方 L4–L5 的 LineHighlight 行高亮底色
    if clean {
        "▏" // Clean 极细左竖线
    } else {
        "▎" // 选中行竖轨；按 W 可切换长行折行以观察 󰘍 续行符 —— 这是一段故意拉长的注释用于测试代码折行续行符表现
    }
}
```

```diff
--- a/src/layout/mod.rs
+++ b/src/layout/mod.rs
@@ -1561,4 +1561,4 @@
-    ["▌ ", "▎ ", "▪ ", "▸ ", "· ", "· "]
+    ["▌ ", "▎ ", "■ ", "□ ", "▪ ", "▫ "]
--- i;
+++ i;
```

---

## 7. LaTeX 数学与 Mermaid 流程图

行内公式：$\sin x + \log n + x^{-1} = \mathbf{\nabla} \cdot \mathbbm{1}_{A}$，TeX 定界符：\(\alpha \overset{\text{iid}}{\sim} \mathcal{N}(0, \sigma^2)\)。

$$
\text{Attention}(Q, K, V) = \text{softmax}\left(\frac{QK^T}{\sqrt{d_k}}\right)V \tag{1}\label{eq:attn}
$$

```mermaid
flowchart LR
    MD["Markdown / HTML"] --> AST["AST + AnchorIndex"]
    AST --> LAY["Layout & Auto-Cards"]
    LAY --> UI["TUI Chrome (Header / Footer / Popup)"]
```

---

## 8. 现场检查所有 UI Chrome 的快捷键清单

| 想看的 UI 组件 | 立即按这个键 | 观察要点 |
|---|---|---|
| 左侧大纲栏 Sidebar | `T`（非表格行） | 宽屏左栏 `󰠶 Outline`、`▎` 选中竖轨、`󰅂` 折叠、右侧 `│` 分隔 |
| 大纲 / 文件 / 链接 / 反链弹窗 | `t` / `r` / `gl` / `gb` | 居中圆角框、`N matches`、`/ Type to filter`、`▎` 选中竖轨 |
| 屏幕内跳链 / 复制徽章 | `f` / `c` | `a `–`z ` `Surface::Found` 覆盖徽章 |
| 快捷键帮助 / 快速预览 | `F1` / `K` | 居中帮助弹窗 vs 贴底预览弹窗 |
| 搜索与右侧刻度 | `/UI` 回车 | 底栏搜索态、正文 `Surface::Found`、最右列 `▪` 搜索刻度 |
| 视觉选区与 Focus 模式 | `v` / `V` / `zf` | `VISUAL` / `VISUAL LINE` / `FOCUS` 底栏模式标签与正文变暗 |
| 实时对比 9 套主题与排版风格 | `C` / `zB` / `zS` / `zK` / `zi` / `zI` / `z-` | 跨主题对比对比度、边框与导轨呼吸感 |

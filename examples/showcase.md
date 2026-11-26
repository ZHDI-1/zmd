---
title: zmd · 分屏阅读手册
reader: zmd
languages: [中文, English]
workflow: SSH + tmux
draft: false
---

# zmd 分屏阅读手册

这份示例同时练习 **中文排版**、*English emphasis*、~~旧方案~~、行内代码
和 [跳到指标表](#指标表-metrics)。把窗口缩到 50 列看窄屏卡片，再放宽看网格。
Press **F1** for the command reference and **t** for the fuzzy outline.

![一张无需位图的路线图](https://example.org/assets/reader-map.png)

## 阅读路径 Reading paths

### 缩进与折行 Wrap samples

#### 混排 Mixed scripts

##### 标点与宽字符 Punctuation

###### 继续阅读 Continue here

在tmux分屏里阅读Markdown时，中文逐字折行，English words stay together。注意（很长的括号说明不会在开括号后折行），以及半角ｶﾞ、组合字符é、家庭 emoji 👨‍👩‍👧‍👦。链接 https://example.org/docs/reading/terminal?lang=zh&chapter=typography 仅在需要时按界限折行。

> 左侧引文导线会沿着每一条续行保持。这里有一段足够长的引文，适合在 SSH 的窄窗口里查看自动折行。
>
> > Nested quote with a list inside.
> >
> > 9. 第一条把中文和terminal放在一起，后半段有一些足够长的英文内容来检查连续导线与悬挂缩进。
> > 10. 第二条继续检查两位数编号的宽度；long continuations align with the text.
>
> - [x] 检查嵌套任务 task and the wrapped quotation guide on the following display row
>   - [ ] Check a nested task with a continuation long enough to leave the first display row.

<details>
<summary>展开只读笔记 Read-only notes</summary>

按 **Tab** 展开这个折叠块。程序会在编辑保存后保住当前锚点。

<details open>
<summary>嵌套的展开块 Nested disclosure</summary>

Use [[showcase#指标表-metrics|the metrics section]] to jump across the document.

</details>
</details>

## 指标表 Metrics

| 状态 | 吞吐 / ops/s | 延迟 p99 | 描述 Description | 路径 / reference |
| :--- | ---: | :---: | :--- | :--- |
| **OK** | 120,300 | 4.7 ms | 中文叙述没有空格时仍然允许逐字断行，同时保留 *emphasis* 和 [引用](#公式-math)。 | https://example.org/reading/layout/cjk/tables |
| WAIT | 94,235 | 11.0 ms | Compact IDs should remain intact. 这里还有一段用来观察窄屏行高的说明。 | `src/layout/table.rs` |
| HOT | 208,015 | 19.4 ms | 故意拉宽最后一列来测试表格聚焦后的横向滚动与数字完整性。 | /data/archive/2026/11/terminal-markdown/measurements.tsv |

| 编号 | 动作 | 结果 |
| :---: | :--- | ---: |
| 01 | 原生选区 / drag-select | 100% |
| 02 | 语义复制 / semantic copy | 100% |

## 代码 Code

打开 [table.rs:42](../src/layout/table.rs#L42)，或按 **e** 直接在当前源码行编辑。底部脚注[^1]也可用鼠标悬停式键盘预览。

```rust src/demo.rs
fn pane_label(id: u32) -> String {
    let label = format!("分屏 pane {id}");
    let note = "This deliberately long source line lets the reader test horizontal pan, soft wrapping, and numbered continuation rows at once.";
    println!("{label}: {note}");
    label
}
```

```diff layout.patch
@@ -1,3 +1,3 @@
 reader: zmd
-viewport: whole terminal window
+viewport: SSH + tmux split pane
 mouse: native selection by default
```

## 提示 Callouts

> [!NOTE]- Reading note
> 按 Tab 展开这条默认折叠的说明。

> [!TIP]+ Keyboard tip
> Use c followed by a hint key to copy a source block.

> [!IMPORTANT]
> 保存后用语义锚点恢复当前位置。

> [!WARNING]
> Check the link target before opening it outside the reader.

> [!CAUTION]
> 字体需要覆盖中英文混排字符。

> [!ABSTRACT]
> A pure-text reading surface.

> [!SUMMARY]
> 一行概括当前章节。

> [!TLDR]
> Skim the outline with t.

> [!INFO]
> Line numbers refer to the Markdown source.

> [!TODO]
> 检查折叠、展开后续行是否保留前缀。

> [!HINT]
> Use zp to toggle virtual Pangu spacing.

> [!SUCCESS]
> 中文表格已经能够按字折行。

> [!CHECK]
> Verify the keyboard position with tmux copy-mode.

> [!DONE]
> 本段说明可以直接语义复制。

> [!QUESTION]
> What is visible in a 70-column pane?

> [!HELP]
> 按 F1 查阅完整键位。

> [!FAQ]
> Why does a wide table become cards?

> [!ATTENTION]
> 缩小宽度，观察表头和数字列。

> [!FAILURE]
> Raw source remains available if a diagram cannot render.

> [!FAIL]
> 损坏的公式内容退回源码。

> [!MISSING]
> The file picker follows .gitignore.

> [!DANGER]
> Check hot paths with a long document.

> [!ERROR]
> 输入出错时显示相应文件路径。

> [!BUG]
> Report the Markdown and pane width together.

> [!EXAMPLE]
> > 这条内容也可以含有嵌套引用。

> [!QUOTE]
> Good typesetting supports uninterrupted reading.

> [!CITE]
> 请参阅文件内的相关章节。

## 图表 Diagrams

### 流程图 Flowchart

```mermaid
flowchart TD
    A[读入 Markdown] --> B{Parse}
    B -->|OK| C[Layout]
    B -->|fallback| D[源码]
    C --> D
```

### 时序图 Sequence

```mermaid
sequenceDiagram
    participant R as Reader
    participant T as Terminal
    R->>T: OSC 66 probe
    alt CPR advances
        T-->>R: 支持
    else Plain grid
        T-->>R: Unicode
    end
```

### 状态图 State

```mermaid
stateDiagram-v2
    [*] --> Normal
    Normal --> Visual: v
    Visual --> Normal: Esc
    Normal --> [*]
```

### 类图 Class

```mermaid
classDiagram
    class Document {
        +String source
        +parse()
    }
    class Layout {
        +lines()
    }
    Document --> Layout : feeds
```

### 实体关系图 ER

```mermaid
erDiagram
    DOCUMENT ||--o{ SECTION : contains
    SECTION ||--o{ BLOCK : owns
    DOCUMENT {
        string path PK
    }
```

## 公式 Math

Inline 行内公式 $\mathbb{R}$, $\mathcal{A}$, $\alpha_i^2 + \beta \leq \infty$.

$$
\boxed{\frac{1+\sqrt{x^2+1}}{2}} =
\frac{x_1+x_2}{\sqrt{1+\alpha}}
$$

$$
\begin{pmatrix}
1 & \frac{a}{b} \\
\sqrt{c} & d
\end{pmatrix}
\qquad
\begin{aligned}
f(x) &= x^2 + 1 \\
f'(x) &= 2x
\end{aligned}
$$

[^1]: 这是双语脚注。 Use **K**, **Enter**, or link hints to show it in a bottom preview.

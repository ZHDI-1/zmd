---
title: Split panes · 分屏
tags: [markdown, tmux]
---

# Typography 排版

ReadMarkdown时保留空隙，English words stay together。中文（开、闭标点）保持在同一侧。Visit https://example.org/docs/tty/width?mode=terminal before resizing.

## 指南 Guide

> - Quoted list with enough words to show hanging indentation. 用一小段不加空格的中文测试引文里的列表换行和左边线。

> [!TIP]+ 阅读提示 Tip
> 选择Unicode和Markdown，复制看不见的盘古空隙时会保留原文。

### 表格 Table

| 状态 | 次数 | 描述 / note | reference |
| :---: | ---: | :--- | :--- |
| **OK** | 120,300 | 这是没有空格的中文描述并保留单元格内的*强调*。 | /var/data/signals/metrics/2026/reader/source.tsv |
| WAIT | 9,812 | Markdown keeps choice and counts. | [docs](https://example.org) |

~~~diff sample.patch
-before text
+after text
~~~

~~~mermaid
flowchart TD
A[中文] -->|parse| B(Layout)
~~~

$$
\boxed{\frac{\alpha}{\sqrt{x}}}=2
$$

<details>
<summary>折叠细节 Folded detail</summary>

Hidden until selected.

</details>

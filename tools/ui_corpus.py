"""Seeded Markdown inputs for the terminal UI review."""

import json
import random
from pathlib import Path

CJK = [
    "压缩检查点之后，写入路径仍需等待副本确认。读请求可以继续使用旧的索引。",
    "「先看现象，再确认条件」是现场记录的顺序。窄屏折行时，句号、冒号与括号保持成对。",
    "检索结果包含中英文、数字与路径；每一步都有可单独定位的源代码行。",
    "长文本没有空格仍能连续换行。列表与引用的续行沿着左侧引导线保持对齐。",
]
ENGLISH = [
    "Read the sample alongside the implementation. The second paragraph is long enough to reveal how prose settles into a narrow pane.",
    "A checkpoint survives an interrupted write if the previous index remains valid until its replacement is durable.",
    "The useful unit of comparison is the rate per batch, together with the latency distribution and the input dimensions.",
    "The report keeps the exact source line, a readable section title, and links back to the surrounding notes.",
]
CALLOUTS = (
    "NOTE", "TIP", "IMPORTANT", "WARNING", "CAUTION", "ABSTRACT", "SUMMARY",
    "TLDR", "INFO", "TODO", "HINT", "SUCCESS", "CHECK", "DONE", "QUESTION",
    "HELP", "FAQ", "ATTENTION", "FAILURE", "FAIL", "MISSING", "DANGER",
    "ERROR", "BUG", "EXAMPLE", "QUOTE", "CITE",
)
DIAGRAMS = (
    "flowchart TD\nA[采集] --> B{Ready?}\nB -->|valid| C[Publish]\nB -->|retry| D[重试]",
    "flowchart LR\nA[Request] --> B[队列] --> C[Response]",
    "flowchart BT\nA[底部] --> B[顶部]",
    "flowchart RL\nA[Producer] --> B[Consumer]",
    "sequenceDiagram\nparticipant A as Reader\nparticipant B as Store\nA->>B: Checkpoint\nB-->>A: 确认",
    "stateDiagram-v2\n[*] --> Idle\nIdle --> Running: start\nRunning --> Idle: finish",
    "classDiagram\nclass Reader {\n+String title\n+render()\n}\nReader --> Page : opens",
    "erDiagram\nDOCUMENT ||--o{ SECTION : contains\nDOCUMENT {\nstring title PK\n}",
    "pie\n\"Unsupported render family\" : 12",
)
MATH = (
    r"\boxed{\frac{1+\sqrt{x^2+1}}{2}}=\frac{x_1+x_2}{\sqrt{1+\alpha}}",
    r"\begin{pmatrix} a & \frac{b}{c} \\ d & e \end{pmatrix}",
    r"\begin{aligned} f(x)&=x^2+1 \\ f'(x)&=2x \end{aligned}",
    r"\sqrt[3]{\frac{1+x}{1-x}}",
    r"\unsupported{\frac{1}{2}}",
)
LANGUAGES = (
    ("rust", "src/checkpoint.rs", "let pending = Writer::new(path)?;\nlet readable = pending.publish(next_version).await?;"),
    ("python", "checkpoint.py", "def publish(path, payload):\n    path.write_bytes(payload)\n    return path.stat().st_size"),
    ("typescript", "render.ts", "export function measure(title: string): number {\n  return Array.from(title).length;\n}"),
    ("bash", "capture.sh", "set -eu\nprintf '%s\\n' '采集 complete'"),
    ("json", "document.json", '{\n  "title": "索引 / index",\n  "examples": [1, 2, 3]\n}'),
    ("yaml", "matrix.yml", "matrix:\n  columns: [36, 52, 70, 96, 140]\n  title: 双语 bilingual"),
    ("sql", "metrics.sql", "SELECT source, COUNT(*) FROM readings\nWHERE duration_ms < 12 GROUP BY source;"),
    ("diff", "checkpoint.diff", "@@ -1,2 +1,2 @@\n-    old_index.flush()?;\n+    next_index.sync_all()?;\n     Ok(())"),
)
TICK = chr(96)

def fenced(language, body):
    return f"~~~{language}\n{body}\n~~~"

def metrics(rng, columns, length):
    headers = ("Shard", "Requests/s", "Latency p99", "Outcome / 结果", "Path", "复核 / Review", "Owner", "Offset")
    align = (":---", "---:", "---:", ":---", ":---", ":---:", ":---", "---:")
    lines = ["| " + " | ".join(headers[:columns]) + " |", "| " + " | ".join(align[:columns]) + " |"]
    for row in range(length):
        values = (
            f"**S-{row:02}**",
            f"{rng.randrange(3_000, 999_900):,}",
            f"{rng.randrange(5, 250) / 10:.1f} ms",
            f"*{rng.choice(CJK)}*",
            f"[archive](https://example.org/storage/snapshots/2026/11/shard-{row:02}/index.html?view=recent)",
            "已核对" if row % 2 == 0 else "pending",
            "R&D",
            f"{TICK}0x{row * 32 + 2048:x}{TICK}",
        )
        lines.append("| " + " | ".join(values[:columns]) + " |")
    return "\n".join(lines)

def document(number, count):
    rng = random.Random(0x5A4D44 + number)
    code_lang, code_name, code = LANGUAGES[number % len(LANGUAGES)]
    callout = CALLOUTS[number % len(CALLOUTS)]
    level = 2 + number % 5
    previous, next_ = (number - 1) % count, (number + 1) % count
    title = ("分屏抄录与检查点" if number % 2 else "Reader field notes") + f" {number:03}"
    if number % 11 == 0:
        title += " / 为什么一段非常长的双语标题需要稳定截断和恰当的尾部省略"
    opener = ""
    if number % 3 == 0:
        opener = f'---\ntitle: "{title}"\nlabels: [storage, 存储, markdown]\nowner: team-{number % 8}\n---\n\n'
    elif number % 3 == 1:
        opener = f'+++\ntitle = "{title}"\nlabels = ["grid", "终端"]\n[owner]\nteam = {number % 8}\n+++\n\n'
    sections = [
        f"# {title}\n\n{rng.choice(ENGLISH)} {rng.choice(CJK)} Markdown与tmux混排。"
        " Emoji 👩🏽‍💻、👨‍👩‍👧‍👦、🇨🇳，半角ｶﾞﾊﾟ、组合字符é。"
        f" Return to [previous](../batch-{previous // 64:02}/note-{previous:04}.md) "
        f"or open [[note-{next_:04}|the next note]]. Keep the full footnote[^reading].",
        "## Reading surface / 阅读界面\n\n"
        f"{'#' * level} 嵌套说明 Nested notes\n\n"
        f"> 9. {rng.choice(ENGLISH)}\n"
        f"> 10. {rng.choice(CJK)} {rng.choice(ENGLISH)}\n"
        ">\n"
        ">    - [x] A nested item with **bold**, *italic*, and a [link](#measurements).\n"
        ">      > Quoted inside a list. 左侧引导线始终对齐。\n"
        ">    - [ ] 第二个条目包含一段很长的连续说明文本以检查多层缩进。",
        f"> [!{callout}]{('', '+', '-')[number % 3]} {callout.title()} / 快照 {number:03}\n"
        f"> {rng.choice(ENGLISH)} {rng.choice(CJK)}\n\n"
        '<details' + (" open" if number % 2 == 0 else "") + ">\n"
        "<summary>补充上下文 Supplemental context</summary>\n\n"
        "This disclosure includes a [section jump](#measurements) and a nested block.\n\n"
        "<details><summary>Secondary note</summary>Inline disclosure</details>\n\n</details>",
        f"## Measurements\n\n{metrics(rng, 2 + number % 7, 2 + number % 5)}",
        f"## Code / 源码\n\n[Open the exact source line](src/checkpoint.rs#L42)\n\n"
        + fenced(f"{code_lang} {code_name}", code + "\n\n" + (" " * 4) + "token_" + "ab" * (number % 27 + 6)),
        "## Figure and formula\n\n"
        + fenced("mermaid", DIAGRAMS[number % len(DIAGRAMS)])
        + "\n\nInline math $\\mathbb{R}$, $E=mc^2$, $\\alpha_i \\leq \\pi$.\n\n"
        + "$$\n" + MATH[number % len(MATH)] + "\n$$",
        "## References\n\n"
        "![备用架构图 / Backup schematic](https://example.org/assets/very-long-schematic.png?version=stable&locale=zh)\n\n"
        "https://example.org/storage/snapshots/2026/11/parameterized/report.html?view=delta&scope=write#notes\n\n"
        "[^reading]: Footnotes can carry **inline formatting** and a second sentence. "
        "读者可以用键盘打开这个解释，并留在原处。",
    ]
    return opener + "\n\n".join(sections) + "\n"

def review_notes():
    return """# Design notes 终端排版设计笔记

A quiet surface for long reading sessions. Use **typography**, *contrast*, and a
short line measure to establish hierarchy. 中文不必依赖空格断行，混排Markdown和tmux时仍可保持节奏。

> The room to breathe is as important as the words themselves. 引用里也有层次。
>
> 9. A hanging indent follows the line as it wraps, even when a paragraph spans several rows.
> 10. 「连接 Unicode 与 ASCII」测试标点、折行和连续的引用引导线。

## Reading navigation and source anchors

A section title can be long enough to consume most of a narrow pane. Footnotes[^aside] and [links](#folding) sit in the text.

### Nested layouts / 源码与表格

Keep small columns dense. **状态** stays aligned when a long mixed-language cell wraps.

| Shard | Requests/s | p99 | Note / 备注 |
| :--- | ---: | ---: | :--- |
| **A** | 243,180 | 8.6 ms | Retains *inline emphasis* and [links](#folding). |
| B | 109,432 | 19.2 ms | 中文描述没有空格也能折行，数值仍然对齐。 |
| C | 92,028 | 34.2 ms | Multi-line cells use a quiet separator. |

#### Search results and marks

NIGHTSHIFT tracks the recent checkpoints. The next NIGHTSHIFT match sits below.

> [!TIP]+ Reader controls
> Filter the outline, select text, or follow a link and return with history.
>
> - 阅读旁注：跨页引用。
> - 续行对齐，保持同一个阅读位置。

## Folding

<details>
<summary>Expansion details / 展开说明</summary>

Optional background that can stay folded. A small badge indicates how much is hidden.

</details>

## Rendered figures

""" + fenced("mermaid", DIAGRAMS[0]) + "\n\n$$\n" + MATH[0] + """
$$

## Runtime source

""" + fenced("rust src/checkpoint.rs", """
// 数据写入路径 / publish a new checkpoint.
pub fn commit(path: &Path, data: &[u8]) -> Result<()> {
    let draft = path.with_extension("tmp");
    fs::write(&draft, data)?;
    fs::rename(draft, path)?;
    Ok(())
}
""".strip()) + """

""" + fenced("diff checkpoint.diff", LANGUAGES[-1][2]) + """

## Final notes

NIGHTSHIFT is ready. See [external documentation](https://example.org/checkpoints)
or [the exact line](src/checkpoint.rs#L42).

[^aside]: Small bits of context belong close to their references. 说明内容可以在阅读时及时查看。
"""

def generate(root: Path, count: int):
    corpus = root / "corpus"
    outputs = []
    for number in range(count):
        target = corpus / f"batch-{number // 64:02}" / f"note-{number:04}.md"
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(document(number, count), encoding="utf-8")
        outputs.append(target)
    (corpus / "README.md").write_text(
        "# Reader corpus / 阅读语料\n\n"
        + "\n".join(f"- [Note {i:03}]({path.relative_to(corpus).as_posix()})" for i, path in enumerate(outputs))
        + "\n", encoding="utf-8",
    )
    curated = root / "fixtures"
    curated.mkdir(parents=True, exist_ok=True)
    (curated / "reader-notes.md").write_text(review_notes(), encoding="utf-8")
    (curated / "wide-metrics.md").write_text(
        "# Wide metrics / 分片指标\n\n" + metrics(random.Random(40), 8, 8) + "\n",
        encoding="utf-8",
    )
    (curated / "review-breakout.md").write_text(
        "Review this block\n\n```text\n" + "X" * 160 + "\n```\n",
        encoding="utf-8",
    )
    (curated / "empty.md").write_text("", encoding="utf-8")
    stress = curated / "100k-lines.md"
    with stress.open("w", encoding="utf-8") as output:
        output.write("# Deep file / 大文件\n\n")
        for number in range(1, 26_001):
            output.write(f"## Sample {number:05}\n\nReading row {number:05} · 大文件光标定位检查。\n\n")
        output.write("END-OF-CORPUS / 结束\n")
    (root / "corpus.json").write_text(
        json.dumps(
            {"seed": "0x5A4D44", "files": [path.relative_to(root).as_posix() for path in outputs],
             "stress": stress.relative_to(root).as_posix(), "stress_source_lines": 104_003},
            indent=2,
        ) + "\n", encoding="utf-8",
    )
    return outputs

use zmd::{
    app::headless,
    config::{Config, Icons},
    diagram::{self, glyphs::DiagramGlyphs},
    icons::{DiagramOverrides, IconOverrides},
    text,
};

fn assert_renders(name: &str, mermaid: &str, widths: &[usize], needles: &[&str]) {
    let md = format!("```mermaid\n{mermaid}\n```\n");
    for &w in widths {
        let out = headless(md.clone(), w, &Config::default());
        assert!(
            !out.contains("unsupported") && !out.contains("invalid syntax"),
            "{name} @ {w} unexpectedly fell back:\n{out}"
        );
        for line in out.lines() {
            assert!(
                text::width(line) <= w,
                "{name} @ {w} overflowed ({} > {w}): {line:?}",
                text::width(line)
            );
            assert_eq!(
                line,
                line.trim_end(),
                "{name} @ {w} leaked trailing spaces: {line:?}"
            );
            assert!(!line.contains('\x1b'), "{name} @ {w} leaked ANSI: {line:?}");
        }
        if w >= 80 {
            for &needle in needles {
                assert!(
                    out.contains(needle),
                    "{name} @ {w} missing expected {needle:?}:\n{out}"
                );
            }
        }
    }
}

#[test]
fn all_mermaid_v11_families_render_cleanly_across_widths() {
    let widths = &[32, 40, 60, 80, 120, 160];

    // 1. Global preprocessing (YAML frontmatter folded/escaped title, init directive, accTitle/accDescr,
    //    Markdown strings, HTML <br />, multiline entity with semicolon)
    assert_renders(
        "global-preprocess",
        "---\ntitle: >-\n  Signal \\u03A9\n  Report\n---\n%%{init: {\"theme\": \"neutral\"}}%%\nflowchart TD\naccTitle: Hidden Acc\naccDescr {\n  Ignored description\n}\nA[\"`**Bold** and *Italic*\nLeft #38; Right`\"] -->|\"One<br />Two\"| B([Stadium])\nB --> C((Circle))\nC ==> D@{ shape: cyl, label: \"Storage\" }",
        widths,
        &["Signal", "Report", "Bold and Italic", "Left & Right", "One", "Two", "Storage"],
    );

    // 2. Flowchart v11 shapes, connectors, edge IDs, nested subgraphs, collapsed subgraph
    assert_renders(
        "flowchart-v11",
        "flowchart TB\n  subgraph outer[\"Outer Plane\"]\n    direction LR\n    A[Start] & B(Mid) e1@--> C{Check}\n    C == thick ==> D[[Subproc]]\n    C -. dotted .-> E{{Hex}}\n    D o--o|peer| E\n    subgraph inner[\"Inner\"]\n      F[(DB)] --- G>Flag]\n    end\n    E --> inner\n  end\n  e1@{ animate: true }\n  classDef hi fill:#f9f\n  class A hi",
        widths,
        &["Outer Plane", "Start", "Check", "Subproc", "DB", "Flag", "peer"],
    );

    // 3. Swimlane-beta
    assert_renders(
        "swimlane",
        "swimlane-beta TB\n  subgraph User[\"User Lane\"]\n    A[Click] --> B[Submit]\n  end\n  subgraph Server[\"Server Lane\"]\n    B --> C[Validate] --> D[Respond]\n  end",
        widths,
        &["User Lane", "Server Lane", "Click", "Respond"],
    );

    // 4. State Diagram v2 (composite, concurrent regions, fork/join/choice, multiline note)
    assert_renders(
        "state-v2",
        "stateDiagram-v2\n  [*] --> Active\n  state \"Active Mode\" as Active {\n    [*] --> Idle\n    Idle --> Run : start [ok] / init\n    state F <<fork>>\n    Run --> F\n    --\n    [*] --> Monitor\n    state C <<choice>>\n    Monitor --> C\n  }\n  note right of Active\n    Line 1\n    Line 2\n  end note\n  Active --> [*]",
        widths,
        &["Active Mode", "Idle", "Run", "Monitor", "Line 1", "Line 2"],
    );

    // 5. Class Diagram v2 (generics, stereotypes, compartments, multiplicities, namespace, lollipop)
    assert_renders(
        "class-v2",
        "classDiagram\n  namespace core {\n    class Router~T~ {\n      <<service>>\n      +List~T~ queue$\n      +dispatch(cmd) bool*\n    }\n    class Worker {\n      -int pid\n      +run() void\n    }\n    Router \"1\" --> \"1..*\" Worker : dispatches\n    Port ()-- Router\n  }",
        widths,
        &["service", "Router<T>", "+List<T> queue$", "+dispatch(cmd) bool*", "Worker", "dispatches"],
    );

    // 6. ER Diagram (Crow's Foot symbols + v11 text aliases + attributes + subgraph)
    assert_renders(
        "er-v11",
        "erDiagram\n  USER[\"Account\"] {\n    int id PK \"primary\"\n    string email UK\n  }\n  ORDER {\n    int id PK\n    int user_id FK\n  }\n  USER one optionally to zero or more ORDER : places\n  USER ||--|{ AUDIT : logs",
        widths,
        &["Account", "email", "ORDER", "places", "AUDIT"],
    );

    // 7. Sequence Diagram (full v11 features: actors, database, box, create/destroy, +/- activations,
    //    half-arrows, alt/else/loop, autonumber) — width >= 40 renders (width 32 may fall back)
    assert_renders(
        "sequence-v11",
        "sequenceDiagram\n  autonumber\n  box Ingress\n    actor U as User\n    participant G as Gateway\n  end\n  database DB as SQLite\n  U->>+G: Submit\n  alt Cached\n    G-->>U: Hit\n  else Miss\n    G->>+DB: Write\n    DB-->>-G: OK\n    G-->>-U: Done\n  end\n  destroy G\n  U-xG: Close",
        &[40, 60, 80, 120, 160],
        &["User", "Gateway", "SQLite", "Submit", "Cached", "Write", "Close"],
    );

    // 8. ZenUML
    assert_renders(
        "zenuml",
        "zenuml\n  @Actor Client\n  @Database Store\n  Client->Api.handle(req) {\n    if (valid) {\n      res = Store.save(req)\n      return res\n    }\n  }",
        &[40, 60, 80, 120, 160],
        &["Client", "Api", "Store", "handle", "save"],
    );

    // 9. Pie (+ inline title + showData)
    assert_renders(
        "pie",
        "pie showData title Token Budget\n  \"Router\" : 20\n  \"Worker\" : 60\n  \"Review\" : 20",
        widths,
        &["Token Budget", "Router", "Worker", "60.0%"],
    );

    // 10. Gantt (calendar deps, after, milestone, crit, done, active, excludes)
    assert_renders(
        "gantt",
        "gantt\n  title Release Plan\n  dateFormat YYYY-MM-DD\n  excludes weekends\n  section Build\n  Parser :done, p1, 2026-01-05, 3d\n  Layout :active, crit, p2, after p1, 4d\n  Ship   :milestone, after p2, 0d",
        widths,
        &["Release Plan", "Build", "Parser", "Layout", "Ship"],
    );

    // 11. Timeline
    assert_renders(
        "timeline",
        "timeline\n  title Roadmap\n  section Q1\n  09:30 Jan : Parser : Canvas\n  : Tests",
        widths,
        &["Roadmap", "Q1", "09:30 Jan", "Parser", "Tests"],
    );

    // 12. Journey
    assert_renders(
        "journey",
        "journey\n  title Onboarding\n  section Setup\n  Install zmd: 5: Dev\n  Read docs: 4: Dev, Lead",
        widths,
        &["Onboarding", "Install zmd", "Read docs", "Dev"],
    );

    // 13. QuadrantChart
    assert_renders(
        "quadrant",
        "quadrantChart\n  title Tradeoffs\n  x-axis Low Cost --> High Cost\n  y-axis Low Impact --> High Impact\n  quadrant-1 Expand\n  quadrant-2 Quick Win\n  quadrant-3 Defer\n  quadrant-4 Avoid\n  Native TUI: [0.3, 0.9]\n  Heavy App: [0.8, 0.4]",
        widths,
        &["Tradeoffs", "Quick Win", "Expand", "Native TUI", "[0.3, 0.9]"],
    );

    // 14. XYChart (vertical + horizontal)
    assert_renders(
        "xychart",
        "xychart-beta\n  title Latency\n  x-axis [p50, p95, p99]\n  y-axis \"ms\" 0 --> 100\n  bar \"v1\" [12, 48, 86]\n  line \"v2\" [8, 22, 41]",
        widths,
        &["Latency", "p50", "p99", "v1", "v2"],
    );

    // 15. Sankey
    assert_renders(
        "sankey",
        "sankey-beta\nInput,\"Router, Main\",60\n\"Router, Main\",Worker,45\n\"Router, Main\",Cache,15",
        widths,
        &["Input", "Router, Main", "Worker", "45"],
    );

    // 16. Radar
    assert_renders(
        "radar",
        "radar-beta\n  title Engine Comparison\n  axis s[\"Speed\"], m[\"Memory\"], c[\"CJK\"]\n  curve z[\"zmd\"]{95, 90, 98}\n  curve o[\"other\"]{60, 50, 70}",
        widths,
        &["Engine Comparison", "Speed", "CJK", "zmd"],
    );

    // 17. Mindmap
    assert_renders(
        "mindmap",
        "mindmap\n  root((zmd))\n    Typography\n      CJK Wrap\n      Kinsoku\n    Diagrams::icon(chart)\n      [Flowchart]\n      {{Sequence}}",
        widths,
        &["zmd", "Typography", "CJK Wrap", "Diagrams", "Flowchart"],
    );

    // 18. TreeView-beta (+ icon(none))
    assert_renders(
        "treeview",
        "treeView-beta\n  src/ ## source root\n    diagram/\n      mod.rs icon(none) ## dispatcher",
        widths,
        &["src/", "source root", "mod.rs", "dispatcher"],
    );

    // 19. GitGraph (+ config showBranches/showCommitLabel)
    assert_renders(
        "gitgraph",
        "gitGraph\n  commit id: \"init\"\n  branch feat\n  commit id: \"work\" type: HIGHLIGHT\n  checkout main\n  merge feat tag: \"v1.0\"",
        widths,
        &["main", "init", "feat", "work", "v1.0"],
    );

    // 20. Kanban
    assert_renders(
        "kanban",
        "kanban\n  todo[To Do]\n    t1[Fix layout]@{ ticket: ZMD-1, assigned: 'Ada', priority: 'High' }\n  done[Done]\n    t2[Ship v1]",
        widths,
        &["To Do", "Fix layout", "ZMD-1", "Done", "Ship v1"],
    );

    // 21. Packet-beta
    assert_renders(
        "packet",
        "packet-beta\n  title IPv4\n  0-3: \"Ver\"\n  4-7: \"IHL\"\n  +8: \"TOS\"\n  +16: \"Total Length\"",
        widths,
        &["IPv4", "Ver", "IHL", "TOS", "Total Length"],
    );

    // 22. Treemap-beta
    assert_renders(
        "treemap",
        "treemap-beta\n  \"Repo\"\n    \"src\": 70\n    \"tests\": 30",
        widths,
        &["Repo", "src", "tests", "70"],
    );

    // 23. Ishikawa, Venn, Cynefin, Railroad (IR/EBNF/ABNF/PEG), Info
    assert_renders(
        "ishikawa",
        "ishikawa-beta\n  Slow Render\n    CPU\n      Regex Recompile\n    IO\n      Unbuffered Flush",
        widths,
        &["Slow Render", "CPU", "Regex Recompile", "Unbuffered Flush"],
    );
    assert_renders(
        "venn",
        "venn-beta\n  set A[\"Fast\"]:50\n  set B[\"Readable\"]:50\n  union A,B[\"zmd\"]:20",
        widths,
        &["Fast", "Readable", "zmd"],
    );
    assert_renders(
        "cynefin",
        "cynefin-beta\n  title Domains\n  clear\n    \"SOP\"\n  complex\n    \"Probe\"\n  complex --> clear : \"codify\"",
        widths,
        &["Domains", "SOP", "Probe", "codify"],
    );
    assert_renders(
        "railroad-ebnf",
        "railroad-ebnf-beta\n  title Grammar\n  expr = term, { \"+\", term } ;",
        widths,
        &["Grammar", "expr", "term"],
    );
    assert_renders("info", "info", widths, &["v11.17.2"]);

    // 24. C4 (+ UpdateLayoutConfig), Architecture-beta, Block-beta (nested), Requirement, EventModeling, Wardley
    assert_renders(
        "c4",
        "C4Context\n  title Platform\n  Person(u, \"User\", \"Operator\")\n  System_Boundary(b, \"Core\") {\n    System(s, \"Router\", \"Sequences work\")\n    SystemDb(d, \"DB\", \"SQLite\")\n  }\n  Rel(u, s, \"Uses\", \"HTTPS\")\n  UpdateLayoutConfig($c4ShapeInRow=\"1\")",
        widths,
        &["Platform", "User", "Core", "Router", "HTTPS"],
    );
    assert_renders(
        "architecture",
        "architecture-beta\n  group api(cloud)[API]\n  service gw(server)[Gateway] in api\n  service db(database)[DB] in api\n  gw:R --> L:db",
        widths,
        &["API", "Gateway", "DB"],
    );
    assert_renders(
        "block-nested",
        "block-beta\n  columns 3\n  A[\"Ingress\"]\n  block:mid:2\n    columns 2\n    B[\"Check\"] C[\"B final\"]\n  end\n  A --> B",
        widths,
        &["Ingress", "Check", "B final"],
    );
    assert_renders(
        "requirement",
        "requirementDiagram\n  requirement speed_req {\n    id: R1\n    text: Render under 10ms\n    risk: low\n    verifymethod: test\n  }\n  element engine {\n    type: rust\n  }\n  engine - satisfies -> speed_req",
        widths,
        &["speed_req", "R1", "Render under 10ms", "satisfies"],
    );
    assert_renders(
        "eventmodeling",
        "eventmodeling\n  tf 1 ui SubmitForm\n  tf 2 cmd CreateTicket\n  tf 3 evt TicketCreated ->> 2",
        widths,
        &["SubmitForm", "CreateTicket", "TicketCreated"],
    );
    assert_renders(
        "wardley",
        "wardley-beta\n  title Value Chain\n  anchor User [0.95, 0.50]\n  component Reader [0.80, 0.45]\n  component Terminal [0.30, 0.90]\n  User -> Reader\n  Reader -> Terminal",
        widths,
        &["Value Chain", "User", "Reader", "Terminal"],
    );
}

#[test]
fn mermaid_malformed_inputs_reject_cleanly_without_panics() {
    let cases = [
        ("bad-init", "%%{init: {\"theme\": \"dark\"\nflowchart TD\nA --> B"),
        ("bad-accdescr", "flowchart TD\naccDescr {\n  unterminated\nA --> B"),
        ("bad-shape", "flowchart TD\nA@{ shape: nonexistent_shape, label: \"X\" }"),
        ("bad-seq-deact", "sequenceDiagram\nA->>B: Hi\ndeactivate B"),
        ("bad-pie", "pie\nUnquoted : 5"),
        ("bad-er", "erDiagram\nA ééé"),
        ("empty-c4", "C4Context"),
        ("empty-arch", "architecture-beta"),
        ("empty-block", "block-beta"),
        ("empty-req", "requirementDiagram"),
        ("empty-event", "eventmodeling"),
        ("empty-wardley", "wardley-beta"),
    ];
    for (name, src) in cases {
        let res = diagram::render_detailed(src, 80);
        assert!(res.is_err(), "{name} should reject cleanly, got Ok");
        let err = res.unwrap_err();
        assert!(
            !err.contains('\n'),
            "{name} error must stay single-line: {err:?}"
        );
    }

    // Distinct shapes for rounded, stadium, and circle.
    let r = headless("```mermaid\nflowchart LR\nA(Same)\n```".into(), 80, &Config::default());
    let s = headless("```mermaid\nflowchart LR\nA([Same])\n```".into(), 80, &Config::default());
    let c = headless("```mermaid\nflowchart LR\nA((Same))\n```".into(), 80, &Config::default());
    assert_ne!(r, s, "rounded vs stadium must differ");
    assert_ne!(r, c, "rounded vs circle must differ");
    assert_ne!(s, c, "stadium vs circle must differ");

    // GitGraph respects showBranches: false and showCommitLabel: false.
    let git_hidden = headless(
        "```mermaid\n---\nconfig:\n  gitGraph:\n    mainBranchName: trunk\n    showBranches: false\n    showCommitLabel: false\n---\ngitGraph\ncommit id: \"secret1\"\nbranch rel\ncommit id: \"secret2\"\ncheckout trunk\nmerge rel\n```"
            .into(),
        80,
        &Config::default(),
    );
    assert!(!git_hidden.contains("secret1") && !git_hidden.contains("secret2"), "{git_hidden}");
    assert!(!git_hidden.contains("[trunk]") && !git_hidden.contains("[rel]"), "{git_hidden}");
}

fn is_pua(ch: char) -> bool {
    matches!(
        ch as u32,
        0xE000..=0xF8FF | 0xF0000..=0xFFFFD | 0x100000..=0x10FFFD
    )
}

fn flatten_rows(rows: &[Vec<text::Span>]) -> Vec<String> {
    rows.iter()
        .map(|row| row.iter().map(|span| span.text.as_str()).collect::<String>())
        .collect()
}

#[test]
fn all_mermaid_v11_families_render_strict_ascii_under_ascii_glyphs() {
    let families: &[(&str, &str)] = &[
        (
            "global-preprocess",
            "---\ntitle: >-\n  Signal\n  Report\n---\n%%{init: {\"theme\": \"neutral\"}}%%\nflowchart TD\nA[\"`**Bold** and *Italic*\nLeft #38; Right`\"] -->|\"One<br />Two\"| B([Stadium])\nB --> C((Circle))\nC ==> D@{ shape: cyl, label: \"Storage\" }",
        ),
        (
            "flowchart-v11-shapes",
            "flowchart TB\n  subgraph outer[\"Outer Plane\"]\n    direction LR\n    A[Start] & B(Mid) e1@--> C{Check}\n    C == thick ==> D[[Subproc]]\n    C -. dotted .-> E{{Hex}}\n    D o--o|peer| E\n    E <--> F[(DB)]\n    F x--x G>Flag]\n    G --> H@{ shape: hourglass, label: \"Wait\" }\n    H --> I@{ shape: bolt, label: \"Trigger\" }\n    I --> J@{ shape: cross-circ, label: \"Sum\" }\n    J --> K@{ shape: tri, label: \"Extract\" }\n    K --> L@{ shape: flip-tri, label: \"Merge\" }\n    L --> M@{ shape: lean-r, label: \"Input\" }\n    M --> N@{ shape: lean-l, label: \"Output\" }\n    N --> O@{ shape: doc, label: \"Report\" }\n    O --> P@{ shape: notch-rect, label: \"Card\" }\n  end",
        ),
        (
            "swimlane",
            "swimlane-beta TB\n  subgraph User[\"User Lane\"]\n    A[Click] --> B[Submit]\n  end\n  subgraph Server[\"Server Lane\"]\n    B --> C[Validate] --> D[Respond]\n  end",
        ),
        (
            "state-v2",
            "stateDiagram-v2\n  [*] --> Active\n  state \"Active Mode\" as Active {\n    [*] --> Idle\n    Idle --> Run : start [ok] / init\n    state F <<fork>>\n    Run --> F\n    --\n    [*] --> Monitor\n    state C <<choice>>\n    Monitor --> C\n  }\n  note right of Active\n    Line 1\n    Line 2\n  end note\n  Active --> [*]",
        ),
        (
            "class-v2",
            "classDiagram\n  namespace core {\n    class Router~T~ {\n      <<service>>\n      +List~T~ queue$\n      +dispatch(cmd) bool*\n    }\n    class Worker {\n      -int pid\n      +run() void\n    }\n    class Base\n    Router --|> Base : extends\n    Base <|-- Worker\n    Router *-- Worker : owns\n    Router \"1\" o-- \"1..*\" Worker : uses\n    Port ()-- Router\n  }",
        ),
        (
            "er-v11",
            "erDiagram\n  USER[\"Account\"] {\n    int id PK \"primary\"\n    string email UK\n  }\n  ORDER {\n    int id PK\n    int user_id FK\n  }\n  USER ||--o{ ORDER : places\n  ORDER }o--|| AUDIT : logs\n  USER }|--|{ ROLE : holds",
        ),
        (
            "sequence-v11",
            "sequenceDiagram\n  autonumber\n  box Ingress\n    actor U as User\n    participant G as Gateway\n  end\n  database DB as SQLite\n  U->>+G: Submit\n  create participant W as Worker\n  G-|\\W: TopR\n  G-|/W: BotR\n  G/|-W: TopL\n  G\\|-W: BotL\n  G-\\\\W: StickTopR\n  G-//W: StickBotR\n  alt Cached\n    G-->>U: Hit\n  else Miss\n    G->>+DB: Write\n    DB-->>-G: OK\n    G-->>-U: Done\n  end\n  Note right of G: Watchdog\n  destroy W\n  G-xW: Close",
        ),
        (
            "zenuml",
            "zenuml\n  @Actor Client\n  @Database Store\n  Client->Api.handle(req) {\n    if (valid) {\n      res = Store.save(req)\n      return res\n    }\n  }",
        ),
        (
            "pie",
            "pie showData title Token Budget\n  \"Router\" : 20\n  \"Worker\" : 60\n  \"Review\" : 20",
        ),
        (
            "gantt",
            "gantt\n  title Release Plan\n  dateFormat YYYY-MM-DD\n  excludes weekends\n  section Build\n  Parser :done, p1, 2026-01-05, 3d\n  Layout :active, p2, after p1, 4d\n  Hotfix :crit, p3, after p2, 2d\n  Plain  :p4, after p3, 2d\n  Ship   :milestone, after p4, 0d\n  Freeze :vert, 2026-01-12, 0d",
        ),
        (
            "timeline",
            "timeline\n  title Roadmap\n  section Q1\n  09:30 Jan : Parser : Canvas\n  : Tests",
        ),
        (
            "journey",
            "journey\n  title Onboarding\n  section Setup\n  Install zmd: 5: Dev\n  Read docs: 4: Dev, Lead",
        ),
        (
            "quadrant",
            "quadrantChart\n  title Tradeoffs\n  x-axis Low Cost --> High Cost\n  y-axis Low Impact --> High Impact\n  quadrant-1 Expand\n  quadrant-2 Quick Win\n  quadrant-3 Defer\n  quadrant-4 Avoid\n  EdgeMax: [1.0, 0.5]\n  EdgeMin: [0.0, 0.5]\n  OverlapA: [0.5, 0.5]\n  OverlapB: [0.5, 0.5]\n  Native TUI: [0.3, 0.9]\n  Heavy App: [0.8, 0.4]",
        ),
        (
            "xychart-vertical",
            "xychart-beta\n  title Latency\n  x-axis [p50, p95, p99]\n  y-axis \"ms\" 0 --> 100\n  bar \"v1\" [12, 48, 86]\n  line \"v2\" [8, 22, 41]\n  line \"v3\" [8, 22, 70]",
        ),
        (
            "xychart-horizontal",
            "xychart-beta horizontal\n  title Throughput\n  x-axis [A, B, C]\n  y-axis \"ops\" 0 --> 100\n  bar \"v1\" [20, 60, 90]\n  line \"v2\" [25, 55, 85]",
        ),
        (
            "sankey",
            "sankey-beta\nInput,\"Router, Main\",60\n\"Router, Main\",Worker,45\n\"Router, Main\",Cache,15",
        ),
        (
            "radar",
            "radar-beta\n  title Engine Comparison\n  axis s[\"Speed\"], m[\"Memory\"], c[\"CJK\"]\n  curve z[\"zmd\"]{95, 90, 98}\n  curve o[\"other\"]{60, 50, 70}",
        ),
        (
            "mindmap",
            "mindmap\n  root((zmd))\n    ))Bang((\n    (Circle)\n    )Cloud(\n    {{Hex}}\n    [Square]\n    Diagrams::icon(chart)\n      Flowchart",
        ),
        (
            "treeview",
            "treeView-beta\n  src/ ## source root\n    diagram/\n      mod.rs icon(none) ## dispatcher",
        ),
        (
            "gitgraph-lr",
            "gitGraph\n  commit id: \"init\"\n  branch feat\n  commit id: \"work\" type: HIGHLIGHT\n  commit id: \"rev\" type: REVERSE\n  checkout main\n  cherry-pick id: \"work\"\n  merge feat tag: \"v1.0\"",
        ),
        (
            "gitgraph-tb",
            "gitGraph TB:\n  commit id: \"c1\"\n  branch dev\n  commit id: \"c2\"\n  checkout main\n  merge dev",
        ),
        (
            "gitgraph-bt",
            "gitGraph BT:\n  commit id: \"c1\"\n  branch dev\n  commit id: \"c2\"\n  checkout main\n  merge dev",
        ),
        (
            "kanban",
            "kanban\n  todo[To Do]\n    t1[Fix layout]@{ ticket: ZMD-1, assigned: 'Ada', priority: 'High' }\n  done[Done]\n    t2[Ship v1]",
        ),
        (
            "packet",
            "packet-beta\n  title IPv4\n  0-3: \"Ver\"\n  4-7: \"IHL\"\n  +8: \"TOS\"\n  +16: \"Total Length\"",
        ),
        (
            "treemap",
            "treemap-beta\n  \"Repo\"\n    \"src\": 70\n    \"tests\": 30",
        ),
        (
            "ishikawa",
            "ishikawa-beta\n  Slow Render\n    CPU\n      Regex Recompile\n    IO\n      Unbuffered Flush",
        ),
        (
            "venn",
            "venn-beta\n  set A[\"Fast\"]:50\n  set B[\"Readable\"]:50\n  union A,B[\"zmd\"]:20",
        ),
        (
            "cynefin",
            "cynefin-beta\n  title Domains\n  clear\n    \"SOP\"\n  complex\n    \"Probe\"\n  complex --> clear : \"codify\"",
        ),
        (
            "railroad-ebnf",
            "railroad-ebnf-beta\n  title Grammar\n  expr = term, { \"+\", term } ;",
        ),
        (
            "railroad-abnf",
            "railroad-abnf-beta\n  pair = key \"=\" val",
        ),
        (
            "railroad-peg",
            "railroad-peg-beta\n  item <- \"a\" / \"b\"+",
        ),
        (
            "railroad-ir",
            "railroad-beta\n  rule = sequence(terminal(\"id\"), optional(nonterminal(\"tail\")))",
        ),
        ("info", "info"),
        (
            "c4",
            "C4Context\n  title Platform\n  Person(u, \"User\", \"Operator\")\n  System_Boundary(b, \"Core\") {\n    System(s, \"Router\", \"Sequences work\")\n    SystemDb(d, \"DB\", \"SQLite\")\n  }\n  Rel(u, s, \"Uses\", \"HTTPS\")\n  BiRel(s, d, \"Sync\", \"SQL\")\n  UpdateLayoutConfig($c4ShapeInRow=\"1\")",
        ),
        (
            "architecture",
            "architecture-beta\n  group api(cloud)[API]\n  service gw(server)[Gateway] in api\n  service db(database)[DB] in api\n  service dsk(disk)[Store] in api\n  service net(internet)[Edge] in api\n  junction j in api\n  net:R --> L:gw\n  gw:R <--> L:j\n  j:R --> L:db\n  db:B -- T:dsk",
        ),
        (
            "block-nested",
            "block-beta\n  columns 3\n  A[\"Ingress\"]\n  block:mid:2\n    columns 2\n    B[\"Check\"] C[\"B final\"]\n  end\n  A --> B",
        ),
        (
            "requirement",
            "requirementDiagram\n  requirement speed_req {\n    id: R1\n    text: Render under 10ms\n    risk: low\n    verifymethod: test\n  }\n  element engine {\n    type: rust\n  }\n  engine - satisfies -> speed_req",
        ),
        (
            "eventmodeling",
            "eventmodeling\n  tf 1 ui SubmitForm\n  tf 2 cmd CreateTicket\n  tf 3 evt TicketCreated ->> 2",
        ),
        (
            "wardley",
            "wardley-beta\n  title Value Chain\n  anchor User [0.95, 0.50]\n  component Reader [0.80, 0.45] (inertia)\n  component Terminal [0.30, 0.90]\n  evolve Reader 0.75\n  User -> Reader\n  Reader -> Terminal",
        ),
    ];

    let ascii = DiagramGlyphs::ascii();
    let unicode = DiagramGlyphs::unicode();

    for &(name, src) in families {
        for &w in &[40usize, 80, 120] {
            let rows = diagram::render_detailed_with(src, w, &ascii)
                .unwrap_or_else(|err| panic!("{name} @ {w} ascii failed: {err}"));
            for line in flatten_rows(&rows) {
                assert!(
                    line.is_ascii(),
                    "{name} @ {w} leaked non-ASCII under DiagramGlyphs::ascii(): {line:?}"
                );
                assert!(
                    text::width(&line) <= w,
                    "{name} @ {w} ascii overflowed ({} > {w}): {line:?}",
                    text::width(&line)
                );
            }
        }

        let u_rows = diagram::render_detailed_with(src, 80, &unicode)
            .unwrap_or_else(|err| panic!("{name} unicode failed: {err}"));
        for line in flatten_rows(&u_rows) {
            for ch in line.chars() {
                assert!(
                    !is_pua(ch),
                    "{name} leaked PUA U+{:04X} under DiagramGlyphs::unicode(): {line:?}",
                    ch as u32
                );
            }
        }
    }

    // End-to-end headless rendering under Icons::Ascii must wire DiagramGlyphs::ascii() through layout.
    let ascii_cfg = Config {
        icons: Icons::Ascii,
        ..Config::default()
    };
    let md = "```mermaid\nflowchart LR\nA[Start] --> B[End]\n```\n\n```mermaid\nsequenceDiagram\nA->>B: Ping\nB-->>A: Pong\n```\n";
    let rendered = headless(md.into(), 80, &ascii_cfg);
    assert!(
        rendered.is_ascii(),
        "headless under Icons::Ascii leaked non-ASCII:\n{rendered}"
    );
    assert!(rendered.contains("Start") && rendered.contains("Pong"));
}

#[test]
fn mermaid_nerd_defaults_quadrant_margin_and_overrides() {
    let nerd = DiagramGlyphs::nerd();

    // Quadrant x == 1.0 keeps a 1-column right margin so non-Mono Nerd glyphs never collide with '│'.
    let quad_rows = diagram::render_detailed_with(
        "quadrantChart\n  title Margin\n  x-axis Low --> High\n  y-axis Low --> High\n  MaxX: [1.0, 0.5]\n  MinX: [0.0, 0.5]",
        80,
        &nerd,
    )
    .expect("quadrant render");
    let quad_lines = flatten_rows(&quad_rows);
    let max_line = quad_lines
        .iter()
        .find(|line| line.contains("󰲡"))
        .unwrap_or_else(|| panic!("expected circled 1 (󰲡) in quadrant:\n{}", quad_lines.join("\n")));
    assert!(
        !max_line.contains("󰲡│"),
        "quadrant x=1.0 glyph must keep a 1-column right margin before right border:\n{max_line}"
    );

    // Sequence S1 Powerline solid half-arrows & create glyph.
    let seq_rows = diagram::render_detailed_with(
        "sequenceDiagram\n  create participant B\n  A-|\\B: TopR\n  A-|/B: BotR\n  A/|-B: TopL\n  A\\|-B: BotL",
        80,
        &nerd,
    )
    .expect("sequence render");
    let seq_text = flatten_rows(&seq_rows).join("\n");
    for expected in ["󰐙", "", "", "", ""] {
        assert!(
            seq_text.contains(expected),
            "expected Nerd sequence glyph {expected:?} in:\n{seq_text}"
        );
    }

    // Architecture I1 outline badges.
    let arch_rows = diagram::render_detailed_with(
        "architecture-beta\n  group api(cloud)[API]\n  service gw(server)[GW] in api\n  service db(database)[DB] in api\n  gw:R --> L:db",
        80,
        &nerd,
    )
    .expect("architecture render");
    let arch_text = flatten_rows(&arch_rows).join("\n");
    for expected in ["", "󰒋", "󱘲"] {
        assert!(
            arch_text.contains(expected),
            "expected Nerd outline badge {expected:?} in:\n{arch_text}"
        );
    }

    // A1 UML direction-aware hollow triangles + diamonds, and E1 ER crow's foot.
    let class_lr = diagram::render_detailed_with(
        "classDiagram\n  direction LR\n  A --|> B\n  B <|-- C\n  C *-- D\n  D o-- E",
        100,
        &nerd,
    )
    .expect("class LR render");
    let class_lr_text = flatten_rows(&class_lr).join("\n");
    for expected in ["󰨃", "󰨂", "󰨐", "󱓜"] {
        assert!(
            class_lr_text.contains(expected),
            "expected A1 UML glyph {expected:?} in:\n{class_lr_text}"
        );
    }
    let class_tb = diagram::render_detailed_with(
        "classDiagram\n  direction TB\n  A --|> B\n  B <|-- C",
        80,
        &nerd,
    )
    .expect("class TB render");
    let class_tb_text = flatten_rows(&class_tb).join("\n");
    for expected in ["󰚶", "󰚷"] {
        assert!(
            class_tb_text.contains(expected),
            "expected A1 vertical hollow triangle {expected:?} in:\n{class_tb_text}"
        );
    }
    let er_rows = diagram::render_detailed_with(
        "erDiagram\n  A }|--o{ B : links",
        80,
        &nerd,
    )
    .expect("ER render");
    let er_text = flatten_rows(&er_rows).join("\n");
    assert!(
        er_text.contains("}│") && er_text.contains("○{"),
        "expected E1 ER crow's foot glyphs in:\n{er_text}"
    );

    // M1 markers: gitGraph, gantt, treemap, venn, railroad.
    let git_rows = diagram::render_detailed_with(
        "gitGraph\n  commit id: \"a\" type: HIGHLIGHT\n  branch dev\n  commit id: \"b\" type: REVERSE\n  checkout main\n  merge dev",
        80,
        &nerd,
    )
    .expect("gitGraph render");
    let git_text = flatten_rows(&git_rows).join("\n");
    for expected in ["", "󰅚", "󰨑"] {
        assert!(
            git_text.contains(expected),
            "expected M1 gitGraph glyph {expected:?} in:\n{git_text}"
        );
    }
    let gantt_rows = diagram::render_detailed_with(
        "gantt\n  dateFormat YYYY-MM-DD\n  A :done, 2026-01-01, 2d\n  B :active, 2026-01-03, 2d",
        80,
        &nerd,
    )
    .expect("gantt render");
    let gantt_text = flatten_rows(&gantt_rows).join("\n");
    assert!(
        gantt_text.contains("󰄬") && gantt_text.contains("󰐊"),
        "expected M1 gantt glyphs in:\n{gantt_text}"
    );
    let tree_text = flatten_rows(
        &diagram::render_detailed_with("treemap-beta\n  \"R\"\n    \"A\": 10", 80, &nerd).unwrap(),
    )
    .join("\n");
    assert!(tree_text.contains("󰒠"), "expected M1 treemap sum:\n{tree_text}");
    let venn_text = flatten_rows(
        &diagram::render_detailed_with(
            "venn-beta\n  set A:10\n  set B:10\n  union A,B:5",
            80,
            &nerd,
        )
        .unwrap(),
    )
    .join("\n");
    assert!(venn_text.contains("󰝹"), "expected M1 venn intersect:\n{venn_text}");
    let rr_text = flatten_rows(
        &diagram::render_detailed_with("railroad-ebnf-beta\n  a = b ;", 80, &nerd).unwrap(),
    )
    .join("\n");
    assert!(
        rr_text.contains('❬') && rr_text.contains('❭'),
        "expected M1 railroad chevrons:\n{rr_text}"
    );

    // DiagramOverrides flow cleanly via IconSet::apply_overrides and change rendered output.
    let mut icons = zmd::icons::IconSet::nerd();
    icons.apply_overrides(&IconOverrides {
        diagram: Some(DiagramOverrides {
            arrow_right: Some("»".into()),
            ..DiagramOverrides::default()
        }),
        ..IconOverrides::default()
    });
    let custom_rows =
        diagram::render_detailed_with("flowchart LR\nA --> B", 80, &icons.diagram).unwrap();
    let custom_text = flatten_rows(&custom_rows).join("\n");
    assert!(
        custom_text.contains('»'),
        "override arrow_right should appear in rendered diagram:\n{custom_text}"
    );
}

#[test]
fn compound_subgraph_layout_cycles_boundaries_shelves_and_horizontal_bands() {
    let unicode = DiagramGlyphs::unicode();

    // 1. Cyclic multi-subgraph compound architecture renders as unified 2D canvas (zero `Links` fallback, strict badge bijection).
    let cyclic_compound = "\
flowchart TD
  subgraph AppGroup[App Coordinator]
    App[App State]
  end
  subgraph L1[Layer 1: Document IR]
    Doc[Document]
    Blocks[Blocks]
  end
  subgraph L2[Layer 2: Layout]
    Lines[Lines]
    HLCache[HighlightCache]
  end
  subgraph L3[Layer 3: Interaction]
    Cursor[Cursor]
    Review[ReviewComment]
  end
  subgraph L4[Layer 4: Terminal Frame]
    Frame[Frame Rows]
  end
  App --> Doc
  App --> Lines
  App --> HLCache
  App --> L3
  Doc -->|build| Lines
  Lines -.->|block id| Blocks
  Cursor -.->|row index| Lines
  Review -.->|anchor| Lines
  Lines -->|project| Frame
  L3 -->|overlay| Frame
";
    let rows = diagram::render_detailed_with(cyclic_compound, 140, &unicode)
        .expect("cyclic compound graph renders");
    let lines = flatten_rows(&rows);
    for line in &lines {
        assert!(text::width(line) <= 140, "line overflowed 140 cols: {line:?}");
    }
    let out = lines.join("\n");
    assert!(!out.contains("\nLinks\n"), "should stay unified 2D without Links fallback:\n{out}");
    assert!(!out.contains("Flow outline"), "should stay 2D at width 140:\n{out}");
    for expected in ["App Coordinator", "Layer 1: Document IR", "Layer 2: Layout", "Layer 3: Interaction", "Layer 4: Terminal Frame"] {
        assert!(out.contains(expected), "missing subgraph title {expected:?}:\n{out}");
    }
    // Check strict legend bijection: every `[N]` in the Edges footer must exist on the canvas above it!
    if let Some((canvas_part, edges_part)) = out.split_once("\nEdges\n") {
        let mut expected_idx = 1_usize;
        for line in edges_part.lines() {
            let trimmed = line.trim_start();
            if trimmed.starts_with('[')
                && let Some(end) = trimmed.find(']')
            {
                let badge = &trimmed[..=end];
                assert_eq!(badge, format!("[{expected_idx}]"), "non-contiguous badge in:\n{out}");
                assert!(
                    canvas_part.contains(badge),
                    "phantom legend badge {badge} missing on canvas:\n{out}"
                );
                expected_idx += 1;
            }
        }
    }

    // 2. Wide 8-sibling fan-out packs into balanced 2D shelves cleanly without dropping to outline.
    let eight_wide = "\
flowchart TD
  Router[Shard Router]
  Router --> P0[Part 00]
  Router --> P1[Part 01]
  Router --> P2[Part 02]
  Router --> P3[Part 03]
  Router --> P4[Part 04]
  Router --> P5[Part 05]
  Router --> P6[Part 06]
  Router --> P7[Part 07]
  P0 --> Merge[Fan-in Merge]
  P1 --> Merge
  P2 --> Merge
  P3 --> Merge
  P4 --> Merge
  P5 --> Merge
  P6 --> Merge
  P7 --> Merge
";
    let wide_rows = diagram::render_detailed_with(eight_wide, 100, &unicode)
        .expect("8-wide shelf split renders");
    let wide_out = flatten_rows(&wide_rows).join("\n");
    assert!(!wide_out.contains("Flow outline"), "8-wide graph should pack into 2D shelves:\n{wide_out}");
    for part in ["Part 00", "Part 03", "Part 07", "Fan-in Merge"] {
        assert!(wide_out.contains(part), "missing {part} in:\n{wide_out}");
    }

    // 3. State diagram concurrent regions (`--`) render dashed frames + boundary transitions in 2D.
    let concurrent_state = "\
stateDiagram-v2
  [*] --> Active
  state Active {
    [*] --> Heartbeat
    Heartbeat --> Heartbeat : tick
    --
    [*] --> Sync
    Sync --> Ready : caught up
  }
  Active --> Shutdown : drain
  Shutdown --> [*]
";
    let state_rows = diagram::render_detailed_with(concurrent_state, 100, &unicode)
        .expect("concurrent state diagram renders");
    let state_out = flatten_rows(&state_rows).join("\n");
    assert!(!state_out.contains("Flow outline"), "state diagram should render 2D:\n{state_out}");
    assert!(state_out.contains("Active") && state_out.contains("Heartbeat") && state_out.contains("Ready"),
        "expected concurrent state nodes in:\n{state_out}");
}

#[test]
fn graph_layout_adversarial_correctness_regressions() {
    let unicode = DiagramGlyphs::unicode();
    let render = |src: &str, w: usize| -> String {
        let rows = diagram::render_detailed_with(src, w, &unicode)
            .unwrap_or_else(|e| panic!("failed to render at width {w}: {e}\nsource:\n{src}"));
        let lines = flatten_rows(&rows);
        for line in &lines {
            assert!(
                text::width(line) <= w,
                "overflow at width {w}: got {} cols for {line:?}\nsource:\n{src}",
                text::width(line)
            );
        }
        lines.join("\n")
    };

    // P0-1: Collapsed LR subgraph must NEVER hang and must NEVER leak hidden child nodes.
    let p0_1a = render("flowchart LR\nsubgraph G\nA --> B\nend\nG@{ view: collapsed }", 80);
    assert!(p0_1a.contains("╔") && p0_1a.contains("G") && !p0_1a.contains("│ A │"), "p0-1a:\n{p0_1a}");
    let p0_1b = render("flowchart LR\nsubgraph G\nA[HIDDEN]\nend\nG@{ view: collapsed }", 80);
    assert!(p0_1b.contains("G") && !p0_1b.contains("HIDDEN"), "p0-1b leaked hidden node:\n{p0_1b}");

    // P0-2: Unrelated exit stem and entry stem in the same gap must NEVER fuse vertically (`├───┤`).
    let p0_2 = render("flowchart TD\nA ~~~ B ~~~ C ~~~ D ~~~ E\nA --> C\nA --> E\nB --> D", 80);
    assert!(
        !p0_2.contains("├───┤") && !p0_2.contains("├───┼"),
        "false vertical stem fusion between B and C:\n{p0_2}"
    );
    assert!(p0_2.contains("└───┼─┐") && p0_2.contains("┌───┤"), "expected separated exit above entry:\n{p0_2}");

    // P0-3: Direct boundary-to-boundary edges (`G --- H`, `G <--> H`) and boundary self-loops (`G -->|again| G`).
    let p0_3a = render("flowchart TD\nsubgraph G\nend\nsubgraph H\nend\nG --- H", 80);
    let g_bot = p0_3a.lines().position(|l| l.contains('╰')).unwrap();
    let h_top = p0_3a.lines().position(|l| l.contains("H")).unwrap();
    assert!(
        p0_3a.lines().skip(g_bot + 1).take(h_top - g_bot - 1).any(|l| l.contains('│')),
        "G --- H missing connecting stem:\n{p0_3a}"
    );
    let p0_3b = render("flowchart TD\nsubgraph G\nend\nsubgraph H\nend\nG <--> H", 80);
    assert!(p0_3b.contains('▲') && p0_3b.contains('▼'), "G <--> H lost arrowhead:\n{p0_3b}");
    let p0_3c = render("flowchart TD\nsubgraph G\nA\nend\nG -->|again| G", 80);
    assert!(p0_3c.contains("again") && p0_3c.contains("◄─┘"), "G -->|again| G missing boundary loop:\n{p0_3c}");

    // P0-4: Failed badge placement at width 20 must NEVER silently drop authored labels or leave numbering gaps.
    let p0_4 = render("flowchart TD\nA -->|abcdefghijk| B --> C\nC -->|red| A\nC -->|tan| A", 20);
    for lbl in ["abcdefghijk", "red", "tan"] {
        assert!(p0_4.contains(lbl), "lost label {lbl:?} at width 20:\n{p0_4}");
    }

    // P0-5: Self-loops render directly beside loop wire and NEVER create phantom footer entries.
    let p0_5 = render("flowchart TD\nA -->|12345678901| B\nA -->|selflooplong| A\nA -->|abcdefghijk| B", 26);
    assert!(p0_5.contains("[1]") && p0_5.contains("[2]") && !p0_5.contains("[3]"), "expected contiguous [1],[2] only:\n{p0_5}");
    assert!(!p0_5.contains("A → A"), "phantom self-loop entry in footer:\n{p0_5}");

    // P0-6: Multiple ER multi-cell markers on the same box side must NOT overwrite each other (`}}│`).
    let p0_6 = render("erDiagram\nA }o--o{ B : a\nA }|--|| C : b", 80);
    assert!(p0_6.contains("}○") && p0_6.contains("}│") && !p0_6.contains("}}"), "ER markers corrupted:\n{p0_6}");

    // P0-7: Parallel edges preserve all labels and distinct routes in both LR subgraphs and narrow vertical boxes.
    let p0_7a = render("flowchart TD\nsubgraph G\ndirection LR\nA -->|first| B\nA -->|second| B\nend", 80);
    assert!(p0_7a.contains("first") && p0_7a.contains("second"), "parallel LR subgraph lost label:\n{p0_7a}");
    assert!(p0_7a.matches('▼').count() == 2, "expected 2 parallel arrows in:\n{p0_7a}");
    let p0_7b = render("flowchart TD\nA -->|p1| B\nA -->|p2| B\nA -->|p3| B\nA -->|p4| B", 80);
    assert_eq!(p0_7b.matches('▼').count(), 4, "expected 4 distinct vertical parallel arrows:\n{p0_7b}");
    for lbl in ["p1", "p2", "p3", "p4"] {
        assert!(p0_7b.contains(lbl), "missing parallel label {lbl:?}:\n{p0_7b}");
    }

    // P1-1: Long inline label must NOT erase an unrelated sibling vertical wire.
    let p1_1 = render("flowchart TD\nA -->|ABCDEFGHIJKLMNOP| B\nC --> D", 80);
    assert!(p1_1.contains("ABCDEFGHIJKLMNOP"), "missing promoted label:\n{p1_1}");
    let stem_rows: Vec<&str> = p1_1
        .lines()
        .skip_while(|l| !l.contains("└───┘"))
        .skip(1)
        .take_while(|l| !l.contains('▼'))
        .collect();
    assert!(
        stem_rows.iter().all(|l| l.contains('│')),
        "unrelated vertical wire was erased by inline label:\n{p1_1}"
    );

    // P1-2: Bidirectional self-loop and same-rank jump start arrowheads must point INTO their boxes.
    let p1_2a = render("flowchart TD\nA <--> A", 80);
    assert_eq!(p1_2a.matches('◄').count(), 2, "bidir self-loop needs two inward ◄ heads:\n{p1_2a}");
    assert!(!p1_2a.contains('►'), "bidir self-loop must not point outward:\n{p1_2a}");
    let p1_2b = render("flowchart TD\nsubgraph G\ndirection LR\nA --> B --> C\nA <--> C\nend", 80);
    assert_eq!(p1_2b.matches('▲').count(), 2, "bidir same-rank jump needs two upward ▲ heads:\n{p1_2b}");
    assert!(!p1_2b.contains('▼'), "bidir same-rank jump must not point downward:\n{p1_2b}");

    // P1-3: Multiline labels on self-loops and LR edges must render ALL lines without clipping or overwriting frames.
    let p1_3a = render("flowchart TD\nA -->|\"1<br/>2<br/>3<br/>4<br/>5<br/>6\"| A", 80);
    for n in ["1", "2", "3", "4", "5", "6"] {
        assert!(p1_3a.contains(n), "6-line self-loop clipped line {n}:\n{p1_3a}");
    }
    let p1_3b = render("flowchart TD\nsubgraph G\ndirection LR\nA -->|\"1<br/>2<br/>3<br/>4<br/>5<br/>6\"| B\nend", 80);
    let top_line = p1_3b.lines().find(|l| l.contains('╭')).unwrap();
    assert!(top_line.contains("╭─ G ─") && !top_line.contains('1'), "LR label overwrote top border:\n{p1_3b}");
    assert!(p1_3b.contains("────►"), "LR label overwrote horizontal wire:\n{p1_3b}");
    for n in ["1", "2", "3", "4", "5", "6"] {
        assert!(p1_3b.contains(n), "6-line LR label missing line {n}:\n{p1_3b}");
    }

    // P1-4: Collapsed subgraph must appear ONLY once (no duplicate empty frame).
    let p1_4 = render("flowchart TD\nsubgraph G[Private]\nA\nend\nG@{ view: collapsed }\nsubgraph H\nend", 80);
    assert_eq!(p1_4.matches("Private").count(), 1, "collapsed group duplicated:\n{p1_4}");

    // P1-5: Subgraph explicit vertical direction overrides outer direction (`BT` inside `TD`, `TB` inside `BT`).
    let p1_5a = render("flowchart TD\nsubgraph G\ndirection BT\nA --> B\nend", 80);
    assert!(
        p1_5a.find("│ B │").unwrap() < p1_5a.find("│ A │").unwrap() && p1_5a.contains('▲'),
        "inner direction BT ignored inside TD:\n{p1_5a}"
    );
    let p1_5b = render("flowchart BT\nsubgraph G\ndirection TB\nA --> B\nend", 80);
    assert!(
        p1_5b.find("│ A │").unwrap() < p1_5b.find("│ B │").unwrap() && p1_5b.contains('▼'),
        "inner direction TB ignored inside BT:\n{p1_5b}"
    );

    // P2-1: Rank-0 back-edge inside a subgraph must NOT clip the group title when width permits.
    let p2_1 = render("flowchart TD\nsubgraph G[Deployment]\nA --> B --> C --> A\nend", 80);
    assert!(p2_1.contains("Deployment") && !p2_1.contains("Deplo…"), "rank-0 back-edge clipped title:\n{p2_1}");

    // P2-2: Cross-subgraph entry node and pure dashed cycle both honor entry-node SCC ordering.
    let p2_2a = render("flowchart TD\nX\nsubgraph G\nA --> B --> C --> A\nend\nX --> C", 80);
    assert!(
        p2_2a.find("│ X │").unwrap() < p2_2a.find("│ C │").unwrap()
            && p2_2a.find("│ C │").unwrap() < p2_2a.find("│ A │").unwrap(),
        "cross-subgraph SCC entry C should sit above A:\n{p2_2a}"
    );
    let p2_2b = render("flowchart TD\nX\nA\nB\nC\nX -.-> C\nA -.-> B\nB -.-> C\nC -.-> A", 80);
    assert!(
        p2_2b.find("│ X │").unwrap() < p2_2b.find("│ C │").unwrap()
            && p2_2b.find("│ C │").unwrap() < p2_2b.find("│ A │").unwrap(),
        "pure dashed cycle should put X above C above A:\n{p2_2b}"
    );
}

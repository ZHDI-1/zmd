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

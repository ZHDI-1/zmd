use zmd::{app::headless, config::Config, diagram, text};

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

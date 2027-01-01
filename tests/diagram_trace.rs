use zmd::diagram::{self, DiagramGlyphs};
use zmd::text;

fn lines(diagram: &diagram::Diagram) -> Vec<String> {
    diagram
        .rows
        .iter()
        .map(|row| row.iter().map(|span| span.text.as_str()).collect())
        .collect()
}

#[test]
fn routed_edges_and_labels_follow_trimmed_canvas_and_title_rows() {
    let glyphs = DiagramGlyphs::unicode();
    let src = "---\ntitle: Directed graph\n---\nflowchart LR\nA[Alpha] -->|测试| B[Beta]";
    let graph = diagram::render_traced_with(src, 80, &glyphs).unwrap();
    let rows = lines(&graph);
    let trace = graph.trace.unwrap();
    assert_eq!(rows[0], "Directed graph");
    assert_eq!(trace.edges.len(), 1);
    let edge = &trace.edges[0];
    let a = &trace.nodes[edge.from];
    let b = &trace.nodes[edge.to];
    assert_eq!(a.name, "Alpha");
    assert_eq!(b.name, "Beta");
    assert!(rows[a.y + 1].contains("Alpha"));
    assert_eq!(edge.path.first(), Some(&(a.x + a.width, a.y + 1)));
    assert_eq!(edge.path.last(), Some(&(b.x - 1, b.y + 1)));
    let (x, y, width) = edge.labels[0];
    assert_eq!(width, 4);
    assert_eq!(text::width(rows[y].split_once("测试").unwrap().0), x);
    assert!(trace.legend.is_none() && trace.symbols.is_empty());
}

#[test]
fn clear_horizontal_arm_inlines_caption_and_keeps_remaining_legend_contiguous() {
    let src = "flowchart TB\nA[First initial node] --> B --> C[Last destination node]\nA -->|yes| C\nC -->|retry the operation after a transient failure| A";
    let graph = diagram::render_traced_with(src, 120, &DiagramGlyphs::unicode()).unwrap();
    let rows = lines(&graph);
    let trace = graph.trace.unwrap();
    let footer = trace.legend.unwrap();
    assert!(rows[footer].is_empty());
    assert_eq!(rows[footer + 1], "Edges");
    let inline = trace.edges.iter().find(|e| e.label == "yes").unwrap();
    assert_eq!(inline.number, None);
    let (x, y, width) = inline.labels[0];
    assert_eq!(width, 3);
    assert_eq!(text::width(rows[y].split_once("yes").unwrap().0), x);
    assert!(rows[y].contains("─yes─"));
    let edge = trace.edges.iter().find(|e| e.number.is_some()).unwrap();
    assert_eq!(edge.number, Some(1));
    assert_eq!(edge.path.len(), 6);
    assert!(
        edge.path
            .windows(2)
            .all(|p| p[0].0 == p[1].0 || p[0].1 == p[1].1)
    );
    let (bx, by, _) = edge.labels[0];
    assert_eq!(text::width(rows[by].split_once("[1]").unwrap().0), bx);
    assert!(rows[footer + 2].contains("[1]"));
    assert!(rows[footer + 2].contains(&edge.label));
    assert!(!rows.join("\n").contains("[2]"));
}

#[test]
fn trace_uses_only_visible_nodes_and_explains_rendered_symbols() {
    let glyphs = DiagramGlyphs::unicode();
    let graph = diagram::render_traced_with(
        "flowchart LR\nsubgraph G\nA --> B\nend\nG@{ view: collapsed }\nG --> C",
        80,
        &glyphs,
    )
    .unwrap();
    let trace = graph.trace.unwrap();
    assert_eq!(trace.edges.len(), 1);
    assert_eq!(trace.nodes[trace.edges[0].from].name, "G");
    assert!(trace.symbols.iter().any(|s| s.contains("collapsed")));
    let er = diagram::render_traced_with("erDiagram\nA ||--o{ B : has", 80, &glyphs).unwrap();
    let er_trace = er.trace.unwrap();
    assert!(er_trace.symbols.iter().any(|s| s.ends_with("0..*")));
    let seq = diagram::render_traced_with("sequenceDiagram\nA->>B: hello", 80, &glyphs).unwrap();
    assert!(seq.trace.is_none());
}

use std::collections::{HashMap, HashSet};

use crate::{
    text::{self, Span},
    theme::Role,
};

use super::{
    Direction, Edge, EdgeHead, Graph, NoteSide, Subgraph,
    super::{
        canvas::{Canvas, Point, SEP_SOLID, Shape, Stroke},
        glyphs::{ArrowDir, DiagramGlyphs},
        Diagram, Trace, TraceEdge, TraceNode, wrap_lines, wrap_row, wrap_str,
    },
};

/// A hierarchical subgraph band on the 2D vertical canvas.
#[derive(Clone, Debug)]
struct Band {
    group: usize,
    depth: usize,
    start_rank: usize,
    end_rank: usize,
    dashed: bool,
}

/// Visual projection of a parsed `Graph` onto a unified 2D canvas.
struct CanvasProjection {
    /// For every original node, which node represents it after collapsing collapsed subgraphs.
    projected: Vec<usize>,
    /// If node `n` is the boundary alias of an EXPANDED (non-collapsed) subgraph `g`, `Some(g)`.
    boundary_of: Vec<Option<usize>>,
    /// Effective parent group of each node after collapsed projection and note re-homing.
    eff_group: Vec<Option<usize>>,
    /// Whether node `n` is rendered as a node box (not hidden inside a collapsed subgraph, and not
    /// an expanded subgraph's invisible boundary alias).
    visible_box: Vec<bool>,
    /// Whether subgraph `g` is expanded and rendered as a frame (not collapsed and not inside a collapsed ancestor).
    expanded_sg: Vec<bool>,
    /// Projected visible edges (index into original `graph.edges`, effective `(from, to)`).
    edges: Vec<(usize, usize, usize)>,
}

impl CanvasProjection {
    fn build(graph: &Graph) -> Self {
        let n = graph.nodes.len();
        let sg_count = graph.subgraphs.len();

        let mut raw_boundary = vec![None; n];
        for (g, sg) in graph.subgraphs.iter().enumerate() {
            if let Some(b) = sg.boundary {
                raw_boundary[b] = Some(g);
            }
        }

        // A subgraph is hidden if it or any ancestor is collapsed.
        let mut hidden_sg = vec![false; sg_count];
        for g in 0..sg_count {
            let mut cur = Some(g);
            while let Some(id) = cur {
                if graph.subgraphs[id].collapsed {
                    hidden_sg[g] = true;
                    break;
                }
                cur = graph.subgraphs[id].parent;
            }
        }

        // Project descendants of collapsed subgraphs onto the outermost collapsed ancestor's boundary node.
        let projected: Vec<usize> = (0..n)
            .map(|node| {
                let mut proj = node;
                let mut scope = raw_boundary[node].or(graph.node_group[node]);
                while let Some(g) = scope {
                    let sg = &graph.subgraphs[g];
                    if sg.collapsed
                        && let Some(b) = sg.boundary
                    {
                        proj = b;
                    }
                    scope = sg.parent;
                }
                proj
            })
            .collect();

        let expanded_sg: Vec<bool> = (0..sg_count).map(|g| !hidden_sg[g]).collect();

        let mut boundary_of = vec![None; n];
        for (g, sg) in graph.subgraphs.iter().enumerate() {
            if expanded_sg[g]
                && let Some(b) = sg.boundary
            {
                boundary_of[b] = Some(g);
            }
        }

        let mut eff_group = graph.node_group.clone();
        // Move attached notes into their target's subgraph if the target is a visible box inside a subgraph.
        for edge in &graph.edges {
            if let Some((note, target)) = edge.note_and_target() {
                let p_note = projected[note];
                let p_target = projected[target];
                if p_note == note && boundary_of[p_target].is_none() {
                    eff_group[p_note] = eff_group[p_target];
                }
            }
        }

        let visible_box: Vec<bool> = (0..n)
            .map(|node| projected[node] == node && boundary_of[node].is_none())
            .collect();

        let mut edges = Vec::with_capacity(graph.edges.len());
        for (ei, edge) in graph.edges.iter().enumerate() {
            let from = projected[edge.from];
            let to = projected[edge.to];
            // Drop edges wholly collapsed inside a collapsed subgraph.
            if from == to && (from != edge.from || to != edge.to) {
                continue;
            }
            edges.push((ei, from, to));
        }

        Self {
            projected,
            boundary_of,
            eff_group,
            visible_box,
            expanded_sg,
            edges,
        }
    }

    /// Return the direct unit inside `scope` containing `node` (either `Unit::Group(g)` or `Unit::Node(n)`),
    /// or `None` if `node` is outside `scope`.
    fn unit_in_scope(&self, graph: &Graph, node: usize, scope: Option<usize>) -> Option<ScopeUnit> {
        if !self.visible_box[node] && self.boundary_of[node].is_none() {
            return None;
        }
        if let Some(bg) = self.boundary_of[node] {
            // The boundary node represents subgraph `bg` itself.
            if graph.subgraphs[bg].parent == scope {
                return Some(ScopeUnit::Group(bg));
            }
            let mut cur = graph.subgraphs[bg].parent;
            let mut child = bg;
            while let Some(p) = cur {
                if Some(p) == scope {
                    return Some(ScopeUnit::Group(child));
                }
                child = p;
                cur = graph.subgraphs[p].parent;
            }
            if scope.is_none() {
                return Some(ScopeUnit::Group(child));
            }
            return None;
        }
        let g = self.eff_group[node];
        if g == scope {
            return self.visible_box[node].then_some(ScopeUnit::Node(node));
        }
        let mut cur = g;
        while let Some(group) = cur {
            if graph.subgraphs[group].parent == scope {
                return Some(ScopeUnit::Group(group));
            }
            cur = graph.subgraphs[group].parent;
        }
        None
    }

    fn subgraph_depth(&self, graph: &Graph, g: usize) -> usize {
        let mut d = 0;
        let mut cur = graph.subgraphs[g].parent;
        while let Some(p) = cur {
            d += 1;
            cur = graph.subgraphs[p].parent;
        }
        d
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum ScopeUnit {
    Group(usize),
    Node(usize),
}

/// Order nodes inside a nontrivial SCC via DFS starting from SCC entry nodes (nodes receiving edges
/// from outside the SCC, or smallest declaration index), prioritizing solid/thick edges over dashed
/// edges so state machines (`[*] --> Idle --> Fork --> Lease/Replica --> Join --> Gate --> Idle`)
/// break ONLY the true feedback edge (`Gate --> Idle`) regardless of statement declaration order!
fn order_scc_by_entry_dfs(
    members: &[usize],
    all_edges: &[(usize, usize, usize, bool)],
    external_entries: &HashSet<usize>,
) -> Vec<usize> {
    if members.len() <= 1 {
        return members.to_vec();
    }
    let member_set: HashSet<usize> = members.iter().copied().collect();
    let mut has_external_in: HashSet<usize> = members
        .iter()
        .copied()
        .filter(|m| external_entries.contains(m))
        .collect();
    let mut solid_out: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut dashed_out: HashMap<usize, Vec<usize>> = HashMap::new();
    for &(u, v, _, is_dashed) in all_edges {
        if member_set.contains(&v) && !member_set.contains(&u) {
            has_external_in.insert(v);
        }
        if member_set.contains(&u) && member_set.contains(&v) && u != v {
            let map = if is_dashed { &mut dashed_out } else { &mut solid_out };
            let list = map.entry(u).or_default();
            if !list.contains(&v) {
                list.push(v);
            }
        }
    }
    for list in solid_out.values_mut() {
        list.sort_unstable();
    }
    for list in dashed_out.values_mut() {
        list.sort_unstable();
    }
    // Seed roots: external-entry nodes first (sorted by declaration index), then remaining members.
    let mut seeds: Vec<usize> = members.to_vec();
    seeds.sort_by_key(|&m| (!has_external_in.contains(&m), m));

    let use_dashed = solid_out.is_empty();
    let mut state: HashMap<usize, u8> = HashMap::new(); // 0=unvisited, 1=active, 2=done
    let mut postorder: Vec<usize> = Vec::with_capacity(members.len());

    fn dfs(
        u: usize,
        solid_out: &HashMap<usize, Vec<usize>>,
        dashed_out: &HashMap<usize, Vec<usize>>,
        use_dashed: bool,
        state: &mut HashMap<usize, u8>,
        postorder: &mut Vec<usize>,
    ) {
        state.insert(u, 1);
        if let Some(nbs) = solid_out.get(&u) {
            for &v in nbs {
                if state.get(&v).copied().unwrap_or(0) == 0 {
                    dfs(v, solid_out, dashed_out, use_dashed, state, postorder);
                }
            }
        }
        if use_dashed
            && let Some(nbs) = dashed_out.get(&u)
        {
            for &v in nbs {
                if state.get(&v).copied().unwrap_or(0) == 0 {
                    dfs(v, solid_out, dashed_out, use_dashed, state, postorder);
                }
            }
        }
        state.insert(u, 2);
        postorder.push(u);
    }

    for s in seeds {
        if state.get(&s).copied().unwrap_or(0) == 0 {
            dfs(s, &solid_out, &dashed_out, use_dashed, &mut state, &mut postorder);
        }
    }
    postorder.reverse();
    postorder
}

/// Cycle-tolerant deterministic ordering via Tarjan SCC + topological sort of SCCs + entry-DFS
/// reverse-postorder inside nontrivial SCCs. First tries ignoring dashed edges if the solid/thick
/// subgraph is non-empty and acyclic (preferring primary solid flow!).
fn order_units_cycle_tolerant(
    ucount: usize,
    all_edges: &[(usize, usize, usize, bool)], // (u, v, weight, is_dashed)
    use_entry_dfs: bool,
    external_entries: &HashSet<usize>,
) -> Vec<usize> {
    if ucount <= 1 {
        return (0..ucount).collect();
    }
    // Attempt 1: strict topological sort on ALL edges (preserves exact author order on DAGs).
    if let Some(order) = topo_sort_model_order(ucount, all_edges.iter().map(|&(u, v, _, _)| (u, v))) {
        return order;
    }
    let solid_count = all_edges.iter().filter(|&&(_, _, _, d)| !d).count();
    // Attempt 2: strict topological sort on SOLID/THICK edges ONLY if at least one solid edge exists!
    // (Skip when all edges are dashed so pure dashed cycles still go through Tarjan SCC + entry DFS.)
    if solid_count > 0
        && let Some(order) = topo_sort_model_order(
            ucount,
            all_edges
                .iter()
                .filter(|&&(_, _, _, dashed)| !dashed)
                .map(|&(u, v, _, _)| (u, v)),
        )
    {
        return order;
    }
    // Attempt 3: Tarjan SCCs on solid/thick edges (or all edges if solid has no edges),
    // topological sort across SCCs, and entry-DFS (for nodes) or model-order (for subgraphs) inside each SCC.
    let active_pairs: Vec<(usize, usize)> = if solid_count > 0 {
        all_edges
            .iter()
            .filter(|&&(_, _, _, d)| !d)
            .map(|&(u, v, _, _)| (u, v))
            .collect()
    } else {
        all_edges.iter().map(|&(u, v, _, _)| (u, v)).collect()
    };
    let sccs = tarjan_scc(ucount, &active_pairs);
    let mut comp_of = vec![0_usize; ucount];
    for (ci, members) in sccs.iter().enumerate() {
        for &u in members {
            comp_of[u] = ci;
        }
    }
    let ccount = sccs.len();
    let mut c_out: Vec<Vec<usize>> = vec![Vec::new(); ccount];
    let mut c_in: Vec<usize> = vec![0; ccount];
    for &(u, v) in &active_pairs {
        let cu = comp_of[u];
        let cv = comp_of[v];
        if cu != cv && !c_out[cu].contains(&cv) {
            c_out[cu].push(cv);
            c_in[cv] += 1;
        }
    }
    // Order SCCs deterministically by smallest member index first.
    let min_member: Vec<usize> = sccs
        .iter()
        .map(|m| m.iter().copied().min().unwrap_or(usize::MAX))
        .collect();
    let mut ready: Vec<usize> = (0..ccount).filter(|&c| c_in[c] == 0).collect();
    let mut order = Vec::with_capacity(ucount);
    while !ready.is_empty() {
        ready.sort_by_key(|&c| min_member[c]);
        let c = ready.remove(0);
        let ordered_members = if use_entry_dfs && sccs[c].len() > 1 {
            order_scc_by_entry_dfs(&sccs[c], all_edges, external_entries)
        } else {
            let mut members = sccs[c].clone();
            members.sort_unstable();
            members
        };
        order.extend(ordered_members);
        for &next in &c_out[c] {
            c_in[next] = c_in[next].saturating_sub(1);
            if c_in[next] == 0 {
                ready.push(next);
            }
        }
    }
    if order.len() < ucount {
        for u in 0..ucount {
            if !order.contains(&u) {
                order.push(u);
            }
        }
    }
    order
}

fn topo_sort_model_order(
    ucount: usize,
    pairs: impl Iterator<Item = (usize, usize)>,
) -> Option<Vec<usize>> {
    let mut out = vec![Vec::new(); ucount];
    let mut indeg = vec![0_usize; ucount];
    for (u, v) in pairs {
        if u != v && !out[u].contains(&v) {
            out[u].push(v);
            indeg[v] += 1;
        }
    }
    let mut ready: Vec<usize> = (0..ucount).filter(|&u| indeg[u] == 0).collect();
    let mut order = Vec::with_capacity(ucount);
    while !ready.is_empty() {
        ready.sort_unstable();
        let u = ready.remove(0);
        order.push(u);
        for &next in &out[u] {
            indeg[next] = indeg[next].saturating_sub(1);
            if indeg[next] == 0 {
                ready.push(next);
            }
        }
    }
    (order.len() == ucount).then_some(order)
}

fn tarjan_scc(n: usize, edges: &[(usize, usize)]) -> Vec<Vec<usize>> {
    let mut adj = vec![Vec::new(); n];
    for &(u, v) in edges {
        if u != v && !adj[u].contains(&v) {
            adj[u].push(v);
        }
    }
    let mut index = 0_usize;
    let mut indices = vec![usize::MAX; n];
    let mut lowlink = vec![0_usize; n];
    let mut on_stack = vec![false; n];
    let mut stack = Vec::new();
    let mut sccs = Vec::new();

    #[allow(clippy::too_many_arguments)]
    fn strongconnect(
        v: usize,
        adj: &[Vec<usize>],
        index: &mut usize,
        indices: &mut [usize],
        lowlink: &mut [usize],
        on_stack: &mut [bool],
        stack: &mut Vec<usize>,
        sccs: &mut Vec<Vec<usize>>,
    ) {
        indices[v] = *index;
        lowlink[v] = *index;
        *index += 1;
        stack.push(v);
        on_stack[v] = true;

        for &w in &adj[v] {
            if indices[w] == usize::MAX {
                strongconnect(w, adj, index, indices, lowlink, on_stack, stack, sccs);
                lowlink[v] = lowlink[v].min(lowlink[w]);
            } else if on_stack[w] {
                lowlink[v] = lowlink[v].min(indices[w]);
            }
        }

        if lowlink[v] == indices[v] {
            let mut comp = Vec::new();
            while let Some(w) = stack.pop() {
                on_stack[w] = false;
                comp.push(w);
                if w == v {
                    break;
                }
            }
            sccs.push(comp);
        }
    }

    for v in 0..n {
        if indices[v] == usize::MAX {
            strongconnect(
                v,
                &adj,
                &mut index,
                &mut indices,
                &mut lowlink,
                &mut on_stack,
                &mut stack,
                &mut sccs,
            );
        }
    }
    sccs
}

/// Rank a set of nodes within a single leaf scope, preserving author order on cycles
/// and applying single-pass source tightening + note co-ranking.
fn rank_local_nodes(
    graph: &Graph,
    proj: &CanvasProjection,
    members: &[usize],
    direction: Direction,
) -> Vec<Vec<usize>> {
    if members.is_empty() {
        return Vec::new();
    }
    let m = members.len();
    let local_idx: HashMap<usize, usize> =
        members.iter().enumerate().map(|(i, &n)| (n, i)).collect();

    // First determine a cycle-free topological / model order for these local nodes.
    // Also record local nodes receiving edges from OUTSIDE `members` so SCC entry-DFS
    // honors cross-subgraph entry points (e.g. `X --> C` into `subgraph G { A --> B --> C --> A }`).
    let mut dep_edges = Vec::new();
    let mut external_entries = HashSet::new();
    for &(ei, from, to) in &proj.edges {
        let edge = &graph.edges[ei];
        if from == to || (!direction.horizontal() && edge.attachment.is_some()) {
            continue;
        }
        match (local_idx.get(&from), local_idx.get(&to)) {
            (Some(&lf), Some(&lt)) => {
                let is_dashed = edge.stroke == Stroke::Dashed;
                dep_edges.push((lf, lt, if is_dashed { 1 } else { 4 }, is_dashed));
            }
            (None, Some(&lt)) => {
                external_entries.insert(lt);
            }
            _ => {}
        }
    }
    let unit_order = order_units_cycle_tolerant(m, &dep_edges, true, &external_entries);
    let mut pos_in_order = vec![0_usize; m];
    for (p, &u) in unit_order.iter().enumerate() {
        pos_in_order[u] = p;
    }

    // Build forward DAG using only forward edges (`pos_in_order[lf] < pos_in_order[lt]`).
    let mut out = vec![Vec::new(); m];
    let mut orig_ind = vec![0_usize; m];
    for &(ei, from, to) in &proj.edges {
        let edge = &graph.edges[ei];
        if from == to || (!direction.horizontal() && edge.attachment.is_some()) {
            continue;
        }
        let (ef, et) = if direction == Direction::Left && edge.attachment.is_some() {
            (to, from)
        } else {
            (from, to)
        };
        if let (Some(&lf), Some(&lt)) = (local_idx.get(&ef), local_idx.get(&et))
            && pos_in_order[lf] < pos_in_order[lt]
        {
            out[lf].push((lt, edge.span));
            orig_ind[lt] += 1;
        }
    }

    let mut ranks = vec![0_usize; m];
    for &u in &unit_order {
        for &(nx, span) in &out[u] {
            ranks[nx] = ranks[nx].max(ranks[u] + span);
        }
    }

    // Source-node rank tightening: pull zero-indegree sidecars (e.g. Watchdog) down to right above earliest consumer.
    for i in 0..m {
        if orig_ind[i] == 0 && !out[i].is_empty() {
            if let Some(latest) = out[i]
                .iter()
                .map(|&(child, span)| ranks[child].saturating_sub(span))
                .min()
                && latest > ranks[i]
            {
                ranks[i] = latest;
            }
        }
    }

    // Place attached notes on the same rank as their target in vertical modes.
    if !direction.horizontal() {
        for &(ei, from, to) in &proj.edges {
            if let Some((note, target)) = graph.edges[ei].note_and_target() {
                let pn = proj.projected[note];
                let pt = proj.projected[target];
                if pn == from || pn == to {
                    if let (Some(&ln), Some(&lt)) = (local_idx.get(&pn), local_idx.get(&pt)) {
                        ranks[ln] = ranks[lt];
                    }
                }
            }
        }
    }

    let lcount = ranks.iter().max().copied().unwrap_or(0) + 1;
    let mut local_layers = vec![Vec::new(); lcount];
    for (i, r) in ranks.into_iter().enumerate() {
        local_layers[r].push(members[i]);
    }
    local_layers.retain(|l| !l.is_empty());
    local_layers
}

/// Recursively lay out a compound graph (arbitrary nesting depth, cycles, empty subgraphs,
/// subgraph boundary edges, and optional horizontal `direction LR`/`RL` bands inside vertical layout).
fn layered_compound(
    graph: &Graph,
    proj: &CanvasProjection,
    direction: Direction,
    allow_horiz_bands: bool,
) -> (Vec<Vec<usize>>, Vec<Band>, HashSet<usize>) {
    let mut layers: Vec<Vec<usize>> = Vec::new();
    let mut bands: Vec<Band> = Vec::new();
    let mut horiz_ranks: HashSet<usize> = HashSet::new();

    #[allow(clippy::too_many_arguments)]
    fn visit_scope(
        graph: &Graph,
        proj: &CanvasProjection,
        scope: Option<usize>,
        direction: Direction,
        allow_horiz_bands: bool,
        layers: &mut Vec<Vec<usize>>,
        bands: &mut Vec<Band>,
        horiz_ranks: &mut HashSet<usize>,
    ) {
        // Collect direct units in first-appearance order: direct child subgraphs + direct visible nodes.
        let mut units: Vec<ScopeUnit> = Vec::new();
        let mut unit_idx: HashMap<ScopeUnit, usize> = HashMap::new();
        let mut seen_sg: HashSet<usize> = HashSet::new();

        // Interleave direct nodes and child subgraphs in document order.
        for n in 0..graph.nodes.len() {
            if let Some(u) = proj.unit_in_scope(graph, n, scope) {
                if !unit_idx.contains_key(&u) {
                    if let ScopeUnit::Group(g) = u {
                        seen_sg.insert(g);
                    }
                    unit_idx.insert(u, units.len());
                    units.push(u);
                }
            }
        }
        // Also append any empty expanded child subgraphs that had no nodes referencing them.
        for (g, sg) in graph.subgraphs.iter().enumerate() {
            if proj.expanded_sg[g] && sg.parent == scope && !seen_sg.contains(&g) {
                let u = ScopeUnit::Group(g);
                unit_idx.insert(u, units.len());
                units.push(u);
            }
        }

        if units.is_empty() {
            return;
        }

        // If ALL units in this scope are plain nodes (no child subgraphs), use local node ranker directly!
        if units.iter().all(|u| matches!(u, ScopeUnit::Node(_))) {
            let members: Vec<usize> = units
                .iter()
                .filter_map(|u| match *u {
                    ScopeUnit::Node(n) => Some(n),
                    ScopeUnit::Group(_) => None,
                })
                .collect();
            let eff_dir = scope
                .and_then(|g| graph.subgraphs[g].direction)
                .unwrap_or(direction);
            let mut local_layers = rank_local_nodes(graph, proj, &members, direction);
            // Check whether any local pair has parallel edges (if so, avoid 1-row horizontal chain so
            // parallel edges get distinct vertical ports and non-overlapping labels!).
            let member_set: HashSet<usize> = members.iter().copied().collect();
            let mut local_pairs: HashMap<(usize, usize), usize> = HashMap::new();
            let mut has_local_parallel = false;
            for &(ei, from, to) in &proj.edges {
                if graph.edges[ei].stroke != Stroke::Invisible
                    && from != to
                    && member_set.contains(&from)
                    && member_set.contains(&to)
                {
                    let key = (from.min(to), from.max(to));
                    let cnt = local_pairs.entry(key).or_default();
                    *cnt += 1;
                    if *cnt > 1 {
                        has_local_parallel = true;
                        break;
                    }
                }
            }
            // If this subgraph explicitly asked for LR/RL and forms a clean horizontal chain (1 node per rank,
            // length 2..=5, no parallel edges), flatten it into ONE horizontal rank!
            if allow_horiz_bands
                && scope.is_some()
                && eff_dir.horizontal()
                && !has_local_parallel
                && local_layers.len() >= 2
                && local_layers.len() <= 5
                && local_layers.iter().all(|l| l.len() == 1)
            {
                let mut chain: Vec<usize> = local_layers.into_iter().map(|l| l[0]).collect();
                if eff_dir == Direction::Left {
                    chain.reverse();
                }
                let r = layers.len();
                layers.push(chain);
                horiz_ranks.insert(r);
            } else {
                // Honor explicit vertical subgraph direction (`direction BT` inside `TD`, or `TB` inside `BT`)!
                if !eff_dir.horizontal() && eff_dir.reverse() != direction.reverse() {
                    local_layers.reverse();
                }
                layers.extend(local_layers);
            }
            return;
        }

        // Mixed scope: contains child subgraphs (and possibly direct nodes).
        let ucount = units.len();
        let mut dep_edges: Vec<(usize, usize, usize, bool)> = Vec::new();
        for &(ei, from, to) in &proj.edges {
            let edge = &graph.edges[ei];
            if from == to || edge.attachment.is_some() {
                continue;
            }
            let Some(uf_unit) = proj.unit_in_scope(graph, from, scope) else {
                continue;
            };
            let Some(ut_unit) = proj.unit_in_scope(graph, to, scope) else {
                continue;
            };
            if uf_unit != ut_unit
                && let (Some(&uf), Some(&ut)) = (unit_idx.get(&uf_unit), unit_idx.get(&ut_unit))
            {
                let is_dashed = edge.stroke == Stroke::Dashed;
                dep_edges.push((uf, ut, if is_dashed { 1 } else { 4 }, is_dashed));
            }
        }
        let empty_ext = HashSet::new();
        let order = order_units_cycle_tolerant(ucount, &dep_edges, false, &empty_ext);

        // Emit units in order, batching consecutive direct nodes into local ranked layers so
        // adjacent ungrouped nodes (like `MD --> Pre --> IR` or `Document IR` + `Config`) pack cleanly!
        let mut pending_nodes: Vec<usize> = Vec::new();
        let flush_nodes = |pending: &mut Vec<usize>, layers: &mut Vec<Vec<usize>>| {
            if !pending.is_empty() {
                let batch = std::mem::take(pending);
                let ranked = rank_local_nodes(graph, proj, &batch, direction);
                layers.extend(ranked);
            }
        };

        for u in order {
            match units[u] {
                ScopeUnit::Node(n) => {
                    pending_nodes.push(n);
                }
                ScopeUnit::Group(g) => {
                    flush_nodes(&mut pending_nodes, layers);
                    let start_r = layers.len();
                    visit_scope(
                        graph,
                        proj,
                        Some(g),
                        direction,
                        allow_horiz_bands,
                        layers,
                        bands,
                        horiz_ranks,
                    );
                    if layers.len() == start_r {
                        layers.push(Vec::new());
                    }
                    let end_r = layers.len().saturating_sub(1);
                    bands.push(Band {
                        group: g,
                        depth: proj.subgraph_depth(graph, g),
                        start_rank: start_r,
                        end_rank: end_r,
                        dashed: graph.subgraphs[g].region,
                    });
                }
            }
        }
        flush_nodes(&mut pending_nodes, layers);
    }

    visit_scope(
        graph,
        proj,
        None,
        direction,
        allow_horiz_bands,
        &mut layers,
        &mut bands,
        &mut horiz_ranks,
    );

    if direction.reverse() {
        let total = layers.len();
        layers.reverse();
        let mut new_horiz = HashSet::new();
        for r in horiz_ranks {
            new_horiz.insert(total - 1 - r);
        }
        horiz_ranks = new_horiz;
        for b in &mut bands {
            let ns = total - 1 - b.end_rank;
            let ne = total - 1 - b.start_rank;
            b.start_rank = ns;
            b.end_rank = ne;
        }
    }
    // Sort bands deterministically outer-to-inner by (start_rank, depth, group).
    bands.sort_by_key(|b| (b.start_rank, b.depth, b.group));
    (layers, bands, horiz_ranks)
}

/// Split any oversized sibling layer into balanced physical shelves so wide ranks (e.g. 6–8 wide boxes)
/// fit cleanly on the 2D canvas without collapsing to Flow outline!
fn split_wide_shelves(
    graph: &Graph,
    proj: &CanvasProjection,
    layers: &mut Vec<Vec<usize>>,
    bands: &mut [Band],
    horiz_ranks: &mut HashSet<usize>,
    footprint_w: &[usize],
    cross_gap: usize,
    avail_width: usize,
) {
    if avail_width < 20 {
        return;
    }
    // Identify layers that have same-rank edges (never shelf-split a horizontal chain or note pair).
    let mut rank_of = vec![usize::MAX; graph.nodes.len()];
    for (r, layer) in layers.iter().enumerate() {
        for &n in layer {
            rank_of[n] = r;
        }
    }
    let mut has_same_rank_edge = vec![false; layers.len()];
    for &(ei, from, to) in &proj.edges {
        if from != to
            && rank_of[from] < layers.len()
            && rank_of[from] == rank_of[to]
            && graph.edges[ei].stroke != Stroke::Invisible
        {
            has_same_rank_edge[rank_of[from]] = true;
        }
    }

    let mut new_layers: Vec<Vec<usize>> = Vec::with_capacity(layers.len() + 4);
    let mut rank_map: Vec<(usize, usize)> = Vec::with_capacity(layers.len());
    let mut new_horiz: HashSet<usize> = HashSet::new();

    for (r, layer) in layers.drain(..).enumerate() {
        let start_new = new_layers.len();
        let layer_w = if layer.is_empty() {
            0
        } else {
            layer.iter().map(|&n| footprint_w[n]).sum::<usize>()
                + cross_gap * layer.len().saturating_sub(1)
        };
        if layer.len() >= 2
            && layer_w > avail_width
            && !horiz_ranks.contains(&r)
            && !has_same_rank_edge[r]
        {
            // Find smallest number of balanced shelves `k` where every shelf fits in `avail_width`.
            let len = layer.len();
            let mut chosen: Option<Vec<Vec<usize>>> = None;
            for k in 2..=len {
                let base = len / k;
                let rem = len % k;
                let mut shelves = Vec::with_capacity(k);
                let mut idx = 0;
                let mut all_fit = true;
                for s in 0..k {
                    let take = base + usize::from(s < rem);
                    let slice = &layer[idx..idx + take];
                    idx += take;
                    let sw = slice.iter().map(|&n| footprint_w[n]).sum::<usize>()
                        + cross_gap * slice.len().saturating_sub(1);
                    if sw > avail_width {
                        all_fit = false;
                        break;
                    }
                    shelves.push(slice.to_vec());
                }
                if all_fit {
                    chosen = Some(shelves);
                    break;
                }
            }
            if let Some(shelves) = chosen {
                new_layers.extend(shelves);
            } else {
                // Greedy bin-pack fallback when individual boxes have very uneven widths.
                let mut cur: Vec<usize> = Vec::new();
                let mut cur_w = 0_usize;
                for n in layer {
                    let w = footprint_w[n];
                    let add = if cur.is_empty() { w } else { cross_gap + w };
                    if !cur.is_empty() && cur_w + add > avail_width {
                        new_layers.push(std::mem::take(&mut cur));
                        cur_w = 0;
                    }
                    cur_w += if cur.is_empty() { w } else { cross_gap + w };
                    cur.push(n);
                }
                if !cur.is_empty() {
                    new_layers.push(cur);
                }
            }
        } else {
            if horiz_ranks.contains(&r) {
                new_horiz.insert(start_new);
            }
            new_layers.push(layer);
        }
        let end_new = new_layers.len().saturating_sub(1);
        rank_map.push((start_new, end_new));
    }

    for b in bands.iter_mut() {
        if b.start_rank < rank_map.len() && b.end_rank < rank_map.len() {
            b.start_rank = rank_map[b.start_rank].0;
            b.end_rank = rank_map[b.end_rank].1;
        }
    }
    *layers = new_layers;
    *horiz_ranks = new_horiz;
}

/// Crossing minimization: direction-aware barycenter sweeps + adjacent-pair transposition pass,
/// preserving horizontal-band chains untouched.
fn order_layers_v2(
    graph: &Graph,
    proj: &CanvasProjection,
    layers: &mut [Vec<usize>],
    horiz_ranks: &HashSet<usize>,
) {
    let n = graph.nodes.len();
    let mut rank_of = vec![usize::MAX; n];
    let mut pos = vec![0_usize; n];
    for (r, layer) in layers.iter().enumerate() {
        for (i, &node) in layer.iter().enumerate() {
            rank_of[node] = r;
            pos[node] = i;
        }
    }

    // Build rank-directed upper/lower neighbor lists (always aligned with physical layer order!).
    let mut upper = vec![Vec::new(); n];
    let mut lower = vec![Vec::new(); n];
    for &(_, from, to) in &proj.edges {
        if from == to {
            continue;
        }
        let rf = rank_of[from];
        let rt = rank_of[to];
        if rf == usize::MAX || rt == usize::MAX || rf == rt {
            continue;
        }
        if rf < rt {
            lower[from].push(to);
            upper[to].push(from);
        } else {
            upper[from].push(to);
            lower[to].push(from);
        }
    }

    // Build strictly adjacent-rank neighbor lists so pair-crossing delta is O(deg(u) * deg(v))!
    let mut adj_upper = vec![Vec::new(); n];
    let mut adj_lower = vec![Vec::new(); n];
    for u in 0..n {
        let ru = rank_of[u];
        if ru == usize::MAX {
            continue;
        }
        for &v in &upper[u] {
            if rank_of[v] + 1 == ru {
                adj_upper[u].push(v);
            }
        }
        for &v in &lower[u] {
            if rank_of[v] == ru + 1 {
                adj_lower[u].push(v);
            }
        }
    }

    // Count crossings between edges incident to `u` (placed left of `v`) and `v` in one neighbor list.
    let pair_crossings = |nbs_left: &[usize], nbs_right: &[usize], pos: &[usize]| -> usize {
        let mut c = 0;
        for &a in nbs_left {
            let pa = pos[a];
            for &b in nbs_right {
                if pa > pos[b] {
                    c += 1;
                }
            }
        }
        c
    };

    for _ in 0..4 {
        for r in 1..layers.len() {
            if horiz_ranks.contains(&r) || layers[r].len() <= 1 {
                continue;
            }
            let mut scored: Vec<(usize, usize, usize)> = layers[r]
                .iter()
                .enumerate()
                .map(|(orig, &node)| {
                    let nb = &upper[node];
                    let score = if nb.is_empty() {
                        orig * 100
                    } else {
                        nb.iter().map(|&p| pos[p]).sum::<usize>() * 100 / nb.len()
                    };
                    (score, orig, node)
                })
                .collect();
            scored.sort_by_key(|&(s, o, _)| (s, o));
            layers[r] = scored.into_iter().map(|(_, _, node)| node).collect();
            for (i, &node) in layers[r].iter().enumerate() {
                pos[node] = i;
            }
        }
        for r in (0..layers.len().saturating_sub(1)).rev() {
            if horiz_ranks.contains(&r) || layers[r].len() <= 1 {
                continue;
            }
            let mut scored: Vec<(usize, usize, usize)> = layers[r]
                .iter()
                .enumerate()
                .map(|(orig, &node)| {
                    let nb = &lower[node];
                    let score = if nb.is_empty() {
                        orig * 100
                    } else {
                        nb.iter().map(|&c| pos[c]).sum::<usize>() * 100 / nb.len()
                    };
                    (score, orig, node)
                })
                .collect();
            scored.sort_by_key(|&(s, o, _)| (s, o));
            layers[r] = scored.into_iter().map(|(_, _, node)| node).collect();
            for (i, &node) in layers[r].iter().enumerate() {
                pos[node] = i;
            }
        }
    }

    // Local adjacent-pair transposition hill-climbing (O(deg(u) * deg(v)) per pair).
    for _ in 0..2 {
        let mut improved = false;
        for r in 0..layers.len() {
            if horiz_ranks.contains(&r) || layers[r].len() <= 1 {
                continue;
            }
            for i in 0..layers[r].len() - 1 {
                let u = layers[r][i];
                let v = layers[r][i + 1];
                let before = pair_crossings(&adj_upper[u], &adj_upper[v], &pos)
                    + pair_crossings(&adj_lower[u], &adj_lower[v], &pos);
                let after = pair_crossings(&adj_upper[v], &adj_upper[u], &pos)
                    + pair_crossings(&adj_lower[v], &adj_lower[u], &pos);
                if after < before {
                    layers[r].swap(i, i + 1);
                    pos[v] = i;
                    pos[u] = i + 1;
                    improved = true;
                }
            }
        }
        if !improved {
            break;
        }
    }
}

/// Interval-packed lane assignment (Left-Edge algorithm): non-overlapping `[lo, hi]` intervals reuse the same lane!
fn assign_gutter_lanes(intervals: &[(usize, usize, usize)]) -> (HashMap<usize, usize>, usize) {
    // Each item: (trunk_id, lo_rank, hi_rank)
    let mut sorted: Vec<(usize, usize, usize)> = intervals.to_vec();
    sorted.sort_by_key(|&(id, lo, hi)| (lo, hi, id));
    let mut lane_spans: Vec<Vec<(usize, usize)>> = Vec::new();
    let mut assigned: HashMap<usize, usize> = HashMap::new();
    for (id, lo, hi) in sorted {
        let mut chosen = None;
        for (li, spans) in lane_spans.iter().enumerate() {
            if spans.iter().all(|&(s, e)| hi < s || lo > e) {
                chosen = Some(li);
                break;
            }
        }
        let li = match chosen {
            Some(li) => {
                lane_spans[li].push((lo, hi));
                li
            }
            None => {
                let li = lane_spans.len();
                lane_spans.push(vec![(lo, hi)]);
                li
            }
        };
        assigned.insert(id, li);
    }
    (assigned, lane_spans.len())
}

/// Bus track entry inside a horizontal gap zone.
#[derive(Clone, Copy)]
struct BusTrack {
    from_node: usize,
    to_node: usize,
    stroke: Stroke,
    start_mark: Option<EdgeHead>,
    end_mark: Option<EdgeHead>,
    lo: usize,
    hi: usize,
    track: usize,
    /// Allow fan-out / fan-in bus merging with compatible siblings.
    allow_fan_out: bool,
    allow_fan_in: bool,
    /// Columns whose vertical stems travel UP to the top of the gap (`gap_top..=track`).
    top_stems: [Option<usize>; 2],
}

/// Allocate a horizontal track row in `tracks` using Left-Edge packing with symmetric
/// stroke-safe fan-out AND fan-in bus merging AND vertical stem non-fusion (`top_stem` track < `bot_stem` track).
#[allow(clippy::too_many_arguments)]
fn alloc_bus_track(
    tracks: &mut Vec<BusTrack>,
    from_node: usize,
    to_node: usize,
    stroke: Stroke,
    start_mark: Option<EdgeHead>,
    end_mark: Option<EdgeHead>,
    lo: usize,
    hi: usize,
    allow_fan_out: bool,
    allow_fan_in: bool,
    top_stems: [Option<usize>; 2],
    bot_stem: Option<usize>,
) -> usize {
    // Guarantee ZERO false stem fusion: if this track drops a vertical stem DOWN at `bx`,
    // it must sit strictly BELOW every earlier track that sends a vertical stem UP at `bx`
    // (unless it belongs to the exact same source node's legitimate fan-out/fan-in!).
    let mut min_track = 0_usize;
    if let Some(bx) = bot_stem {
        for t in tracks.iter() {
            let same_family = (allow_fan_out && t.allow_fan_out && t.from_node == from_node)
                || (allow_fan_in && t.allow_fan_in && t.to_node == to_node);
            if !same_family && t.top_stems.contains(&Some(bx)) {
                min_track = min_track.max(t.track + 1);
            }
        }
    }

    // 1. Try sharing a bus row with compatible fan-out siblings (same source, stroke, start_mark, distinct target).
    if allow_fan_out {
        let candidate_tracks: Vec<usize> = tracks
            .iter()
            .filter(|t| {
                t.track >= min_track
                    && t.allow_fan_out
                    && t.from_node == from_node
                    && t.to_node != to_node
                    && t.stroke == stroke
                    && t.start_mark == start_mark
            })
            .map(|t| t.track)
            .collect();
        for tr in candidate_tracks {
            // Compute expanded union interval of this fan-out family on `tr` and check unrelated tracks.
            let mut u_lo = lo;
            let mut u_hi = hi;
            for t in tracks.iter().filter(|t| t.track == tr && t.from_node == from_node) {
                u_lo = u_lo.min(t.lo);
                u_hi = u_hi.max(t.hi);
            }
            let conflict = tracks.iter().any(|t| {
                t.track == tr
                    && !(t.allow_fan_out
                        && t.from_node == from_node
                        && t.to_node != to_node
                        && t.stroke == stroke
                        && t.start_mark == start_mark)
                    && t.hi >= u_lo
                    && u_hi >= t.lo
            });
            if !conflict {
                tracks.push(BusTrack {
                    from_node,
                    to_node,
                    stroke,
                    start_mark,
                    end_mark,
                    lo,
                    hi,
                    track: tr,
                    allow_fan_out,
                    allow_fan_in,
                    top_stems,
                });
                return tr;
            }
        }
    }

    // 2. Try sharing a bus row with compatible fan-in siblings (same target, stroke, end_mark, distinct source).
    if allow_fan_in {
        let candidate_tracks: Vec<usize> = tracks
            .iter()
            .filter(|t| {
                t.track >= min_track
                    && t.allow_fan_in
                    && t.to_node == to_node
                    && t.from_node != from_node
                    && t.stroke == stroke
                    && t.end_mark == end_mark
            })
            .map(|t| t.track)
            .collect();
        for tr in candidate_tracks {
            let mut u_lo = lo;
            let mut u_hi = hi;
            for t in tracks.iter().filter(|t| t.track == tr && t.to_node == to_node) {
                u_lo = u_lo.min(t.lo);
                u_hi = u_hi.max(t.hi);
            }
            let conflict = tracks.iter().any(|t| {
                t.track == tr
                    && !(t.allow_fan_in
                        && t.to_node == to_node
                        && t.from_node != from_node
                        && t.stroke == stroke
                        && t.end_mark == end_mark)
                    && t.hi >= u_lo
                    && u_hi >= t.lo
            });
            if !conflict {
                tracks.push(BusTrack {
                    from_node,
                    to_node,
                    stroke,
                    start_mark,
                    end_mark,
                    lo,
                    hi,
                    track: tr,
                    allow_fan_out,
                    allow_fan_in,
                    top_stems,
                });
                return tr;
            }
        }
    }

    // 3. Otherwise allocate the lowest non-overlapping track row >= min_track.
    let mut tr = min_track;
    while tracks
        .iter()
        .any(|t| t.track == tr && t.hi >= lo && hi >= t.lo)
    {
        tr += 1;
    }
    tracks.push(BusTrack {
        from_node,
        to_node,
        stroke,
        start_mark,
        end_mark,
        lo,
        hi,
        track: tr,
        allow_fan_out,
        allow_fan_in,
        top_stems,
    });
    tr
}

/// Paint and preserve the same projected route for both orientations. ER
/// cardinalities may occupy two cells even when a wire is vertical.
fn paint_route(
    canvas: &mut Canvas,
    trace: &mut Trace,
    edge: &Edge,
    (ei, from, to): (usize, usize, usize),
    (mut path, start_dir, end_dir): (Vec<Point>, ArrowDir, ArrowDir),
    glyphs: &DiagramGlyphs,
) {
    edge.wire(canvas, &path);
    if let Some(start) = edge.start {
        let mark = start.canvas_glyph(start_dir, true, glyphs);
        let (x, y) = path[0];
        canvas.label((x, y), &mark, Role::Edge);
        let width = text::width(&mark);
        if width > 1 {
            path.insert(0, (x + width - 1, y));
        }
        record_symbol(trace, start, &mark);
    }
    if let Some(end) = edge.end && let Some(&(x, y)) = path.last() {
        let mark = end.canvas_glyph(end_dir, false, glyphs);
        let extra = text::width(&mark).saturating_sub(1);
        let left = if end_dir == ArrowDir::Right { x.saturating_sub(extra) } else { x };
        canvas.label((left, y), &mark, Role::Edge);
        if extra > 0 {
            path.push((if left == x { x + extra } else { left }, y));
        }
        record_symbol(trace, end, &mark);
    }
    trace.edges[ei] = TraceEdge {
        from, to, path,
        label: text::safe(&edge.display_label(glyphs)),
        ..TraceEdge::default()
    };
}

fn paint_label(canvas: &mut Canvas, edge: &mut TraceEdge, x: usize, y: usize, text: &str) {
    canvas.label((x, y), text, Role::Edge);
    edge.labels.push((x, y, text::width(text)));
}

fn record_symbol(trace: &mut Trace, head: EdgeHead, mark: &str) {
    let meaning = match head {
        EdgeHead::OpenDiamond => "aggregation",
        EdgeHead::FilledDiamond => "composition",
        EdgeHead::HollowTriangle => "generalization / realization",
        EdgeHead::Lollipop => "interface",
        EdgeHead::ErOnlyOne => "1",
        EdgeHead::ErZeroOrOne => "0..1",
        EdgeHead::ErOneOrMore => "1..*",
        EdgeHead::ErZeroOrMore => "0..*",
        EdgeHead::ErUnknown => "unknown",
        EdgeHead::Cross | EdgeHead::Arrow => return,
    };
    let entry = format!("{mark} {meaning}");
    if !trace.symbols.contains(&entry) {
        trace.symbols.push(entry);
    }
}

fn finish_canvas(canvas: Canvas, glyphs: &DiagramGlyphs, trace: &mut Trace) -> Vec<Vec<Span>> {
    let (rows, removed) = canvas.finish_with_offset(glyphs, &glyphs.box_draw.dash_h);
    trace.edges.retain(|edge| !edge.path.is_empty());
    trace.shift_rows(-(removed as isize));
    rows
}

/// Try placing `[N]` directly onto a wire's horizontal elbow or right next to its vertical gutter trunk.
/// Return the actual painted position, including beside-the-wire fallback badges.
fn try_place_skip_badge(
    canvas: &mut Canvas,
    badge: &str,
    points: &[Point],
    side_is_right: bool,
    lane_x: usize,
    inline_only: bool,
) -> Option<Point> {
    let bw = text::width(badge);
    if bw == 0 || points.len() < 4 {
        return None;
    }

    // Helper: try placing `badge` on a horizontal segment (x0..=x1, y) avoiding corners and vertical crossings.
    let try_horiz = |canvas: &mut Canvas, a: Point, b: Point| -> Option<Point> {
        if a.1 != b.1 || a.0.abs_diff(b.0) < bw + 2 {
            return None;
        }
        let y = a.1;
        let margin = 1 + usize::from(inline_only);
        let lo = a.0.min(b.0) + margin;
        let hi = a.0.max(b.0).saturating_sub(margin - 1);
        if hi < lo + bw {
            return None;
        }
        let mid = (lo + hi).saturating_sub(bw) / 2;
        // Search outward from midpoint for a clean horizontal-only wire span of length `bw`.
        let mut candidates: Vec<usize> = (lo..=hi - bw).collect();
        candidates.sort_by_key(|&x| x.abs_diff(mid));
        for sx in candidates {
            let clean = (sx..sx + bw).all(|x| {
                canvas.get((x, y)).is_some_and(|c| {
                    c.text.is_empty()
                        && !c.continuation
                        && (c.edges & (2 | 8)) != 0
                        && (c.edges & (1 | 4)) == 0
                })
            });
            if clean {
                canvas.label((sx, y), badge, Role::Edge);
                return Some((sx, y));
            }
        }
        None
    };

    // Tier 1: exit horizontal elbow `points[1] -> points[2]`.
    if let Some(pt) = try_horiz(canvas, points[1], points[2]) {
        return Some(pt);
    }
    // Tier 2: entry horizontal elbow `points[3] -> points[4]` (when 6-point route).
    if points.len() >= 5 && let Some(pt) = try_horiz(canvas, points[3], points[4]) {
        return Some(pt);
    }
    if inline_only {
        return None;
    }

    // Tier 3: right beside the vertical gutter run `points[2] -> points[3]` in empty cells!
    let (v_lo, v_hi) = (points[2].1.min(points[3].1), points[2].1.max(points[3].1));
    if v_hi > v_lo + 1 {
        let bx = if side_is_right {
            Some(lane_x + 1)
        } else {
            lane_x.checked_sub(bw)
        };
        if let Some(bx) = bx {
            let mid_y = (v_lo + v_hi) / 2;
            let mut ys: Vec<usize> = (v_lo + 1..v_hi).collect();
            ys.sort_by_key(|&y| y.abs_diff(mid_y));
            for y in ys {
                let clean = (bx..bx + bw).all(|x| {
                    canvas
                        .get((x, y))
                        .is_some_and(|c| c.text.is_empty() && c.edges == 0 && !c.continuation)
                });
                if clean {
                    canvas.label((bx, y), badge, Role::Edge);
                    return Some((bx, y));
                }
            }
        }
    }

    // Tier 4: relax Tier 1/2 to allow placing immediately adjacent to a corner (`lo = min + 1`, `hi = max`).
    for seg in points.windows(2) {
        let (a, b) = (seg[0], seg[1]);
        if a.1 == b.1 && a.0.abs_diff(b.0) >= bw {
            let y = a.1;
            let lo = a.0.min(b.0);
            let hi = a.0.max(b.0);
            for sx in (lo + 1)..=hi.saturating_sub(bw) {
                let clean = (sx..sx + bw).all(|x| {
                    canvas
                        .get((x, y))
                        .is_some_and(|c| c.text.is_empty() && !c.continuation)
                });
                if clean {
                    canvas.label((sx, y), badge, Role::Edge);
                    return Some((sx, y));
                }
            }
        }
    }
    None
}

impl Graph {
    pub(in crate::diagram) fn draw(
        &self,
        limit: usize,
        glyphs: &DiagramGlyphs,
    ) -> Result<Diagram, String> {
        // Unified 2D compound planner first! It natively handles:
        // - flat & arbitrarily nested subgraphs (rounded + dashed concurrent regions)
        // - cyclic dependencies between subgraphs (Tarjan SCC + model-order feedback)
        // - subgraph boundary endpoints (`App --> L3`, `SG1 --> SG2`, `[*] --> Online`)
        // - collapsed & empty subgraphs
        // - horizontal `direction LR`/`RL` subgraphs inside `TD`/`BT`
        // - wide-rank balanced shelf splitting (`8 -> 4 + 4`)
        // - dual-side spaced interval-reused gutters + committed on-wire `[N]` badges!
        let mut diagram = match self.draw_layout(limit, glyphs) {
            Ok(rows) => rows,
            Err(_) => {
                // Only fall back to scoped GroupLayout if unified 2D fails completely and we have subgraphs.
                if !self.subgraphs.is_empty() {
                    let groups = GroupLayout::new(self);
                    Diagram::plain(groups.draw_scope(None, self.direction, limit, glyphs)?)
                } else if limit >= 12 {
                    Diagram::plain(self.draw_outline(limit, glyphs))
                } else {
                    return Err("diagram too narrow".into());
                }
            }
        };

        let before = diagram.rows.len();
        diagram.rows = bounded_rows(diagram.rows, limit, &glyphs.punct.fallback_char);
        // Defensive rewrapping can invalidate hit coordinates on malformed input.
        if diagram.rows.len() != before {
            diagram.trace = None;
        }
        Ok(diagram)
    }

    // Keep original edge indices while painting. Each layout pass records geometry
    // only after it has chosen a concrete route. Invisible edges have no path.
    fn start_trace(
        &self,
        proj: &CanvasProjection,
        glyphs: &DiagramGlyphs,
        rect: impl Fn(usize) -> Option<(usize, usize, usize, usize)>,
    ) -> Trace {
        let nodes = (0..self.nodes.len()).map(|i| {
            let group = proj.boundary_of[i].is_some();
            if !group && !proj.visible_box[i] {
                return TraceNode::default();
            }
            let Some((x, right, y, bottom)) = rect(i) else {
                return TraceNode::default();
            };
            TraceNode {
                x, y,
                width: right.saturating_sub(x) + 1,
                height: bottom.saturating_sub(y) + 1,
                name: text::safe(&self.endpoint_title(proj, i, glyphs)),
                group,
            }
        }).collect();
        let mut trace = Trace {
            nodes,
            edges: vec![TraceEdge::default(); self.edges.len()],
            ..Trace::default()
        };
        let bx = &glyphs.box_draw;
        if self.subgraphs.iter().any(|sg| sg.collapsed && sg.boundary.is_some_and(|i| proj.visible_box[i])) {
            trace.symbols.push(format!("{}{}{} collapsed", bx.dbl_tl, bx.dbl_h, bx.dbl_tr));
        }
        if self.subgraphs.iter().enumerate().any(|(i, sg)| sg.region && proj.expanded_sg[i]) {
            trace.symbols.push(format!("{}{} parallel region", bx.dash_h, bx.dash_h));
        }
        trace
    }

    fn layers_for(&self, direction: Direction) -> Vec<Vec<usize>> {
        let proj = CanvasProjection::build(self);
        let members: Vec<usize> = (0..self.nodes.len())
            .filter(|&n| proj.visible_box[n])
            .collect();
        let mut layers = rank_local_nodes(self, &proj, &members, direction);
        if direction.reverse() {
            layers.reverse();
        }
        layers
    }

    fn place_notes(&self, proj: &CanvasProjection, layers: &mut [Vec<usize>]) {
        for &(ei, _, _) in &proj.edges {
            let edge = &self.edges[ei];
            let Some((note, target)) = edge.note_and_target() else {
                continue;
            };
            let note = proj.projected[note];
            let target = proj.projected[target];
            if !proj.visible_box[note] || !proj.visible_box[target] {
                continue;
            }
            for layer in layers.iter_mut() {
                let Some(pos) = layer.iter().position(|&node| node == note) else {
                    continue;
                };
                layer.remove(pos);
                if let Some(tpos) = layer.iter().position(|&node| node == target) {
                    layer.insert(
                        tpos + usize::from(matches!(edge.attachment, Some(NoteSide::Right))),
                        note,
                    );
                } else {
                    layer.insert(pos, note);
                }
                break;
            }
        }
    }

    fn compute_base_layers(
        &self,
        proj: &CanvasProjection,
        direction: Direction,
        allow_horiz_bands: bool,
    ) -> (Vec<Vec<usize>>, Vec<Band>, HashSet<usize>) {
        let has_expanded_sg = proj.expanded_sg.iter().any(|&e| e);
        let (mut layers, bands, horiz_ranks) = if has_expanded_sg {
            layered_compound(self, proj, direction, allow_horiz_bands)
        } else {
            let members: Vec<usize> = (0..self.nodes.len())
                .filter(|&n| proj.visible_box[n])
                .collect();
            let mut l = rank_local_nodes(self, proj, &members, direction);
            if direction.reverse() {
                l.reverse();
            }
            (l, Vec::new(), HashSet::new())
        };
        if !layers.is_empty() {
            order_layers_v2(self, proj, &mut layers, &horiz_ranks);
            self.place_notes(proj, &mut layers);
        }
        (layers, bands, horiz_ranks)
    }

    fn draw_layout(
        &self,
        limit: usize,
        glyphs: &DiagramGlyphs,
    ) -> Result<Diagram, String> {
        let mut last_err = String::new();
        let proj = CanvasProjection::build(self);
        let has_expanded_subgraphs = proj.expanded_sg.iter().any(|&e| e);

        if self.direction.horizontal() && !has_expanded_subgraphs {
            match self.draw_horizontal(&proj, self.direction, limit, glyphs) {
                Ok(rows) => return Ok(rows),
                Err(err) => last_err = err,
            }
        }

        let vertical = match self.direction {
            Direction::Right => Direction::Down,
            Direction::Left => Direction::Up,
            other => other,
        };
        let has_labels = self.edges.iter().any(Edge::has_label);

        // Cache layered_compound + crossing minimization across compaction retries!
        let mut cache_horiz_true: Option<(Vec<Vec<usize>>, Vec<Band>, HashSet<usize>)> = None;
        let mut cache_horiz_false: Option<(Vec<Vec<usize>>, Vec<Band>, HashSet<usize>)> = None;

        // Progressive compaction ladder:
        // (node_wrap, edge_wrap, cross_gap, box_pad, use_legend, gutter_stride, allow_shelves, allow_horiz_bands)
        let attempts: &[(Option<usize>, Option<usize>, usize, usize, bool, usize, bool, bool)] = &[
            (None, None, 4, 4, false, 2, false, true),
            (Some(32), Some(28), 3, 4, false, 2, false, true),
            (Some(24), Some(22), 2, 4, false, 2, true, true),
            (Some(20), Some(20), 2, 4, false, 2, true, false),
            (Some(18), Some(18), 2, 2, false, 2, true, false),
            (Some(24), None, 2, 4, true, 2, true, true),
            (Some(18), None, 2, 2, true, 2, true, false),
            (Some(14), None, 2, 2, true, 2, true, false),
            (Some(12), None, 1, 2, true, 2, true, false),
            (Some(10), None, 1, 2, true, 2, true, false),
            (Some(14), None, 1, 2, true, 1, true, false),
            (Some(10), None, 1, 2, true, 1, true, false),
        ];

        for &(node_wrap, edge_wrap, cross_gap, box_pad, legend, gutter_stride, allow_shelves, allow_horiz_bands) in
            attempts
        {
            if legend && !has_labels {
                continue;
            }
            let base = if allow_horiz_bands || !has_expanded_subgraphs {
                cache_horiz_true.get_or_insert_with(|| {
                    self.compute_base_layers(&proj, vertical, true)
                })
            } else {
                cache_horiz_false.get_or_insert_with(|| {
                    self.compute_base_layers(&proj, vertical, false)
                })
            };
            match self.draw_vertical_v2(
                &proj,
                base,
                limit,
                node_wrap,
                edge_wrap,
                cross_gap,
                box_pad,
                legend,
                gutter_stride,
                allow_shelves,
                glyphs,
            ) {
                Ok(rows) => return Ok(rows),
                Err(err) => last_err = err,
            }
        }
        if !has_expanded_subgraphs && limit >= 12 {
            return Ok(Diagram::plain(self.draw_outline(limit, glyphs)));
        }
        Err(last_err)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_vertical_v2(
        &self,
        proj: &CanvasProjection,
        base: &(Vec<Vec<usize>>, Vec<Band>, HashSet<usize>),
        limit: usize,
        node_wrap: Option<usize>,
        edge_wrap: Option<usize>,
        cross_gap: usize,
        box_pad: usize,
        use_legend: bool,
        gutter_stride: usize,
        allow_shelves: bool,
        glyphs: &DiagramGlyphs,
    ) -> Result<Diagram, String> {
        let (mut layers, mut bands, mut horiz_ranks) = base.clone();
        if layers.is_empty() {
            return Err("empty layout".into());
        }

        let is_special_head = |h: Option<EdgeHead>| -> bool {
            matches!(
                h,
                Some(
                    EdgeHead::HollowTriangle
                        | EdgeHead::FilledDiamond
                        | EdgeHead::OpenDiamond
                        | EdgeHead::Cross
                        | EdgeHead::Lollipop
                        | EdgeHead::ErOnlyOne
                        | EdgeHead::ErZeroOrOne
                        | EdgeHead::ErOneOrMore
                        | EdgeHead::ErZeroOrMore
                        | EdgeHead::ErUnknown
                )
            )
        };

        // Compute wrapped labels & node box sizes.
        let labels: Vec<Vec<String>> = self
            .nodes
            .iter()
            .map(|node| wrap_lines(&node.labels(glyphs), node_wrap))
            .collect();
        let mut sizes: Vec<(usize, usize)> = labels
            .iter()
            .map(|lines| {
                let width = lines.iter().map(|l| text::width(l)).max().unwrap_or(0);
                (width.max(1) + box_pad, lines.len() + 2)
            })
            .collect();

        // Pre-widen narrow boxes so parallel vertical pairs (`A --> B` x4) and multi-cell
        // ER/Class cardinality markers (`}○`, `}│`) NEVER collapse or overwrite adjacent ports!
        let mut prelim_rank = vec![usize::MAX; self.nodes.len()];
        for (r, layer) in layers.iter().enumerate() {
            for &n in layer {
                prelim_rank[n] = r;
            }
        }
        let mut prelim_pair_totals: HashMap<(usize, usize), usize> = HashMap::new();
        let mut prelim_special_side: HashMap<(usize, bool), (usize, usize)> = HashMap::new();
        for &(ei, from, to) in &proj.edges {
            let e = &self.edges[ei];
            if e.stroke == Stroke::Invisible || from == to {
                continue;
            }
            let key = (from.min(to), from.max(to));
            *prelim_pair_totals.entry(key).or_default() += 1;

            let rf = prelim_rank[from];
            let rt = prelim_rank[to];
            let adj_up = rf < layers.len() && rt < layers.len() && rf == rt + 1;
            let from_bot = !adj_up;
            let to_bot = adj_up;
            if proj.visible_box[from] && e.start.is_some() {
                let start_dir = if from_bot { ArrowDir::Up } else { ArrowDir::Down };
                let mw = text::width(&e.start.unwrap().canvas_glyph(start_dir, true, glyphs));
                let entry = prelim_special_side.entry((from, from_bot)).or_insert((0, 1));
                entry.0 += 1;
                entry.1 = entry.1.max(mw);
            }
            if proj.visible_box[to] && is_special_head(e.end) {
                let end_dir = if to_bot { ArrowDir::Up } else { ArrowDir::Down };
                let mw = text::width(&e.end.unwrap().canvas_glyph(end_dir, false, glyphs));
                let entry = prelim_special_side.entry((to, to_bot)).or_insert((0, 1));
                entry.0 += 1;
                entry.1 = entry.1.max(mw);
            }
        }
        for ((u, v), p) in prelim_pair_totals {
            if p >= 2 {
                let needed = p * 2 + 1;
                if proj.visible_box[u] {
                    sizes[u].0 = sizes[u].0.max(needed);
                }
                if proj.visible_box[v] {
                    sizes[v].0 = sizes[v].0.max(needed);
                }
            }
        }
        for ((node, _), (count, max_mw)) in prelim_special_side {
            if count >= 2 {
                let step = max_mw + 1;
                let needed = (count - 1) * step + max_mw + 2;
                sizes[node].0 = sizes[node].0.max(needed);
            }
        }

        // Self-loop padding on right side of a node OR expanded subgraph boundary.
        let mut self_loops_on: Vec<Vec<usize>> = vec![Vec::new(); self.nodes.len()];
        for &(ei, from, to) in &proj.edges {
            if self.edges[ei].stroke != Stroke::Invisible
                && from == to
                && (proj.visible_box[from] || proj.boundary_of[from].is_some())
            {
                self_loops_on[from].push(ei);
            }
        }
        let mut self_loop_labels: HashMap<usize, Vec<String>> = HashMap::new();
        let loop_wrap = edge_wrap.or(node_wrap);
        for &(ei, from, to) in &proj.edges {
            if self.edges[ei].stroke != Stroke::Invisible && from == to {
                let el = self.edges[ei].display_label(glyphs);
                if !el.is_empty() {
                    self_loop_labels.insert(ei, wrap_str(&el, loop_wrap));
                }
            }
        }
        let node_right_pad: Vec<usize> = (0..self.nodes.len())
            .map(|n| {
                let loops = &self_loops_on[n];
                if loops.is_empty() {
                    return 0;
                }
                let max_lbl_w = loops
                    .iter()
                    .filter_map(|ei| self_loop_labels.get(ei))
                    .flat_map(|ls| ls.iter())
                    .map(|l| text::width(l))
                    .max()
                    .unwrap_or(0);
                let wire_span = 3 + 2 * loops.len().saturating_sub(1);
                wire_span + if max_lbl_w > 0 { 2 + max_lbl_w } else { 0 }
            })
            .collect();
        let footprint_w: Vec<usize> = (0..self.nodes.len())
            .map(|n| sizes[n].0 + node_right_pad[n])
            .collect();

        let max_depth = bands.iter().map(|b| b.depth + 1).max().unwrap_or(0);
        // Reserve modest provisional room for frames + potential gutters when deciding shelf splits.
        if allow_shelves {
            let reserve = max_depth * 4 + 8;
            let avail_inner = limit.saturating_sub(reserve).max(20);
            split_wide_shelves(
                self,
                proj,
                &mut layers,
                &mut bands,
                &mut horiz_ranks,
                &footprint_w,
                cross_gap,
                avail_inner,
            );
        }

        // Map subgraph index -> band index, and visible node -> rank index.
        let mut band_of_sg: HashMap<usize, usize> = HashMap::new();
        let mut band_starts_at: Vec<Vec<usize>> = vec![Vec::new(); layers.len()];
        let mut band_ends_at: Vec<Vec<usize>> = vec![Vec::new(); layers.len()];
        for (bi, b) in bands.iter().enumerate() {
            band_of_sg.insert(b.group, bi);
            if b.start_rank < layers.len() && b.end_rank < layers.len() {
                band_starts_at[b.start_rank].push(bi);
                band_ends_at[b.end_rank].push(bi);
            }
        }
        for v in &mut band_starts_at {
            v.sort_by_key(|&bi| (bands[bi].depth, bands[bi].group));
        }
        for v in &mut band_ends_at {
            v.sort_by_key(|&bi| (std::cmp::Reverse(bands[bi].depth), bands[bi].group));
        }
        let has_bands = !bands.is_empty();

        let mut rank_of = vec![usize::MAX; self.nodes.len()];
        let mut pos_in_layer = vec![0_usize; self.nodes.len()];
        for (r, layer) in layers.iter().enumerate() {
            for (idx, &n) in layer.iter().enumerate() {
                rank_of[n] = r;
                pos_in_layer[n] = idx;
            }
        }

        // Helper: rank span `(start_rank, end_rank)` for any endpoint (visible node or expanded subgraph boundary).
        let endpoint_rank_span = |node: usize| -> Option<(usize, usize)> {
            if let Some(g) = proj.boundary_of[node] {
                let &bi = band_of_sg.get(&g)?;
                Some((bands[bi].start_rank, bands[bi].end_rank))
            } else if rank_of[node] < layers.len() {
                Some((rank_of[node], rank_of[node]))
            } else {
                None
            }
        };

        // Classify every projected edge.
        #[derive(Clone, Copy, Eq, PartialEq)]
        enum EdgeClass {
            SelfLoop,
            SameRankAdj,
            SameRankJump,
            AdjDown { gap: usize },
            AdjUp { gap: usize },
            SkipRight { rf: usize, rt: usize },
            BackLeft { rf: usize, rt: usize },
            Skip, // invisible or unroutable degenerate
        }

        let mut edge_class: Vec<EdgeClass> = Vec::with_capacity(proj.edges.len());
        let mut pair_totals: HashMap<(usize, usize), usize> = HashMap::new();
        for &(ei, from, to) in &proj.edges {
            if self.edges[ei].stroke == Stroke::Invisible {
                continue;
            }
            if from != to {
                let key = (from.min(to), from.max(to));
                *pair_totals.entry(key).or_default() += 1;
            }
        }

        for &(ei, from, to) in &proj.edges {
            if self.edges[ei].stroke == Stroke::Invisible {
                edge_class.push(EdgeClass::Skip);
                continue;
            }
            if from == to {
                edge_class.push(
                    if proj.visible_box[from] || proj.boundary_of[from].is_some() {
                        EdgeClass::SelfLoop
                    } else {
                        EdgeClass::Skip
                    },
                );
                continue;
            }
            let (Some((fs, fe)), Some((ts, te))) =
                (endpoint_rank_span(from), endpoint_rank_span(to))
            else {
                edge_class.push(EdgeClass::Skip);
                continue;
            };
            if fe < ts {
                // Downward edge: exits bottom (`fe`), enters top (`ts`).
                if ts == fe + 1 {
                    edge_class.push(EdgeClass::AdjDown { gap: fe });
                } else {
                    edge_class.push(EdgeClass::SkipRight { rf: fe, rt: ts });
                }
            } else if te < fs {
                // Upward edge:
                // If directly adjacent (`te + 1 == fs`), route straight up in `gap = te`!
                // Otherwise route cleanly via the LEFT exterior back-edge gutter (from bottom of `fe` up to top of `ts`)!
                if fs == te + 1 {
                    edge_class.push(EdgeClass::AdjUp { gap: te });
                } else {
                    edge_class.push(EdgeClass::BackLeft { rf: fe, rt: ts });
                }
            } else if fs == ts && fe == te && proj.visible_box[from] && proj.visible_box[to] {
                if pos_in_layer[from].abs_diff(pos_in_layer[to]) == 1 {
                    edge_class.push(EdgeClass::SameRankAdj);
                } else {
                    edge_class.push(EdgeClass::SameRankJump);
                }
            } else {
                // Ancestor <-> descendant boundary edge (e.g. subgraph frame to child inside it):
                // route via left gutter cleanly.
                edge_class.push(EdgeClass::BackLeft { rf: fe, rt: ts });
            }
        }

        // Build bundled skip/back trunks so multi-rank fan-out/fan-in stars (even across different
        // target/source ranks, e.g. `App --> L3, HLCache, Line` or shelf-split stars!) share ONE gutter lane!
        #[derive(Clone, Eq, Hash, PartialEq)]
        enum TrunkKey {
            RightFanOut(usize, u8, Option<EdgeHead>), // (from, stroke, start)
            RightFanIn(usize, u8, Option<EdgeHead>),  // (to, stroke, end)
            Single(usize),                            // proj_edge_idx
        }
        let stroke_code = |s: Stroke| -> u8 {
            match s {
                Stroke::Solid => 0,
                Stroke::Dashed => 1,
                Stroke::Thick => 2,
                Stroke::Invisible => 3,
            }
        };

        // Count unlabeled right-skip stars to decide fan-out vs fan-in bundling.
        let mut right_out_count: HashMap<(usize, u8, Option<EdgeHead>), usize> = HashMap::new();
        let mut right_in_count: HashMap<(usize, u8, Option<EdgeHead>), usize> = HashMap::new();
        for (pi, &(ei, from, to)) in proj.edges.iter().enumerate() {
            if let EdgeClass::SkipRight { .. } = edge_class[pi] {
                let e = &self.edges[ei];
                if !e.has_label() {
                    *right_out_count
                        .entry((from, stroke_code(e.stroke), e.start))
                        .or_default() += 1;
                    *right_in_count
                        .entry((to, stroke_code(e.stroke), e.end))
                        .or_default() += 1;
                }
            }
        }

        let mut right_trunk_id: HashMap<TrunkKey, usize> = HashMap::new();
        let mut right_intervals: Vec<(usize, usize, usize)> = Vec::new();
        let mut edge_right_trunk: Vec<Option<usize>> = vec![None; proj.edges.len()];

        let mut left_intervals: Vec<(usize, usize, usize)> = Vec::new();
        let mut edge_left_trunk: Vec<Option<usize>> = vec![None; proj.edges.len()];

        for (pi, &(ei, from, to)) in proj.edges.iter().enumerate() {
            let e = &self.edges[ei];
            match edge_class[pi] {
                EdgeClass::SkipRight { rf, rt } => {
                    let key = if !e.has_label() {
                        let k_out = (from, stroke_code(e.stroke), e.start);
                        let k_in = (to, stroke_code(e.stroke), e.end);
                        let c_out = right_out_count.get(&k_out).copied().unwrap_or(0);
                        let c_in = right_in_count.get(&k_in).copied().unwrap_or(0);
                        if c_out >= 2 && c_out >= c_in {
                            TrunkKey::RightFanOut(k_out.0, k_out.1, k_out.2)
                        } else if c_in >= 2 {
                            TrunkKey::RightFanIn(k_in.0, k_in.1, k_in.2)
                        } else {
                            TrunkKey::Single(pi)
                        }
                    } else {
                        TrunkKey::Single(pi)
                    };
                    let tid = *right_trunk_id.entry(key).or_insert_with(|| {
                        let id = right_intervals.len();
                        right_intervals.push((id, rf, rt));
                        id
                    });
                    // Expand trunk vertical interval to span all branches of this fan-out / fan-in star.
                    right_intervals[tid].1 = right_intervals[tid].1.min(rf);
                    right_intervals[tid].2 = right_intervals[tid].2.max(rt);
                    edge_right_trunk[pi] = Some(tid);
                }
                EdgeClass::BackLeft { rf, rt } => {
                    let tid = left_intervals.len();
                    let lo = rf.min(rt);
                    let hi = rf.max(rt);
                    left_intervals.push((tid, lo, hi));
                    edge_left_trunk[pi] = Some(tid);
                }
                _ => {}
            }
        }

        let (right_lane_of, right_lane_count) = assign_gutter_lanes(&right_intervals);
        let (left_lane_of, left_lane_count) = assign_gutter_lanes(&left_intervals);

        // Prepare edge display labels & pre-assign legend numbers (self-loops render directly beside
        // their loop wire and NEVER enter `pending_legend`!).
        let mut edge_display: Vec<Vec<String>> = vec![Vec::new(); proj.edges.len()];
        let mut pending_legend: Vec<(usize, String, String, String, String)> = Vec::new();
        let mut edge_skip_badge: Vec<Option<String>> = vec![None; proj.edges.len()];

        for (pi, &(ei, from, to)) in proj.edges.iter().enumerate() {
            if matches!(edge_class[pi], EdgeClass::Skip | EdgeClass::SelfLoop) {
                continue;
            }
            let edge_label = self.edges[ei].display_label(glyphs);
            if edge_label.is_empty() {
                continue;
            }
            let is_gutter = matches!(
                edge_class[pi],
                EdgeClass::SkipRight { .. } | EdgeClass::BackLeft { .. } | EdgeClass::SameRankJump
            );
            if is_gutter || (use_legend && text::width(&edge_label) > 10) {
                let idx = pending_legend.len();
                let badge = format!("[{}]", idx + 1);
                let from_t = self.endpoint_title(proj, from, glyphs);
                let to_t = self.endpoint_title(proj, to, glyphs);
                pending_legend.push((pi, badge.clone(), from_t, to_t, edge_label.replace('\n', " ")));
                if is_gutter {
                    edge_skip_badge[pi] = Some(badge);
                } else {
                    edge_display[pi] = vec![badge];
                }
            } else {
                edge_display[pi] = wrap_str(&edge_label, edge_wrap);
            }
        }

        // Compute per-pair horizontal gap needed for adjacent same-rank edges (e.g. `direction LR` bands!).
        let mut same_rank_gap: HashMap<(usize, usize), usize> = HashMap::new();
        for (pi, &(_, from, to)) in proj.edges.iter().enumerate() {
            if edge_class[pi] == EdgeClass::SameRankAdj {
                let r = rank_of[from];
                let lo_i = pos_in_layer[from].min(pos_in_layer[to]);
                let lbl_w = edge_display[pi]
                    .iter()
                    .map(|l| text::width(l))
                    .max()
                    .unwrap_or(0);
                let needed = (lbl_w + 4).max(5).max(cross_gap);
                let entry = same_rank_gap.entry((r, lo_i)).or_insert(cross_gap);
                *entry = (*entry).max(needed);
            }
        }
        let gap_after = |r: usize, idx: usize| -> usize {
            same_rank_gap.get(&(r, idx)).copied().unwrap_or(cross_gap)
        };

        // Reserve left gutter space (for left back-edge lanes + optional left badge margin).
        let left_badge_pad = if edge_skip_badge
            .iter()
            .enumerate()
            .any(|(pi, b)| b.is_some() && matches!(edge_class[pi], EdgeClass::BackLeft { .. }))
        {
            4
        } else {
            0
        };
        let left_gutter_w = if left_lane_count > 0 {
            left_badge_pad + 1 + left_lane_count * gutter_stride + 1
        } else {
            0
        };
        let frame_left_outer = left_gutter_w;
        let pad_left = if has_bands {
            frame_left_outer + max_depth * 2
        } else {
            left_gutter_w.max(1)
        };

        // Compute initial horizontal widths & x-placement.
        let layer_widths: Vec<usize> = layers
            .iter()
            .enumerate()
            .map(|(r, layer)| {
                if layer.is_empty() {
                    return 0;
                }
                let boxes: usize = layer.iter().map(|&n| footprint_w[n]).sum();
                let gaps: usize = (0..layer.len().saturating_sub(1))
                    .map(|i| gap_after(r, i))
                    .sum();
                boxes + gaps
            })
            .collect();
        let right_gutter_est = if right_lane_count > 0 {
            1 + right_lane_count * gutter_stride + 4
        } else {
            0
        };
        let title_min_inner = if has_bands {
            let max_title = bands
                .iter()
                .map(|b| text::width(&self.subgraphs[b.group].title.replace('\n', " / ")) + 4 + b.depth * 4)
                .max()
                .unwrap_or(0);
            let max_allowed = limit.saturating_sub(pad_left + max_depth * 2 + right_gutter_est + 2);
            max_title.min(max_allowed)
        } else {
            0
        };
        let cross_total = layer_widths
            .iter()
            .copied()
            .max()
            .unwrap_or(1)
            .max(title_min_inner);

        let mut xs = vec![0_usize; self.nodes.len()];
        for (r, layer) in layers.iter().enumerate() {
            let mut x = pad_left + cross_total.saturating_sub(layer_widths[r]) / 2;
            for (idx, &n) in layer.iter().enumerate() {
                xs[n] = x;
                x += footprint_w[n];
                if idx + 1 < layer.len() {
                    x += gap_after(r, idx);
                }
            }
        }

        // Barycenter coordinate refinement (respecting per-pair same-rank gaps).
        let mut upper_nb = vec![Vec::new(); self.nodes.len()];
        let mut lower_nb = vec![Vec::new(); self.nodes.len()];
        for &(_, from, to) in &proj.edges {
            if from != to && proj.visible_box[from] && proj.visible_box[to] {
                let rf = rank_of[from];
                let rt = rank_of[to];
                if rf < layers.len() && rt < layers.len() && rf != rt {
                    if rf < rt {
                        lower_nb[from].push(to);
                        upper_nb[to].push(from);
                    } else {
                        upper_nb[from].push(to);
                        lower_nb[to].push(from);
                    }
                }
            }
        }
        let canvas_right = pad_left + cross_total;
        let align_layer = |r: usize,
                           layer: &[usize],
                           xs: &mut [usize],
                           neighbors: &[Vec<usize>],
                           max_right: usize| {
            if layer.is_empty() || horiz_ranks.contains(&r) {
                return;
            }
            let targets: Vec<usize> = layer
                .iter()
                .map(|&n| {
                    let nb = &neighbors[n];
                    if nb.is_empty() {
                        xs[n]
                    } else {
                        let avg_center =
                            nb.iter().map(|&p| xs[p] + sizes[p].0 / 2).sum::<usize>() / nb.len();
                        avg_center.saturating_sub(sizes[n].0 / 2)
                    }
                })
                .collect();
            let mut placed = vec![0_usize; layer.len()];
            for i in 0..layer.len() {
                let min_x = if i == 0 {
                    pad_left
                } else {
                    placed[i - 1] + footprint_w[layer[i - 1]] + gap_after(r, i - 1)
                };
                placed[i] = targets[i].max(min_x);
            }
            let last_right = placed[layer.len() - 1] + footprint_w[layer[layer.len() - 1]];
            if last_right > max_right {
                let shift = last_right - max_right;
                let mut cur_max = max_right;
                for i in (0..layer.len()).rev() {
                    let w = footprint_w[layer[i]];
                    let desired = placed[i].saturating_sub(shift);
                    placed[i] = desired.min(cur_max.saturating_sub(w)).max(pad_left);
                    if i > 0 {
                        cur_max = placed[i].saturating_sub(gap_after(r, i - 1));
                    }
                }
            }
            for (i, &n) in layer.iter().enumerate() {
                xs[n] = placed[i];
            }
        };
        for _ in 0..2 {
            for r in 1..layers.len() {
                align_layer(r, &layers[r], &mut xs, &upper_nb, canvas_right);
            }
            for r in (0..layers.len().saturating_sub(1)).rev() {
                align_layer(r, &layers[r], &mut xs, &lower_nb, canvas_right);
            }
        }
        // Straighten 1-col parity jogs on 1-to-1 vertical edges (top-down AND bottom-up for root parents!).
        for r in 1..layers.len() {
            if horiz_ranks.contains(&r) {
                continue;
            }
            let layer = &layers[r];
            for (idx, &n) in layer.iter().enumerate() {
                if upper_nb[n].len() == 1 {
                    let p = upper_nb[n][0];
                    let pc = xs[p] + sizes[p].0 / 2;
                    let nc = xs[n] + sizes[n].0 / 2;
                    if pc.abs_diff(nc) == 1 {
                        let candidate = if pc > nc {
                            xs[n] + 1
                        } else {
                            xs[n].saturating_sub(1)
                        };
                        let left_ok = idx == 0
                            || candidate
                                >= xs[layer[idx - 1]]
                                    + footprint_w[layer[idx - 1]]
                                    + gap_after(r, idx - 1);
                        let right_ok = idx + 1 == layer.len()
                            || candidate + footprint_w[n] + gap_after(r, idx)
                                <= xs[layer[idx + 1]];
                        if left_ok
                            && right_ok
                            && candidate >= pad_left
                            && candidate + footprint_w[n] <= canvas_right
                        {
                            xs[n] = candidate;
                        }
                    }
                }
            }
        }
        for r in (0..layers.len().saturating_sub(1)).rev() {
            if horiz_ranks.contains(&r) {
                continue;
            }
            let layer = &layers[r];
            for (idx, &n) in layer.iter().enumerate() {
                if lower_nb[n].len() == 1 && upper_nb[n].len() != 1 {
                    let c = lower_nb[n][0];
                    let cc = xs[c] + sizes[c].0 / 2;
                    let nc = xs[n] + sizes[n].0 / 2;
                    if cc.abs_diff(nc) == 1 {
                        let candidate = if cc > nc {
                            xs[n] + 1
                        } else {
                            xs[n].saturating_sub(1)
                        };
                        let left_ok = idx == 0
                            || candidate
                                >= xs[layer[idx - 1]]
                                    + footprint_w[layer[idx - 1]]
                                    + gap_after(r, idx - 1);
                        let right_ok = idx + 1 == layer.len()
                            || candidate + footprint_w[n] + gap_after(r, idx)
                                <= xs[layer[idx + 1]];
                        if left_ok
                            && right_ok
                            && candidate >= pad_left
                            && candidate + footprint_w[n] <= canvas_right
                        {
                            xs[n] = candidate;
                        }
                    }
                }
            }
        }

        // Smart port allocator:
        // 1. Separates parallel edges between the same unordered node pair.
        // 2. Separates distinct/multi-cell markers (ER crow's-foot, Class diamonds/triangles) on the SAME box side!
        // 3. Plain-arrow fan-in/fan-out siblings keep the shared center port for crisp bus merging.
        let mut pair_seen: HashMap<(usize, usize), usize> = HashMap::new();
        let mut edge_pair_slot: Vec<(usize, usize)> = vec![(0, 1); proj.edges.len()];
        for (pi, &(ei, from, to)) in proj.edges.iter().enumerate() {
            if self.edges[ei].stroke != Stroke::Invisible && from != to {
                let key = (from.min(to), from.max(to));
                let idx = *pair_seen.entry(key).or_default();
                *pair_seen.get_mut(&key).unwrap() += 1;
                edge_pair_slot[pi] = (idx, pair_totals[&key]);
            }
        }

        // Collect per-(node, is_bottom_side) special-marker edges (non-Arrow / multi-cell heads or start-marked)
        // AND track max rendered marker width per side so multi-cell markers (e.g. `}○`, `}│`) NEVER overwrite each other!
        let mut side_special_ports: HashMap<(usize, bool), Vec<usize>> = HashMap::new();
        let mut side_special_max_w: HashMap<(usize, bool), usize> = HashMap::new();
        for (pi, &(ei, from, to)) in proj.edges.iter().enumerate() {
            let e = &self.edges[ei];
            if !proj.visible_box[from] && !proj.visible_box[to] {
                continue;
            }
            match edge_class[pi] {
                EdgeClass::AdjDown { .. } | EdgeClass::SkipRight { .. } => {
                    if proj.visible_box[from] && (is_special_head(e.start) || e.start.is_some()) {
                        side_special_ports.entry((from, true)).or_default().push(pi);
                        let mw = text::width(
                            &e.start.unwrap().canvas_glyph(ArrowDir::Up, true, glyphs),
                        );
                        let w = side_special_max_w.entry((from, true)).or_insert(1);
                        *w = (*w).max(mw);
                    }
                    if proj.visible_box[to] && is_special_head(e.end) {
                        side_special_ports.entry((to, false)).or_default().push(pi);
                        let mw = text::width(
                            &e.end.unwrap().canvas_glyph(ArrowDir::Down, false, glyphs),
                        );
                        let w = side_special_max_w.entry((to, false)).or_insert(1);
                        *w = (*w).max(mw);
                    }
                }
                EdgeClass::AdjUp { .. } => {
                    if proj.visible_box[from] && (is_special_head(e.start) || e.start.is_some()) {
                        side_special_ports.entry((from, false)).or_default().push(pi);
                        let mw = text::width(
                            &e.start.unwrap().canvas_glyph(ArrowDir::Down, true, glyphs),
                        );
                        let w = side_special_max_w.entry((from, false)).or_insert(1);
                        *w = (*w).max(mw);
                    }
                    if proj.visible_box[to] && is_special_head(e.end) {
                        side_special_ports.entry((to, true)).or_default().push(pi);
                        let mw = text::width(
                            &e.end.unwrap().canvas_glyph(ArrowDir::Up, false, glyphs),
                        );
                        let w = side_special_max_w.entry((to, true)).or_insert(1);
                        *w = (*w).max(mw);
                    }
                }
                EdgeClass::BackLeft { .. } => {
                    if proj.visible_box[from] && e.start.is_some() {
                        side_special_ports.entry((from, true)).or_default().push(pi);
                        let mw = text::width(
                            &e.start.unwrap().canvas_glyph(ArrowDir::Up, true, glyphs),
                        );
                        let w = side_special_max_w.entry((from, true)).or_insert(1);
                        *w = (*w).max(mw);
                    }
                    if proj.visible_box[to] && is_special_head(e.end) {
                        side_special_ports.entry((to, false)).or_default().push(pi);
                        let mw = text::width(
                            &e.end.unwrap().canvas_glyph(ArrowDir::Down, false, glyphs),
                        );
                        let w = side_special_max_w.entry((to, false)).or_insert(1);
                        *w = (*w).max(mw);
                    }
                }
                _ => {}
            }
        }
        // Sort special ports on each side by remote node's X center so wires don't cross!
        let node_center_x = |node: usize| -> usize {
            if proj.visible_box[node] {
                xs[node] + sizes[node].0 / 2
            } else {
                pad_left + cross_total / 2
            }
        };
        for (&(owner, _), list) in &mut side_special_ports {
            list.sort_by_key(|&pi| {
                let (_, from, to) = proj.edges[pi];
                let remote = if from == owner { to } else { from };
                (node_center_x(remote), pi)
            });
        }

        let mut has_plain_out = vec![false; self.nodes.len()];
        let mut has_marked_out = vec![false; self.nodes.len()];
        for (pi, &(ei, from, _)) in proj.edges.iter().enumerate() {
            if proj.visible_box[from]
                && matches!(
                    edge_class[pi],
                    EdgeClass::AdjDown { .. } | EdgeClass::SkipRight { .. }
                )
            {
                if self.edges[ei].start.is_some() {
                    has_marked_out[from] = true;
                } else {
                    has_plain_out[from] = true;
                }
            }
        }

        let mut used_frame_ports: HashMap<(usize, bool), Vec<usize>> = HashMap::new();
        let alloc_frame_x = |g: usize,
                             is_bottom: bool,
                             preferred_x: usize,
                             used: &mut HashMap<(usize, bool), Vec<usize>>|
         -> usize {
            let depth = bands[band_of_sg[&g]].depth;
            let lo = frame_left_outer + depth * 2 + 2;
            let hi = (canvas_right + max_depth.saturating_sub(depth) * 2)
                .saturating_sub(2)
                .max(lo);
            let target = preferred_x.clamp(lo, hi);
            let taken = used.entry((g, is_bottom)).or_default();
            let mut best = target;
            for delta in 0..=(hi - lo) {
                let cands = [target.saturating_add(delta), target.saturating_sub(delta)];
                if let Some(&x) = cands
                    .iter()
                    .find(|&&x| x >= lo && x <= hi && taken.iter().all(|&t| t.abs_diff(x) >= 2))
                {
                    best = x;
                    break;
                }
            }
            taken.push(best);
            best
        };

        let box_port_x = |node: usize,
                          is_bottom: bool,
                          pi: usize,
                          is_exit: bool,
                          slot: usize,
                          total: usize|
         -> usize {
            let w = sizes[node].0;
            // First check if this side has multiple distinct special markers (ER/Class).
            if let Some(list) = side_special_ports.get(&(node, is_bottom))
                && list.len() > 1
                && let Some(pos) = list.iter().position(|&p| p == pi)
            {
                let count = list.len();
                let max_mw = side_special_max_w
                    .get(&(node, is_bottom))
                    .copied()
                    .unwrap_or(1);
                let step = max_mw + 1;
                let span = (count - 1) * step + max_mw;
                let interior = w.saturating_sub(2);
                let start = if interior >= span {
                    xs[node] + 1 + (interior - span) / 2
                } else {
                    xs[node] + 1
                };
                return start + pos * step;
            }
            if total > 1 && w >= 4 {
                let interior = w - 2;
                let span = interior.min(total * 2 - 1);
                let start = xs[node] + (w - span) / 2;
                return if span <= 1 {
                    xs[node] + w / 2
                } else {
                    start + slot * (span - 1) / (total - 1)
                };
            }
            let base = xs[node] + w / 2;
            if is_exit
                && is_bottom
                && self.edges[proj.edges[pi].0].start.is_some()
                && has_plain_out[node]
                && has_marked_out[node]
            {
                let right_edge = xs[node] + w.saturating_sub(2);
                (base + 3).min(right_edge)
            } else {
                base
            }
        };

        // Precompute `(fx, tx)` port columns for every projected edge!
        let mut edge_fx = vec![0_usize; proj.edges.len()];
        let mut edge_tx = vec![0_usize; proj.edges.len()];
        let shared_parallel_x = |u: usize, v: usize, slot: usize, total: usize| -> Option<usize> {
            let lo = (xs[u] + 1).max(xs[v] + 1);
            let hi = (xs[u] + sizes[u].0.saturating_sub(2))
                .min(xs[v] + sizes[v].0.saturating_sub(2));
            if hi < lo || total <= 1 {
                return None;
            }
            let avail = hi - lo + 1;
            let span = avail.min(total * 2 - 1);
            let start = lo + (avail - span) / 2;
            Some(if span <= 1 {
                lo
            } else {
                start + slot * (span - 1) / (total - 1)
            })
        };
        for (pi, &(_, from, to)) in proj.edges.iter().enumerate() {
            let (slot, total) = edge_pair_slot[pi];
            match edge_class[pi] {
                EdgeClass::AdjDown { .. } => {
                    if total > 1
                        && proj.visible_box[from]
                        && proj.visible_box[to]
                        && let Some(sx) = shared_parallel_x(from, to, slot, total)
                    {
                        edge_fx[pi] = sx;
                        edge_tx[pi] = sx;
                    } else {
                        let pref_to = if proj.visible_box[to] {
                            box_port_x(to, false, pi, false, slot, total)
                        } else {
                            node_center_x(from)
                        };
                        let fx = if let Some(g) = proj.boundary_of[from] {
                            alloc_frame_x(g, true, pref_to, &mut used_frame_ports)
                        } else {
                            box_port_x(from, true, pi, true, slot, total)
                        };
                        let tx = if let Some(g) = proj.boundary_of[to] {
                            alloc_frame_x(g, false, fx, &mut used_frame_ports)
                        } else {
                            box_port_x(to, false, pi, false, slot, total)
                        };
                        edge_fx[pi] = fx;
                        edge_tx[pi] = tx;
                    }
                }
                EdgeClass::SkipRight { .. } | EdgeClass::BackLeft { .. } => {
                    let pref_to = if proj.visible_box[to] {
                        box_port_x(to, false, pi, false, slot, total)
                    } else {
                        node_center_x(from)
                    };
                    let fx = if let Some(g) = proj.boundary_of[from] {
                        alloc_frame_x(g, true, pref_to, &mut used_frame_ports)
                    } else {
                        box_port_x(from, true, pi, true, slot, total)
                    };
                    let tx = if let Some(g) = proj.boundary_of[to] {
                        alloc_frame_x(g, false, fx, &mut used_frame_ports)
                    } else {
                        box_port_x(to, false, pi, false, slot, total)
                    };
                    edge_fx[pi] = fx;
                    edge_tx[pi] = tx;
                }
                EdgeClass::AdjUp { .. } => {
                    if total > 1
                        && proj.visible_box[from]
                        && proj.visible_box[to]
                        && let Some(sx) = shared_parallel_x(from, to, slot, total)
                    {
                        edge_fx[pi] = sx;
                        edge_tx[pi] = sx;
                    } else {
                        let pref_to = if proj.visible_box[to] {
                            box_port_x(to, true, pi, false, slot, total)
                        } else {
                            node_center_x(from)
                        };
                        let fx = if let Some(g) = proj.boundary_of[from] {
                            alloc_frame_x(g, false, pref_to, &mut used_frame_ports)
                        } else {
                            box_port_x(from, false, pi, true, slot, total)
                        };
                        let tx = if let Some(g) = proj.boundary_of[to] {
                            alloc_frame_x(g, true, fx, &mut used_frame_ports)
                        } else {
                            box_port_x(to, true, pi, false, slot, total)
                        };
                        edge_fx[pi] = fx;
                        edge_tx[pi] = tx;
                    }
                }
                EdgeClass::SameRankJump => {
                    edge_fx[pi] = box_port_x(from, true, pi, true, slot, total);
                    edge_tx[pi] = box_port_x(to, true, pi, false, slot, total);
                }
                _ => {}
            }
        }
        // Prevent gutter entry/exit ports from colliding with opposite-direction ports on the same box side
        // (e.g., `D -->|recover| B` entering top of `Replica` colliding with `B -->|ack| A` leaving top!).
        let mut occupied_top_out: HashMap<usize, Vec<usize>> = HashMap::new();
        let mut occupied_bot_in: HashMap<usize, Vec<usize>> = HashMap::new();
        for (pi, &(_, from, to)) in proj.edges.iter().enumerate() {
            if matches!(edge_class[pi], EdgeClass::AdjUp { .. }) {
                if proj.visible_box[from] {
                    occupied_top_out.entry(from).or_default().push(edge_fx[pi]);
                }
                if proj.visible_box[to] {
                    occupied_bot_in.entry(to).or_default().push(edge_tx[pi]);
                }
            }
        }
        for (pi, &(_, from, to)) in proj.edges.iter().enumerate() {
            match edge_class[pi] {
                EdgeClass::BackLeft { .. } | EdgeClass::SkipRight { .. } => {
                    let is_left = matches!(edge_class[pi], EdgeClass::BackLeft { .. });
                    if proj.visible_box[to]
                        && let Some(used) = occupied_top_out.get(&to)
                        && used.contains(&edge_tx[pi])
                    {
                        let lo = xs[to] + 1;
                        let hi = xs[to] + sizes[to].0.saturating_sub(2);
                        let cand = if is_left {
                            (lo..=hi).find(|x| !used.contains(x))
                        } else {
                            (lo..=hi).rev().find(|x| !used.contains(x))
                        };
                        if let Some(nx) = cand {
                            edge_tx[pi] = nx;
                        }
                    }
                    if proj.visible_box[from]
                        && let Some(used) = occupied_bot_in.get(&from)
                        && used.contains(&edge_fx[pi])
                    {
                        let lo = xs[from] + 1;
                        let hi = xs[from] + sizes[from].0.saturating_sub(2);
                        let cand = if is_left {
                            (lo..=hi).find(|x| !used.contains(x))
                        } else {
                            (lo..=hi).rev().find(|x| !used.contains(x))
                        };
                        if let Some(nx) = cand {
                            edge_fx[pi] = nx;
                        }
                    }
                }
                _ => {}
            }
        }

        // First compute inline gap labels (avoiding unrelated vertical stems!) & widen `max_body_right`
        // BEFORE freezing `frame_right` and `right_gutter_base`!
        let num_gaps = layers.len().saturating_sub(1);
        let mut out_degree = vec![0_usize; self.nodes.len()];
        let mut in_degree = vec![0_usize; self.nodes.len()];
        for &(_, from, to) in &proj.edges {
            if from != to {
                out_degree[from] += 1;
                in_degree[to] += 1;
            }
        }
        // Record every vertical wire stem column crossing the lower (label) band of gap `g`.
        let mut gap_stems: Vec<Vec<(usize, usize, usize)>> = vec![Vec::new(); num_gaps];
        for (pi, &(_, from, to)) in proj.edges.iter().enumerate() {
            match edge_class[pi] {
                EdgeClass::AdjDown { gap } if gap < num_gaps => {
                    gap_stems[gap].push((edge_tx[pi], from, to));
                }
                EdgeClass::AdjUp { gap } if gap < num_gaps => {
                    gap_stems[gap].push((edge_fx[pi], from, to));
                }
                EdgeClass::SkipRight { rt, .. } | EdgeClass::BackLeft { rt, .. }
                    if rt > 0 && rt - 1 < num_gaps =>
                {
                    gap_stems[rt - 1].push((edge_tx[pi], from, to));
                }
                _ => {}
            }
        }

        let mut gap_labels: Vec<Vec<(usize, usize, Vec<String>)>> = vec![Vec::new(); num_gaps];
        for (pi, &(_, from, to)) in proj.edges.iter().enumerate() {
            if edge_display[pi].is_empty() {
                continue;
            }
            let gap_idx = match edge_class[pi] {
                EdgeClass::AdjDown { gap } | EdgeClass::AdjUp { gap } => gap,
                _ => continue,
            };
            if gap_idx >= num_gaps {
                continue;
            }
            let fx = edge_fx[pi];
            let tx = edge_tx[pi];
            let anchor_x = if in_degree[to] > 1 && out_degree[from] == 1 {
                fx
            } else {
                tx
            };
            gap_labels[gap_idx].push((pi, anchor_x, edge_display[pi].clone()));
        }

        let mut max_body_right = canvas_right;
        let mut gap_label_rects: Vec<Vec<(usize, usize, Vec<String>)>> = vec![Vec::new(); num_gaps];
        for g in 0..num_gaps {
            let mut items = std::mem::take(&mut gap_labels[g]);
            items.sort_by_key(|&(_, ax, _)| ax);
            // Store `(pi, lx, lines, min_left_bound)` so gentle pull-back never crosses an unrelated stem!
            let mut placed: Vec<(usize, usize, Vec<String>, usize)> =
                Vec::with_capacity(items.len());
            for (pi, ax, mut lines) in items {
                let (ei, from, to) = proj.edges[pi];
                let pair = (from.min(to), from.max(to));
                let own_x = match edge_class[pi] {
                    EdgeClass::AdjUp { .. } => edge_fx[pi],
                    _ => edge_tx[pi],
                };
                let left_wall = gap_stems[g]
                    .iter()
                    .filter(|&&(wx, f2, t2)| (f2.min(t2), f2.max(t2)) != pair && wx < own_x)
                    .map(|&(wx, _, _)| wx)
                    .max();
                let right_wall = gap_stems[g]
                    .iter()
                    .filter(|&&(wx, f2, t2)| (f2.min(t2), f2.max(t2)) != pair && wx > own_x)
                    .map(|&(wx, _, _)| wx)
                    .min();

                let wall_lo = left_wall.map_or(pad_left, |w| w + 1);
                let mut min_lx = wall_lo;
                if let Some((_, prev_x, prev_lines, _)) = placed.last() {
                    let prev_w = prev_lines.iter().map(|l| text::width(l)).max().unwrap_or(0);
                    min_lx = min_lx.max(prev_x + prev_w + 2);
                }

                let mut lw = lines.iter().map(|l| text::width(l)).max().unwrap_or(0);
                let lx = if let Some(rw) = right_wall {
                    let avail = rw.saturating_sub(min_lx);
                    if lw <= avail {
                        ax.saturating_sub(lw / 2).clamp(min_lx, rw - lw)
                    } else {
                        let raw_label = self.edges[ei].display_label(glyphs);
                        let mut fitted = false;
                        // Try clean word-wrap if spaces exist and corridor is reasonably wide.
                        if avail >= 8 && raw_label.contains(' ') {
                            let wrapped = wrap_str(&raw_label, Some(avail));
                            let ww = wrapped.iter().map(|l| text::width(l)).max().unwrap_or(0);
                            if wrapped.len() <= 3 && ww <= avail {
                                lines = wrapped;
                                lw = ww;
                                fitted = true;
                            }
                        }
                        if !fitted {
                            // Promote colliding inline label to a compact `[N]` legend badge so it NEVER cuts an unrelated wire!
                            let already_badge = pending_legend.iter().any(|&(p, _, _, _, _)| p == pi);
                            if !already_badge {
                                let idx = pending_legend.len();
                                let badge = format!("[{}]", idx + 1);
                                let bw = text::width(&badge);
                                if bw <= avail {
                                    let from_t = self.endpoint_title(proj, from, glyphs);
                                    let to_t = self.endpoint_title(proj, to, glyphs);
                                    pending_legend.push((
                                        pi,
                                        badge.clone(),
                                        from_t,
                                        to_t,
                                        raw_label.replace('\n', " "),
                                    ));
                                    edge_display[pi] = vec![badge.clone()];
                                    lines = vec![badge];
                                    lw = bw;
                                    fitted = true;
                                }
                            }
                        }
                        if !fitted {
                            return Err("inline edge label collides with unrelated vertical wire".into());
                        }
                        ax.saturating_sub(lw / 2).clamp(min_lx, rw - lw)
                    }
                } else {
                    ax.saturating_sub(lw / 2).max(min_lx)
                };
                placed.push((pi, lx, lines, wall_lo));
            }
            // Pull back gently if this gap overshoots available body budget while fitting inside it
            // AND never crossing any label's left unrelated-stem wall!
            let body_cap = limit.saturating_sub(max_depth * 2 + right_gutter_est + 1);
            if let Some((_, last_x, last_lines, _)) = placed.last() {
                let last_w = last_lines.iter().map(|l| text::width(l)).max().unwrap_or(0);
                if last_x + last_w > body_cap {
                    let total_lbl: usize = placed
                        .iter()
                        .map(|(_, _, ls, _)| ls.iter().map(|l| text::width(l)).max().unwrap_or(0))
                        .sum::<usize>()
                        + 2 * placed.len().saturating_sub(1);
                    if pad_left + total_lbl <= body_cap {
                        let mut cur = body_cap;
                        for (_, lx, ls, wall_lo) in placed.iter_mut().rev() {
                            let lw = ls.iter().map(|l| text::width(l)).max().unwrap_or(0);
                            if *lx + lw > cur {
                                *lx = cur.saturating_sub(lw).max(*wall_lo);
                            }
                            cur = lx.saturating_sub(2);
                        }
                    }
                }
            }
            for (_, lx, ls, _) in &placed {
                let lw = ls.iter().map(|l| text::width(l)).max().unwrap_or(0);
                max_body_right = max_body_right.max(lx + lw + 1);
            }
            gap_label_rects[g] = placed
                .into_iter()
                .map(|(pi, lx, ls, _)| (pi, lx, ls))
                .collect();
        }

        // Reserve horizontal space right of `frame_right_outer` for any self-loops on expanded subgraph boundaries!
        let boundary_loop_pad: usize = (0..self.nodes.len())
            .filter(|&n| proj.boundary_of[n].is_some() && !self_loops_on[n].is_empty())
            .map(|n| node_right_pad[n])
            .max()
            .unwrap_or(0);

        // NOW freeze frame_right and gutter lane columns using the TRUE `max_body_right`!
        let mut frame_right_outer = if has_bands {
            max_body_right + max_depth * 2 - 1
        } else {
            max_body_right
        };
        // Ensure every band's top border has a wire-free span wide enough for its title (avoiding
        // clipping short titles like "Server Lane" or "Deployment" when a wire bisects a narrow band).
        if has_bands {
            let right_gutter_needed = boundary_loop_pad
                + if right_lane_count > 0 {
                    2 + (right_lane_count - 1) * gutter_stride
                        + 1
                        + if edge_skip_badge.iter().enumerate().any(|(pi, b)| {
                            b.is_some() && matches!(edge_class[pi], EdgeClass::SkipRight { .. })
                        }) {
                            4
                        } else {
                            0
                        }
                } else {
                    1
                };
            let max_frame_right = limit.saturating_sub(right_gutter_needed);
            for b in &bands {
                let clean_title = self.subgraphs[b.group].title.replace('\n', " / ");
                let title_w = text::width(&clean_title) + 2;
                if title_w <= 2 {
                    continue;
                }
                let left = frame_left_outer + b.depth * 2;
                let right = frame_right_outer.saturating_sub(b.depth * 2);
                // Find columns where vertical wires cross this band's top border (entering `start_rank..=end_rank`
                // from above `start_rank`, OR rank-0 / start-rank BackLeft re-entry dropping from above `b`!).
                let mut crossing_xs: Vec<usize> = Vec::new();
                for (pi, &(_, from, to)) in proj.edges.iter().enumerate() {
                    let (Some((fs, fe)), Some((ts, te))) =
                        (endpoint_rank_span(from), endpoint_rank_span(to))
                    else {
                        continue;
                    };
                    // An edge crosses band `b`'s top border if one endpoint is strictly above `b.start_rank`
                    // and the other is inside `b` (and NOT terminating on `b`'s own outer boundary!),
                    // OR a `BackLeft` edge returns to `rt == b.start_rank` inside `b` from above `b`'s top border!
                    let from_above = fe < b.start_rank;
                    let to_inside = ts >= b.start_rank
                        && te <= b.end_rank
                        && proj.boundary_of[to] != Some(b.group);
                    let to_above = te < b.start_rank;
                    let from_inside = fs >= b.start_rank
                        && fe <= b.end_rank
                        && proj.boundary_of[from] != Some(b.group);
                    if from_above && to_inside {
                        crossing_xs.push(edge_tx[pi]);
                    } else if to_above && from_inside && matches!(edge_class[pi], EdgeClass::AdjUp { .. }) {
                        crossing_xs.push(edge_fx[pi]);
                    } else if let EdgeClass::BackLeft { rt, .. } = edge_class[pi]
                        && rt == b.start_rank
                        && to_inside
                    {
                        crossing_xs.push(edge_tx[pi]);
                    }
                }
                if crossing_xs.is_empty() {
                    continue;
                }
                crossing_xs.sort_unstable();
                crossing_xs.dedup();
                let inner_start = left + 2;
                let max_wire_x = *crossing_xs.last().unwrap();
                // Check if any existing segment left of `max_wire_x` already fits `title_w`.
                let mut best_seg = 0_usize;
                let mut prev = inner_start;
                for &wx in &crossing_xs {
                    if wx > prev {
                        best_seg = best_seg.max(wx - prev);
                    }
                    prev = (wx + 1).max(prev);
                }
                if right > prev {
                    best_seg = best_seg.max(right - prev);
                }
                if best_seg < title_w {
                    let needed_right = max_wire_x + 1 + title_w;
                    let needed_outer = needed_right + b.depth * 2;
                    if needed_outer <= max_frame_right {
                        frame_right_outer = frame_right_outer.max(needed_outer);
                    } else {
                        // Even at max_frame_right, check whether the title would be severely chopped.
                        let avail_outer = max_frame_right.max(frame_right_outer);
                        let avail_right = avail_outer.saturating_sub(b.depth * 2);
                        let max_possible = best_seg.max(avail_right.saturating_sub(max_wire_x + 1));
                        let min_legible = title_w.min(18);
                        if max_possible < min_legible && limit < 60 {
                            return Err("narrow pane chops subgraph title on crossing wire".into());
                        }
                        frame_right_outer = avail_outer;
                    }
                }
            }
        }
        let right_gutter_base = if has_bands {
            frame_right_outer + 2 + boundary_loop_pad
        } else {
            max_body_right + 1
        };
        let right_lane_x = |lane_idx: usize| -> usize { right_gutter_base + lane_idx * gutter_stride };
        // Left lanes expand outward leftward from `frame_left_outer - 2` so inner lanes stay closest to frames!
        let left_lane_x = |lane_idx: usize| -> usize {
            frame_left_outer
                .saturating_sub(2)
                .saturating_sub(lane_idx * gutter_stride)
        };

        // Allocate horizontal bus tracks in 3 strict vertical phases inside every gap (`0..num_gaps`)
        // plus top/bottom turnaround tracks:
        //   Phase 1: Top-anchored (UP stems ONLY: SkipRight exit, BackLeft exit, SameRankJump)
        //   Phase 2: Spanning (AdjDown, AdjUp — sorted so UP-stem feeders run before DOWN-stem receivers)
        //   Phase 3: Bottom-anchored (DOWN stems ONLY: SkipRight entry, BackLeft entry)
        // This guarantees `y_exit < y_entry` whenever columns coincide — ZERO false stem fusion!
        let mut gap_tracks: Vec<Vec<BusTrack>> = vec![Vec::new(); num_gaps];
        let mut top_tracks: Vec<BusTrack> = Vec::new();
        let mut bottom_tracks: Vec<BusTrack> = Vec::new();
        let mut edge_exit_track = vec![0_usize; proj.edges.len()];
        let mut edge_entry_track = vec![0_usize; proj.edges.len()];
        let mut edge_lane_col = vec![0_usize; proj.edges.len()];

        // Phase 1: Top-anchored exits & same-rank jumps.
        for (pi, &(ei, from, to)) in proj.edges.iter().enumerate() {
            let e = &self.edges[ei];
            let fx = edge_fx[pi];
            let tx = edge_tx[pi];
            match edge_class[pi] {
                EdgeClass::SameRankJump => {
                    let r = rank_of[from];
                    let lo = fx.min(tx);
                    let hi = fx.max(tx);
                    if r < num_gaps {
                        edge_exit_track[pi] = alloc_bus_track(
                            &mut gap_tracks[r],
                            from,
                            to,
                            e.stroke,
                            e.start,
                            e.end,
                            lo,
                            hi,
                            false,
                            false,
                            [Some(fx), Some(tx)],
                            None,
                        );
                    } else {
                        edge_exit_track[pi] = alloc_bus_track(
                            &mut bottom_tracks,
                            from,
                            to,
                            e.stroke,
                            e.start,
                            e.end,
                            lo,
                            hi,
                            false,
                            false,
                            [Some(fx), Some(tx)],
                            None,
                        );
                    }
                }
                EdgeClass::SkipRight { rf, .. } => {
                    let tid = edge_right_trunk[pi].unwrap();
                    let lane = right_lane_x(right_lane_of[&tid]);
                    edge_lane_col[pi] = lane;
                    if rf < num_gaps {
                        let lo = fx.min(lane);
                        let hi = fx.max(lane);
                        let allow_fo = !e.has_label() && e.start.is_none();
                        let allow_fi = !e.has_label() && !is_special_head(e.end);
                        edge_exit_track[pi] = alloc_bus_track(
                            &mut gap_tracks[rf],
                            from,
                            to,
                            e.stroke,
                            e.start,
                            e.end,
                            lo,
                            hi,
                            allow_fo,
                            allow_fi,
                            [Some(fx), None],
                            None,
                        );
                    }
                }
                EdgeClass::BackLeft { rf, .. } => {
                    let tid = edge_left_trunk[pi].unwrap();
                    let lane = left_lane_x(left_lane_of[&tid]);
                    edge_lane_col[pi] = lane;
                    let lo_ex = fx.min(lane);
                    let hi_ex = fx.max(lane);
                    if rf < num_gaps {
                        edge_exit_track[pi] = alloc_bus_track(
                            &mut gap_tracks[rf],
                            from,
                            to,
                            e.stroke,
                            e.start,
                            e.end,
                            lo_ex,
                            hi_ex,
                            false,
                            false,
                            [Some(fx), None],
                            None,
                        );
                    } else {
                        edge_exit_track[pi] = alloc_bus_track(
                            &mut bottom_tracks,
                            from,
                            to,
                            e.stroke,
                            e.start,
                            e.end,
                            lo_ex,
                            hi_ex,
                            false,
                            false,
                            [Some(fx), None],
                            None,
                        );
                    }
                }
                _ => {}
            }
        }

        // Phase 2: Spanning adjacent edges (`AdjDown`, `AdjUp`), ordered per gap so any edge whose
        // top-stem column matches another spanning edge's bottom-stem column gets an upper track!
        let mut phase2_by_gap: Vec<Vec<usize>> = vec![Vec::new(); num_gaps];
        for (pi, _) in proj.edges.iter().enumerate() {
            match edge_class[pi] {
                EdgeClass::AdjDown { gap } | EdgeClass::AdjUp { gap }
                    if edge_fx[pi] != edge_tx[pi] && gap < num_gaps =>
                {
                    phase2_by_gap[gap].push(pi);
                }
                _ => {}
            }
        }
        for g in 0..num_gaps {
            let edges_g = &mut phase2_by_gap[g];
            if edges_g.len() > 1 {
                let bot_cols: HashSet<usize> = edges_g
                    .iter()
                    .map(|&pi| match edge_class[pi] {
                        EdgeClass::AdjUp { .. } => edge_fx[pi],
                        _ => edge_tx[pi],
                    })
                    .collect();
                // Edges whose UP-stem column hits someone else's DOWN-stem column go FIRST!
                edges_g.sort_by_key(|&pi| {
                    let top_x = match edge_class[pi] {
                        EdgeClass::AdjUp { .. } => edge_tx[pi],
                        _ => edge_fx[pi],
                    };
                    (usize::from(!bot_cols.contains(&top_x)), pi)
                });
            }
            for &pi in edges_g.iter() {
                let (ei, from, to) = proj.edges[pi];
                let e = &self.edges[ei];
                let (_, total) = edge_pair_slot[pi];
                let fx = edge_fx[pi];
                let tx = edge_tx[pi];
                let lo = fx.min(tx);
                let hi = fx.max(tx);
                let allow_fo = total == 1 && !is_special_head(e.start) && e.start.is_none();
                let allow_fi = total == 1 && !is_special_head(e.end);
                let (top_x, bot_x) = match edge_class[pi] {
                    EdgeClass::AdjUp { .. } => (tx, fx),
                    _ => (fx, tx),
                };
                edge_exit_track[pi] = alloc_bus_track(
                    &mut gap_tracks[g],
                    from,
                    to,
                    e.stroke,
                    e.start,
                    e.end,
                    lo,
                    hi,
                    allow_fo,
                    allow_fi,
                    [Some(top_x), None],
                    Some(bot_x),
                );
            }
        }

        // Phase 3: Bottom-anchored entries (`SkipRight` entry, `BackLeft` entry).
        for (pi, &(ei, from, to)) in proj.edges.iter().enumerate() {
            let e = &self.edges[ei];
            let tx = edge_tx[pi];
            match edge_class[pi] {
                EdgeClass::SkipRight { rt, .. } => {
                    let lane = edge_lane_col[pi];
                    if rt > 0 && rt - 1 < num_gaps {
                        let g_to = rt - 1;
                        let lo = tx.min(lane);
                        let hi = tx.max(lane);
                        let allow_fo = !e.has_label() && e.start.is_none();
                        let allow_fi = !e.has_label() && !is_special_head(e.end);
                        edge_entry_track[pi] = alloc_bus_track(
                            &mut gap_tracks[g_to],
                            from,
                            to,
                            e.stroke,
                            e.start,
                            e.end,
                            lo,
                            hi,
                            allow_fo,
                            allow_fi,
                            [None, None],
                            Some(tx),
                        );
                    }
                }
                EdgeClass::BackLeft { rt, .. } => {
                    let lane = edge_lane_col[pi];
                    let lo_en = tx.min(lane);
                    let hi_en = tx.max(lane);
                    if rt > 0 && rt - 1 < num_gaps {
                        edge_entry_track[pi] = alloc_bus_track(
                            &mut gap_tracks[rt - 1],
                            from,
                            to,
                            e.stroke,
                            e.start,
                            e.end,
                            lo_en,
                            hi_en,
                            false,
                            false,
                            [None, None],
                            Some(tx),
                        );
                    } else {
                        edge_entry_track[pi] = alloc_bus_track(
                            &mut top_tracks,
                            from,
                            to,
                            e.stroke,
                            e.start,
                            e.end,
                            lo_en,
                            hi_en,
                            false,
                            false,
                            [None, None],
                            Some(tx),
                        );
                    }
                }
                _ => {}
            }
        }

        // Compute strict gap heights guaranteeing `from.1 < bus_y < to.1` (ZERO dangling stems,
        // ZERO arrow collisions, and ZERO zero-length collapsed boundary-to-boundary edges!).
        let mut gap_span = vec![1_usize; num_gaps];
        let mut gap_has_flush_adj = vec![false; num_gaps];
        let is_flush_top = |node: usize, g: usize| -> bool {
            if let Some(sg) = proj.boundary_of[node] {
                band_of_sg.get(&sg).copied() == band_ends_at[g].last().copied()
            } else {
                band_ends_at[g].is_empty()
            }
        };
        let is_flush_bot = |node: usize, g: usize| -> bool {
            if let Some(sg) = proj.boundary_of[node] {
                band_of_sg.get(&sg).copied() == band_starts_at[g + 1].first().copied()
            } else {
                band_starts_at[g + 1].is_empty()
            }
        };
        for (pi, &(ei, from, to)) in proj.edges.iter().enumerate() {
            match edge_class[pi] {
                EdgeClass::AdjDown { gap } if gap < num_gaps => {
                    gap_span[gap] = gap_span[gap].max(self.edges[ei].span);
                    if is_flush_top(from, gap) && is_flush_bot(to, gap) {
                        gap_has_flush_adj[gap] = true;
                    }
                }
                EdgeClass::AdjUp { gap } if gap < num_gaps => {
                    gap_span[gap] = gap_span[gap].max(self.edges[ei].span);
                    if is_flush_top(to, gap) && is_flush_bot(from, gap) {
                        gap_has_flush_adj[gap] = true;
                    }
                }
                _ => {}
            }
        }

        let mut gap_bus_rows = vec![0_usize; num_gaps];
        let mut gap_top_pad = vec![1_usize; num_gaps];
        let mut gap_heights = vec![3_usize; num_gaps];
        for g in 0..num_gaps {
            let bus_count = gap_tracks[g]
                .iter()
                .map(|t| t.track + 1)
                .max()
                .unwrap_or(0);
            gap_bus_rows[g] = bus_count;
            let max_lbl_lines = gap_label_rects[g]
                .iter()
                .map(|(_, _, ls)| ls.len())
                .max()
                .unwrap_or(0);
            let between_bands = !band_ends_at[g].is_empty() || !band_starts_at[g + 1].is_empty();
            // Always reserve 1 top clearance row (for exit stem / start markers like `}│`, `▲`, `󰚷`)
            // and 1 bottom clearance row (for entry arrows like `▼`, `○{`) whenever a bus OR inline label exists!
            let top_pad = if bus_count > 0 || max_lbl_lines > 0 { 1 } else { 0 };
            let bot_pad = if bus_count > 0 || max_lbl_lines > 0 { 1 } else { 0 };
            gap_top_pad[g] = top_pad;
            let lbl_h = max_lbl_lines;
            // Direct flush edges (e.g. `G --- H`, `G <--> H`, `G --- B`) need >= 3 rows so
            // undirected stems render visibly and bidirectional arrowheads never overwrite each other!
            let min_h = if between_bands && !gap_has_flush_adj[g] {
                1
            } else {
                3
            };
            let needed = top_pad + bus_count + lbl_h + bot_pad;
            gap_heights[g] = needed.max(min_h) + gap_span[g] - 1;
        }

        // Top and bottom turnaround margins for left-gutter back-edges touching rank 0 or the last rank.
        let top_bus_count = top_tracks.iter().map(|t| t.track + 1).max().unwrap_or(0);
        let top_margin = if top_bus_count > 0 {
            top_bus_count + 2 // bus rows + 1 vertical drop row before rank 0 / top frame
        } else {
            0
        };
        let bot_bus_count = bottom_tracks.iter().map(|t| t.track + 1).max().unwrap_or(0);
        let bottom_margin = if bot_bus_count > 0 {
            bot_bus_count + 2 // 1 exit stem row + bus rows + 1 bottom safety row
        } else {
            1
        };

        // Compute Y coordinates for every layer, gap, and nested subgraph band!
        // Reserve explicit top headroom above boxes for multi-line `SameRankAdj` labels so they
        // NEVER overwrite top subgraph borders or the horizontal wire itself!
        let mut max_box_of: Vec<usize> = Vec::with_capacity(layers.len());
        let mut same_lbl_headroom: Vec<usize> = Vec::with_capacity(layers.len());
        let mut layer_heights: Vec<usize> = Vec::with_capacity(layers.len());
        for (r, layer) in layers.iter().enumerate() {
            if layer.is_empty() {
                max_box_of.push(1);
                same_lbl_headroom.push(0);
                layer_heights.push(1);
                continue;
            }
            let max_box = layer
                .iter()
                .map(|&n| {
                    let loop_lines: usize = self_loops_on[n]
                        .iter()
                        .filter_map(|ei| self_loop_labels.get(ei))
                        .map(Vec::len)
                        .sum();
                    sizes[n].1.max(1 + loop_lines)
                })
                .max()
                .unwrap_or(3);
            let same_lbl_h = proj
                .edges
                .iter()
                .enumerate()
                .filter(|&(pi, &(_, from, _))| {
                    edge_class[pi] == EdgeClass::SameRankAdj && rank_of[from] == r
                })
                .map(|(pi, _)| edge_display[pi].len())
                .max()
                .unwrap_or(0);
            let wire_offset = max_box.saturating_sub(1) / 2;
            let headroom = same_lbl_h.saturating_sub(wire_offset);
            max_box_of.push(max_box);
            same_lbl_headroom.push(headroom);
            layer_heights.push(headroom + max_box);
        }
        // Ensure expanded subgraph boundaries with multi-line self-loops have tall enough frames!
        for n in 0..self.nodes.len() {
            if let Some(g) = proj.boundary_of[n]
                && !self_loops_on[n].is_empty()
                && let Some(&bi) = band_of_sg.get(&g)
            {
                let loop_lines: usize = self_loops_on[n]
                    .iter()
                    .filter_map(|ei| self_loop_labels.get(ei))
                    .map(Vec::len)
                    .sum();
                let b = &bands[bi];
                let inner_h: usize = (b.start_rank..=b.end_rank)
                    .map(|r| layer_heights[r])
                    .sum::<usize>()
                    + (b.start_rank..b.end_rank)
                        .map(|g_idx| gap_heights[g_idx])
                        .sum::<usize>()
                    + 4;
                if inner_h < loop_lines + 1 {
                    let extra = loop_lines + 1 - inner_h;
                    layer_heights[b.end_rank] += extra;
                    max_box_of[b.end_rank] += extra;
                }
            }
        }

        let mut ys = vec![0_usize; self.nodes.len()];
        let mut layer_top = vec![0_usize; layers.len()];
        let mut layer_bot = vec![0_usize; layers.len()];
        let mut cur_y = top_margin;
        let mut gap_start_y = vec![0_usize; num_gaps];
        let mut band_y: Vec<(usize, usize)> = vec![(0, 0); bands.len()];

        for (r, layer) in layers.iter().enumerate() {
            for &bi in &band_starts_at[r] {
                band_y[bi].0 = cur_y;
                cur_y += 2; // Top border + 1 row inner top margin.
            }
            layer_top[r] = cur_y;
            for &n in layer {
                ys[n] = cur_y + same_lbl_headroom[r] + (max_box_of[r] - sizes[n].1) / 2;
            }
            cur_y += layer_heights[r];
            layer_bot[r] = cur_y;
            for &bi in &band_ends_at[r] {
                cur_y += 1; // 1 row inner bottom margin.
                band_y[bi].1 = cur_y;
                cur_y += 1; // Bottom border row.
            }
            if r < num_gaps {
                gap_start_y[r] = cur_y;
                cur_y += gap_heights[r];
            }
        }
        let bottom_gutter_start_y = cur_y;

        // Compute total canvas dimensions (including right badge strip & boundary self-loops!).
        let right_badge_pad = if edge_skip_badge
            .iter()
            .enumerate()
            .any(|(pi, b)| b.is_some() && matches!(edge_class[pi], EdgeClass::SkipRight { .. }))
        {
            4
        } else {
            0
        };
        let skip_right = if right_lane_count > 0 {
            right_lane_x(right_lane_count - 1) + 1 + right_badge_pad
        } else {
            frame_right_outer + 1 + boundary_loop_pad
        };
        let cols = (frame_right_outer + 1 + boundary_loop_pad)
            .max(max_body_right)
            .max(skip_right);
        let rows = cur_y + bottom_margin;
        let mut canvas = Canvas::new(cols, rows, limit)?;

        // Helper: exact bounding rect `(left, right, top, bot)` (inclusive) for any endpoint.
        let endpoint_rect = |node: usize| -> (usize, usize, usize, usize) {
            if let Some(g) = proj.boundary_of[node] {
                let bi = band_of_sg[&g];
                let d = bands[bi].depth;
                (
                    frame_left_outer + d * 2,
                    frame_right_outer.saturating_sub(d * 2),
                    band_y[bi].0,
                    band_y[bi].1,
                )
            } else {
                (
                    xs[node],
                    xs[node] + sizes[node].0.saturating_sub(1),
                    ys[node],
                    ys[node] + sizes[node].1.saturating_sub(1),
                )
            }
        };

        let mut trace = self.start_trace(proj, glyphs, |i| {
            endpoint_rank_span(i).map(|_| endpoint_rect(i))
        });
        // 1. Paint all wires & record routed paths for badge placement.
        let mut loop_seen = vec![0_usize; self.nodes.len()];
        let mut routed_gutter_paths: Vec<(usize, Vec<Point>, bool, usize)> = Vec::new();
        let mut same_rank_labels: Vec<(usize, usize, usize, Vec<String>)> = Vec::new();

        for (pi, &(ei, from, to)) in proj.edges.iter().enumerate() {
            let edge = &self.edges[ei];
            if matches!(edge_class[pi], EdgeClass::Skip) {
                continue;
            }
            let (fl, fr, ft, fb) = endpoint_rect(from);
            let (tl, tr, tt, tb) = endpoint_rect(to);
            let fx = edge_fx[pi];
            let tx = edge_tx[pi];

            let (points, end_dir, start_dir) = match edge_class[pi] {
                EdgeClass::SelfLoop => {
                    let k = loop_seen[from];
                    loop_seen[from] += 1;
                    let right_anchor = if proj.boundary_of[from].is_some() {
                        frame_right_outer
                    } else {
                        fr
                    };
                    let begin = (fr + 1, ft + 1);
                    let return_y = fb.saturating_sub(1).max(ft + 2);
                    let outer = (right_anchor + 3 + k * 2).min(cols.saturating_sub(1));
                    (
                        vec![
                            begin,
                            (outer, begin.1),
                            (outer, return_y),
                            (fr + 1, return_y),
                        ],
                        ArrowDir::Left,
                        ArrowDir::Left,
                    )
                }
                EdgeClass::SameRankAdj => {
                    let right = fl < tl;
                    let from_pt = (if right { fr + 1 } else { fl.saturating_sub(1) }, (ft + fb) / 2);
                    let to_pt = (if right { tl.saturating_sub(1) } else { tr + 1 }, (tt + tb) / 2);
                    let mid_x = (from_pt.0 + to_pt.0) / 2;
                    if !edge_display[pi].is_empty() {
                        let lw = edge_display[pi]
                            .iter()
                            .map(|l| text::width(l))
                            .max()
                            .unwrap_or(0);
                        let lx = mid_x.saturating_sub(lw / 2).max(from_pt.0.min(to_pt.0) + 1);
                        let ly = from_pt.1.min(to_pt.1).saturating_sub(edge_display[pi].len());
                        same_rank_labels.push((ei, lx, ly, edge_display[pi].clone()));
                    }
                    let pts = if from_pt.1 == to_pt.1 {
                        vec![from_pt, to_pt]
                    } else {
                        vec![from_pt, (mid_x, from_pt.1), (mid_x, to_pt.1), to_pt]
                    };
                    (
                        pts,
                        if right { ArrowDir::Right } else { ArrowDir::Left },
                        if right { ArrowDir::Left } else { ArrowDir::Right },
                    )
                }
                EdgeClass::SameRankJump => {
                    let r = rank_of[from];
                    let from_pt = (fx, fb + 1);
                    let to_pt = (tx, tb + 1);
                    let bus_y = if r < num_gaps {
                        gap_start_y[r] + gap_top_pad[r] + edge_exit_track[pi]
                    } else {
                        bottom_gutter_start_y + 1 + edge_exit_track[pi]
                    };
                    let pts = vec![from_pt, (fx, bus_y), (tx, bus_y), to_pt];
                    if edge_skip_badge[pi].is_some() {
                        routed_gutter_paths.push((pi, pts.clone(), true, fx.max(tx)));
                    }
                    (pts, ArrowDir::Up, ArrowDir::Up)
                }
                EdgeClass::AdjDown { gap } => {
                    let from_pt = (fx, fb + 1);
                    let to_pt = (tx, tt.saturating_sub(1));
                    let pts = if fx == tx {
                        vec![from_pt, to_pt]
                    } else {
                        let bus_y = gap_start_y[gap] + gap_top_pad[gap] + edge_exit_track[pi];
                        vec![from_pt, (fx, bus_y), (tx, bus_y), to_pt]
                    };
                    (pts, ArrowDir::Down, ArrowDir::Up)
                }
                EdgeClass::AdjUp { gap } => {
                    let from_pt = (fx, ft.saturating_sub(1));
                    let to_pt = (tx, tb + 1);
                    let pts = if fx == tx {
                        vec![from_pt, to_pt]
                    } else {
                        let bus_y = gap_start_y[gap] + gap_top_pad[gap] + edge_exit_track[pi];
                        vec![from_pt, (fx, bus_y), (tx, bus_y), to_pt]
                    };
                    (pts, ArrowDir::Up, ArrowDir::Down)
                }
                EdgeClass::SkipRight { rf, rt } => {
                    let from_pt = (fx, fb + 1);
                    let to_pt = (tx, tt.saturating_sub(1));
                    let y1 = gap_start_y[rf] + gap_top_pad[rf] + edge_exit_track[pi];
                    let g_to = rt.saturating_sub(1);
                    let y2 = gap_start_y[g_to] + gap_top_pad[g_to] + edge_entry_track[pi];
                    let lane = edge_lane_col[pi].min(cols.saturating_sub(1));
                    let pts = vec![from_pt, (fx, y1), (lane, y1), (lane, y2), (tx, y2), to_pt];
                    if edge_skip_badge[pi].is_some() {
                        routed_gutter_paths.push((pi, pts.clone(), true, lane));
                    }
                    (pts, ArrowDir::Down, ArrowDir::Up)
                }
                EdgeClass::BackLeft { rf, rt } => {
                    let from_pt = (fx, fb + 1);
                    let to_pt = (tx, tt.saturating_sub(1));
                    let y1 = if rf < num_gaps {
                        gap_start_y[rf] + gap_top_pad[rf] + edge_exit_track[pi]
                    } else {
                        bottom_gutter_start_y + 1 + edge_exit_track[pi]
                    };
                    let y2 = if rt > 0 && rt - 1 < num_gaps {
                        let g_to = rt - 1;
                        gap_start_y[g_to] + gap_top_pad[g_to] + edge_entry_track[pi]
                    } else {
                        edge_entry_track[pi]
                    };
                    let lane = edge_lane_col[pi];
                    let pts = vec![from_pt, (fx, y1), (lane, y1), (lane, y2), (tx, y2), to_pt];
                    if edge_skip_badge[pi].is_some() {
                        routed_gutter_paths.push((pi, pts.clone(), false, lane));
                    }
                    (pts, ArrowDir::Down, ArrowDir::Up)
                }
                EdgeClass::Skip => continue,
            };

            paint_route(
                &mut canvas, &mut trace, edge, (ei, from, to),
                (points, start_dir, end_dir), glyphs,
            );
        }

        // 2. Draw node boxes on top of wires (Canvas::rectangle clears interiors!).
        for i in 0..self.nodes.len() {
            if !proj.visible_box[i] {
                continue;
            }
            canvas.rectangle(
                (xs[i], ys[i]),
                sizes[i].0,
                &labels[i],
                self.nodes[i].shape,
                glyphs,
            );
        }

        // 3. Draw nested subgraph frames (outer to inner, wire-safe titles!).
        for (bi, b) in bands.iter().enumerate() {
            let (top, bot) = band_y[bi];
            let left = frame_left_outer + b.depth * 2;
            let right = frame_right_outer.saturating_sub(b.depth * 2);
            canvas.subgraph_frame_styled(
                left,
                right,
                top,
                bot,
                &self.subgraphs[b.group].title,
                b.dashed,
                glyphs,
            );
        }

        // 4. Draw self-loop labels to the right of each loop's outermost wire (boxes AND expanded boundaries!).
        for n in 0..self.nodes.len() {
            let loops = &self_loops_on[n];
            if loops.is_empty() {
                continue;
            }
            let (_, fr, ft, fb) = endpoint_rect(n);
            let right_anchor = if proj.boundary_of[n].is_some() {
                frame_right_outer
            } else {
                fr
            };
            let outer_max = right_anchor + 3 + 2 * loops.len().saturating_sub(1);
            let lx = outer_max + 2;
            let total_lines: usize = loops
                .iter()
                .filter_map(|ei| self_loop_labels.get(ei))
                .map(Vec::len)
                .sum();
            let (min_y, max_end_y) = if proj.boundary_of[n].is_some() {
                (ft, fb + 1)
            } else if rank_of[n] < layers.len() {
                (layer_top[rank_of[n]], layer_bot[rank_of[n]])
            } else {
                (ft, rows)
            };
            let mut ly = ft + 1;
            if ly + total_lines > max_end_y {
                ly = max_end_y.saturating_sub(total_lines).max(min_y);
            }
            for &ei in loops {
                if let Some(ls) = self_loop_labels.get(&ei) {
                    for text_line in ls {
                        if ly < rows {
                            paint_label(&mut canvas, &mut trace.edges[ei], lx, ly, text_line);
                        }
                        ly += 1;
                    }
                }
            }
        }

        // 5. Draw same-rank inline edge labels.
        for (ei, lx, ly, lines) in same_rank_labels {
            for (li, text_line) in lines.iter().enumerate() {
                if ly + li < rows {
                    paint_label(&mut canvas, &mut trace.edges[ei], lx, ly + li, text_line);
                }
            }
        }

        // 6. Draw inter-layer inline edge labels cleanly below the bus zone.
        for g in 0..num_gaps {
            let label_top = gap_start_y[g] + gap_top_pad[g] + gap_bus_rows[g];
            for &(pi, lx, ref lines) in &gap_label_rects[g] {
                let ei = proj.edges[pi].0;
                for (li, text_line) in lines.iter().enumerate() {
                    let y = label_top + li;
                    if y < rows {
                        let lw = text::width(text_line);
                        let max_w = lines.iter().map(|l| text::width(l)).max().unwrap_or(lw);
                        let centered_x = lx + max_w.saturating_sub(lw) / 2;
                        paint_label(&mut canvas, &mut trace.edges[ei], centered_x, y, text_line);
                    }
                }
            }
        }

        // Reserve all fallback badges first. A short caption must never steal
        // the only available location for a neighbouring edge's badge.
        for (pi, pts, side_is_right, lane_x) in routed_gutter_paths {
            let Some(ref badge) = edge_skip_badge[pi] else { continue };
            let Some((x, y)) = try_place_skip_badge(
                &mut canvas, badge, &pts, side_is_right, lane_x, false,
            ) else {
                return Err("could not place all edge legend badges cleanly".into());
            };
            trace.edges[proj.edges[pi].0].labels.push((x, y, text::width(badge)));
        }

        let mut final_legend = Vec::new();
        for (pi, old_badge, from_t, to_t, label) in pending_legend {
            let edge = &mut trace.edges[proj.edges[pi].0];
            let Some(&(x, y, width)) = edge.labels.first() else {
                return Err("unpainted edge legend badge".into());
            };
            // Release only the ASCII badge, leaving the underlying wire mask
            // intact. Renumbering can only shrink the subsequent markers.
            for col in x..x + width {
                if let Some(cell) = canvas.cell((col, y)) {
                    cell.text.clear();
                }
            }
            edge.labels.clear();
            if edge_skip_badge[pi].is_some()
                && text::width(&label) <= 10
                && !edge.label.contains('\n')
                && !label.starts_with('[')
                && let Some((lx, ly)) = try_place_skip_badge(
                    &mut canvas, &label, &edge.path, false, 0, true,
                )
            {
                edge.labels.push((lx, ly, text::width(&label)));
                continue;
            }
            let number = final_legend.len() + 1;
            let badge = format!("[{number}]");
            debug_assert!(badge.len() <= old_badge.len());
            edge.number = Some(number);
            paint_label(&mut canvas, edge, x, y, &badge);
            final_legend.push((badge, from_t, to_t, label));
        }

        let mut out = finish_canvas(canvas, glyphs, &mut trace);
        if !final_legend.is_empty() {
            trace.legend = Some(out.len());
            out.push(Vec::new());
            out.push(vec![Span::styled("Edges", Role::Muted)]);
            let arrow = &glyphs.arrows.thin_right;
            for (badge, from_t, to_t, label) in final_legend {
                let prefix = format!(" {badge} ");
                let cont = " ".repeat(text::width(&prefix));
                let body = format!("{from_t} {arrow} {to_t}: {label}");
                let avail = limit.saturating_sub(text::width(&prefix)).max(8);
                for (i, line) in wrap_str(&body, Some(avail)).into_iter().enumerate() {
                    let mut row = Vec::new();
                    if i == 0 {
                        row.push(Span::styled(prefix.clone(), Role::Edge));
                    } else {
                        row.push(Span::styled(cont.clone(), Role::Muted));
                    }
                    row.push(Span::styled(line, Role::Muted));
                    out.push(row);
                }
            }
        }
        Ok(Diagram { rows: out, trace: Some(trace.into()) })
    }

    fn endpoint_title(&self, proj: &CanvasProjection, node: usize, glyphs: &DiagramGlyphs) -> String {
        if let Some(g) = proj.boundary_of[node] {
            self.subgraphs[g].title.replace('\n', " ")
        } else {
            self.nodes[node].display_title(glyphs).replace('\n', " ")
        }
    }

    fn draw_horizontal(
        &self,
        proj: &CanvasProjection,
        direction: Direction,
        limit: usize,
        glyphs: &DiagramGlyphs,
    ) -> Result<Diagram, String> {
        let members: Vec<usize> = (0..self.nodes.len())
            .filter(|&n| proj.visible_box[n])
            .collect();
        let mut layers = rank_local_nodes(self, proj, &members, direction);
        if direction.reverse() {
            layers.reverse();
        }
        order_layers_v2(self, proj, &mut layers, &HashSet::new());
        if layers.is_empty() {
            return Err("empty horizontal layout".into());
        }

        let mut rank_of = vec![usize::MAX; self.nodes.len()];
        for (r, layer) in layers.iter().enumerate() {
            for &n in layer {
                rank_of[n] = r;
            }
        }

        let mut pair_totals: HashMap<(usize, usize), usize> = HashMap::new();
        let mut self_loop_counts = vec![0_usize; self.nodes.len()];
        let mut has_skip_or_back = false;
        for &(ei, from, to) in &proj.edges {
            let e = &self.edges[ei];
            if e.stroke == Stroke::Invisible || !proj.visible_box[from] || !proj.visible_box[to] {
                continue;
            }
            if from == to {
                self_loop_counts[from] += 1;
                if self_loop_counts[from] > 1 {
                    return Err("multiple self-loops: use vertical layout".into());
                }
            } else {
                if rank_of[from].abs_diff(rank_of[to]) > 1 {
                    has_skip_or_back = true;
                }
                let key = (from.min(to), from.max(to));
                *pair_totals.entry(key).or_default() += 1;
            }
        }
        if has_skip_or_back {
            return Err("horizontal skip/back-edge: use vertical layout".into());
        }
        let max_parallel = pair_totals.values().copied().max().unwrap_or(1);
        if max_parallel > 2 || (max_parallel == 2 && layers.iter().any(|l| l.len() > 1)) {
            return Err("parallel edges: use vertical layout".into());
        }
        let labels: Vec<Vec<String>> = self.nodes.iter().map(|n| n.labels(glyphs)).collect();
        let edge_labels: Vec<String> = self.edges.iter().map(|e| e.display_label(glyphs)).collect();
        let sizes: Vec<_> = labels
            .iter()
            .map(|lines| {
                let width = lines.iter().map(|l| text::width(l)).max().unwrap_or(0);
                (width.max(1) + 4, lines.len() + 2)
            })
            .collect();
        let node_loop_pad: Vec<usize> = (0..self.nodes.len())
            .map(|n| {
                proj.edges
                    .iter()
                    .filter(|&&(ei, from, to)| {
                        self.edges[ei].stroke != Stroke::Invisible
                            && from == n
                            && to == n
                            && proj.visible_box[n]
                    })
                    .map(|&(ei, _, _)| {
                        let lw = edge_labels[ei]
                            .split('\n')
                            .map(text::width)
                            .max()
                            .unwrap_or(0);
                        3 + if lw > 0 { 2 + lw } else { 0 }
                    })
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        let label_width = proj
            .edges
            .iter()
            .filter(|&&(ei, from, to)| {
                self.edges[ei].stroke != Stroke::Invisible
                    && from != to
                    && proj.visible_box[from]
                    && proj.visible_box[to]
            })
            .map(|&(ei, _, _)| {
                edge_labels[ei]
                    .split('\n')
                    .map(text::width)
                    .max()
                    .unwrap_or(0)
            })
            .max()
            .unwrap_or(0);
        let max_label_lines = proj
            .edges
            .iter()
            .filter(|&&(ei, from, to)| {
                self.edges[ei].stroke != Stroke::Invisible
                    && proj.visible_box[from]
                    && proj.visible_box[to]
                    && !edge_labels[ei].is_empty()
            })
            .map(|&(ei, _, _)| edge_labels[ei].split('\n').count())
            .max()
            .unwrap_or(1);
        let span = proj
            .edges
            .iter()
            .filter(|&&(_, from, to)| proj.visible_box[from] && proj.visible_box[to])
            .map(|&(ei, _, _)| self.edges[ei].span)
            .max()
            .unwrap_or(1);
        let run_gap = (label_width + 4).max(6) + span - 1;
        let cross_gap = 3.max(max_label_lines + 1);
        let run_sizes: Vec<_> = layers
            .iter()
            .map(|layer| {
                layer
                    .iter()
                    .map(|&i| sizes[i].0 + node_loop_pad[i])
                    .max()
                    .unwrap_or(1)
            })
            .collect();
        let cross_sizes: Vec<_> = layers
            .iter()
            .map(|layer| {
                layer
                    .iter()
                    .map(|&i| {
                        let loop_lines = proj
                            .edges
                            .iter()
                            .filter(|&&(ei, from, to)| {
                                self.edges[ei].stroke != Stroke::Invisible
                                    && from == i
                                    && to == i
                                    && !edge_labels[ei].is_empty()
                            })
                            .map(|&(ei, _, _)| edge_labels[ei].split('\n').count())
                            .max()
                            .unwrap_or(0);
                        sizes[i].1.max(1 + loop_lines)
                    })
                    .sum::<usize>()
                    + cross_gap * layer.len().saturating_sub(1)
            })
            .collect();
        let run_total = run_sizes.iter().sum::<usize>() + run_gap * layers.len().saturating_sub(1);
        let cross_total = cross_sizes.iter().copied().max().unwrap_or(1);
        let top_margin = max_label_lines.max(2);
        let bottom_margin = if max_parallel == 2 {
            3 + max_label_lines
        } else {
            2
        };
        let cols = run_total + 4;
        let rows = cross_total + top_margin + bottom_margin;
        let mut canvas = Canvas::new(cols, rows, limit)?;
        let mut positions = vec![(0, 0); self.nodes.len()];
        let mut run = 1;
        for (rank, layer) in layers.iter().enumerate() {
            let mut cross = (cross_total - cross_sizes[rank]) / 2 + top_margin;
            for &i in layer {
                let (w, h) = sizes[i];
                positions[i] = (run + (run_sizes[rank] - w - node_loop_pad[i]) / 2, cross);
                cross += h + cross_gap;
            }
            run += run_sizes[rank] + run_gap;
        }
        let mut trace = self.start_trace(proj, glyphs, |i| {
            let (x, y) = positions[i];
            Some((x, x + sizes[i].0 - 1, y, y + sizes[i].1 - 1))
        });
        let mut pair_seen: HashMap<(usize, usize), usize> = HashMap::new();
        let mut pending_labels: Vec<(usize, usize, usize, Vec<String>)> = Vec::new();
        for &(ei, from, to) in &proj.edges {
            let edge = &self.edges[ei];
            if edge.stroke == Stroke::Invisible
                || !proj.visible_box[from]
                || !proj.visible_box[to]
            {
                continue;
            }
            let (x, y) = positions[from];
            let (w, h) = sizes[from];
            let (a, b) = positions[to];
            let (s, t) = sizes[to];
            let pair_idx = if from != to {
                let key = (from.min(to), from.max(to));
                let idx = *pair_seen.entry(key).or_default();
                *pair_seen.get_mut(&key).unwrap() += 1;
                idx
            } else {
                0
            };
            let label_lines: Vec<String> = if edge_labels[ei].is_empty() {
                Vec::new()
            } else {
                edge_labels[ei].split('\n').map(str::to_owned).collect()
            };
            let max_lw = label_lines
                .iter()
                .map(|l| text::width(l))
                .max()
                .unwrap_or(0);
            let (points, label_origin, end_dir, start_dir) = if from == to {
                let begin = (x + w, y + 1);
                let return_y = (y + h.saturating_sub(2)).max(y + 2);
                let outer = x + w + 2;
                (
                    vec![
                        begin,
                        (outer, begin.1),
                        (outer, return_y),
                        (x + w, return_y),
                    ],
                    (outer + 2, y + 1),
                    ArrowDir::Left,
                    ArrowDir::Left,
                )
            } else if x + w <= a || a + s <= x {
                let right = x < a;
                if pair_idx == 1 {
                    let bypass_y = (y + h).max(b + t) + 1;
                    let from_pt = (x + w / 2, y + h);
                    let to_pt = (a + s / 2, b + t);
                    let mid_x = (from_pt.0 + to_pt.0) / 2;
                    let lx = mid_x.saturating_sub(max_lw / 2).max(1);
                    (
                        vec![from_pt, (from_pt.0, bypass_y), (to_pt.0, bypass_y), to_pt],
                        (lx, bypass_y + 1),
                        ArrowDir::Up,
                        ArrowDir::Up,
                    )
                } else {
                    let from_pt = (
                        if right { x + w } else { x.saturating_sub(1) },
                        y + h / 2,
                    );
                    let to_pt = (
                        if right { a.saturating_sub(1) } else { a + s },
                        b + t / 2,
                    );
                    let mid = (from_pt.0 + to_pt.0) / 2;
                    let wire_y = from_pt.1.min(to_pt.1);
                    let ly = wire_y.saturating_sub(label_lines.len().max(1));
                    let left_x = from_pt.0.min(to_pt.0);
                    let lx = if left_x + 1 + max_lw <= from_pt.0.max(to_pt.0) {
                        left_x + 1
                    } else {
                        left_x
                    };
                    (
                        vec![from_pt, (mid, from_pt.1), (mid, to_pt.1), to_pt],
                        (lx, ly),
                        if right { ArrowDir::Right } else { ArrowDir::Left },
                        if right { ArrowDir::Left } else { ArrowDir::Right },
                    )
                }
            } else {
                let down = y < b;
                let from_pt = (
                    x + w / 2,
                    if down { y + h } else { y.saturating_sub(1) },
                );
                let to_pt = (
                    a + s / 2,
                    if down { b.saturating_sub(1) } else { b + t },
                );
                let mid = (from_pt.1 + to_pt.1) / 2;
                (
                    vec![from_pt, (from_pt.0, mid), (to_pt.0, mid), to_pt],
                    (from_pt.0.max(to_pt.0) + 1, mid),
                    if down { ArrowDir::Down } else { ArrowDir::Up },
                    if down { ArrowDir::Up } else { ArrowDir::Down },
                )
            };
            paint_route(
                &mut canvas, &mut trace, edge, (ei, from, to),
                (points, start_dir, end_dir), glyphs,
            );
            if !label_lines.is_empty() {
                if label_origin.0 + max_lw > cols || label_origin.1 + label_lines.len() > rows {
                    return Err(format!(
                        "edge label too wide: need {} cols",
                        label_origin.0 + max_lw
                    ));
                }
                pending_labels.push((ei, label_origin.0, label_origin.1, label_lines));
            }

        }
        for (i, &point) in positions.iter().enumerate() {
            if !proj.visible_box[i] {
                continue;
            }
            canvas.rectangle(point, sizes[i].0, &labels[i], self.nodes[i].shape, glyphs);
        }
        for (ei, lx, ly, lines) in pending_labels {
            for (li, text_line) in lines.iter().enumerate() {
                paint_label(&mut canvas, &mut trace.edges[ei], lx, ly + li, text_line);
            }
        }
        let rows = finish_canvas(canvas, glyphs, &mut trace);
        Ok(Diagram { rows, trace: Some(trace.into()) })
    }

    fn draw_outline(&self, limit: usize, glyphs: &DiagramGlyphs) -> Vec<Vec<Span>> {
        let long_header = format!(
            "Flow outline {} press Enter to zoom diagram",
            glyphs.punct.mid_dot
        );
        let header = [
            long_header.as_str(),
            "Flow outline (Enter zoom)",
            "Flow outline",
        ]
        .into_iter()
        .find(|s| text::width(s) <= limit)
        .unwrap_or_else(|| text::clip("Flow outline", limit));
        let mut out = vec![vec![Span::styled(header, Role::Muted)]];
        let proj = CanvasProjection::build(self);
        let mut adj: Vec<Vec<(usize, &Edge)>> = vec![Vec::new(); self.nodes.len()];
        for &(ei, from, to) in &proj.edges {
            adj[from].push((to, &self.edges[ei]));
        }
        let (layers, bands, _) = if proj.expanded_sg.iter().any(|&e| e) {
            layered_compound(self, &proj, Direction::Down, false)
        } else {
            (self.layers_for(Direction::Down), Vec::new(), HashSet::new())
        };
        let mut band_starts: HashMap<usize, Vec<usize>> = HashMap::new();
        for b in &bands {
            band_starts.entry(b.start_rank).or_default().push(b.group);
        }
        let h2 = format!("{}{}", glyphs.box_draw.h, glyphs.box_draw.h);
        for (rank, layer) in layers.into_iter().enumerate() {
            if let Some(groups) = band_starts.get(&rank) {
                for &group in groups {
                    let heading = format!(
                        "{h2} {} {h2}",
                        self.subgraphs[group].title.replace('\n', " / ")
                    );
                    out.extend(wrap_row(&heading, Role::Muted, limit));
                }
            }
            for node in layer {
                let mark_glyph: &str = match self.nodes[node].shape {
                    Shape::Diamond => &glyphs.uml.open_diamond,
                    Shape::Round => &glyphs.markers.state_start,
                    Shape::Stadium => &glyphs.markers.outline_stadium,
                    Shape::Cylinder => &glyphs.badges.database,
                    Shape::Hexagon => &glyphs.badges.hexagon,
                    Shape::DoubleSquare => &glyphs.badges.subproc,
                    Shape::Asymmetric => &glyphs.uml.hollow_right,
                    Shape::Note => &glyphs.badges.note,
                    Shape::Square => &glyphs.markers.outline_square,
                };
                let mark = format!("{mark_glyph} ");
                let cont = " ".repeat(text::width(&mark));
                for (line, label) in self.nodes[node].labels(glyphs).iter().enumerate() {
                    let prefix = if line == 0 {
                        mark.as_str()
                    } else {
                        cont.as_str()
                    };
                    let text = if label == SEP_SOLID {
                        h2.as_str()
                    } else {
                        label.as_str()
                    };
                    out.extend(wrap_row(&format!("{prefix}{text}"), Role::Node, limit));
                }
                for (i, &(target_id, edge)) in adj[node].iter().enumerate() {
                    if edge.stroke == Stroke::Invisible && !edge.has_label() {
                        continue;
                    }
                    let branch: &str = if i + 1 == adj[node].len() {
                        &glyphs.box_draw.bl
                    } else {
                        &glyphs.box_draw.tee_left
                    };
                    let target = self.endpoint_title(&proj, target_id, glyphs);
                    let line = format!("  {branch}{}", edge.outline(&target, glyphs));
                    out.extend(wrap_row(&line, Role::Edge, limit));
                }
            }
        }
        out
    }
}

struct GroupLayout<'a> {
    graph: &'a Graph,
    boundaries: Vec<Option<usize>>,
    projected: Vec<usize>,
}

impl<'a> GroupLayout<'a> {
    fn new(graph: &'a Graph) -> Self {
        let mut boundaries = vec![None; graph.nodes.len()];
        for (group, sg) in graph.subgraphs.iter().enumerate() {
            if let Some(node) = sg.boundary {
                boundaries[node] = Some(group);
            }
        }
        let projected = (0..graph.nodes.len())
            .map(|node| {
                let mut projected = node;
                let mut scope = boundaries[node].or(graph.node_group[node]);
                while let Some(group) = scope {
                    let sg = &graph.subgraphs[group];
                    if sg.collapsed
                        && let Some(boundary) = sg.boundary
                    {
                        projected = boundary;
                    }
                    scope = sg.parent;
                }
                projected
            })
            .collect();
        Self {
            graph,
            boundaries,
            projected,
        }
    }

    fn draw_scope(
        &self,
        scope: Option<usize>,
        direction: Direction,
        limit: usize,
        glyphs: &DiagramGlyphs,
    ) -> Result<Vec<Vec<Span>>, String> {
        let graph = self.graph;
        let mut local = Graph {
            direction,
            ..Graph::default()
        };
        let mut indices = vec![None; graph.nodes.len()];
        for (node, index) in indices.iter_mut().enumerate() {
            if graph.node_group[node] == scope
                && self.projected[node] == node
                && self.boundaries[node].is_none_or(|group| graph.subgraphs[group].collapsed)
            {
                *index = Some(local.nodes.len());
                local.nodes.push(graph.nodes[node].clone());
                local.node_group.push(None);
            }
        }

        // Group cross-scope relations cleanly by source scope for scannable Links fallback!
        let mut grouped_relations: Vec<(String, Vec<(String, String)>)> = Vec::new();
        let mut group_map: HashMap<String, usize> = HashMap::new();

        for edge in &graph.edges {
            let from = self.projected[edge.from];
            let to = self.projected[edge.to];
            if from == to && (from != edge.from || to != edge.to) {
                continue;
            }
            if let (Some(from), Some(to)) = (indices[from], indices[to]) {
                let mut local_edge = edge.clone();
                local_edge.from = from;
                local_edge.to = to;
                local.edges.push(local_edge);
            } else if self.common_scope(from, to) == scope && edge.stroke != Stroke::Invisible {
                let (src_group, src_local) = self.split_endpoint_name(from, scope, glyphs);
                let dst_full = self.endpoint_name(to, scope, glyphs);
                let rel = edge.outline(&dst_full, glyphs);
                let gi = *group_map.entry(src_group.clone()).or_insert_with(|| {
                    let idx = grouped_relations.len();
                    grouped_relations.push((src_group, Vec::new()));
                    idx
                });
                grouped_relations[gi].1.push((src_local, rel));
            }
        }
        let mut rows = if local.nodes.is_empty() {
            Vec::new()
        } else {
            local.draw_layout(limit, glyphs)?.rows
        };
        for (group, sg) in graph.subgraphs.iter().enumerate() {
            if sg.parent != scope || sg.collapsed {
                continue;
            }
            let inner_limit = if limit >= 16 { limit - 4 } else { limit };
            let child_direction = sg.direction.unwrap_or(direction);
            let child = self.draw_scope(Some(group), child_direction, inner_limit, glyphs)?;
            append_group(&mut rows, child, sg, limit, inner_limit, glyphs);
        }
        if !grouped_relations.is_empty() {
            if !rows.is_empty() {
                rows.push(Vec::new());
            }
            rows.push(vec![Span::styled("Links", Role::Muted)]);
            for (src_group, items) in grouped_relations {
                if !src_group.is_empty() {
                    rows.extend(wrap_row(&src_group, Role::Node, limit));
                }
                for (src_local, rel) in items {
                    let prefix = if src_group.is_empty() { "" } else { "  " };
                    let line = format!("{prefix}{src_local} {rel}");
                    rows.extend(wrap_row(&line, Role::Edge, limit));
                }
            }
        }
        Ok(rows)
    }

    fn common_scope(&self, from: usize, to: usize) -> Option<usize> {
        let mut ancestor = self.graph.node_group[from];
        while let Some(scope) = ancestor {
            let mut other = self.graph.node_group[to];
            while let Some(group) = other {
                if scope == group {
                    return Some(scope);
                }
                other = self.graph.subgraphs[group].parent;
            }
            ancestor = self.graph.subgraphs[scope].parent;
        }
        None
    }

    fn split_endpoint_name(
        &self,
        node: usize,
        scope: Option<usize>,
        glyphs: &DiagramGlyphs,
    ) -> (String, String) {
        let full = self.endpoint_name(node, scope, glyphs);
        if let Some((grp, rest)) = full.split_once(" / ") {
            (grp.to_owned(), rest.to_owned())
        } else {
            (String::new(), full)
        }
    }

    fn endpoint_name(
        &self,
        node: usize,
        scope: Option<usize>,
        glyphs: &DiagramGlyphs,
    ) -> String {
        let mut path = vec![
            self.graph.nodes[node]
                .display_title(glyphs)
                .replace('\n', " / "),
        ];
        let mut ancestor = self.graph.node_group[node];
        while ancestor != scope {
            let Some(group) = ancestor else { break };
            let sg = &self.graph.subgraphs[group];
            path.push(sg.title.replace('\n', " / "));
            ancestor = sg.parent;
        }
        path.reverse();
        path.join(" / ")
    }
}

fn append_group(
    out: &mut Vec<Vec<Span>>,
    child: Vec<Vec<Span>>,
    group: &Subgraph,
    limit: usize,
    inner_limit: usize,
    glyphs: &DiagramGlyphs,
) {
    let bx = &glyphs.box_draw;
    if !out.is_empty() {
        out.push(Vec::new());
    }
    let line: &str = if group.region { &bx.dash_h } else { &bx.h };
    let title = group.title.replace('\n', " / ");
    if inner_limit == limit {
        out.extend(wrap_row(
            &format!("{line}{line} {title}"),
            Role::Guide,
            limit,
        ));
        out.extend(child);
        return;
    }
    let mut rows = wrap_row(&title, Role::Node, inner_limit);
    let title_rows = rows.len();
    rows.extend(child);
    let width = rows
        .iter()
        .map(|row| row_width(row))
        .max()
        .unwrap_or(0)
        .min(inner_limit);
    let bar = line.repeat(width + 2);
    out.push(vec![Span::styled(
        format!("{}{bar}{}", bx.round_tl, bx.round_tr),
        Role::Guide,
    )]);
    for (i, row) in rows.into_iter().enumerate() {
        if i == title_rows {
            out.push(vec![Span::styled(
                format!("{}{bar}{}", bx.tee_left, bx.tee_right),
                Role::Guide,
            )]);
        }
        let padding = width.saturating_sub(row_width(&row));
        let mut framed = vec![Span::styled(format!("{} ", bx.v), Role::Guide)];
        framed.extend(row);
        framed.push(Span::styled(
            format!("{} {}", " ".repeat(padding), bx.v),
            Role::Guide,
        ));
        out.push(framed);
    }
    out.push(vec![Span::styled(
        format!("{}{bar}{}", bx.round_bl, bx.round_br),
        Role::Guide,
    )]);
}

fn row_width(row: &[Span]) -> usize {
    row.iter().map(|span| text::width(&span.text)).sum()
}

fn bounded_rows(rows: Vec<Vec<Span>>, limit: usize, fallback: &str) -> Vec<Vec<Span>> {
    let mut out = Vec::with_capacity(rows.len());
    for mut row in rows {
        for span in &mut row {
            if span.text.contains('\t') {
                span.text = span.text.replace('\t', " ");
            }
        }
        while let Some(span) = row.last_mut() {
            span.text.truncate(span.text.trim_end().len());
            if !span.text.is_empty() {
                break;
            }
            row.pop();
        }
        if row_width(&row) <= limit && row.iter().all(|span| !span.text.contains('\n')) {
            out.push(row);
            continue;
        }
        let mut glyphs = text::glyphs(&row, false);
        for glyph in &mut glyphs {
            if glyph.width() > limit {
                glyph.text = fallback.into();
                glyph.set_width(1);
            }
        }
        for range in text::wrap(&glyphs, limit) {
            let mut spans: Vec<Span> = Vec::new();
            for glyph in &glyphs[range] {
                if let Some(last) = spans.last_mut().filter(|last| last.style == glyph.style) {
                    last.text.push_str(&glyph.text);
                } else {
                    spans.push(Span {
                        text: glyph.text.to_string(),
                        style: glyph.style,
                        ..Span::default()
                    });
                }
            }
            out.push(spans);
        }
    }
    out
}

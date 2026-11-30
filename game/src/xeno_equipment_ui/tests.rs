use super::*;

fn node(index: u32, depth: i32, successors: &[u32]) -> AnalysisNodeInfo {
    AnalysisNodeInfo {
        index,
        id: format!("{index:03}"),
        depth,
        locked: true,
        active: false,
        unlockable: false,
        durability: 5,
        max_durability: 5,
        has_info: false,
        effect: String::new(),
        triggers: vec!["trigger-tip".into()],
        predecessors: 0,
        research_value: 0,
        successors: successors.to_vec(),
    }
}

/// Два сегмента: 0 → (1, 2) и одиночный 3.
fn state() -> AnalysisConsoleState {
    AnalysisConsoleState {
        has_analyzer: true,
        artifact: Some(astrocore_net::NetEntity(1)),
        nodes: vec![
            node(0, 0, &[1, 2]),
            node(1, 1, &[]),
            node(2, 1, &[]),
            node(3, 0, &[]),
        ],
        segments: vec![vec![0, 1, 2], vec![3]],
    }
}

#[test]
fn layout_stacks_depth_upwards_and_segments_left_to_right() {
    let placed = graph_layout(&state(), GRAPH_SIZE);
    assert_eq!(placed.len(), 4);
    let at = |i: u32| placed.iter().find(|p| p.index == i).unwrap().center;
    // Глубже — выше.
    assert!(at(1).y < at(0).y);
    assert_eq!(at(1).y, at(2).y);
    // Ряд глубины 1 — два узла рядом, корень между ними.
    assert!(at(1).x < at(2).x);
    assert!(at(1).x < at(0).x + NODE_DIAMETER && at(0).x < at(2).x + NODE_DIAMETER);
    // Второй сегмент правее первого.
    assert!(at(3).x > at(2).x);
    // Всё в поле.
    for p in &placed {
        assert!(
            p.center.x >= NODE_RADIUS && p.center.x <= GRAPH_SIZE.x,
            "{p:?}"
        );
        assert!(
            p.center.y >= NODE_RADIUS && p.center.y <= GRAPH_SIZE.y,
            "{p:?}"
        );
    }
}

#[test]
fn colors_follow_node_state() {
    let mut n = node(0, 0, &[]);
    assert_eq!(node_color(&n), LOCKED);
    n.unlockable = true;
    assert_eq!(node_color(&n), UNLOCKABLE);
    n.locked = false;
    assert_eq!(node_color(&n), UNLOCKED);
    n.active = true;
    assert_eq!(node_color(&n), ACTIVE);
}

#[test]
fn node_info_and_extraction_lines() {
    let world = crate::testing::world_with("");
    let mut n = node(7, 0, &[]);
    let lines = node_lines(&world, &n);
    assert_eq!(lines.len(), 6);
    assert!(lines[0].1.starts_with("analysis-console-info-id-value"));
    // Без сведений триггер подписан строкой эффекта, как в SS14.
    assert!(lines[5].1.starts_with("analysis-console-info-effect-value"));
    n.has_info = true;
    assert!(
        node_lines(&world, &n)[5]
            .1
            .starts_with("analysis-console-info-triggered-value")
    );
    let mut s = state();
    assert_eq!(
        extract_lines(&world, &s),
        [text(&world, "analysis-console-extract-none", &[])]
    );
    s.nodes[1].research_value = 100;
    assert_eq!(extract_lines(&world, &s).len(), 1);
}

#[test]
fn scanner_window_texts() {
    let world = crate::testing::world_with("");
    let state = NodeScannerState {
        connected: false,
        state: ArtifactState::None,
        triggered: Vec::new(),
    };
    let (artifact, connected) = scanner_lines(&world, &state);
    assert_eq!(artifact, "\u{2800}");
    assert!(connected.starts_with("node-scanner-artifact-non-connected"));
}

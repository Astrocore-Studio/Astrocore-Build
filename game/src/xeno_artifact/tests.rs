use astrocore_ecs::GameWorldExt;
use astrocore_prototypes::PrototypeWorldExt;

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: entityTable
  id: TestEffects
  table: !type:GroupSelector
    children:
    - id: EffectA
    - id: EffectB
- type: entityTable
  id: TestTriggers
  table: !type:GroupSelector
    conditionsForChildren:
    - !type:ExcludeEntitiesFromContextCondition
    children:
    - id: T1
    - id: T2
    - id: T3
    - id: T4
    - id: T5
    - id: T6
    - id: T7
    - id: T8
- type: entity
  abstract: true
  id: BaseEffect
  components:
  - type: XenoArtifactNode
- type: entity
  parent: BaseEffect
  id: EffectA
- type: entity
  parent: BaseEffect
  id: EffectB
- type: entity
  id: T1
  name: trigger one
  components:
  - type: Item
- type: entity
  id: T2
- type: entity
  id: T3
- type: entity
  id: T4
- type: entity
  id: T5
- type: entity
  id: T6
- type: entity
  id: T7
- type: entity
  id: T8
- type: entity
  id: Artifact
  components:
  - type: UseDelay
  - type: XenoArtifact
    nodeCount:
      min: 6
      max: 6
    segmentSize:
      min: 3
      max: 3
    effectsTable: !type:NestedSelector
      tableId: TestEffects
    triggersTable: !type:NestedSelector
      tableId: TestTriggers
- type: entity
  parent: Artifact
  id: EmptyArtifact
  components:
  - type: XenoArtifact
    isGenerationRequired: false
"#;

fn seconds(world: &mut World, seconds: f64) {
    for _ in 0..(seconds * 30.0).round() as usize {
        world.run_tick();
    }
}

fn locked(world: &World, node: Entity) -> bool {
    world.get::<XenoArtifactNode>(node).unwrap().locked
}

#[test]
fn table_excludes_used_entities() {
    let mut world = world_with(PROTOTYPES);
    let table = effects_table_of(&world, "TestTriggers");
    let mut exclude: BTreeSet<String> = (1..=7).map(|i| format!("T{i}")).collect();
    for _ in 0..20 {
        let picked = first_from_table(&mut world, &table, &exclude);
        assert_eq!(picked.as_deref(), Some("T8"));
    }
    exclude.insert("T8".into());
    assert_eq!(first_from_table(&mut world, &table, &exclude), None);
}

fn effects_table_of(world: &World, id: &str) -> DataNode {
    world
        .resource::<Prototypes>()
        .resolved_node("entityTable", id)
        .unwrap()
        .get("table")
        .unwrap()
        .clone()
}

#[test]
fn generation_builds_graph_with_unique_triggers() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let artifact = spawn_at(&mut world, "Artifact", grid, 2, 2);
    let nodes = all_nodes(&world, artifact);
    assert_eq!(nodes.len(), 6);
    let component = world.get::<XenoArtifact>(artifact).unwrap();
    assert_eq!(component.node_vertices.len(), 6);
    assert!(component.cached_active_nodes.is_empty());
    // Два сегмента по три узла; как в SS14, сегмент может остаться не связным до конца.
    assert!(component.cached_segments.len() >= 2);
    assert_eq!(
        component
            .cached_segments
            .iter()
            .map(Vec::len)
            .sum::<usize>(),
        6
    );
    let mut tips = BTreeSet::new();
    for node in &nodes {
        let n = world.get::<XenoArtifactNode>(*node).unwrap();
        assert!(n.locked);
        assert!((3..=5).contains(&n.max_durability), "{}", n.max_durability);
        assert_eq!(n.durability, n.max_durability);
        assert_eq!(
            world.containing_container(*node).map(|c| c.owner),
            Some(artifact)
        );
        tips.insert(index_of(&world, artifact, *node).unwrap());
    }
    assert_eq!(tips.len(), 6);
    // Триггер «один» дал узлу свой компонент, если выпал.
    let with_item = nodes
        .iter()
        .filter(|n| world.get::<crate::item::Item>(**n).is_some())
        .count();
    assert!(with_item <= 1);
}

/// Артефакт с цепочкой узлов `a → b`.
fn chain() -> (World, Entity, Entity, Entity) {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let artifact = spawn_at(&mut world, "EmptyArtifact", grid, 2, 2);
    let a = create_node(&mut world, artifact, "EffectA", "T1", 0).unwrap();
    let b = create_node(&mut world, artifact, "EffectB", "T2", 1).unwrap();
    let (ia, ib) = (
        index_of(&world, artifact, a).unwrap(),
        index_of(&world, artifact, b).unwrap(),
    );
    add_edge(&mut world, artifact, ia, ib, true);
    (world, artifact, a, b)
}

#[test]
fn unlocking_follows_the_graph() {
    let (mut world, artifact, a, b) = chain();
    assert!(can_trigger(&world, artifact, a));
    // У «б» предшественник заперт.
    assert!(!can_trigger(&world, artifact, b));
    trigger_xeno_artifact(&mut world, artifact, Some(a), false);
    assert!(world.get::<XenoArtifactUnlocking>(artifact).is_some());
    seconds(&mut world, 6.5);
    assert!(world.get::<XenoArtifactUnlocking>(artifact).is_none());
    assert!(!locked(&world, a));
    assert_eq!(active_nodes(&world, artifact), [a]);
    // Передышка: триггеры не срабатывают.
    assert!(!can_trigger(&world, artifact, b));
    seconds(&mut world, 5.5);
    // Один «б» — не путь целиком: разблокировка не удаётся.
    trigger_xeno_artifact(&mut world, artifact, Some(b), false);
    seconds(&mut world, 6.5);
    assert!(locked(&world, b));
    seconds(&mut world, 5.5);
    // «а» и «б» вместе — «б» открывается, активен только он.
    trigger_xeno_artifact(&mut world, artifact, Some(a), false);
    let end = world
        .get::<XenoArtifactUnlocking>(artifact)
        .unwrap()
        .end_time;
    trigger_xeno_artifact(&mut world, artifact, Some(b), false);
    // Подходящий путь продлевает состояние.
    assert_eq!(
        world
            .get::<XenoArtifactUnlocking>(artifact)
            .unwrap()
            .end_time,
        end + 10.0
    );
    seconds(&mut world, 16.5);
    assert!(!locked(&world, b));
    assert_eq!(active_nodes(&world, artifact), [b]);
}

#[test]
fn activation_spends_durability_and_research_grows_with_depth() {
    let (mut world, artifact, a, b) = chain();
    set_node_unlocked(&mut world, artifact, a);
    set_node_unlocked(&mut world, artifact, b);
    rebuild_meta_data(&mut world, artifact);
    let before = world.get::<XenoArtifactNode>(b).unwrap().durability;
    let at = world.coordinates(artifact).unwrap();
    assert!(try_activate_xeno_artifact(
        &mut world, artifact, None, None, at, true
    ));
    assert_eq!(
        world.get::<XenoArtifactNode>(b).unwrap().durability,
        before - 1
    );
    // Пауза использования.
    assert!(!try_activate_xeno_artifact(
        &mut world, artifact, None, None, at, true
    ));
    // Узел с предшественником ценнее.
    assert!(research_value(&world, b) > 0);
    let node_a = world.get::<XenoArtifactNode>(a).unwrap().clone();
    let expected_a =
        (4000.0 * (1.0 + (node_a.durability as f32 / node_a.max_durability as f32).powi(2))) as i32;
    assert_eq!(research_value(&world, a), expected_a);
    // Изношенный узел не срабатывает.
    set_node_durability(&mut world, b, 0);
    assert!(!activate_node(
        &mut world, artifact, b, None, None, at, true
    ));
    // Цена — доля ценности открытых узлов.
    let mut price = PriceCalculation::default();
    world.raise(artifact, &mut price);
    assert!(price.price > 0.0);
    // Удаление узла убирает его связи.
    remove_node(&mut world, artifact, b, true);
    assert!(index_of(&world, artifact, b).is_none());
    assert_eq!(all_nodes(&world, artifact), [a]);
    let _ = world.spawn_prototype("T3");
}

use astrocore_ecs::LifecycleWorldExt;
use astrocore_map::ContainerWorldExt;
use astrocore_net::AppearanceValue;

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r##"
- type: localizedDataset
  id: First
  values:
    prefix: first-
    count: 1
- type: palette
  id: Mono
  name: mono
  colors:
    red: "#FF0000"
- type: entity
  id: Decoy
  components:
  - type: RandomMetadata
    nameSegments: [ First, First ]
    nameFormat: name-format
- type: entity
  id: Book
  components:
  - type: RandomSprite
    available:
    - cover:
        cover_base: Mono
      decor:
        decor_spine: Inherit
      title:
        title_plain: ""
- type: entity
  id: Shelf
  components:
  - type: Storage
    grid:
    - 0,0,3,1
  - type: Appearance
  - type: StorageFillVisualizer
    maxFillLevels: 4
    fillBaseName: shelf
- type: entity
  id: Novel
  components:
  - type: Item
    size: Small
"##;

#[test]
fn random_metadata_and_sprite_are_picked_on_spawn() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let decoy = spawn_at(&mut world, "Decoy", grid, 1, 1);
    // Без перевода — ключ формата.
    assert_eq!(
        world.get::<MetaData>(decoy).unwrap().name.as_deref(),
        Some("name-format")
    );
    let book = spawn_at(&mut world, "Book", grid, 1, 1);
    let selected = world.get::<RandomSprite>(book).unwrap().selected.clone();
    let red = Color::from_hex("#FF0000");
    assert_eq!(selected["cover"], ("cover_base".to_owned(), red));
    // `Inherit` — цвет предыдущего слоя, пусто — без цвета.
    assert_eq!(selected["decor"], ("decor_spine".to_owned(), red));
    assert_eq!(selected["title"], ("title_plain".to_owned(), None));
}

#[test]
fn shelf_fill_level_follows_its_contents() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let shelf = spawn_at(&mut world, "Shelf", grid, 1, 1);
    assert_eq!(
        world.appearance(shelf, FILL_LEVEL),
        Some(&AppearanceValue::Int(0))
    );
    for _ in 0..4 {
        let novel = spawn_at(&mut world, "Novel", grid, 1, 1);
        world
            .insert_into_container(novel, shelf, STORAGE_CONTAINER)
            .unwrap();
    }
    let Some(AppearanceValue::Int(level)) = world.appearance(shelf, FILL_LEVEL).cloned() else {
        panic!("нет уровня");
    };
    assert!(level > 0);
    world.flush_deletions();
}

#[test]
fn selected_layers_read_as_in_ss14_data_and_cross_the_network() {
    let node = astrocore_data::parse_yaml(
        "selected:\n  base:\n    anom: \"#ffffff\"\n  pulse:\n    glow: null\n",
    )
    .unwrap();
    let sprite: RandomSprite = astrocore_data::from_node(&node).unwrap();
    assert_eq!(
        sprite.selected["base"],
        ("anom".to_owned(), Color::from_hex("#ffffff"))
    );
    assert_eq!(sprite.selected["pulse"], ("glow".to_owned(), None));
    let bytes = postcard::to_stdvec(&sprite).unwrap();
    let back: RandomSprite = postcard::from_bytes(&bytes).unwrap();
    assert_eq!(back, sprite);
}

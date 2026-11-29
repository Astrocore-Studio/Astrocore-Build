//! Мелочи библиотеки и не только: случайные имя и описание из наборов строк (книги, ящики),
//! случайный вид слоёв спрайта с цветами из палитр (обложки книг, одежда), заполненность
//! хранилища для вида (книжные полки). Образец — `RandomMetadataSystem`,
//! `RandomMetadataComponent`, `RandomSpriteSystem` (сервера), `RandomSpriteComponent`,
//! `StorageFillVisualizerComponent`, `SharedStorageSystem.UpdateAppearance` (уровень
//! заполнения) SS14 @ 2f4a2aad.
//!
//! Нет пока: смены вида надетой одежды по выбранному (`UpdateClothingComponentAppearance`) —
//! вместе с видом одежды на теле.

use std::collections::BTreeMap;

use astrocore_data::DataNode;
use astrocore_ecs::{EventWorldExt, MapInit, MetaData, RegistryWorldExt};
use astrocore_loc::LocArg;
use astrocore_map::{EntInsertedIntoContainer, EntRemovedFromContainer};
use astrocore_math::Color;
use astrocore_net::{AppearanceWorldExt, NetRegistryWorldExt};
use astrocore_prototypes::Prototypes;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::examine::loc;
use crate::storage::{STORAGE_CONTAINER, Storage};

/// Уровень заполнения (`StorageFillVisuals.FillLevel`).
pub const FILL_LEVEL: &str = "enum.StorageFillVisuals.FillLevel";

fn name_format() -> String {
    "random-metadata-name-format-default".into()
}

fn description_format() -> String {
    "random-metadata-description-format-default".into()
}

/// Случайные имя и описание (`RandomMetadataComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RandomMetadata {
    #[serde(default)]
    pub description_segments: Option<Vec<String>>,
    #[serde(default)]
    pub name_segments: Option<Vec<String>>,
    #[serde(default = "name_format")]
    pub name_format: String,
    #[serde(default = "description_format")]
    pub description_format: String,
}

/// Выбранный слой: состояние и цвет.
pub type SelectedLayer = (String, Option<Color>);

/// Случайный вид слоёв (`RandomSpriteComponent`). Сетевой компонент.
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RandomSprite {
    #[serde(default)]
    pub get_all_groups: bool,
    /// Группы: слой → (состояние → палитра, `Inherit` или ничего). Порядок как в данных.
    #[serde(default)]
    pub available: Vec<DataNode>,
    /// В данных слой записан как `{состояние: цвет}`.
    #[serde(default, with = "selected_serde")]
    pub selected: BTreeMap<String, SelectedLayer>,
}

/// Выбранное как в данных SS14: слой → `{состояние: цвет}`.
mod selected_serde {
    use std::collections::BTreeMap;

    use astrocore_math::Color;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use super::SelectedLayer;

    pub fn serialize<S: Serializer>(
        selected: &BTreeMap<String, SelectedLayer>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let map: BTreeMap<&str, BTreeMap<&str, Option<Color>>> = selected
            .iter()
            .map(|(layer, (state, color))| {
                (layer.as_str(), BTreeMap::from([(state.as_str(), *color)]))
            })
            .collect();
        map.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<BTreeMap<String, SelectedLayer>, D::Error> {
        let map = BTreeMap::<String, BTreeMap<String, Option<Color>>>::deserialize(deserializer)?;
        Ok(map
            .into_iter()
            .filter_map(|(layer, states)| {
                let (state, color) = states.into_iter().next()?;
                Some((layer, (state, color)))
            })
            .collect())
    }
}

/// Заполненность для вида (`StorageFillVisualizerComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageFillVisualizer {
    pub max_fill_levels: i32,
    pub fill_base_name: String,
}

/// Случайная строка набора с переводом.
fn pick_dataset(world: &mut World, dataset: &str) -> String {
    match crate::paper::random_dataset_key(world, dataset) {
        Some(key) => loc(world, &key, &[]),
        None => String::new(),
    }
}

/// Сложить из кусков (`GetRandomFromSegments`): `part0`, `part1`… в строку формата.
pub fn random_from_segments(world: &mut World, segments: &[String], format: &str) -> String {
    let parts: Vec<(String, String)> = segments
        .iter()
        .enumerate()
        .map(|(i, dataset)| (format!("part{i}"), pick_dataset(world, dataset)))
        .collect();
    let args: Vec<(&str, LocArg)> = parts
        .iter()
        .map(|(name, value)| (name.as_str(), LocArg::from(value.clone())))
        .collect();
    loc(world, format, &args)
}

fn on_random_metadata(world: &mut World, entity: Entity) {
    let Some(component) = world.get::<RandomMetadata>(entity).cloned() else {
        return;
    };
    let name = component
        .name_segments
        .as_ref()
        .map(|segments| random_from_segments(world, segments, &component.name_format));
    let description = component
        .description_segments
        .as_ref()
        .map(|segments| random_from_segments(world, segments, &component.description_format));
    if let Some(mut meta) = world.get_mut::<MetaData>(entity) {
        if let Some(name) = name {
            meta.name = Some(name);
        }
        if let Some(description) = description {
            meta.description = Some(description);
        }
    }
}

/// Случайный цвет палитры (`ColorPalettePrototype.Colors`).
fn palette_color(world: &mut World, palette: &str) -> Option<Color> {
    let colors: Vec<Color> = world
        .get_resource::<Prototypes>()?
        .resolved_node("palette", palette)?
        .get("colors")?
        .as_map()?
        .iter()
        .filter_map(|(_, value)| Color::from_hex(value.as_str()?))
        .collect();
    if colors.is_empty() {
        return None;
    }
    let index = crate::random::random(world).range(0, colors.len() as i32) as usize;
    colors.get(index).copied()
}

/// Выбрать вид слоёв при появлении (`RandomSpriteSystem.OnMapInit`).
fn on_random_sprite(world: &mut World, entity: Entity) {
    let Some(component) = world.get::<RandomSprite>(entity).cloned() else {
        return;
    };
    if !component.selected.is_empty() || component.available.is_empty() {
        return;
    }
    let groups: Vec<DataNode> = if component.get_all_groups {
        component.available.clone()
    } else {
        let index =
            crate::random::random(world).range(0, component.available.len() as i32) as usize;
        vec![component.available[index].clone()]
    };
    let mut selected = BTreeMap::new();
    let mut previous: Option<Color> = None;
    for group in groups {
        let Some(layers) = group.as_map() else {
            continue;
        };
        for (layer, states) in layers.iter() {
            let Some(states) = states.as_map() else {
                continue;
            };
            let options: Vec<(String, Option<String>)> = states
                .iter()
                .map(|(state, palette)| {
                    (
                        state.to_owned(),
                        palette
                            .as_str()
                            .filter(|p| !p.is_empty())
                            .map(str::to_owned),
                    )
                })
                .collect();
            if options.is_empty() {
                continue;
            }
            let index = crate::random::random(world).range(0, options.len() as i32) as usize;
            let (state, palette) = options[index].clone();
            let color = match palette.as_deref() {
                None => None,
                // Цвет предыдущего слоя.
                Some("Inherit") => previous,
                Some(palette) => {
                    let color = palette_color(world, palette);
                    previous = color;
                    color
                }
            };
            selected.insert(layer.to_owned(), (state, color));
        }
    }
    if let Some(mut component) = world.get_mut::<RandomSprite>(entity) {
        component.selected = selected;
    }
}

/// Уровень заполнения хранилища (`UpdateAppearance`, `RoundToLevels`).
pub fn update_fill_level(world: &mut World, storage: Entity) {
    let Some(visualizer) = world.get::<StorageFillVisualizer>(storage).cloned() else {
        return;
    };
    let Some(grid) = world.get::<Storage>(storage).map(|s| s.grid.clone()) else {
        return;
    };
    let capacity = crate::storage::shape_area(&grid);
    let used = crate::storage::cumulative_item_areas(world, storage);
    let level = crate::temperature::round_to_levels(
        f64::from(used),
        f64::from(capacity),
        visualizer.max_fill_levels,
    );
    world.set_appearance(storage, FILL_LEVEL, level);
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<RandomMetadata>();
    world.register_data_component::<RandomSprite>();
    world.register_net_serde::<RandomSprite>();
    world.register_data_component::<StorageFillVisualizer>();
    if !side.is_server() {
        return;
    }
    // При появлении, чтобы расставленное на карте менялось от раунда к раунду.
    world.subscribe::<RandomMetadata, MapInit>(|world, entity, _| {
        on_random_metadata(world, entity);
    });
    world.subscribe::<RandomSprite, MapInit>(|world, entity, _| on_random_sprite(world, entity));
    world.subscribe::<StorageFillVisualizer, MapInit>(|world, storage, _| {
        update_fill_level(world, storage);
    });
    world.subscribe::<StorageFillVisualizer, EntInsertedIntoContainer>(|world, storage, event| {
        if *event.container == *STORAGE_CONTAINER {
            update_fill_level(world, storage);
        }
    });
    world.subscribe::<StorageFillVisualizer, EntRemovedFromContainer>(|world, storage, event| {
        if *event.container == *STORAGE_CONTAINER {
            update_fill_level(world, storage);
        }
    });
}

#[cfg(test)]
mod tests;

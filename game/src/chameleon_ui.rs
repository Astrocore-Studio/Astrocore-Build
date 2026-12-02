//! Хамелеон на клиенте: окно выбора облика (подходящие для слота вещи кнопками, выбранная
//! подсвечена) и вид в мире — спрайт копируется из прототипа облика при каждой смене.
//! Образец — `ChameleonBoundUserInterface`, `ChameleonMenu`, `ChameleonClothingSystem`
//! клиента (`UpdateSprite`) SS14 @ 2f4a2aad.
//!
//! Отличие: кнопки со значком прототипа (`GetPrototypeIcon`) и названием списком вместо
//! сетки видов (`EntityPrototypeView`), без поиска (у нас ещё нет поля ввода в окнах).
//! У КПК-хамелеона вместе со спрайтом копируются цвета рамки окна (`PdaBorderColor`).

use astrocore_client::{Game, Sprite, UiAction, UiStyle, UiTexture, WindowKinds, spawn_button};
use astrocore_prototypes::Prototypes;
use astrocore_ui::{OpenUi, UiWorldExt};
use bevy::prelude::*;
use bevy_ecs::entity::Entity as GameEntity;
use bevy_ecs::query::Changed;
use bevy_ecs::world::World as GameWorld;

use crate::chameleon_clothing::variants::valid_targets;
use crate::chameleon_clothing::{
    CHAMELEON_UI_KEY, CHAMELEON_UI_KIND, ChameleonClothing, ChameleonPrototypeSelected,
    ChameleonUiState,
};

const SELECTED: Color = Color::srgba(0.20, 0.45, 0.25, 0.5);

/// Название прототипа для кнопки.
fn prototype_name(world: &GameWorld, id: &str) -> String {
    world
        .get_resource::<Prototypes>()
        .and_then(|p| p.entity(id))
        .and_then(|proto| proto.name.clone())
        .unwrap_or_else(|| id.to_owned())
}

fn window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let uid = ui.entity;
    let state = ui.state::<ChameleonUiState>().unwrap_or_default();
    for id in valid_targets(world, state.slot, state.required_tag.as_deref()) {
        let message = ChameleonPrototypeSelected {
            selected_id: id.clone(),
        };
        let button = spawn_button(
            commands,
            content,
            style,
            &prototype_name(world, &id),
            UiAction::new(move |world| {
                world.send_ui_message(uid, CHAMELEON_UI_KEY, &message);
            }),
        );
        crate::cargo_ui::spawn_icon(commands, button, UiTexture::prototype(&id), true);
        if state.selected_id.as_deref() == Some(id.as_str()) {
            commands.entity(button).insert(BackgroundColor(SELECTED));
        }
    }
}

/// Спрайт облика из прототипа (`UpdateSprite`).
pub fn prototype_sprite(world: &GameWorld, id: &str) -> Option<Sprite> {
    let proto = world.get_resource::<Prototypes>()?.entity(id)?;
    astrocore_data::from_node(&proto.component("Sprite")?.node).ok()
}

fn update_sprites(mut game: ResMut<Game>) {
    let world = &mut game.0;
    let changed: Vec<(GameEntity, Option<String>)> = world
        .query_filtered::<(GameEntity, &ChameleonClothing), Changed<ChameleonClothing>>()
        .iter(world)
        .map(|(e, c)| (e, c.default.clone()))
        .collect();
    for (entity, default) in changed {
        let Some(id) = default else {
            continue;
        };
        if let Some(sprite) = prototype_sprite(world, &id)
            && let Some(mut own) = world.get_mut::<Sprite>(entity)
            && *own != sprite
        {
            *own = sprite;
        }
        // Цвета окна КПК (`PdaBorderColorComponent`): если они есть и у вещи, и у облика.
        let other = world
            .get_resource::<Prototypes>()
            .and_then(|p| p.entity(&id))
            .and_then(|p| p.component("PdaBorderColor"))
            .and_then(|c| astrocore_data::from_node::<crate::pda::PdaBorderColor>(&c.node).ok());
        if let Some(other) = other
            && let Some(mut own) = world.get_mut::<crate::pda::PdaBorderColor>(entity)
            && *own != other
        {
            *own = other;
        }
    }
}

/// Окно и вид хамелеона.
pub struct ChameleonUiPlugin;

impl Plugin for ChameleonUiPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .resource_mut::<WindowKinds>()
            .register(CHAMELEON_UI_KIND, window);
        app.add_systems(Update, update_sprites);
    }
}

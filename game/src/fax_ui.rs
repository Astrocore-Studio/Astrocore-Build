//! Окно факса на клиенте: «От» — имя факса, «Кому» — известные факсы (выбранный подсвечен,
//! без адресата сразу выбирается первый) и «Обновить», состояние лотка, «Копировать» и
//! «Отправить» (серые, когда нельзя). Вид затягивания: слой состояния факса показывает
//! состояние спрайта того, что затягивается. Образец — `FaxBoundUi`, `FaxWindow`,
//! `FaxVisualsSystem` клиента SS14 @ 2f4a2aad.
//!
//! Нет пока: печати файла с диска и выбора бумаги для неё (окно выбора файла).

use std::collections::HashMap;

use astrocore_client::{Game, Sprite, UiAction, UiStyle, WindowKinds, spawn_button, spawn_label};
use astrocore_ecs::EventWorldExt;
use astrocore_net::{AppearanceChange, AppearanceValue, AppearanceWorldExt};
use astrocore_ui::{OpenUi, OpenUis, UiWorldExt};
use bevy::prelude::*;
use bevy_ecs::entity::Entity as GameEntity;
use bevy_ecs::world::World as GameWorld;

use crate::examine::loc;
use crate::fax::{
    FaxCopyMessage, FaxDestinationMessage, FaxMachine, FaxRefreshMessage, FaxSendMessage,
    FaxUiState, INSERTING_STATE, UI_KEY, VISUAL_STATE,
};

const KIND: &str = "FaxBoundUi";
const DISABLED: Color = Color::srgba(0.12, 0.12, 0.14, 1.0);
const DIM: Color = Color::srgb(0.6, 0.6, 0.65);
const SELECTED: Color = Color::srgba(0.20, 0.30, 0.45, 1.0);
const GREEN: Color = Color::srgb(0.0, 0.8, 0.0);
const RED: Color = Color::srgb(0.9, 0.1, 0.1);

fn disabled_button(commands: &mut Commands, parent: Entity, style: &UiStyle, text: &str) {
    let node = commands
        .spawn((
            ChildOf(parent),
            Node {
                padding: UiRect::axes(Val::Px(10.0), Val::Px(4.0)),
                ..default()
            },
            BackgroundColor(DISABLED),
        ))
        .id();
    commands
        .spawn((ChildOf(node), style.text(text, 14.0)))
        .insert(TextColor(DIM));
}

fn row(commands: &mut Commands, parent: Entity) -> Entity {
    commands
        .spawn((
            ChildOf(parent),
            Node {
                column_gap: Val::Px(8.0),
                align_items: AlignItems::Center,
                margin: UiRect::top(Val::Px(4.0)),
                ..default()
            },
        ))
        .id()
}

fn window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let fax = ui.entity;
    let state = ui.state::<FaxUiState>().unwrap_or_default();
    let from = row(commands, content);
    spawn_label(
        commands,
        from,
        style,
        &loc(world, "fax-machine-ui-from", &[]),
    );
    spawn_label(commands, from, style, &state.device_name);

    let to = row(commands, content);
    spawn_label(commands, to, style, &loc(world, "fax-machine-ui-to", &[]));
    let peers = commands
        .spawn((
            ChildOf(to),
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(2.0),
                ..default()
            },
        ))
        .id();
    if state.available_peers.is_empty() {
        disabled_button(
            commands,
            peers,
            style,
            &loc(world, "fax-machine-ui-no-peers", &[]),
        );
    }
    for (address, name) in &state.available_peers {
        let address = *address;
        let button = spawn_button(
            commands,
            peers,
            style,
            name,
            UiAction::new(move |world| {
                world.send_ui_message(fax, UI_KEY, &FaxDestinationMessage { address });
            }),
        );
        if state.destination_address == Some(address) {
            commands.entity(button).insert(BackgroundColor(SELECTED));
        }
    }
    spawn_button(
        commands,
        to,
        style,
        &loc(world, "fax-machine-ui-refresh-button", &[]),
        UiAction::new(move |world| world.send_ui_message(fax, UI_KEY, &FaxRefreshMessage)),
    );

    let (status, color) = if state.is_paper_inserted {
        ("fax-machine-ui-paper-inserted", GREEN)
    } else {
        ("fax-machine-ui-paper-not-inserted", RED)
    };
    let status = spawn_label(commands, content, style, &loc(world, status, &[]));
    commands.entity(status).insert(TextColor(color));

    let buttons = row(commands, content);
    let copy = loc(world, "fax-machine-ui-copy-button", &[]);
    if state.can_copy {
        spawn_button(
            commands,
            buttons,
            style,
            &copy,
            UiAction::new(move |world| world.send_ui_message(fax, UI_KEY, &FaxCopyMessage)),
        );
    } else {
        disabled_button(commands, buttons, style, &copy);
    }
    let send = loc(world, "fax-machine-ui-send-button", &[]);
    if state.can_send {
        spawn_button(
            commands,
            buttons,
            style,
            &send,
            UiAction::new(move |world| world.send_ui_message(fax, UI_KEY, &FaxSendMessage)),
        );
    } else {
        disabled_button(commands, buttons, style, &send);
    }
}

/// Без адресата выбирается первый известный (`UpdateState`): по разу на список.
fn auto_destination(mut game: ResMut<Game>, mut asked: Local<HashMap<GameEntity, i32>>) {
    let world = &mut game.0;
    let Some(open) = world.get_resource::<OpenUis>() else {
        return;
    };
    let wanted: Vec<(GameEntity, Option<i32>)> = open
        .list
        .iter()
        .filter(|ui| ui.kind == KIND)
        .filter_map(|ui| {
            let state = ui.state::<FaxUiState>()?;
            let first = match state.destination_address {
                Some(_) => None,
                None => state.available_peers.first().map(|(a, _)| *a),
            };
            Some((ui.entity, first))
        })
        .collect();
    asked.retain(|fax, _| wanted.iter().any(|(e, _)| e == fax));
    for (fax, first) in wanted {
        let Some(address) = first else {
            asked.remove(&fax);
            continue;
        };
        if asked.get(&fax) == Some(&address) {
            continue;
        }
        asked.insert(fax, address);
        world.send_ui_message(fax, UI_KEY, &FaxDestinationMessage { address });
    }
}

/// Слой состояния при затягивании (`FaxVisualsSystem.OnAppearanceChanged`).
pub fn update_visuals(world: &mut GameWorld, fax: GameEntity) {
    let Some(AppearanceValue::Text(state)) = world.appearance(fax, VISUAL_STATE).cloned() else {
        return;
    };
    if state != "Inserting" {
        return;
    }
    let inserting = match world.appearance(fax, INSERTING_STATE) {
        Some(AppearanceValue::Text(state)) => state.clone(),
        _ => match world.get::<FaxMachine>(fax) {
            Some(component) => component.inserting_state.clone(),
            None => return,
        },
    };
    let Some(mut sprite) = world.get::<Sprite>(fax).cloned() else {
        return;
    };
    let Some(index) = sprite.layer_index(VISUAL_STATE) else {
        return;
    };
    sprite.layers[index].state = Some(inserting);
    if world.get::<Sprite>(fax) != Some(&sprite) {
        world.entity_mut(fax).insert(sprite);
    }
}

/// Подписка вида факса (клиентский `World`).
pub fn install(world: &mut GameWorld) {
    world.subscribe::<FaxMachine, AppearanceChange>(|world, fax, _| update_visuals(world, fax));
}

/// Окно факса.
pub struct FaxUiPlugin;

impl Plugin for FaxUiPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .resource_mut::<WindowKinds>()
            .register(KIND, window);
        app.add_systems(Update, auto_destination);
    }
}

#[cfg(test)]
mod tests {
    use astrocore_client::SpriteLayer;

    use super::*;

    #[test]
    fn inserting_layer_shows_what_is_pulled_in() {
        let mut world = crate::testing::world_with("");
        install(&mut world);
        let fax = world
            .spawn((
                Sprite {
                    layers: vec![SpriteLayer {
                        map: vec![VISUAL_STATE.into()],
                        ..SpriteLayer::default()
                    }],
                    ..Sprite::default()
                },
                astrocore_net::Appearance::default(),
            ))
            .id();
        let node = astrocore_data::parse_yaml("paperSlot: {}\n").unwrap();
        let component: FaxMachine = astrocore_data::from_node(&node).unwrap();
        world.entity_mut(fax).insert(component);
        world.set_appearance(fax, INSERTING_STATE, "inserting_mouse");
        world.set_appearance(fax, VISUAL_STATE, "Inserting");
        let sprite = world.get::<Sprite>(fax).unwrap();
        assert_eq!(sprite.layers[0].state.as_deref(), Some("inserting_mouse"));
    }
}

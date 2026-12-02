//! Окна исследований на клиенте. Консоль: очки, главная дисциплина, уровни дисциплин,
//! карточки текущих технологий (уровень, цена, что открывает, кнопка «изучить» — если
//! хватает очков), доступные и изученные технологии, кнопка списка серверов. Выбор сервера:
//! серверы грида (номер и имя), выбранный отмечен; нажатие на выбранный — отключиться.
//! Консоль дисков: очки сервера, цена диска, печать, список серверов.
//! Образец — `ResearchConsoleBoundUserInterface`, `ResearchConsoleMenu`,
//! `TechnologyCardControl`, `MiniTechnologyCardControl`, `ResearchClientBoundUserInterface`,
//! `ResearchClientServerSelectionMenu`, `DiskConsoleBoundUserInterface`, `DiskConsoleMenu` клиента SS14 @ 2f4a2aad.
//!
//! Значки: у уровня дисциплины — значок дисциплины, у карточки — значки технологии и её
//! дисциплины, у строк доступных и изученных технологий — значок технологии.
//!
//! Без доступа к консоли кнопка изучения серая, с подсказкой «нет доступа».

use astrocore_client::{Tooltip, UiAction, UiStyle, WindowKinds, spawn_label};
use astrocore_loc::LocArg;
use astrocore_ui::{OpenUi, UiWorldExt};
use bevy::prelude::*;
use bevy_ecs::world::World as GameWorld;

use crate::cargo_ui::{button, column, row, text};
use crate::examine::loc;
use crate::research::{
    CLIENT_UI_KEY, CONSOLE_UI_KEY, ConsoleServerSelection, ConsoleUnlockTechnology,
    ResearchClientServerDeselected, ResearchClientServerSelected, ResearchClientState,
    ResearchConsoleState, Technology, TechnologyDatabase, available_technologies,
    highest_discipline_tier, research_prototypes_of, technology_description,
};
use crate::research_disk::{DISK_CONSOLE_UI_KEY, DiskConsolePrintDisk, DiskConsoleState};
use crate::sprite_specifier::SpriteSpecifier;

const CONSOLE_KIND: &str = "ResearchConsoleBoundUserInterface";
const CLIENT_KIND: &str = "ResearchClientBoundUserInterface";
const DISK_CONSOLE_KIND: &str = "DiskConsoleBoundUserInterface";
const DIM: Color = Color::srgb(0.6, 0.6, 0.65);

/// Цвет `#rrggbb` дисциплины.
pub fn parse_color(hex: &str) -> Option<Color> {
    let hex = hex.trim().trim_start_matches('#');
    if hex.len() < 6 {
        return None;
    }
    let channel = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
    Some(Color::srgb_u8(channel(0)?, channel(2)?, channel(4)?))
}

fn lines(commands: &mut Commands, parent: Entity, style: &UiStyle, list: &[String]) {
    for line in list {
        commands
            .spawn((
                ChildOf(parent),
                style.text(crate::examine::strip_markup(line), 12.0),
            ))
            .insert(TextColor(DIM));
    }
}

/// Название технологии.
pub fn technology_name(world: &GameWorld, technology: &Technology) -> String {
    loc(world, &technology.name, &[])
}

/// Уровни дисциплин для окна (`UpdateInformationPanel`): без нулевых; значок дисциплины и
/// уровень.
pub fn tier_lines(
    world: &GameWorld,
    database: &TechnologyDatabase,
) -> Vec<(Option<SpriteSpecifier>, String)> {
    let protos = research_prototypes_of(world);
    database
        .supported_disciplines
        .iter()
        .filter_map(|id| {
            let discipline = protos.disciplines.get(id)?;
            let tier = highest_discipline_tier(&protos, database, discipline);
            (tier != 0).then(|| {
                let tier = text(
                    world,
                    "research-console-tier-info-small",
                    &[("tier", LocArg::from(tier))],
                );
                (discipline.icon.clone(), tier)
            })
        })
        .collect()
}

/// Значок заданного размера.
fn icon(commands: &mut Commands, parent: Entity, sprite: &SpriteSpecifier, size: f32) {
    commands.spawn((
        ChildOf(parent),
        Node {
            width: Val::Px(size),
            height: Val::Px(size),
            flex_shrink: 0.0,
            ..default()
        },
        sprite.ui_texture(),
    ));
}

fn console_window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let console = ui.entity;
    let Some(state) = ui.state::<ResearchConsoleState>() else {
        return;
    };
    let protos = research_prototypes_of(world);
    let top = row(commands, content);
    spawn_label(
        commands,
        top,
        style,
        &text(
            world,
            "research-console-menu-research-points-text",
            &[("points", LocArg::from(state.points))],
        ),
    );
    button(
        commands,
        top,
        style,
        &text(world, "research-console-menu-server-selection-button", &[]),
        true,
        UiAction::new(move |world| {
            world.send_ui_message(console, CONSOLE_UI_KEY, &ConsoleServerSelection);
        }),
    );
    let Some(database) = state.database else {
        return;
    };
    let (discipline, color) = match database
        .main_discipline
        .as_ref()
        .and_then(|d| protos.disciplines.get(d))
    {
        Some(d) => (loc(world, &d.name, &[]), d.color.clone()),
        None => (
            loc(world, "research-discipline-none", &[]),
            "gray".to_owned(),
        ),
    };
    spawn_label(
        commands,
        content,
        style,
        &text(
            world,
            "research-console-menu-main-discipline",
            &[
                ("name", LocArg::from(discipline)),
                ("color", LocArg::from(color)),
            ],
        ),
    );
    let tiers = row(commands, content);
    for (sprite, line) in tier_lines(world, &database) {
        if let Some(sprite) = &sprite {
            icon(commands, tiers, sprite, 32.0);
        }
        spawn_label(commands, tiers, style, &line);
    }

    // Карточки. Без доступа кнопка изучения гаснет (`hasAccess`): нет игрока — доступ есть.
    let has_access = crate::status_icon::local_player(world)
        .is_none_or(|player| crate::access::would_allow(world, player, console));
    let cards = row(commands, content);
    for id in &database.current_technology_cards {
        let Some(technology) = protos.by_id.get(id).cloned() else {
            continue;
        };
        let card = column(commands, cards);
        let head = row(commands, card);
        if let Some(sprite) = &technology.icon {
            icon(commands, head, sprite, 64.0);
        }
        if let Some(sprite) = protos
            .disciplines
            .get(&technology.discipline)
            .and_then(|d| d.icon.as_ref())
        {
            icon(commands, head, sprite, 32.0);
        }
        let label = commands
            .spawn((
                ChildOf(card),
                style.text(technology_name(world, &technology), 14.0),
            ))
            .id();
        if let Some(color) = protos
            .disciplines
            .get(&technology.discipline)
            .and_then(|d| parse_color(&d.color))
        {
            commands.entity(label).insert(TextColor(color));
        }
        let mut description = technology_description(world, &technology, true, true, false);
        description.retain(|l| !l.is_empty());
        lines(commands, card, style, &description);
        let id = technology.id.clone();
        let research = button(
            commands,
            card,
            style,
            &text(world, "research-console-menu-server-research-button", &[]),
            state.points >= technology.cost && has_access,
            UiAction::new(move |world| {
                world.send_ui_message(
                    console,
                    CONSOLE_UI_KEY,
                    &ConsoleUnlockTechnology { id: id.clone() },
                );
            }),
        );
        if !has_access {
            commands.entity(research).insert((
                Tooltip(loc(world, "research-console-no-access-popup", &[])),
                bevy::ui::DeprecatedInteraction::default(),
            ));
        }
    }

    // Доступные и изученные.
    spawn_label(
        commands,
        content,
        style,
        &text(world, "research-console-available-text", &[]),
    );
    let available = column(commands, content);
    for technology in available_technologies(&protos, &database) {
        let line = row(commands, available);
        if let Some(sprite) = &technology.icon {
            icon(commands, line, sprite, 16.0);
        }
        spawn_label(commands, line, style, &technology_name(world, &technology));
        let cost = text(
            world,
            "research-console-cost",
            &[("amount", LocArg::from(technology.cost))],
        );
        commands
            .spawn((ChildOf(line), style.text(cost, 12.0)))
            .insert(TextColor(DIM));
    }
    spawn_label(
        commands,
        content,
        style,
        &text(world, "research-console-unlocked-text", &[]),
    );
    let unlocked = column(commands, content);
    for technology in database
        .unlocked_technologies
        .iter()
        .filter_map(|id| protos.by_id.get(id))
    {
        let line = row(commands, unlocked);
        if let Some(sprite) = &technology.icon {
            icon(commands, line, sprite, 16.0);
        }
        commands
            .spawn((
                ChildOf(line),
                style.text(technology_name(world, technology), 13.0),
            ))
            .insert(TextColor(DIM));
    }
}

/// Строки серверов (`Populate`): текст и выбран ли.
pub fn server_entries(world: &GameWorld, state: &ResearchClientState) -> Vec<(String, i32, bool)> {
    (0..state.server_count.max(0) as usize)
        .filter_map(|i| {
            let id = *state.server_ids.get(i)?;
            let name = state.server_names.get(i)?.clone();
            let label = text(
                world,
                "research-client-server-selection-menu-server-entry-text",
                &[("id", LocArg::from(id)), ("serverName", LocArg::from(name))],
            );
            Some((label, id, id == state.selected_server_id))
        })
        .collect()
}

fn client_window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let client = ui.entity;
    let Some(state) = ui.state::<ResearchClientState>() else {
        return;
    };
    let list = column(commands, content);
    for (label, id, selected) in server_entries(world, &state) {
        let shown = if selected {
            format!("[{label}]")
        } else {
            label
        };
        button(
            commands,
            list,
            style,
            &shown,
            true,
            UiAction::new(move |world| {
                if selected {
                    world.send_ui_message(client, CLIENT_UI_KEY, &ResearchClientServerDeselected);
                } else {
                    world.send_ui_message(
                        client,
                        CLIENT_UI_KEY,
                        &ResearchClientServerSelected { server_id: id },
                    );
                }
            }),
        );
    }
}

fn disk_console_window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let console = ui.entity;
    let Some(state) = ui.state::<DiskConsoleState>() else {
        return;
    };
    button(
        commands,
        content,
        style,
        &text(world, "lathe-menu-server-list", &[]),
        true,
        UiAction::new(move |world| {
            world.send_ui_message(console, DISK_CONSOLE_UI_KEY, &ConsoleServerSelection);
        }),
    );
    spawn_label(
        commands,
        content,
        style,
        &text(
            world,
            "tech-disk-ui-total-label",
            &[("amount", LocArg::from(state.server_points))],
        ),
    );
    spawn_label(
        commands,
        content,
        style,
        &text(
            world,
            "tech-disk-ui-cost-label",
            &[("amount", LocArg::from(state.point_cost))],
        ),
    );
    button(
        commands,
        content,
        style,
        &text(world, "tech-disk-ui-print-button", &[]),
        state.can_print,
        UiAction::new(move |world| {
            world.send_ui_message(console, DISK_CONSOLE_UI_KEY, &DiskConsolePrintDisk);
        }),
    );
}

/// Окна исследований.
pub struct ResearchUiPlugin;

impl Plugin for ResearchUiPlugin {
    fn build(&self, app: &mut App) {
        let mut kinds = app.world_mut().resource_mut::<WindowKinds>();
        kinds.register(CONSOLE_KIND, console_window);
        kinds.register(CLIENT_KIND, client_window);
        kinds.register(DISK_CONSOLE_KIND, disk_console_window);
    }
}

#[cfg(test)]
mod tests;

//! Окно криокапсулы и её вид на клиенте. Окно: давление и температура воздуха капсулы,
//! полоса состава газа, предупреждения (низкое давление, слишком тепло для реагента колбы,
//! отказ замка), состояние и список готовности, полоса колбы с буфером ввода, кнопки ввода
//! 1/5/10/20 ед., «вынуть колбу», «вынуть пациента» и сведения медсканера о пациенте. Вид:
//! крышка открыта, пока капсула пуста; занятая — включена или выключена; лежащий внутри
//! рисуется выше на тайл. Образец — `CryoPodBoundUserInterface`, `CryoPodWindow`,
//! `CryoPodSystem` клиента SS14 @ 2f4a2aad.
//!
//! Подсказки при наведении на полосы заменены подписями под ними.

use std::collections::BTreeSet;

use astrocore_client::{Sprite, UiAction, UiStyle, WindowKinds, spawn_button, spawn_label};
use astrocore_ecs::EventWorldExt;
use astrocore_net::{AppearanceChange, AppearanceValue, AppearanceWorldExt, StateApplied};
use astrocore_ui::{OpenUi, UiWorldExt};
use bevy::prelude::*;
use bevy_ecs::world::World as GameWorld;

use crate::atmos::gas::{GAS_MIN_MOLES, T0C, WARNING_LOW_PRESSURE};
use crate::cryo_pod::{
    CryoPod, CryoPodInjectUiMessage, CryoPodSimpleUiMessage, CryoPodUiState, InsideCryoPod, UI_KEY,
    VISUALS_CONTAINS_ENTITY, VISUALS_IS_ON, max_temperature_requirement,
};
use crate::examine::loc;
use crate::fixed_point::FixedPoint2;
use crate::solution::reagents_of;

const KIND: &str = "CryoPodBoundUserInterface";
const ORANGE: Color = Color::srgb(1.0, 0.65, 0.0);
const SKY_BLUE: Color = Color::srgb(0.0, 0.75, 1.0);
const GRAY: Color = Color::srgb(0.5, 0.5, 0.5);
const DIM: Color = Color::srgb(0.6, 0.6, 0.65);
const INJECTING: Color = Color::srgb(0.0, 0.98, 0.6);
const DISABLED: Color = Color::srgba(0.12, 0.12, 0.14, 1.0);
const BAR_WIDTH: f32 = 230.0;
const BASE_LAYER: &str = "enum.CryoPodVisualLayers.Base";
const COVER_LAYER: &str = "enum.CryoPodVisualLayers.Cover";

/// Капсулы, у которых игрок нажал «вынуть» при запертом замке (`SetEjectErrorVisible`).
/// Ресурс мира клиента.
#[derive(bevy_ecs::resource::Resource, Debug, Default)]
pub struct CryoPodEjectErrors(pub BTreeSet<bevy_ecs::entity::Entity>);

fn column(commands: &mut Commands, parent: Entity, width: Option<f32>) -> Entity {
    commands
        .spawn((
            ChildOf(parent),
            Node {
                flex_direction: FlexDirection::Column,
                min_width: width.map_or(Val::Auto, Val::Px),
                max_width: width.map_or(Val::Auto, Val::Px),
                row_gap: Val::Px(4.0),
                ..default()
            },
        ))
        .id()
}

fn row(commands: &mut Commands, parent: Entity) -> Entity {
    commands
        .spawn((
            ChildOf(parent),
            Node {
                column_gap: Val::Px(6.0),
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .id()
}

fn colored(commands: &mut Commands, parent: Entity, style: &UiStyle, text: &str, color: Color) {
    commands
        .spawn((ChildOf(parent), style.text(text, 14.0)))
        .insert(TextColor(color));
}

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
    colored(commands, node, style, text, DIM);
}

/// Кнопка, недоступная при `disabled`.
fn button(
    commands: &mut Commands,
    parent: Entity,
    style: &UiStyle,
    text: &str,
    disabled: bool,
    action: UiAction,
) {
    if disabled {
        disabled_button(commands, parent, style, text);
    } else {
        spawn_button(commands, parent, style, text, action);
    }
}

/// Рамка предупреждения: заголовок и текст.
fn warning(commands: &mut Commands, parent: Entity, style: &UiStyle, header: &str, text: &str) {
    let panel = commands
        .spawn((
            ChildOf(parent),
            Node {
                flex_direction: FlexDirection::Column,
                border: UiRect::all(Val::Px(1.0)),
                padding: UiRect::all(Val::Px(6.0)),
                ..default()
            },
            BorderColor::all(ORANGE),
        ))
        .id();
    colored(commands, panel, style, header, ORANGE);
    spawn_label(commands, panel, style, text);
}

/// Полоса из долей (`SegmentedBarChart`): `(значение, цвет)` на шкале `capacity`.
fn bar(
    commands: &mut Commands,
    parent: Entity,
    height: f32,
    capacity: f32,
    parts: &[(f32, Color)],
) {
    let track = commands
        .spawn((
            ChildOf(parent),
            Node {
                width: Val::Px(BAR_WIDTH),
                height: Val::Px(height),
                ..default()
            },
            BackgroundColor(Color::srgba(0.2, 0.2, 0.22, 1.0)),
        ))
        .id();
    if capacity <= 0.0 {
        return;
    }
    for (value, color) in parts {
        let width = (value / capacity).clamp(0.0, 1.0) * BAR_WIDTH;
        commands.spawn((
            ChildOf(track),
            Node {
                width: Val::Px(width),
                height: Val::Px(height),
                ..default()
            },
            BackgroundColor(*color),
        ));
    }
}

fn bevy_color(color: astrocore_math::Color) -> Color {
    let [r, g, b, a] = color.to_bytes();
    Color::srgba_u8(r, g, b, a)
}

/// Свойства газа из прототипа: ключ названия и цвет.
fn gas_info(world: &GameWorld, id: &str) -> (String, Color) {
    let node = world
        .get_resource::<astrocore_prototypes::Prototypes>()
        .and_then(|p| p.resolved_node("gas", id));
    let text = |key: &str| {
        node.and_then(|n| n.get(key))
            .and_then(|v| astrocore_data::from_node::<String>(v).ok())
    };
    let name = text("name").map_or_else(|| id.to_owned(), |key| loc(world, &key, &[]));
    let color = text("color")
        .and_then(|hex| Srgba::hex(hex.trim_start_matches('#')).ok())
        .map_or(Color::WHITE, Color::from);
    (name, color)
}

/// Пункт списка готовности (`UpdateChecklistItem`).
fn checklist_item(
    commands: &mut Commands,
    parent: Entity,
    world: &GameWorld,
    style: &UiStyle,
    key: &str,
    okay: bool,
) {
    let line = row(commands, parent);
    // Ромба `⋄` из SS14 в шрифте нет — точка.
    colored(commands, line, style, "·", DIM);
    let text = loc(world, key, &[]);
    if okay {
        colored(commands, line, style, &text, DIM);
    } else {
        let text = loc(
            world,
            "cryo-pod-window-checklist-fail",
            &[("item", text.into())],
        );
        colored(commands, line, style, &text, ORANGE);
    }
}

/// Окно по данным сервера (`Populate`).
fn window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let pod = ui.entity;
    let Some(state) = ui.state::<CryoPodUiState>() else {
        spawn_label(
            commands,
            content,
            style,
            &loc(world, "cryo-pod-window-loading", &[]),
        );
        return;
    };
    let sections = commands
        .spawn((
            ChildOf(content),
            Node {
                column_gap: Val::Px(16.0),
                ..default()
            },
        ))
        .id();
    let cryo = column(commands, sections, Some(250.0));
    spawn_label(
        commands,
        cryo,
        style,
        &loc(world, "cryo-pod-window-product-name", &[]),
    );
    colored(
        commands,
        cryo,
        style,
        &loc(world, "cryo-pod-window-product-subtitle", &[]),
        DIM,
    );

    // Воздух.
    let gas = &state.gas_mix;
    let has_correct_pressure = gas.pressure > WARNING_LOW_PRESSURE;
    let has_gas = gas.pressure > GAS_MIN_MOLES;
    let atmos = row(commands, cryo);
    let pressure = column(commands, atmos, None);
    colored(
        commands,
        pressure,
        style,
        &loc(world, "gas-analyzer-window-pressure-text", &[]),
        DIM,
    );
    spawn_label(
        commands,
        pressure,
        style,
        &loc(
            world,
            "gas-analyzer-window-pressure-val-text",
            &[("pressure", format!("{:.2}", gas.pressure).into())],
        ),
    );
    let temperature = column(commands, atmos, None);
    colored(
        commands,
        temperature,
        style,
        &loc(world, "gas-analyzer-window-temperature-text", &[]),
        DIM,
    );
    let temperature_text = if has_gas {
        loc(
            world,
            "gas-analyzer-window-temperature-val-text",
            &[
                ("tempK", format!("{:.1}", gas.temperature).into()),
                ("tempC", format!("{:.1}", gas.temperature - T0C).into()),
            ],
        )
    } else {
        loc(world, "generic-not-available-shorthand", &[])
    };
    spawn_label(commands, temperature, style, &temperature_text);
    if has_gas {
        let total: f32 = gas.gases.iter().map(|g| g.amount).sum();
        let parts: Vec<(f32, Color)> = gas
            .gases
            .iter()
            .map(|g| (g.amount, gas_info(world, &g.gas).1))
            .collect();
        bar(commands, cryo, 8.0, total, &parts);
        for entry in &gas.gases {
            let (name, _) = gas_info(world, &entry.gas);
            let percent = if total > 0.0 {
                entry.amount / total * 100.0
            } else {
                0.0
            };
            let text = loc(
                world,
                "gas-analyzer-window-molarity-percentage-text",
                &[
                    ("gasName", name.into()),
                    ("amount", format!("{:.2}", entry.amount).into()),
                    ("percentage", format!("{percent:.1}").into()),
                ],
            );
            colored(commands, cryo, style, &text, DIM);
        }
    }

    // Колба и буфер.
    let catalog = reagents_of(world);
    let has_patient = state.health.target_entity.is_some();
    let capacity = state.beaker_capacity.unwrap_or(FixedPoint2::ZERO);
    let injecting = state
        .injecting
        .iter()
        .flatten()
        .fold(FixedPoint2::ZERO, |sum, (_, q)| sum + *q);
    let chart_capacity = if capacity == FixedPoint2::ZERO {
        50.0
    } else {
        capacity.float()
    };
    let chart_max = chart_capacity - injecting.float();
    let mut available = FixedPoint2::ZERO;
    let mut lowest: Option<(f32, String)> = None;
    let mut parts = Vec::new();
    let mut legend = Vec::new();
    for (reagent, quantity) in state.beaker.iter().flatten() {
        available += *quantity;
        // Колба не вытесняет буфер с полосы.
        let overshoot = (available.float() - chart_max).max(0.0);
        let shown = (quantity.float() - overshoot).max(0.0);
        let info = catalog.get(&reagent.prototype);
        let name = info.map_or_else(|| reagent.prototype.clone(), |i| loc(world, &i.name, &[]));
        let color = info.map_or(Color::WHITE, |i| bevy_color(i.color));
        parts.push((shown, color));
        legend.push(format!("{quantity}u {name}"));
        if let Some(max) = max_temperature_requirement(world, &reagent.prototype)
            && lowest.as_ref().is_none_or(|(t, _)| max < *t)
        {
            lowest = Some((max, name));
        }
    }
    if injecting != FixedPoint2::ZERO {
        parts.push((injecting.float(), INJECTING));
        legend.push(loc(
            world,
            "cryo-pod-window-chems-injecting-tooltip",
            &[("quantity", injecting.to_string().into())],
        ));
    }
    let has_beaker = state.beaker.is_some();
    let is_beaker_empty = injecting + available == FixedPoint2::ZERO;

    // Предупреждения и состояние.
    if world
        .get_resource::<CryoPodEjectErrors>()
        .is_some_and(|e| e.0.contains(&pod))
    {
        warning(
            commands,
            cryo,
            style,
            &loc(world, "cryo-pod-window-error-header", &[]),
            &loc(world, "cryo-pod-window-eject-error", &[]),
        );
    }
    let shows_pressure_warning = !has_correct_pressure;
    if shows_pressure_warning {
        warning(
            commands,
            cryo,
            style,
            &loc(world, "cryo-pod-window-warning-header", &[]),
            &loc(world, "cryo-pod-window-low-pressure-warning", &[]),
        );
    }
    let has_correct_temperature = lowest.as_ref().is_none_or(|(t, _)| *t > gas.temperature);
    if !shows_pressure_warning
        && !has_correct_temperature
        && let Some((max, name)) = &lowest
    {
        warning(
            commands,
            cryo,
            style,
            &loc(world, "cryo-pod-window-warning-header", &[]),
            &loc(
                world,
                "cryo-pod-window-high-temperature-warning",
                &[
                    ("reagent", name.clone().into()),
                    ("temperature", (*max).into()),
                ],
            ),
        );
    }
    let has_temperature_check =
        has_gas && has_correct_temperature && (lowest.is_some() || gas.temperature < T0C);
    let has_chemicals = has_beaker && !is_beaker_empty;
    let is_ready = has_correct_pressure && has_chemicals && has_temperature_check;
    let is_cooling = has_patient
        && lowest
            .as_ref()
            .is_some_and(|(t, _)| state.health.temperature.is_some_and(|body| body > *t));
    let status_key = if !is_ready {
        "cryo-pod-window-status-not-ready"
    } else if is_cooling {
        "cryo-pod-window-status-cooling"
    } else if injecting > FixedPoint2::ZERO {
        "cryo-pod-window-status-injecting"
    } else if has_patient {
        "cryo-pod-window-status-ready-to-inject"
    } else {
        "cryo-pod-window-status-ready-for-patient"
    };
    let status = row(commands, cryo);
    spawn_label(
        commands,
        status,
        style,
        &loc(world, "cryo-pod-window-status", &[]),
    );
    colored(
        commands,
        status,
        style,
        &loc(world, status_key, &[]),
        if is_ready { SKY_BLUE } else { ORANGE },
    );
    checklist_item(
        commands,
        cryo,
        world,
        style,
        "cryo-pod-window-checklist-pressure",
        has_correct_pressure,
    );
    checklist_item(
        commands,
        cryo,
        world,
        style,
        "cryo-pod-window-checklist-chemicals",
        has_chemicals,
    );
    checklist_item(
        commands,
        cryo,
        world,
        style,
        "cryo-pod-window-checklist-temperature",
        has_temperature_check,
    );

    // Полоса колбы.
    if has_beaker || injecting != FixedPoint2::ZERO {
        bar(commands, cryo, 24.0, chart_capacity, &parts);
        for line in legend {
            colored(commands, cryo, style, &line, DIM);
        }
    } else {
        colored(
            commands,
            cryo,
            style,
            &loc(world, "cryo-pod-window-chems-no-beaker", &[]),
            GRAY,
        );
    }

    // Кнопки.
    let buttons = row(commands, cryo);
    for (amount, key, threshold, inclusive) in [
        (1, "cryo-pod-window-inject-1u", 0.1, true),
        (5, "cryo-pod-window-inject-5u", 1.0, false),
        (10, "cryo-pod-window-inject-10u", 5.0, false),
        (20, "cryo-pod-window-inject-20u", 10.0, false),
    ] {
        let too_little = if inclusive {
            available.float() < threshold
        } else {
            available.float() <= threshold
        };
        button(
            commands,
            buttons,
            style,
            &loc(world, key, &[]),
            !has_patient || too_little,
            UiAction::new(move |world| {
                world.send_ui_message(
                    pod,
                    UI_KEY,
                    &CryoPodInjectUiMessage {
                        quantity: FixedPoint2::new(amount),
                    },
                );
            }),
        );
    }
    button(
        commands,
        buttons,
        style,
        &loc(world, "cryo-pod-window-eject-beaker", &[]),
        !has_beaker,
        UiAction::new(move |world| {
            world.send_ui_message(pod, UI_KEY, &CryoPodSimpleUiMessage::EjectBeaker);
        }),
    );
    button(
        commands,
        cryo,
        style,
        &loc(world, "cryo-pod-window-eject-patient", &[]),
        !has_patient,
        UiAction::new(move |world| {
            let locked = world.get::<CryoPod>(pod).is_some_and(|c| c.locked);
            let mut errors = world.get_resource_or_insert_with(CryoPodEjectErrors::default);
            if locked {
                errors.0.insert(pod);
            } else {
                errors.0.remove(&pod);
            }
            world.send_ui_message(pod, UI_KEY, &CryoPodSimpleUiMessage::EjectPatient);
        }),
    );

    // Пациент.
    if has_patient {
        let health = column(commands, sections, None);
        crate::health_analyzer_ui::health_section(commands, health, &state.health, world, style);
        if !state.has_damage {
            colored(
                commands,
                health,
                style,
                &loc(world, "cryo-pod-window-health-no-damage", &[]),
                SKY_BLUE,
            );
        }
    }
}

/// Вид капсулы (`OnAppearanceChange`).
fn update_pod_sprite(world: &mut GameWorld, pod: bevy_ecs::entity::Entity) {
    let (Some(AppearanceValue::Bool(open)), Some(AppearanceValue::Bool(on))) = (
        world.appearance(pod, VISUALS_CONTAINS_ENTITY).cloned(),
        world.appearance(pod, VISUALS_IS_ON).cloned(),
    ) else {
        return;
    };
    let Some(mut sprite) = world.get::<Sprite>(pod).cloned() else {
        return;
    };
    let before = sprite.clone();
    let (base, cover) = (
        sprite.layer_index(BASE_LAYER),
        sprite.layer_index(COVER_LAYER),
    );
    if open {
        if let Some(index) = base {
            sprite.layers[index].state = Some("pod-open".to_owned());
        }
        if let Some(index) = cover {
            sprite.layers[index].visible = false;
        }
    } else {
        if let Some(index) = base {
            sprite.layers[index].state = Some(if on { "pod-on" } else { "pod-off" }.to_owned());
        }
        if let Some(index) = cover {
            sprite.layers[index].state = Some(if on { "cover-on" } else { "cover-off" }.to_owned());
            sprite.layers[index].visible = true;
        }
    }
    if sprite != before
        && let Some(mut current) = world.get_mut::<Sprite>(pod)
    {
        *current = sprite;
    }
}

/// Прежний сдвиг спрайта лежащего в капсуле (`InsideCryoPodComponent.PreviousOffset`).
#[derive(bevy_ecs::component::Component, Debug, Clone, Copy)]
struct PreviousOffset(astrocore_math::Vec2);

/// Лежащий в капсуле рисуется на тайл выше; вышел — сдвиг прежний
/// (`OnCryoPodInsertion`, `OnCryoPodRemoval`).
fn update_inside_offsets(world: &mut GameWorld) {
    let inside: Vec<bevy_ecs::entity::Entity> = world
        .query_filtered::<bevy_ecs::entity::Entity, (
            bevy_ecs::query::With<InsideCryoPod>,
            bevy_ecs::query::With<Sprite>,
            bevy_ecs::query::Without<PreviousOffset>,
        )>()
        .iter(world)
        .collect();
    for entity in inside {
        let Some(offset) = world.get::<Sprite>(entity).map(|s| s.offset) else {
            continue;
        };
        world.entity_mut(entity).insert(PreviousOffset(offset));
        if let Some(mut sprite) = world.get_mut::<Sprite>(entity) {
            sprite.offset = astrocore_math::Vec2::new(0.0, 1.0);
        }
    }
    let left: Vec<(bevy_ecs::entity::Entity, astrocore_math::Vec2)> = world
        .query_filtered::<(bevy_ecs::entity::Entity, &PreviousOffset), bevy_ecs::query::Without<InsideCryoPod>>()
        .iter(world)
        .map(|(e, p)| (e, p.0))
        .collect();
    for (entity, offset) in left {
        world.entity_mut(entity).remove::<PreviousOffset>();
        if let Some(mut sprite) = world.get_mut::<Sprite>(entity) {
            sprite.offset = offset;
        }
    }
}

/// Вид капсул в мире клиента.
pub(crate) fn install(world: &mut GameWorld) {
    world.init_resource::<CryoPodEjectErrors>();
    world.subscribe::<CryoPod, AppearanceChange>(|world, pod, _| update_pod_sprite(world, pod));
    world.subscribe_broadcast::<StateApplied>(|world, _| update_inside_offsets(world));
}

/// Окно криокапсулы.
pub struct CryoPodUiPlugin;

impl Plugin for CryoPodUiPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .resource_mut::<WindowKinds>()
            .register(KIND, window);
    }
}

//! Аномалии на клиенте: при импульсе и сверхкритичности основной слой прячется и
//! показывается анимированный; во время сверхкритичности спрайт растёт до `maxScaleAmount`
//! и становится прозрачнее, по её окончании — прежний размер. Окно сканера: данные аномалии
//! и время до импульса (каждую секунду). Окно генератора: заряды, перезарядка, готовность,
//! кнопка. Образец — клиентские `AnomalySystem`,
//! `AnomalyScannerBoundUserInterface`, `AnomalyScannerMenu`,
//! `AnomalyGeneratorBoundUserInterface`, `AnomalyGeneratorWindow` SS14 @ 2f4a2aad.
//!
//! Нет пока: парения спрайта (`FloatingVisualizer`), экрана сканера на его спрайте,
//! индикатора заряда метателя (`AnomalyStatusControl`).

use astrocore_client::{Game, Sprite, UiAction, UiStyle, WindowKinds};
use astrocore_ecs::{EventWorldExt, GameTime};
use astrocore_loc::LocArg;
use astrocore_math::Vec2;
use astrocore_net::{AppearanceChange, AppearanceValue, AppearanceWorldExt};
use astrocore_ui::{OpenUi, OpenUis, UiWorldExt};
use bevy::prelude::*;
use bevy_ecs::entity::Entity as GameEntity;
use bevy_ecs::world::World as GameWorld;

use crate::anomaly::{
    ANIMATED_LAYER, Anomaly, AnomalyScannerState, AnomalySupercritical, BASE_LAYER,
    IS_PULSING_VISUALS, SUPERCRITICAL_VISUALS,
};
use crate::anomaly_equipment::{AnomalyGeneratorGenerate, AnomalyGeneratorState, GENERATOR_UI_KEY};
use crate::cargo_ui::{button, column, redraw, text};

const SCANNER_KIND: &str = "AnomalyScannerBoundUserInterface";
const GENERATOR_KIND: &str = "AnomalyGeneratorBoundUserInterface";

/// Спрайт увеличен сверхкритичностью. Компонент мира клиента.
#[derive(bevy_ecs::component::Component, Debug, Clone, Copy)]
struct SupercriticalScaled;

fn flag(world: &GameWorld, entity: GameEntity, key: &str) -> bool {
    matches!(
        world.appearance(entity, key),
        Some(AppearanceValue::Bool(true))
    )
}

/// Слои по виду (`OnAppearanceChanged`).
fn on_appearance(world: &mut GameWorld, entity: GameEntity) {
    let pulsing = flag(world, entity, IS_PULSING_VISUALS)
        || flag(world, entity, SUPERCRITICAL_VISUALS)
        || world.get::<AnomalySupercritical>(entity).is_some();
    let Some(mut sprite) = world.get::<Sprite>(entity).cloned() else {
        return;
    };
    let (Some(base), Some(animated)) = (
        sprite.layer_index(BASE_LAYER),
        sprite.layer_index(ANIMATED_LAYER),
    ) else {
        return;
    };
    sprite.layers[base].visible = !pulsing;
    sprite.layers[animated].visible = pulsing;
    if let Some(mut current) = world.get_mut::<Sprite>(entity)
        && *current != sprite
    {
        *current = sprite;
    }
}

/// Размер и прозрачность при сверхкритичности (`Update`).
pub fn supercritical_scale(now: f64, end_time: f64, duration: f64, max_scale: f32) -> (f32, f32) {
    let completion = if duration > 0.0 {
        1.0 - ((end_time - now) / duration) as f32
    } else {
        1.0
    };
    let scale = completion * (max_scale - 1.0) + 1.0;
    let alpha = (65.0 * (1.0 - completion) + 190.0) / 255.0;
    (scale, alpha)
}

fn animate(mut game: ResMut<Game>) {
    let world = &mut game.0;
    let Some(now) = world
        .get_resource::<GameTime>()
        .map(|t| t.cur_time().as_secs_f64())
    else {
        return;
    };
    let growing: Vec<(GameEntity, f64, f64, f32)> = world
        .query::<(GameEntity, &Anomaly, &AnomalySupercritical, &Sprite)>()
        .iter(world)
        .map(|(e, a, s, _)| (e, s.end_time, a.supercritical_duration, s.max_scale_amount))
        .collect();
    for (entity, end_time, duration, max_scale) in growing {
        let (scale, alpha) = supercritical_scale(now, end_time, duration, max_scale);
        if let Some(mut sprite) = world.get_mut::<Sprite>(entity) {
            sprite.scale = Vec2::new(scale, scale);
            if alpha < sprite.color.a {
                sprite.color = sprite.color.with_alpha(alpha);
            }
        }
        world.entity_mut(entity).insert(SupercriticalScaled);
    }
    // Сверхкритичность снята — прежний вид (`OnShutdown`).
    let done: Vec<GameEntity> = world
        .query_filtered::<GameEntity, (
            bevy_ecs::query::With<SupercriticalScaled>,
            bevy_ecs::query::Without<AnomalySupercritical>,
        )>()
        .iter(world)
        .collect();
    for entity in done {
        world.entity_mut(entity).remove::<SupercriticalScaled>();
        if let Some(mut sprite) = world.get_mut::<Sprite>(entity) {
            sprite.scale = Vec2::ONE;
            sprite.color = sprite.color.with_alpha(1.0);
        }
    }
}

/// Строки окна сканера с отсчётом до импульса (`UpdateMenu`).
pub fn scanner_lines(world: &GameWorld, state: &AnomalyScannerState, now: f64) -> Vec<String> {
    let mut lines: Vec<String> = state
        .message
        .iter()
        .map(|l| crate::examine::strip_markup(l))
        .collect();
    if let Some(next) = state.next_pulse_time {
        lines.push(String::new());
        let left = (next - now).max(0.0) as u64;
        let time = format!("{:02}:{:02}", left / 60 % 60, left % 60);
        lines.push(text(
            world,
            "anomaly-scanner-pulse-timer",
            &[("time", LocArg::from(time))],
        ));
    }
    lines
}

fn scanner_window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let Some(state) = ui.state::<AnomalyScannerState>() else {
        return;
    };
    let now = world
        .get_resource::<GameTime>()
        .map_or(0.0, |t| t.cur_time().as_secs_f64());
    let list = column(commands, content);
    for line in scanner_lines(world, &state, now) {
        commands.spawn((ChildOf(list), style.text(line, 13.0)));
    }
}

/// Строки окна генератора (`AnomalyGeneratorWindow`): заряды, перезарядка, готовность.
pub fn generator_lines(
    world: &GameWorld,
    state: &AnomalyGeneratorState,
    now: f64,
) -> (Vec<String>, bool) {
    let charges = if state.fuel_cost > 0 {
        state.fuel_amount / state.fuel_cost
    } else {
        0
    };
    let mut lines = vec![text(
        world,
        "anomaly-generator-charges",
        &[("charges", LocArg::from(charges))],
    )];
    if now > state.cooldown_end_time {
        lines.push(text(world, "anomaly-generator-no-cooldown", &[]));
    } else {
        let left = (state.cooldown_end_time - now) as u64;
        let time = format!("{}:{:02}", left / 60 % 60, left % 60);
        lines.push(text(
            world,
            "anomaly-generator-cooldown",
            &[("time", LocArg::from(time))],
        ));
    }
    let ready = state.fuel_cost <= state.fuel_amount && now > state.cooldown_end_time;
    let key = if ready {
        "anomaly-generator-yes-fire"
    } else {
        "anomaly-generator-no-fire"
    };
    lines.push(text(world, key, &[]));
    (lines, ready)
}

fn generator_window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let generator = ui.entity;
    let Some(state) = ui.state::<AnomalyGeneratorState>() else {
        return;
    };
    let now = world
        .get_resource::<GameTime>()
        .map_or(0.0, |t| t.cur_time().as_secs_f64());
    let (lines, ready) = generator_lines(world, &state, now);
    let list = column(commands, content);
    for line in lines {
        commands.spawn((ChildOf(list), style.text(line, 13.0)));
    }
    button(
        commands,
        content,
        style,
        &text(world, "anomaly-generator-generate", &[]),
        ready,
        UiAction::new(move |world| {
            world.send_ui_message(generator, GENERATOR_UI_KEY, &AnomalyGeneratorGenerate);
        }),
    );
}

/// Отсчёт до импульса: окно перерисовывается раз в секунду.
fn tick_clock(mut game: ResMut<Game>, mut shown: Local<u64>) {
    let world = &mut game.0;
    let open = world.get_resource::<OpenUis>().is_some_and(|o| {
        o.list
            .iter()
            .any(|u| u.kind == SCANNER_KIND || u.kind == GENERATOR_KIND)
    });
    if !open {
        return;
    }
    let second = world
        .get_resource::<GameTime>()
        .map_or(0, |t| t.cur_time().as_secs());
    if *shown != second {
        *shown = second;
        redraw(world);
    }
}

pub(crate) fn install(world: &mut GameWorld) {
    world.subscribe::<Anomaly, AppearanceChange>(|world, entity, _| on_appearance(world, entity));
}

/// Вид аномалий и окно сканера.
pub struct AnomalyViewPlugin;

impl Plugin for AnomalyViewPlugin {
    fn build(&self, app: &mut App) {
        let mut kinds = app.world_mut().resource_mut::<WindowKinds>();
        kinds.register(SCANNER_KIND, scanner_window);
        kinds.register(GENERATOR_KIND, generator_window);
        app.add_systems(Update, (animate, tick_clock));
    }
}

#[cfg(test)]
mod tests;

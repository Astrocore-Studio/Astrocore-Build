//! Окна ботаники на клиенте: анализатор растений (состояние, свойства с отличием от вида,
//! условия, газы, химия плодов, мутации, предупреждения) и лоток (ресурсы, реагенты почвы,
//! предупреждения), а также масштаб плода по силе. Образец — `PlantAnalyzerBoundUserInterface`,
//! `PlantAnalyzerWindow`, `PlantTrayBoundUserInterface`, `PlantTrayWindow`,
//! `BotanyMetricControl`, `PotencyVisualsSystem` клиента SS14 @ 2f4a2aad.
//!
//! Под именем — вид растения (лотка) 64×64; у здоровья, роста и ресурсов лотка — полосы
//! прогресса цветами `BotanySheetlet`.

use astrocore_client::{Sprite, UiSpriteView, UiStyle, WindowKinds, spawn_label};
use astrocore_ecs::EventWorldExt;
use astrocore_net::{AppearanceChange, AppearanceValue, AppearanceWorldExt, NetEntities};
use astrocore_ui::OpenUi;
use bevy::prelude::*;
use bevy_ecs::world::World as GameWorld;

use crate::botany::PotencyVisuals;
use crate::botany::analyzer::{PlantAnalyzerUiState, PlantTrayUiState};
use crate::botany::items::POTENCY_VISUALS;
use crate::chem_master_ui::reagent_name;
use crate::examine::{loc, strip_markup};

const ANALYZER_KIND: &str = "PlantAnalyzerBoundUserInterface";
const TRAY_KIND: &str = "PlantTrayBoundUserInterface";
const DIM: Color = Color::srgb(0.6, 0.6, 0.65);
const GOOD: Color = Color::srgb(0.196, 0.804, 0.196);
const BAD: Color = Color::srgb(0.863, 0.078, 0.235);

/// Число как `0.#` в C#.
pub fn short(value: f32) -> String {
    let rounded = (value * 10.0).round() / 10.0;
    if rounded.fract() == 0.0 {
        format!("{rounded:.0}")
    } else {
        format!("{rounded:.1}")
    }
}

/// Отличие от вида как `(+#.#;-#.#;0)` и его цвет: больше — лучше, кроме сроков.
pub fn delta_text(delta: f32, invert: bool) -> (String, Color) {
    let rounded = (delta * 10.0).round() / 10.0;
    let text = if rounded > 0.0 {
        format!("(+{})", short(rounded))
    } else if rounded < 0.0 {
        format!("(-{})", short(-rounded))
    } else {
        "(0)".to_owned()
    };
    let color = match (rounded > 0.0, rounded < 0.0, invert) {
        (true, _, false) | (_, true, true) => GOOD,
        (_, true, false) | (true, _, true) => BAD,
        _ => DIM,
    };
    (text, color)
}

fn column(commands: &mut Commands, parent: Entity, width: f32) -> Entity {
    commands
        .spawn((
            ChildOf(parent),
            Node {
                flex_direction: FlexDirection::Column,
                min_width: Val::Px(width),
                row_gap: Val::Px(3.0),
                padding: UiRect::all(Val::Px(6.0)),
                ..default()
            },
        ))
        .id()
}

fn heading(commands: &mut Commands, parent: Entity, style: &UiStyle, text: &str) {
    commands
        .spawn((ChildOf(parent), style.text(text, 15.0)))
        .insert(TextColor(Color::WHITE));
}

fn weak(commands: &mut Commands, parent: Entity, style: &UiStyle, text: &str) {
    commands
        .spawn((ChildOf(parent), style.text(text, 13.0)))
        .insert(TextColor(DIM));
}

fn bullets(
    commands: &mut Commands,
    parent: Entity,
    style: &UiStyle,
    lines: &[String],
    empty: &str,
) {
    if lines.is_empty() {
        weak(commands, parent, style, empty);
        return;
    }
    for line in lines {
        spawn_label(
            commands,
            parent,
            style,
            &format!("• {}", strip_markup(line)),
        );
    }
}

fn row(commands: &mut Commands, parent: Entity) -> Entity {
    commands
        .spawn((
            ChildOf(parent),
            Node {
                column_gap: Val::Px(6.0),
                ..default()
            },
        ))
        .id()
}

fn trait_row(
    commands: &mut Commands,
    parent: Entity,
    style: &UiStyle,
    title: &str,
    value: &str,
    delta: Option<(String, Color)>,
) {
    let line = row(commands, parent);
    weak(commands, line, style, title);
    spawn_label(commands, line, style, value);
    if let Some((text, color)) = delta {
        commands
            .spawn((ChildOf(line), style.text(text, 13.0)))
            .insert(TextColor(color));
    }
}

/// Цвета полос (`BotanySheetlet`).
const HEALTH: Color = Color::srgb(0.878, 0.424, 0.459);
const GROWTH: Color = Color::srgb(0.596, 0.765, 0.475);
const WATER: Color = Color::srgb(0.337, 0.714, 0.761);
const NUTRIENTS: Color = Color::srgb(0.898, 0.753, 0.482);
const WEEDS: Color = Color::srgb(0.478, 0.671, 0.333);
const PESTS: Color = Color::srgb(0.820, 0.604, 0.400);
const TOXINS: Color = Color::srgb(0.776, 0.471, 0.867);

/// Полоса прогресса метрики (`BotanyMetricControl.Progress`): доля от 0 до 1.
fn progress_bar(commands: &mut Commands, parent: Entity, progress: f32, color: Color) {
    let bar = commands
        .spawn((
            ChildOf(parent),
            Node {
                height: Val::Px(8.0),
                min_width: Val::Px(200.0),
                ..default()
            },
            BackgroundColor(Color::srgb(0.1, 0.1, 0.12)),
        ))
        .id();
    commands.spawn((
        ChildOf(bar),
        Node {
            width: Val::Percent(progress.clamp(0.0, 1.0) * 100.0),
            ..default()
        },
        BackgroundColor(color),
    ));
}

/// Вид сущности под именем (`SpriteView` 64×64, направление юг).
fn sprite_view(
    commands: &mut Commands,
    parent: Entity,
    world: &GameWorld,
    entity: Option<bevy_ecs::entity::Entity>,
) {
    let Some(entity) = entity.filter(|entity| world.get_entity(*entity).is_ok()) else {
        return;
    };
    commands.spawn((
        ChildOf(parent),
        Node {
            width: Val::Px(64.0),
            height: Val::Px(64.0),
            ..default()
        },
        UiSpriteView {
            entity,
            direction: 0,
        },
    ));
}

/// Доли полос анализатора (`UpdatePlantStatus`): здоровье и рост.
pub fn analyzer_progress(state: &PlantAnalyzerUiState) -> (f32, f32) {
    let health = if state.endurance > 0.0 {
        state.health / state.endurance
    } else {
        1.0
    };
    let growth = if state.ready_for_harvest || state.harvest_age <= 0.0 {
        1.0
    } else {
        state.age as f32 / state.harvest_age
    };
    (health, growth)
}

/// Доля полосы ресурса лотка (`UpdateResource`).
pub fn resource_progress((value, max): (f32, f32)) -> f32 {
    if max > 0.0 { value / max } else { 0.0 }
}

fn condition(world: &GameWorld, range: (Option<f32>, Option<f32>), unit: &str) -> String {
    let unit = loc(world, unit, &[]);
    match range {
        (Some(min), Some(max)) => loc(
            world,
            "botany-ui-condition-range",
            &[
                ("minimum", short(min).into()),
                ("maximum", short(max).into()),
                ("unit", unit.into()),
            ],
        ),
        (Some(min), None) => loc(
            world,
            "botany-ui-condition-minimum",
            &[("minimum", short(min).into()), ("unit", unit.into())],
        ),
        (None, Some(max)) => loc(
            world,
            "botany-ui-condition-maximum",
            &[("maximum", short(max).into()), ("unit", unit.into())],
        ),
        (None, None) => loc(world, "botany-ui-condition-current-missing", &[]),
    }
}

fn analyzer_window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let Some(state) = ui.state::<PlantAnalyzerUiState>() else {
        return;
    };
    heading(commands, content, style, &state.name);
    let target = state
        .target
        .and_then(|net| world.get_resource::<NetEntities>()?.entity(net));
    sprite_view(commands, content, world, target);
    let (health_progress, growth_progress) = analyzer_progress(&state);
    let body = commands
        .spawn((
            ChildOf(content),
            Node {
                column_gap: Val::Px(10.0),
                ..default()
            },
        ))
        .id();
    // Слева: состояние и свойства.
    let left = column(commands, body, 240.0);
    heading(
        commands,
        left,
        style,
        &loc(world, "botany-ui-section-plant", &[]),
    );
    trait_row(
        commands,
        left,
        style,
        &loc(world, "botany-ui-health", &[]),
        &format!("{} / {}", short(state.health), short(state.endurance)),
        None,
    );
    progress_bar(commands, left, health_progress, HEALTH);
    let growth = if state.ready_for_harvest {
        loc(world, "botany-ui-harvest-ready", &[])
    } else {
        format!(
            "{} / {} {}",
            state.age,
            short(state.harvest_age),
            loc(world, "botany-ui-unit-cycles", &[])
        )
    };
    trait_row(
        commands,
        left,
        style,
        &loc(world, "botany-ui-growth", &[]),
        &growth,
        None,
    );
    progress_bar(commands, left, growth_progress, GROWTH);
    heading(
        commands,
        left,
        style,
        &loc(world, "botany-ui-section-traits", &[]),
    );
    trait_row(
        commands,
        left,
        style,
        &loc(world, "botany-ui-age", &[]),
        &state.age.to_string(),
        None,
    );
    trait_row(
        commands,
        left,
        style,
        &loc(world, "botany-ui-growth-stage", &[]),
        &format!("{} / {}", state.growth_stage, state.growth_stages),
        None,
    );
    if let Some(kind) = &state.harvest_type {
        trait_row(
            commands,
            left,
            style,
            &loc(world, "botany-ui-harvest-type", &[]),
            kind,
            None,
        );
    }
    let deltas = state.deltas.unwrap_or_default();
    let traits = [
        (
            "botany-ui-endurance",
            short(state.endurance),
            deltas[0],
            false,
        ),
        (
            "botany-ui-yield",
            state.yield_.to_string(),
            deltas[1],
            false,
        ),
        (
            "botany-ui-lifespan",
            short(state.lifespan),
            deltas[2],
            false,
        ),
        (
            "botany-ui-maturation",
            short(state.maturation),
            deltas[3],
            true,
        ),
        (
            "botany-ui-production",
            short(state.production),
            deltas[4],
            true,
        ),
        ("botany-ui-potency", short(state.potency), deltas[5], false),
    ];
    for (key, value, delta, invert) in traits {
        let delta = state.deltas.map(|_| delta_text(delta, invert));
        trait_row(commands, left, style, &loc(world, key, &[]), &value, delta);
    }
    heading(
        commands,
        left,
        style,
        &loc(world, "botany-ui-section-warnings", &[]),
    );
    bullets(
        commands,
        left,
        style,
        &state.warnings,
        &loc(world, "botany-ui-warnings-none", &[]),
    );
    // Справа: условия, газы, химия, мутации.
    let right = column(commands, body, 260.0);
    heading(
        commands,
        right,
        style,
        &loc(world, "botany-ui-section-conditions", &[]),
    );
    if let Some((low, high)) = state.temperature {
        let text = condition(world, (Some(low), Some(high)), "units-kelvin");
        trait_row(
            commands,
            right,
            style,
            &loc(world, "botany-ui-temperature", &[]),
            &text,
            None,
        );
    }
    if let Some((low, high)) = state.pressure {
        let text = condition(world, (Some(low), Some(high)), "units-k-pascal");
        trait_row(
            commands,
            right,
            style,
            &loc(world, "botany-ui-pressure", &[]),
            &text,
            None,
        );
    }
    if let Some(water) = state.water {
        let text = condition(world, (Some(water), None), "units-u");
        trait_row(
            commands,
            right,
            style,
            &loc(world, "botany-ui-water", &[]),
            &text,
            None,
        );
    }
    if let Some(nutrients) = state.nutrients {
        let text = condition(world, (Some(nutrients), None), "units-u");
        trait_row(
            commands,
            right,
            style,
            &loc(world, "botany-ui-nutrients", &[]),
            &text,
            None,
        );
    }
    let gas_lines = |list: &[(String, f32)]| -> Vec<String> {
        list.iter()
            .map(|(gas, amount)| format!("{gas}: {}", short(*amount)))
            .collect()
    };
    heading(
        commands,
        right,
        style,
        &loc(world, "botany-ui-section-consumed-gases", &[]),
    );
    bullets(
        commands,
        right,
        style,
        &gas_lines(&state.consumed),
        &loc(world, "botany-ui-gases-none", &[]),
    );
    heading(
        commands,
        right,
        style,
        &loc(world, "botany-ui-section-exuded-gases", &[]),
    );
    bullets(
        commands,
        right,
        style,
        &gas_lines(&state.exuded),
        &loc(world, "botany-ui-gases-none", &[]),
    );
    heading(
        commands,
        right,
        style,
        &loc(world, "botany-ui-section-chemicals", &[]),
    );
    let chemicals: Vec<String> = state
        .chemicals
        .iter()
        .map(|(id, amount)| format!("{}: {}", reagent_name(world, id), short(*amount)))
        .collect();
    bullets(
        commands,
        right,
        style,
        &chemicals,
        &loc(world, "botany-ui-chemicals-none", &[]),
    );
    heading(
        commands,
        right,
        style,
        &loc(world, "botany-ui-section-mutations", &[]),
    );
    trait_row(
        commands,
        right,
        style,
        &loc(world, "botany-ui-mutation", &[]),
        &format!(
            "{} / {}",
            short(state.mutation_level),
            short(state.max_mutation_level)
        ),
        None,
    );
    trait_row(
        commands,
        right,
        style,
        &loc(world, "botany-ui-mutation-mod", &[]),
        &format!(
            "{} / {}",
            short(state.mutation_mod),
            short(state.max_mutation_mod)
        ),
        None,
    );
    bullets(
        commands,
        right,
        style,
        &state.mutations,
        &loc(world, "botany-ui-mutations-none", &[]),
    );
}

fn resource(
    world: &GameWorld,
    key: &str,
    (value, max): (f32, f32),
    unit: Option<&str>,
) -> (String, String) {
    let suffix = unit.map_or(String::new(), |u| format!(" {}", loc(world, u, &[])));
    (
        loc(world, key, &[]),
        format!("{} / {}{suffix}", short(value), short(max)),
    )
}

fn tray_window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let Some(state) = ui.state::<PlantTrayUiState>() else {
        return;
    };
    heading(commands, content, style, &state.name);
    sprite_view(commands, content, world, Some(ui.entity));
    let body = column(commands, content, 300.0);
    heading(
        commands,
        body,
        style,
        &loc(world, "botany-ui-section-tray", &[]),
    );
    spawn_label(commands, body, style, &strip_markup(&state.status));
    heading(
        commands,
        body,
        style,
        &loc(world, "botany-ui-section-resources", &[]),
    );
    let resources = [
        ("botany-ui-water", state.water, Some("units-u"), WATER),
        (
            "botany-ui-nutrients",
            state.nutrients,
            Some("units-u"),
            NUTRIENTS,
        ),
        ("botany-ui-weeds", state.weeds, None, WEEDS),
        ("botany-ui-pests", state.pests, None, PESTS),
        ("botany-ui-toxins", state.toxins, None, TOXINS),
    ];
    for (key, level, unit, color) in resources {
        let (title, value) = resource(world, key, level, unit);
        trait_row(commands, body, style, &title, &value, None);
        progress_bar(commands, body, resource_progress(level), color);
    }
    heading(
        commands,
        body,
        style,
        &loc(world, "botany-ui-section-reagents", &[]),
    );
    let reagents: Vec<String> = state
        .reagents
        .iter()
        .map(|(id, quantity)| format!("{}: {quantity}", reagent_name(world, id)))
        .collect();
    bullets(
        commands,
        body,
        style,
        &reagents,
        &loc(world, "botany-ui-reagents-none", &[]),
    );
    heading(
        commands,
        body,
        style,
        &loc(world, "botany-ui-section-warnings", &[]),
    );
    bullets(
        commands,
        body,
        style,
        &state.warnings,
        &loc(world, "botany-ui-warnings-none", &[]),
    );
}

/// Масштаб спрайта плода по силе (`PotencyVisualsSystem.OnAppearanceChange`).
pub fn potency_scale(visuals: &PotencyVisuals, potency: f32) -> f32 {
    let ratio = (potency / 100.0).clamp(0.0, 1.0);
    visuals.minimum_scale + (visuals.maximum_scale - visuals.minimum_scale) * ratio
}

fn on_potency(world: &mut GameWorld, entity: bevy_ecs::entity::Entity) {
    let Some(AppearanceValue::Float(potency)) = world.appearance(entity, POTENCY_VISUALS).cloned()
    else {
        return;
    };
    let Some(visuals) = world.get::<PotencyVisuals>(entity).cloned() else {
        return;
    };
    let scale = potency_scale(&visuals, potency);
    if let Some(mut sprite) = world.get_mut::<Sprite>(entity) {
        sprite.scale = astrocore_math::Vec2::new(scale, scale);
    }
}

/// Подписка вида плода (клиентский `World`).
pub fn install(world: &mut GameWorld) {
    world.subscribe::<PotencyVisuals, AppearanceChange>(|world, entity, _| {
        on_potency(world, entity)
    });
}

/// Окна анализатора и лотка.
pub struct BotanyUiPlugin;

impl Plugin for BotanyUiPlugin {
    fn build(&self, app: &mut App) {
        let mut kinds = app.world_mut().resource_mut::<WindowKinds>();
        kinds.register(ANALYZER_KIND, analyzer_window);
        kinds.register(TRAY_KIND, tray_window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_follows_the_ss14_metrics() {
        let mut state = PlantAnalyzerUiState {
            health: 50.0,
            endurance: 100.0,
            age: 3,
            harvest_age: 12.0,
            ..PlantAnalyzerUiState::default()
        };
        assert_eq!(analyzer_progress(&state), (0.5, 0.25));
        state.endurance = 0.0;
        state.ready_for_harvest = true;
        assert_eq!(analyzer_progress(&state), (1.0, 1.0));
        assert_eq!(resource_progress((30.0, 120.0)), 0.25);
        assert_eq!(resource_progress((30.0, 0.0)), 0.0);
    }

    #[test]
    fn numbers_and_deltas_read_like_the_ss14_window() {
        assert_eq!(short(2.0), "2");
        assert_eq!(short(2.25), "2.3");
        assert_eq!(delta_text(1.5, false), ("(+1.5)".to_owned(), GOOD));
        assert_eq!(delta_text(1.5, true), ("(+1.5)".to_owned(), BAD));
        assert_eq!(delta_text(0.0, false), ("(0)".to_owned(), DIM));
        assert_eq!(delta_text(-2.0, true).1, GOOD);
        let visuals = PotencyVisuals {
            minimum_scale: 1.0,
            maximum_scale: 2.0,
        };
        assert_eq!(potency_scale(&visuals, 50.0), 1.5);
        assert_eq!(potency_scale(&visuals, 400.0), 2.0);
    }
}

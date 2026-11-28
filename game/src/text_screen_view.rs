//! Экраны с текстом на клиенте: каждая буква — слой спрайта из `Effects/text.rsi` (3×5
//! пикселей, шаг 4), строки экрана друг под другом, длинная строка прокручивается по
//! пикселю (если у экрана прокрутка включена), края прячутся на время сдвига, рамка
//! рисуется поверх букв. Таймер экрана: пока идёт отсчёт — «мм:сс» (меньше 100 с — секунды и
//! сотые) в своей строке и свет «идёт», по окончании — надпись по умолчанию и свет «готово».
//! Данные — из внешнего вида (`signal_timer.rs`). Образец — `TextScreenSystem`,
//! `TextScreenVisualsComponent`, `TextScreenTimerVisualsComponent` клиента и `TextScreenVisuals`
//! SS14 @ 2f4a2aad.
//!
//! Время — часы сервера по последнему применённому состоянию.

use std::time::Duration;

use astrocore_client::{Game, Sprite, SpriteLayer};
use astrocore_ecs::{EventWorldExt, GameTime, RegistryWorldExt};
use astrocore_math::{Color, Vec2};
use astrocore_net::{AppearanceChange, AppearanceValue, AppearanceWorldExt, ClientNet};
use bevy::prelude::{App, Plugin, ResMut, Update};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::signal_timer::{
    SCREEN_COLOR, SCREEN_DEFAULT_TEXT, SCREEN_TARGET_TIME, SCREEN_TEXT, SCREEN_TEXT_TIME,
};

/// Начало ключей слоёв букв (`TextMapKey`).
const TEXT_MAP_KEY: &str = "textMapKey";
/// Набор букв (`TextPath`).
const TEXT_PATH: &str = "Effects/text.rsi";
/// Ширина буквы, пикселей (`CharWidth`).
const CHAR_WIDTH: i32 = 4;
/// Пиксель в метрах (`PixelSize`).
const PIXEL_SIZE: f32 = 1.0 / 32.0;
/// Слой света таймера (`TimerVisualLayers.Light`).
pub const TIMER_LIGHT_LAYER: &str = "enum.TimerVisualLayers.Light";

fn default_color() -> Color {
    Color::from_bytes([15, 151, 251, 255])
}
fn seven() -> i32 {
    7
}
fn five() -> usize {
    5
}
fn five_seconds() -> f64 {
    5.0
}
fn tenth() -> f64 {
    0.1
}
fn thirty_two() -> usize {
    32
}
fn two_rows() -> Vec<TextScreenRow> {
    vec![TextScreenRow::default(), TextScreenRow::default()]
}
fn yes() -> bool {
    true
}

/// Строка экрана (`TextScreenRow`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextScreenRow {
    #[serde(skip, default = "infinity")]
    pub next_scroll: f64,
    #[serde(skip, default = "infinity")]
    pub scroll_delay: f64,
    #[serde(default)]
    pub scroll_position: i32,
    /// Ключ слоя и его состояние.
    #[serde(skip)]
    pub layers: Vec<(String, Option<String>)>,
    #[serde(default)]
    pub text: String,
}

fn infinity() -> f64 {
    f64::INFINITY
}

impl Default for TextScreenRow {
    fn default() -> Self {
        Self {
            next_scroll: f64::INFINITY,
            scroll_delay: f64::INFINITY,
            scroll_position: 0,
            layers: Vec::new(),
            text: String::new(),
        }
    }
}

/// Экран (`TextScreenVisualsComponent`). Время — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextScreenVisuals {
    #[serde(default = "default_color")]
    pub color: Color,
    #[serde(skip)]
    pub current_color: Option<Color>,
    #[serde(default)]
    pub text_offset: Vec2,
    #[serde(default = "seven")]
    pub row_offset: i32,
    #[serde(default = "five")]
    pub row_length: usize,
    #[serde(default = "five_seconds")]
    pub max_message_scroll_time: f64,
    #[serde(default = "tenth")]
    pub max_pixel_scroll_time: f64,
    #[serde(default = "thirty_two")]
    pub max_scrolling_characters: usize,
    #[serde(default)]
    pub horizontal_scroll_offset: i32,
    #[serde(default)]
    pub left_invisible_pixels: i32,
    #[serde(default)]
    pub right_invisible_pixels: i32,
    #[serde(default)]
    pub frame_state: Option<SpriteLayer>,
    #[serde(default)]
    pub scroll_enabled: bool,
    #[serde(default = "two_rows")]
    pub row_data: Vec<TextScreenRow>,
    #[serde(skip)]
    pub text_to_display: Option<String>,
    #[serde(skip)]
    pub text_time: f64,
    #[serde(skip)]
    pub new_text_to_display: bool,
    /// Слои созданы (`ComponentStartup`).
    #[serde(skip)]
    pub started: bool,
}

/// Показ таймера: старшее и младшее поле (`TimerDisplay`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimerDisplay(pub i32, pub i32);

impl std::fmt::Display for TimerDisplay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:02}:{:02}", self.0.clamp(0, 99), self.1.clamp(0, 99))
    }
}

/// Таймер экрана (`TextScreenTimerVisualsComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextScreenTimerVisuals {
    #[serde(skip)]
    pub target_time: Option<f64>,
    #[serde(default)]
    pub running_text: String,
    #[serde(default)]
    pub finished_text: String,
    #[serde(default)]
    pub timer_row: i32,
    #[serde(default = "yes")]
    pub show_centiseconds: bool,
    #[serde(skip)]
    pub screen_value: TimerDisplay,
    #[serde(default)]
    pub running_state: Option<String>,
    #[serde(default)]
    pub finished_state: Option<String>,
}

/// Время на клиенте: часы сервера по последнему применённому состоянию.
fn now(world: &World) -> f64 {
    let Some(time) = world.get_resource::<GameTime>() else {
        return 0.0;
    };
    match world.get_resource::<ClientNet>() {
        Some(net) => time.time_of(net.applied).as_secs_f64(),
        None => time.cur_time().as_secs_f64(),
    }
}

/// Показ времени (`ConvertTimeToDisplayValue`).
pub fn convert_time_to_display_value(duration: f64, show_centiseconds: bool) -> TimerDisplay {
    if duration < 0.0 {
        return TimerDisplay(0, 0);
    }
    let millis = duration * 1000.0;
    if show_centiseconds && millis < 100_000.0 {
        let centis = millis as i32 / 10;
        return TimerDisplay(centis / 100, centis % 100);
    }
    let total = Duration::from_secs_f64(duration).as_secs() as i32;
    if millis < 3_600_000.0 {
        return TimerDisplay(total / 60 % 60, total % 60);
    }
    TimerDisplay(total / 3600 % 24, total / 60 % 60)
}

/// Рисунок буквы (`GetStateFromChar`); не латиница и не цифра — нет.
pub fn state_from_char(character: char) -> Option<String> {
    let special = match character {
        '<' => "angle-l",
        '>' => "angle-r",
        '\'' => "apostrophe",
        '\\' => "backslash",
        '[' => "bracket-l",
        ']' => "bracket-r",
        '^' => "caret",
        ':' => "colon",
        ',' => "comma",
        '-' => "dash",
        '=' => "equals",
        '!' => "exclamation",
        '#' => "hash",
        '(' => "paren-l",
        ')' => "paren-r",
        '%' => "percent",
        '.' => "period",
        '+' => "plus",
        '?' => "question",
        '"' => "quotation",
        ';' => "semicolon",
        '/' => "slash",
        '$' => "speso",
        '*' => "star",
        '_' => "underscore",
        c if c.is_ascii_alphanumeric() => return Some(c.to_ascii_lowercase().to_string()),
        _ => return None,
    };
    Some(special.to_owned())
}

/// Текст таймера: время в своей строке (`GetTimerString`).
pub fn timer_string(timer: &TextScreenTimerVisuals, value: TimerDisplay) -> String {
    let Ok(row) = usize::try_from(timer.timer_row) else {
        return timer.running_text.clone();
    };
    let mut strings: Vec<String> = timer.running_text.split('\n').map(str::to_owned).collect();
    if strings.len() <= row {
        strings.resize(row + 1, String::new());
    }
    strings[row] = value.to_string();
    strings.join("\n")
}

/// Слой с ключом, нет — новый сверху (`LayerMapReserve`).
fn reserve_layer(sprite: &mut Sprite, key: &str) -> usize {
    sprite.layer_index(key).unwrap_or_else(|| {
        sprite.layers.push(SpriteLayer {
            map: vec![key.to_owned()],
            ..SpriteLayer::default()
        });
        sprite.layers.len() - 1
    })
}

fn set_layer(sprite: &mut Sprite, key: &str, apply: impl FnOnce(&mut SpriteLayer)) {
    if let Some(index) = sprite.layer_index(key) {
        apply(&mut sprite.layers[index]);
    }
}

/// Слои букв и рамка (`OnStartup`).
fn startup(screen: &mut TextScreenVisuals, sprite: &mut Sprite) {
    screen.started = true;
    if screen.current_color.is_none() {
        screen.current_color = Some(screen.color);
    }
    let color = screen.current_color.unwrap_or(screen.color);
    let max_index = if screen.scroll_enabled {
        screen.row_length + 1
    } else {
        screen.row_length
    };
    for (row_index, row) in screen.row_data.iter_mut().enumerate() {
        for chr in 0..max_index {
            let key = format!("{TEXT_MAP_KEY}{row_index}{chr}");
            let index = reserve_layer(sprite, &key);
            sprite.layers[index].sprite = Some(TEXT_PATH.to_owned());
            sprite.layers[index].color = color;
            row.layers.push((key, None));
        }
    }
    // Рамка поверх букв: прячет края при прокрутке.
    if let Some(frame) = &screen.frame_state {
        sprite.layers.push(frame.clone());
    }
}

/// Сдвиг строки по времени (`ScrollRow`).
fn scroll_row(row: &mut TextScreenRow, now: f64) {
    let mut difference = now - row.next_scroll;
    if difference.is_nan() || difference <= 0.0 {
        difference = 0.0;
    }
    let mut increments = 1;
    if row.scroll_delay > 0.0 {
        increments += (difference / row.scroll_delay).trunc() as i32;
    }
    row.scroll_position += increments;
    row.next_scroll += f64::from(increments) * row.scroll_delay;
}

/// Слои строки (`DrawLayers`).
fn draw_layers(
    screen: &TextScreenVisuals,
    sprite: &mut Sprite,
    row: &mut TextScreenRow,
    row_index: usize,
) {
    let text: Vec<char> = row.text.chars().collect();
    let scrolling = text.len() > screen.row_length;
    let scroll_offset = if scrolling {
        screen.horizontal_scroll_offset
    } else {
        0
    };
    let sub_char_offset = row.scroll_position % CHAR_WIDTH;
    let max_char_index = row.layers.len().min(text.len());
    for j in 0..max_char_index {
        let key = row.layers[j].0.clone();
        let char_index = (j + (row.scroll_position / CHAR_WIDTH) as usize) % text.len();
        let state = state_from_char(text[char_index]);
        let x = (j as f32 - max_char_index as f32 / 2.0 + 0.5) * CHAR_WIDTH as f32
            - sub_char_offset as f32
            + scroll_offset as f32;
        let y = -(row_index as f32) * screen.row_offset as f32;
        let offset = Vec2::new(
            (screen.text_offset.x + x) * PIXEL_SIZE,
            (screen.text_offset.y + y) * PIXEL_SIZE,
        );
        let new_state = state.clone();
        set_layer(sprite, &key, |layer| {
            layer.state = new_state;
            layer.offset = offset;
        });
        row.layers[j] = (key, state);
    }
    for j in max_char_index..row.layers.len() {
        let key = row.layers[j].0.clone();
        set_layer(sprite, &key, |layer| layer.state = None);
        row.layers[j] = (key, None);
    }
    // Края при прокрутке: при росте сдвига текст уходит влево.
    if let (Some(first), Some(last)) = (row.layers.first(), row.layers.last()) {
        let hide_left = scrolling && sub_char_offset >= CHAR_WIDTH - screen.left_invisible_pixels;
        let hide_right = scrolling && sub_char_offset < screen.right_invisible_pixels;
        let (first, last) = (first.0.clone(), last.0.clone());
        set_layer(sprite, &first, |layer| layer.visible = !hide_left);
        set_layer(sprite, &last, |layer| layer.visible = !hide_right);
    }
}

/// Новые строки и их слои (`UpdateAndDrawText`).
fn update_and_draw_text(screen: &mut TextScreenVisuals, sprite: &mut Sprite, now: f64) {
    let texts: Vec<String> = screen
        .text_to_display
        .as_deref()
        .map(|t| t.split('\n').map(str::to_owned).collect())
        .unwrap_or_default();
    let mut rows = std::mem::take(&mut screen.row_data);
    for (i, row) in rows.iter_mut().enumerate() {
        let text = texts.get(i).filter(|t| !t.is_empty());
        let Some(text) = text else {
            for layer in &mut row.layers {
                set_layer(sprite, &layer.0, |l| l.state = None);
                layer.1 = None;
            }
            row.scroll_delay = f64::INFINITY;
            row.next_scroll = f64::INFINITY;
            row.scroll_position = 0;
            row.text.clear();
            continue;
        };
        let length = text.chars().count();
        if !screen.scroll_enabled || length <= screen.row_length {
            row.scroll_delay = f64::INFINITY;
            row.next_scroll = f64::INFINITY;
            row.scroll_position = 0;
            row.text = text.chars().take(screen.row_length).collect();
        } else {
            let row_text: String = text.chars().take(screen.max_scrolling_characters).collect();
            let count = row_text.chars().count();
            row.text = format!(
                "{row_text}{}",
                " ".repeat(screen.row_length.saturating_sub(1))
            );
            let per_pixel = screen.max_message_scroll_time / count as f64 / f64::from(CHAR_WIDTH);
            row.scroll_delay = per_pixel.min(screen.max_pixel_scroll_time);
            row.next_scroll = screen.text_time;
            row.scroll_position = 0;
            scroll_row(row, now);
        }
        draw_layers(screen, sprite, row, i);
    }
    screen.row_data = rows;
}

fn text_value(world: &World, entity: Entity, key: &str) -> Option<String> {
    match world.appearance(entity, key) {
        Some(AppearanceValue::Text(text)) => Some(text.clone()),
        _ => None,
    }
}

fn time_value(world: &World, entity: Entity, key: &str) -> Option<f64> {
    match world.appearance(entity, key) {
        Some(AppearanceValue::Int(ms)) => Some(*ms as f64 / 1000.0),
        Some(AppearanceValue::Float(s)) => Some(f64::from(*s)),
        _ => None,
    }
}

/// Внешний вид пришёл (`OnAppearanceChange`).
fn on_appearance(world: &mut World, entity: Entity) {
    let Some(mut screen) = world.get::<TextScreenVisuals>(entity).cloned() else {
        return;
    };
    let color = text_value(world, entity, SCREEN_COLOR)
        .and_then(|c| Color::parse(&c))
        .unwrap_or(screen.color);
    let mut any_change = screen.current_color != Some(color);
    screen.current_color = Some(color);
    if any_change && let Some(mut sprite) = world.get::<Sprite>(entity).cloned() {
        for row in &screen.row_data {
            for (key, _) in &row.layers {
                set_layer(&mut sprite, key, |layer| layer.color = color);
            }
        }
        if let Some(mut current) = world.get_mut::<Sprite>(entity) {
            *current = sprite;
        }
    }
    let screen_text = text_value(world, entity, SCREEN_TEXT);
    let default_text = text_value(world, entity, SCREEN_DEFAULT_TEXT);
    let scroll_time = time_value(world, entity, SCREEN_TEXT_TIME).unwrap_or_else(|| now(world));
    let target = time_value(world, entity, SCREEN_TARGET_TIME);
    let timer = world.get::<TextScreenTimerVisuals>(entity).cloned();
    match (timer, target) {
        (Some(mut timer), Some(target)) => {
            if let Some(text) = default_text
                && text != timer.finished_text
            {
                timer.finished_text = text;
                any_change = true;
            }
            if let Some(text) = screen_text
                && text != timer.running_text
            {
                timer.running_text = text;
                any_change = true;
            }
            if timer.target_time != Some(target) {
                timer.target_time = Some(target);
                any_change = true;
            }
            if let Some(mut current) = world.get_mut::<TextScreenTimerVisuals>(entity) {
                *current = timer;
            }
        }
        _ => {
            let new_text = screen_text.or(default_text);
            if new_text != screen.text_to_display {
                screen.text_to_display = new_text;
                any_change = true;
            }
        }
    }
    screen.text_time = scroll_time;
    // В SS14 значения приходят пачкой за кадр; здесь — по одному, флаг копится до кадра.
    screen.new_text_to_display |= any_change;
    if let Some(mut current) = world.get_mut::<TextScreenVisuals>(entity) {
        *current = screen;
    }
}

fn set_text_to_display(screen: &mut TextScreenVisuals, text: Option<String>) {
    if screen.text_to_display == text {
        return;
    }
    screen.text_to_display = text;
    screen.new_text_to_display = true;
}

fn timer_light(sprite: &mut Sprite, timer: &TextScreenTimerVisuals, running: bool) {
    let state = if running {
        timer.running_state.clone()
    } else {
        timer.finished_state.clone()
    };
    set_layer(sprite, TIMER_LIGHT_LAYER, |layer| layer.state = state);
}

/// Кадр: таймеры, затем строки — новые или прокрутка (`Update`).
pub fn update(world: &mut World) {
    let now = now(world);
    let entities: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<TextScreenVisuals>>()
        .iter(world)
        .collect();
    for entity in entities {
        let (Some(mut screen), Some(mut sprite)) = (
            world.get::<TextScreenVisuals>(entity).cloned(),
            world.get::<Sprite>(entity).cloned(),
        ) else {
            continue;
        };
        let before = (screen.clone(), sprite.clone());
        if !screen.started {
            startup(&mut screen, &mut sprite);
        }
        let mut timer = world.get::<TextScreenTimerVisuals>(entity).cloned();
        if let Some(timer) = timer.as_mut()
            && let Some(target) = timer.target_time
        {
            if target <= now {
                set_text_to_display(&mut screen, Some(timer.finished_text.clone()));
                timer_light(&mut sprite, timer, false);
                timer.target_time = None;
                timer.screen_value = TimerDisplay(0, 0);
            } else {
                let value = convert_time_to_display_value(target - now, timer.show_centiseconds);
                if value != timer.screen_value {
                    let text = timer_string(timer, value);
                    set_text_to_display(&mut screen, Some(text));
                    timer_light(&mut sprite, timer, true);
                    timer.screen_value = value;
                }
            }
        }
        if screen.new_text_to_display {
            update_and_draw_text(&mut screen, &mut sprite, now);
            screen.new_text_to_display = false;
        } else if screen.scroll_enabled {
            let mut rows = std::mem::take(&mut screen.row_data);
            for (i, row) in rows.iter_mut().enumerate() {
                if row.next_scroll > now {
                    continue;
                }
                scroll_row(row, now);
                draw_layers(&screen, &mut sprite, row, i);
            }
            screen.row_data = rows;
        }
        if let Some(timer) = timer
            && let Some(mut current) = world.get_mut::<TextScreenTimerVisuals>(entity)
            && *current != timer
        {
            *current = timer;
        }
        if before.0 != screen
            && let Some(mut current) = world.get_mut::<TextScreenVisuals>(entity)
        {
            *current = screen;
        }
        if before.1 != sprite
            && let Some(mut current) = world.get_mut::<Sprite>(entity)
        {
            *current = sprite;
        }
    }
}

pub(crate) fn install(world: &mut World) {
    world.register_data_component::<TextScreenVisuals>();
    world.register_data_component::<TextScreenTimerVisuals>();
    world.subscribe::<TextScreenVisuals, AppearanceChange>(|world, entity, _| {
        on_appearance(world, entity)
    });
}

fn tick(mut game: ResMut<Game>) {
    update(&mut game.0);
}

/// Экраны обновляются каждый кадр.
pub struct TextScreenPlugin;

impl Plugin for TextScreenPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, tick);
    }
}

#[cfg(test)]
mod tests;

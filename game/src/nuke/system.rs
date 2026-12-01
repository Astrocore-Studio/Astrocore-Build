//! Работа бомбы: диск в слоте, ввод кода с клавиатуры, закрепление на полу, взвод с
//! объявлением, тревогой и музыкой, сирена за десять секунд, взрыв; разминирование кнопкой
//! (действие на 30 с), откреплением или изъятием диска; пауза после разминирования.
//! Образец — `NukeSystem` SS14 @ 2f4a2aad, сдвиг высоты клавиш — `AudioHelpers.ShiftSemitone`.
//!
//! Как в SS14: открепление бомбы запирает диск, закрепление — отпирает; «взвести» на бомбе,
//! которая не ждёт взвода, начинает разминирование; ноль на клавиатуре поднимает прошлую
//! клавишу на октаву (сдвиг не больше 12 полутонов); песня и её длина общие для всех бомб.

use astrocore_audio::{AudioWorldExt, SoundSpecifier, audio_length};
use astrocore_ecs::{EventWorldExt, GameTime, LifecycleWorldExt};
use astrocore_light::PointLight;
use astrocore_loc::LocArg;
use astrocore_map::{Transform, TransformWorldExt};
use astrocore_net::AppearanceWorldExt;
use astrocore_ui::UiWorldExt;
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;

use super::components::*;
use crate::do_after::{DoAfterArgs, DoAfterDone, DoAfterWorldExt};
use crate::examine::{Examined, loc, strip_markup};
use crate::global_sound::{self, StationEventMusicType};
use crate::item_slots;
use crate::popups::{PopupType, PopupWorldExt};

/// Запас между концом песни и сиреной, с (`NukeSongBuffer`).
const NUKE_SONG_BUFFER: f32 = 1.5;

/// Выбранная при взводе песня и её длина (`_selectedNukeSong`, `_nukeSongLength`).
#[derive(Resource, Debug, Default)]
pub(super) struct NukeSong {
    selected: Option<SoundSpecifier>,
    length: f32,
}

fn nuke(world: &World, entity: Entity) -> Option<Nuke> {
    world.get::<Nuke>(entity).cloned()
}

fn edit(world: &mut World, entity: Entity, change: impl FnOnce(&mut Nuke)) {
    if let Some(mut component) = world.get_mut::<Nuke>(entity) {
        change(&mut component);
    }
}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

fn anchored(world: &World, entity: Entity) -> bool {
    world
        .get::<Transform>(entity)
        .is_some_and(Transform::anchored)
}

fn disk(world: &World, entity: Entity) -> Option<Entity> {
    item_slots::slot_item(world, entity, NUKE_DISK_SLOT)
}

/// Строка случайных цифр (`GenerateRandomNumberString`).
pub fn random_number_string(world: &mut World, length: usize) -> String {
    let mut random = crate::random::random(world);
    (0..length)
        .map(|_| char::from(b'0' + random.range(0, 10) as u8))
        .collect()
}

/// Множитель высоты для сдвига в полутонах (`AudioHelpers.ShiftSemitone`): сдвиг в пределах
/// ±12, высота заменяется, а не умножается.
fn shift_semitone(sound: &SoundSpecifier, shift: i32) -> SoundSpecifier {
    let mut params = sound.params();
    params.pitch = 2f32.powf(shift.clamp(-12, 12) as f32 / 12.0);
    sound.clone().with_params(params)
}

pub(super) fn on_init(world: &mut World, entity: Entity) {
    let Some(component) = nuke(world, entity) else {
        return;
    };
    item_slots::add_item_slot(world, entity, NUKE_DISK_SLOT, component.disk_slot);
    update_status(world, entity);
    update_user_interface(world, entity);
}

pub(super) fn on_map_init(world: &mut World, entity: Entity) {
    let origin_station = crate::stations::owning_station(world, entity);
    let origin_map_grid = world
        .get::<Transform>(entity)
        .map(|t| (t.map(), t.grid()))
        .and_then(|(map, grid)| Some((map?, grid)));
    let length = world.get::<Nuke>(entity).map_or(0, |n| n.code_length);
    let code = random_number_string(world, length);
    edit(world, entity, |n| {
        n.remaining_time = n.timer as f32;
        match origin_station {
            Some(station) => n.origin_station = Some(station),
            None => n.origin_map_grid = origin_map_grid,
        }
        n.code = code;
    });
}

/// Диск в микроволновке (`OnMicrowaved`): один раз сдвигает таймер на случайное время.
pub(super) fn on_microwaved(world: &mut World, disk: Entity) {
    let Some(component) = world.get::<NukeDisk>(disk).cloned() else {
        return;
    };
    if component.time_modifier.is_some() {
        return;
    }
    let seconds = crate::random::random(world)
        .next_gaussian(component.microwave_mean, component.microwave_std);
    if let Some(mut stored) = world.get_mut::<NukeDisk>(disk) {
        stored.time_modifier = Some(seconds);
    }
    let text = loc(world, "nuke-disk-component-microwave", &[]);
    world.popup_entity(&text, disk, PopupType::Medium);
}

pub(super) fn on_item_slot_changed(world: &mut World, entity: Entity, container: &str) {
    if container != NUKE_DISK_SLOT {
        return;
    }
    update_status(world, entity);
    update_user_interface(world, entity);
}

pub(super) fn on_anchor_changed(world: &mut World, entity: Entity, now_anchored: bool) {
    update_user_interface(world, entity);
    let Some(component) = nuke(world, entity) else {
        return;
    };
    // Откреплённую взведённую бомбу можно разминировать и так, но не позже, чем руками.
    if !now_anchored
        && component.status == NukeStatus::Armed
        && component.remaining_time > component.disarm_do_after_length
    {
        disarm_bomb(world, entity);
    }
    update_appearance(world, entity);
}

/// Кнопки окна.
pub(super) fn on_message(world: &mut World, entity: Entity, actor: Entity, message: &NukeMessage) {
    match message {
        NukeMessage::Anchor => on_anchor_pressed(world, entity, actor),
        NukeMessage::KeypadEnter => on_enter_pressed(world, entity),
        NukeMessage::Keypad(value) => on_keypad_pressed(world, entity, *value),
        NukeMessage::KeypadClear => on_clear_pressed(world, entity),
        NukeMessage::Arm => on_arm_pressed(world, entity, actor),
    }
}

/// Закрепить или открепить (`OnAnchorButtonPressed`): только с диском, на полу без космоса.
fn on_anchor_pressed(world: &mut World, entity: Entity, actor: Entity) {
    let Some(component) = nuke(world, entity) else {
        return;
    };
    if component.status == NukeStatus::Armed {
        return;
    }
    if disk(world, entity).is_none() {
        let text = loc(world, "nuke-component-cant-anchor-toggle", &[]);
        world.popup_entity_for(&text, entity, actor, PopupType::MediumCaution);
        return;
    }
    if anchored(world, entity) {
        world.unanchor(entity);
        item_slots::set_lock(world, entity, NUKE_DISK_SLOT, true);
    } else {
        let Some(grid) = world.get::<Transform>(entity).and_then(Transform::grid) else {
            return;
        };
        let Some(at) = world.map_coordinates(entity) else {
            return;
        };
        let cells =
            crate::turf::tiles_in_circle(world, grid, at, component.required_floor_radius, false);
        for cell in cells {
            if crate::turf::is_space_at(world, grid, cell) {
                let text = loc(world, "nuke-component-cant-anchor-floor", &[]);
                world.popup_entity_for(&text, entity, actor, PopupType::MediumCaution);
                return;
            }
        }
        // Закрепление ставит бомбу в центр клетки.
        world.anchor(entity);
        item_slots::set_lock(world, entity, NUKE_DISK_SLOT, false);
    }
    update_user_interface(world, entity);
}

/// Проверить набранный код (`OnEnterButtonPressed`), не чаще раза в секунду.
fn on_enter_pressed(world: &mut World, entity: Entity) {
    let Some(component) = nuke(world, entity) else {
        return;
    };
    if component.status != NukeStatus::AwaitCode {
        return;
    }
    let time = now(world);
    if time < component.last_code_entered_at + ENTER_CODE_COOLDOWN {
        return;
    }
    edit(world, entity, |n| n.last_code_entered_at = time);
    update_status(world, entity);
    update_user_interface(world, entity);
}

fn on_keypad_pressed(world: &mut World, entity: Entity, value: i32) {
    play_keypad_sound(world, entity, value);
    let Some(component) = nuke(world, entity) else {
        return;
    };
    if component.status != NukeStatus::AwaitCode
        || component.entered_code.len() >= component.code_length
    {
        return;
    }
    edit(world, entity, |n| n.entered_code += &value.to_string());
    update_user_interface(world, entity);
}

fn on_clear_pressed(world: &mut World, entity: Entity) {
    let Some(component) = nuke(world, entity) else {
        return;
    };
    world.play_entity(&component.keypad_press_sound, entity, None);
    if component.status != NukeStatus::AwaitCode {
        return;
    }
    edit(world, entity, |n| n.entered_code.clear());
    update_user_interface(world, entity);
}

fn on_arm_pressed(world: &mut World, entity: Entity, actor: Entity) {
    if disk(world, entity).is_none() {
        return;
    }
    let status = world.get::<Nuke>(entity).map(|n| n.status);
    if status == Some(NukeStatus::AwaitArm) && anchored(world, entity) {
        arm_bomb(world, entity);
    } else {
        disarm_bomb_do_after(world, entity, actor);
    }
}

pub(super) fn on_do_after(
    world: &mut World,
    entity: Entity,
    event: &mut DoAfterDone<NukeDisarmDoAfter>,
) {
    if event.handled || event.cancelled {
        return;
    }
    disarm_bomb(world, entity);
    world.raise_broadcast(&mut NukeDisarmSuccess);
    event.handled = true;
}

fn tick_cooldown(world: &mut World, entity: Entity, frame_time: f32) {
    let mut reset = false;
    edit(world, entity, |n| {
        n.cooldown_time -= frame_time;
        if n.cooldown_time <= 0.0 {
            // Бомба снова готова к взводу.
            n.cooldown_time = 0.0;
            n.status = NukeStatus::AwaitArm;
            reset = true;
        }
    });
    if reset {
        update_status(world, entity);
    }
    update_user_interface(world, entity);
}

fn tick_timer(world: &mut World, entity: Entity, frame_time: f32) {
    edit(world, entity, |n| n.remaining_time -= frame_time);
    let Some(component) = nuke(world, entity) else {
        return;
    };
    // Песня начинается так, чтобы кончиться за пару секунд до сирены.
    let (song, song_length) = {
        let song = world.get_resource::<NukeSong>();
        (
            song.and_then(|s| s.selected.clone()),
            song.map_or(0.0, |s| s.length),
        )
    };
    if component.remaining_time <= song_length + component.alert_sound_time + NUKE_SONG_BUFFER
        && !component.played_nuke_song
        && let Some(song) = song
    {
        global_sound::dispatch_station_event_music(
            world,
            entity,
            &song,
            StationEventMusicType::Nuke,
        );
        edit(world, entity, |n| n.played_nuke_song = true);
    }
    // Сирена, когда времени почти не осталось.
    if component.remaining_time <= component.alert_sound_time && !component.played_alert_sound {
        global_sound::play_global_on_station(world, entity, &component.alert_sound, -5.0);
        global_sound::stop_station_event_music(world, entity, StationEventMusicType::Nuke);
        edit(world, entity, |n| n.played_alert_sound = true);
        update_appearance(world, entity);
    }
    if component.remaining_time <= 0.0 {
        edit(world, entity, |n| n.remaining_time = 0.0);
        activate_bomb(world, entity);
    } else {
        update_user_interface(world, entity);
    }
}

/// Таймеры взведённых и остывающих бомб (`Update`).
pub(super) fn update(world: &mut World) {
    let frame_time = world.resource::<GameTime>().frame_time();
    let bombs: Vec<(Entity, NukeStatus)> = world
        .query::<(Entity, &Nuke)>()
        .iter(world)
        .map(|(entity, n)| (entity, n.status))
        .collect();
    for (entity, status) in bombs {
        if world.get_entity(entity).is_err() {
            continue;
        }
        match status {
            NukeStatus::Armed => tick_timer(world, entity, frame_time),
            NukeStatus::Cooldown => tick_cooldown(world, entity, frame_time),
            _ => {}
        }
    }
}

/// Переход состояния (`UpdateStatus`).
fn update_status(world: &mut World, entity: Entity) {
    let Some(component) = nuke(world, entity) else {
        return;
    };
    let disk = disk(world, entity);
    match component.status {
        NukeStatus::AwaitDisk => {
            if disk.is_some() {
                edit(world, entity, |n| n.status = NukeStatus::AwaitCode);
            }
        }
        NukeStatus::AwaitCode => {
            let Some(disk) = disk else {
                edit(world, entity, |n| {
                    n.status = NukeStatus::AwaitDisk;
                    n.entered_code.clear();
                });
                return;
            };
            if component.entered_code == component.code {
                let modifier = world
                    .get::<NukeDisk>(disk)
                    .and_then(|d| d.time_modifier)
                    .unwrap_or(0.0);
                edit(world, entity, |n| {
                    n.status = NukeStatus::AwaitArm;
                    n.remaining_time =
                        (n.timer as f32 + modifier as f32).max(n.minimum_time as f32);
                });
                world.play_entity(&component.access_granted_sound, entity, None);
            } else {
                edit(world, entity, |n| n.entered_code.clear());
                world.play_entity(&component.access_denied_sound, entity, None);
            }
        }
        NukeStatus::AwaitArm => {}
        NukeStatus::Armed => {
            // Диск забрали из взведённой бомбы (например, вызвали обратно).
            if disk.is_none() {
                disarm_bomb(world, entity);
            }
        }
        NukeStatus::Cooldown => {}
    }
}

/// Состояние окна (`UpdateUserInterface`).
pub fn update_user_interface(world: &mut World, entity: Entity) {
    let Some(component) = nuke(world, entity) else {
        return;
    };
    let disk_inserted = disk(world, entity).is_some();
    let state = NukeUiState {
        status: component.status,
        remaining_time: component.remaining_time as i32,
        disk_inserted,
        is_anchored: anchored(world, entity),
        allow_arm: disk_inserted
            && matches!(component.status, NukeStatus::AwaitArm | NukeStatus::Armed),
        entered_code_length: component.entered_code.len(),
        max_code_length: component.code_length,
        cooldown_time: component.cooldown_time as i32,
    };
    world.set_ui_state(entity, NUKE_UI_KEY, &state);
}

/// Звук клавиши по ладу до-миксолидийского блюза (`PlayNukeKeypadSound`).
fn play_keypad_sound(world: &mut World, entity: Entity, number: i32) {
    let Some(component) = nuke(world, entity) else {
        return;
    };
    // 1 2 3 — до, ре, ми-бемоль; 4 5 6 — ми, фа, фа-диез; 7 8 9 — соль, ля, си-бемоль.
    let shift = match number {
        1 => 0,
        2 => 2,
        3 => 3,
        4 => 4,
        5 => 5,
        6 => 6,
        7 => 7,
        8 => 9,
        9 => 10,
        0 => component.last_played_keypad_semitones + 12,
        _ => 0,
    };
    // Ноль не сдвигает октаву дважды.
    if number != 0 {
        edit(world, entity, |n| n.last_played_keypad_semitones = shift);
    }
    let mut sound = shift_semitone(&component.keypad_press_sound, shift);
    let mut params = sound.params();
    params.volume -= 5.0;
    sound = sound.with_params(params);
    world.play_entity(&sound, entity, None);
}

fn set_light(world: &mut World, entity: Entity, enabled: bool) {
    if let Some(mut light) = world.get_mut::<PointLight>(entity) {
        light.enabled = enabled;
    }
}

fn set_beacon(world: &mut World, entity: Entity, enabled: bool) {
    if let Some(mut beacon) = world.get_mut::<crate::ghost::NavMapBeacon>(entity) {
        beacon.enabled = enabled;
    }
}

/// Взвести (`ArmBomb`): тревога станции карты, объявление, звук, песня, огонь, маяк.
pub fn arm_bomb(world: &mut World, entity: Entity) {
    let Some(component) = nuke(world, entity) else {
        return;
    };
    if component.status == NukeStatus::Armed {
        return;
    }
    let map = world.get::<Transform>(entity).and_then(Transform::map);
    let station = map.and_then(|map| crate::stations::station_in_map(world, map));
    // Бомба может быть и не на станции: тогда хотя бы предупредить станцию рядом, а не
    // поднять тревогу на всех станциях.
    if let Some(station) = station {
        crate::alert_level::set_level(
            world,
            station,
            &component.alert_level_on_activate,
            true,
            true,
            true,
            None,
        );
    }
    // Песня выбирается один раз: и для длины, и для проигрывания.
    let selected = world
        .resolve_sound(&component.arm_music)
        .map(|(path, params)| {
            (
                path.clone(),
                SoundSpecifier::path(&path).with_params(params),
            )
        });
    let location = world
        .map_coordinates(entity)
        .map(|at| crate::ghost::nearest_beacon_string(world, at))
        .unwrap_or_default();
    let announcement = loc(
        world,
        "nuke-component-announcement-armed",
        &[
            ("time", LocArg::from(component.remaining_time as i64)),
            ("location", LocArg::from(strip_markup(&location))),
        ],
    );
    let sender = loc(world, "nuke-component-announcement-sender", &[]);
    crate::chat::dispatch_station_announcement(
        world,
        station.unwrap_or(entity),
        &announcement,
        Some(&sender),
        false,
        Some("#FF0000".to_owned()),
    );
    global_sound::play_global_on_station(world, entity, &component.arm_sound, 0.0);
    let length = selected
        .as_ref()
        .and_then(|(path, _)| audio_length(world, path))
        .map_or(0.0, |l| l.as_secs_f32());
    let song = world
        .get_resource_or_insert_with(NukeSong::default)
        .into_inner();
    song.selected = selected.map(|(_, sound)| sound);
    song.length = length;
    // Вращающийся огонь и маяк на карте.
    set_light(world, entity, true);
    set_beacon(world, entity, true);
    item_slots::set_lock(world, entity, NUKE_DISK_SLOT, true);
    if !anchored(world, entity) {
        // Взвод командой администратора.
        world.anchor(entity);
    }
    edit(world, entity, |n| n.status = NukeStatus::Armed);
    update_user_interface(world, entity);
    update_appearance(world, entity);
}

/// Разминировать (`DisarmBomb`): зелёная тревога, объявление, пауза.
pub fn disarm_bomb(world: &mut World, entity: Entity) {
    let Some(component) = nuke(world, entity) else {
        return;
    };
    if component.status != NukeStatus::Armed {
        return;
    }
    if let Some(station) = crate::stations::owning_station(world, entity) {
        crate::alert_level::set_level(
            world,
            station,
            &component.alert_level_on_deactivate,
            true,
            true,
            true,
            None,
        );
    }
    let announcement = loc(world, "nuke-component-announcement-unarmed", &[]);
    let sender = loc(world, "nuke-component-announcement-sender", &[]);
    crate::chat::dispatch_station_announcement(
        world,
        entity,
        &announcement,
        Some(&sender),
        false,
        None,
    );
    edit(world, entity, |n| n.played_nuke_song = false);
    global_sound::play_global_on_station(world, entity, &component.disarm_sound, 0.0);
    global_sound::stop_station_event_music(world, entity, StationEventMusicType::Nuke);
    set_light(world, entity, false);
    set_beacon(world, entity, false);
    item_slots::set_lock(world, entity, NUKE_DISK_SLOT, false);
    edit(world, entity, |n| {
        // Не меньше наименьшего времени.
        n.remaining_time = n.remaining_time.max(n.minimum_time as f32);
        n.played_alert_sound = false;
        n.status = NukeStatus::Cooldown;
        n.cooldown_time = n.cooldown as f32;
    });
    update_user_interface(world, entity);
    update_appearance(world, entity);
}

/// Взвести или разминировать (`ToggleBomb`).
pub fn toggle_bomb(world: &mut World, entity: Entity) {
    if world.get::<Nuke>(entity).map(|n| n.status) == Some(NukeStatus::Armed) {
        disarm_bomb(world, entity);
    } else {
        arm_bomb(world, entity);
    }
}

/// Взрыв (`ActivateBomb`): бомба исчезает.
pub fn activate_bomb(world: &mut World, entity: Entity) {
    let Some(component) = nuke(world, entity) else {
        return;
    };
    if component.exploded {
        return;
    }
    edit(world, entity, |n| n.exploded = true);
    if let Some(at) = world.map_coordinates(entity) {
        crate::explosion::queue_explosion(
            world,
            at,
            &component.explosion_type,
            component.total_intensity,
            component.intensity_slope,
            component.max_intensity,
            Some(entity),
            1.0,
            i32::MAX,
            true,
        );
    }
    let owning_station = world.get::<Transform>(entity).and_then(Transform::grid);
    world.raise_broadcast(&mut NukeExploded { owning_station });
    global_sound::stop_station_event_music(world, entity, StationEventMusicType::Nuke);
    world.delete_entity(entity);
}

/// Поставить время до взрыва (`SetRemainingTime`).
pub fn set_remaining_time(world: &mut World, entity: Entity, timer: f32) {
    edit(world, entity, |n| n.remaining_time = timer);
    update_user_interface(world, entity);
}

/// Разминирование руками (`DisarmBombDoAfter`).
fn disarm_bomb_do_after(world: &mut World, entity: Entity, user: Entity) {
    let Some(component) = nuke(world, entity) else {
        return;
    };
    let mut args = DoAfterArgs::new(
        user,
        f64::from(component.disarm_do_after_length),
        Some(entity),
        None,
        Some(entity),
    );
    args.break_on_damage = true;
    args.break_on_move = true;
    args.need_hand = true;
    if !world.try_start_do_after(args, NukeDisarmDoAfter).ok() {
        return;
    }
    let text = loc(world, "nuke-component-doafter-warning", &[]);
    world.popup_entity_for(&text, user, user, PopupType::LargeCaution);
}

/// Вид: развёрнута ли и какие огни (`UpdateAppearance`).
fn update_appearance(world: &mut World, entity: Entity) {
    let Some(component) = nuke(world, entity) else {
        return;
    };
    let deployed = anchored(world, entity);
    world.set_appearance(entity, VISUALS_DEPLOYED, deployed);
    let state = if component.played_alert_sound {
        NukeVisualState::YoureFucked
    } else if component.status == NukeStatus::Armed {
        NukeVisualState::Armed
    } else {
        NukeVisualState::Idle
    };
    world.set_appearance(entity, VISUALS_STATE, state.name());
}

pub(super) fn on_examined(world: &mut World, entity: Entity, event: &mut Examined) {
    let Some(component) = nuke(world, entity) else {
        return;
    };
    if component.played_alert_sound {
        event.push_markup(loc(world, "nuke-examine-exploding", &[]), 0);
    } else if component.status == NukeStatus::Armed {
        event.push_markup(loc(world, "nuke-examine-armed", &[]), 0);
    }
    let key = if anchored(world, entity) {
        "examinable-anchored"
    } else {
        "examinable-unanchored"
    };
    event.push_markup(loc(world, key, &[]), 0);
}

//! Звонок КПК: мелодия из шести нот, проигрывание с вибрацией, смена мелодии с паузой;
//! мелодия, совпавшая с кодом аплинка, не сохраняется, а открывает или закрывает аплинк.
//! Код аплинка — случайная мелодия на до-мажоре, не совпадающая с уже выданными.
//! Образец — `SharedRingerSystem`, `RingerSystem` сервера, `RingerComponent`,
//! `RingerUplinkComponent`, `RingerAccessUplinkComponent`, `RingerMessagesUI`
//! SS14 @ 2f4a2aad.
//!
//! Как в SS14: новая мелодия КПК при появлении — случайная на до-мажоре; если код
//! привязан к другому КПК, поиск совпадения прекращается; валюту в КПК можно вложить
//! только при открытом аплинке. Отличие: окно звонка получает мелодию состоянием от
//! сервера (в SS14 — сетевым компонентом); вибрацию видят все рядом (в SS14 — в
//! пределах 0,05).

use std::collections::BTreeSet;

use astrocore_audio::{AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{EventWorldExt, GameTime, GameWorldExt, MapInit, RegistryWorldExt, Update};
use astrocore_ui::{BoundUiMessage, UiWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::examine::loc;
use crate::popups::{PopupType, PopupWorldExt};
use crate::store::components::{CurrencyInsertAttempt, STORE_UI_KEY};

/// Ключ окна звонка (`RingerUiKey.Key`).
pub const RINGER_UI_KEY: &str = "enum.RingerUiKey.Key";
/// Длина мелодии (`RingtoneLength`).
pub const RINGTONE_LENGTH: usize = 6;
/// Пауза между нотами, с (`NoteDelay`: 60 / 300).
pub const NOTE_DELAY: f64 = 60.0 / 300.0;

/// Нота (`Note`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Note {
    A,
    Asharp,
    B,
    C,
    Csharp,
    D,
    Dsharp,
    E,
    F,
    Fsharp,
    G,
    Gsharp,
}

impl Note {
    pub const ALL: [Note; 12] = [
        Note::A,
        Note::Asharp,
        Note::B,
        Note::C,
        Note::Csharp,
        Note::D,
        Note::Dsharp,
        Note::E,
        Note::F,
        Note::Fsharp,
        Note::G,
        Note::Gsharp,
    ];

    /// Имя как в SS14: `Asharp`.
    pub fn name(self) -> &'static str {
        match self {
            Note::A => "A",
            Note::Asharp => "Asharp",
            Note::B => "B",
            Note::C => "C",
            Note::Csharp => "Csharp",
            Note::D => "D",
            Note::Dsharp => "Dsharp",
            Note::E => "E",
            Note::F => "F",
            Note::Fsharp => "Fsharp",
            Note::G => "G",
            Note::Gsharp => "Gsharp",
        }
    }

    /// Запись для людей: `A#`.
    pub fn label(self) -> String {
        self.name().replace("sharp", "#")
    }
}

/// Ноты кодов и новых мелодий: до-мажор (`AllowedNotes`).
pub const ALLOWED_NOTES: [Note; 7] = [
    Note::C,
    Note::D,
    Note::E,
    Note::F,
    Note::G,
    Note::A,
    Note::B,
];

fn default_ringtone() -> Vec<Note> {
    vec![Note::A; RINGTONE_LENGTH]
}
fn quarter() -> f64 {
    0.25
}
fn three() -> f32 {
    3.0
}
fn minus_four() -> f32 {
    -4.0
}

/// Звонок (`RingerComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ringer {
    #[serde(default = "default_ringtone")]
    pub ringtone: Vec<Note>,
    #[serde(skip)]
    pub next_ringtone_set_time: f64,
    #[serde(skip)]
    pub next_note_time: Option<f64>,
    /// Пауза между сменами мелодии, с.
    #[serde(default = "quarter")]
    pub cooldown: f64,
    #[serde(skip)]
    pub note_count: usize,
    #[serde(default = "three")]
    pub range: f32,
    #[serde(default = "minus_four")]
    pub volume: f32,
    #[serde(skip)]
    pub active: bool,
}

impl Default for Ringer {
    fn default() -> Self {
        Self {
            ringtone: default_ringtone(),
            next_ringtone_set_time: 0.0,
            next_note_time: None,
            cooldown: quarter(),
            note_count: 0,
            range: three(),
            volume: minus_four(),
            active: false,
        }
    }
}

/// Аплинк за звонком (`RingerUplinkComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RingerUplink {
    pub unlocked: bool,
}

/// Код доступа к магазину (`RingerAccessUplinkComponent`): на магазине аплинка.
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RingerAccessUplink {
    #[serde(default)]
    pub code: Option<Vec<Note>>,
    /// Код открывает только этот КПК.
    #[serde(skip)]
    pub bound_entity: Option<Entity>,
}

/// Выданные коды (`ReservedSerializedRingtones`). Ресурс сервера.
#[derive(Resource, Debug, Default)]
pub struct ReservedRingtones(pub BTreeSet<i32>);

/// Создать код аплинка (`GenerateUplinkCodeEvent`). На магазине.
#[derive(Debug, Clone, Default)]
pub struct GenerateUplinkCode {
    pub code: Option<Vec<Note>>,
}

/// Состояние окна звонка.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RingerUiState {
    pub ringtone: Vec<Note>,
    pub active: bool,
}

/// Проиграть мелодию (`RingerPlayRingtoneMessage`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct RingerPlayRingtoneMessage;

/// Задать мелодию (`RingerSetRingtoneMessage`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RingerSetRingtoneMessage {
    pub ringtone: Vec<Note>,
}

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

/// Мелодия из числа (`TryDeserializeRingtone`): старшая нота — последняя. Как в SS14,
/// ноты берутся из до-мажора, какой бы набор ни передали.
pub fn deserialize_ringtone(notes: &[Note], mut serialized: i32) -> Option<Vec<Note>> {
    let count = notes.len() as i32;
    count.checked_pow(RINGTONE_LENGTH as u32)?;
    let mut ringtone = vec![Note::A; RINGTONE_LENGTH];
    for i in 0..RINGTONE_LENGTH {
        let pow = count.pow((RINGTONE_LENGTH - 1 - i) as u32);
        let value = serialized / pow;
        let note = *ALLOWED_NOTES.get(usize::try_from(value).ok()?)?;
        ringtone[RINGTONE_LENGTH - 1 - i] = note;
        serialized -= value * pow;
    }
    Some(ringtone)
}

/// Мелодия в число (`TrySerializeRingtone`).
pub fn serialize_ringtone(notes: &[Note], ringtone: &[Note]) -> Option<i32> {
    let count = notes.len() as i32;
    count.checked_pow(ringtone.len() as u32)?;
    let mut value = 0;
    for (i, note) in ringtone.iter().enumerate() {
        let index = notes.iter().position(|n| n == note)? as i32;
        value += count.pow(i as u32) * index;
    }
    Some(value)
}

/// Случайное в `[start, end)` мимо исключённых (`NextIntInRangeButExclude`).
fn next_int_excluding(world: &mut World, start: i32, end: i32, excludes: &[i32]) -> i32 {
    let mut excludes = excludes.to_vec();
    excludes.sort_unstable();
    let length = end - start - excludes.len() as i32;
    let mut value = crate::random::random(world).range(0, length) + start;
    for exclude in excludes {
        if exclude > value {
            return value;
        }
        value += 1;
    }
    value
}

/// Случайная мелодия на до-мажоре (`GenerateRingtone`).
pub fn generate_ringtone(
    world: &mut World,
    exclude_reserved: bool,
    reserve: bool,
) -> Option<Vec<Note>> {
    let max = (ALLOWED_NOTES.len() as i32).checked_pow(RINGTONE_LENGTH as u32)?;
    let excludes: Vec<i32> = if exclude_reserved {
        world
            .get_resource_or_insert_with(ReservedRingtones::default)
            .0
            .iter()
            .copied()
            .collect()
    } else {
        Vec::new()
    };
    let generated = next_int_excluding(world, 0, max - 1, &excludes);
    let ringtone = deserialize_ringtone(&ALLOWED_NOTES, generated)?;
    if exclude_reserved && reserve {
        world
            .get_resource_or_insert_with(ReservedRingtones::default)
            .0
            .insert(generated);
    }
    Some(ringtone)
}

/// Разослать состояние окна звонка (`UpdateRingerUi`).
pub fn update_ringer_ui(world: &mut World, ringer: Entity) {
    let Some(comp) = world.get::<Ringer>(ringer) else {
        return;
    };
    let state = RingerUiState {
        ringtone: comp.ringtone.clone(),
        active: comp.active,
    };
    world.set_ui_state(ringer, RINGER_UI_KEY, &state);
}

/// Задать мелодию (`UpdateRingerRingtone`).
pub fn set_ringtone(world: &mut World, ringer: Entity, ringtone: Vec<Note>) {
    if let Some(mut comp) = world.get_mut::<Ringer>(ringer) {
        comp.ringtone = ringtone;
    }
    update_ringer_ui(world, ringer);
}

/// Проиграть мелодию (`RingerPlayRingtone`, `StartRingtone`).
pub fn play_ringtone(world: &mut World, ringer: Entity) {
    let time = now(world);
    {
        let Some(mut comp) = world.get_mut::<Ringer>(ringer) else {
            return;
        };
        if comp.active {
            return;
        }
        comp.active = true;
        comp.note_count = 0;
        comp.next_note_time = Some(time);
    }
    update_ringer_ui(world, ringer);
    let text = loc(world, "comp-ringer-vibration-popup", &[]);
    world.popup_entity(&text, ringer, PopupType::Medium);
}

/// Открыть или закрыть окно звонка (`TryToggleRingerUi`).
pub fn toggle_ringer_ui(world: &mut World, ringer: Entity, actor: Entity) {
    if world.get::<Ringer>(ringer).is_none() {
        return;
    }
    if world.ui_open_for(ringer, RINGER_UI_KEY, actor) {
        world.close_ui(ringer, RINGER_UI_KEY, actor);
    } else if world.open_ui(ringer, RINGER_UI_KEY, actor) {
        update_ringer_ui(world, ringer);
    }
}

/// Закрыть аплинк (`LockUplink`).
pub fn lock_uplink(world: &mut World, entity: Entity) {
    let Some(mut uplink) = world.get_mut::<RingerUplink>(entity) else {
        return;
    };
    uplink.unlocked = false;
    world.close_ui_for_all(entity, STORE_UI_KEY);
}

/// Магазин, код которого совпал с мелодией (`TryMatchRingtoneToStore`).
pub fn match_ringtone_to_store(
    world: &mut World,
    notes: &[Note],
    ringer: Option<Entity>,
) -> Option<Entity> {
    let mut stores: Vec<(Entity, RingerAccessUplink)> = world
        .query::<(Entity, &RingerAccessUplink)>()
        .iter(world)
        .map(|(e, a)| (e, a.clone()))
        .collect();
    stores.sort_by_key(|(e, _)| *e);
    for (store, access) in stores {
        if access.code.as_deref() == Some(notes) {
            if access.bound_entity.is_some() && access.bound_entity != ringer {
                return None;
            }
            return Some(store);
        }
    }
    None
}

/// Мелодия-код открывает или закрывает аплинк (`TryToggleUplink`).
pub fn try_toggle_uplink(world: &mut World, entity: Entity, ringtone: &[Note]) -> bool {
    if world.get::<RingerUplink>(entity).is_none() {
        return false;
    }
    let Some(store) = match_ringtone_to_store(world, ringtone, Some(entity)) else {
        return false;
    };
    if store != entity {
        crate::store::balance::set_remote_store(world, entity, Some(store));
    }
    // `ToggleUplinkInternal`.
    let unlocked = {
        let Some(mut uplink) = world.get_mut::<RingerUplink>(entity) else {
            return false;
        };
        uplink.unlocked = !uplink.unlocked;
        uplink.unlocked
    };
    super::system::update_pda_ui(world, entity);
    if !unlocked {
        world.close_ui_for_all(entity, STORE_UI_KEY);
    }
    true
}

/// Новая мелодия (`OnSetRingtone`): не чаще паузы, ровно шесть нот; код аплинка не
/// сохраняется.
fn on_set_ringtone(world: &mut World, ringer: Entity, ringtone: &[Note]) {
    let time = now(world);
    {
        let Some(mut comp) = world.get_mut::<Ringer>(ringer) else {
            return;
        };
        if comp.next_ringtone_set_time > time {
            return;
        }
        comp.next_ringtone_set_time = time + comp.cooldown;
    }
    if ringtone.len() != RINGTONE_LENGTH {
        return;
    }
    if try_toggle_uplink(world, ringer, ringtone) {
        return;
    }
    set_ringtone(world, ringer, ringtone.to_vec());
}

/// Ноты по очереди (`Update`).
pub fn update_ringers(world: &mut World) {
    let time = now(world);
    let mut ringers: Vec<Entity> = world
        .query::<(Entity, &Ringer)>()
        .iter(world)
        .filter(|(_, r)| r.active && r.next_note_time.is_some_and(|t| time >= t))
        .map(|(e, _)| e)
        .collect();
    ringers.sort();
    for ringer in ringers {
        let Some(comp) = world.get::<Ringer>(ringer).cloned() else {
            continue;
        };
        if let Some(note) = comp.ringtone.get(comp.note_count) {
            let path = format!(
                "/Audio/Effects/RingtoneNotes/{}.ogg",
                note.name().to_lowercase()
            );
            let mut sound = SoundSpecifier::path(&path);
            let mut params = sound.params();
            params.max_distance = comp.range;
            params.volume = comp.volume;
            sound = sound.with_params(params);
            world.play_entity(&sound, ringer, None);
        }
        let finished = {
            let Some(mut comp) = world.get_mut::<Ringer>(ringer) else {
                continue;
            };
            comp.next_note_time = Some(time + NOTE_DELAY);
            comp.note_count += 1;
            if comp.note_count >= RINGTONE_LENGTH {
                comp.active = false;
                comp.next_note_time = None;
                comp.note_count = 0;
                true
            } else {
                false
            }
        };
        if finished {
            update_ringer_ui(world, ringer);
        }
    }
}

pub(super) fn register(world: &mut World) {
    world.register_data_component::<Ringer>();
    world.register_data_component::<RingerUplink>();
    world.register_data_component::<RingerAccessUplink>();
}

pub(super) fn install(world: &mut World) {
    world.register_ui_message::<RingerPlayRingtoneMessage>();
    world.register_ui_message::<RingerSetRingtoneMessage>();
    // Случайная мелодия на до-мажоре (`OnMapInit`).
    world.subscribe::<Ringer, MapInit>(|world, ringer, _| {
        let ringtone = generate_ringtone(world, false, false).unwrap_or_else(default_ringtone);
        set_ringtone(world, ringer, ringtone);
    });
    // Валюту — только в открытый аплинк (`OnCurrencyInsert`).
    world.subscribe::<Ringer, CurrencyInsertAttempt>(|world, ringer, event| {
        if !world
            .get::<RingerUplink>(ringer)
            .is_some_and(|u| u.unlocked)
        {
            event.cancelled = true;
        }
    });
    world.subscribe::<RingerAccessUplink, GenerateUplinkCode>(|world, store, event| {
        let code = generate_ringtone(world, true, true);
        if let Some(mut access) = world.get_mut::<RingerAccessUplink>(store) {
            access.code = code.clone();
        }
        event.code = code;
    });
    world.subscribe::<Ringer, BoundUiMessage<RingerSetRingtoneMessage>>(|world, ringer, event| {
        let ringtone = event.message.ringtone.clone();
        on_set_ringtone(world, ringer, &ringtone);
    });
    world.subscribe::<Ringer, BoundUiMessage<RingerPlayRingtoneMessage>>(|world, ringer, _| {
        play_ringtone(world, ringer);
    });
    world.subscribe_broadcast::<crate::game_ticker::RoundRestartCleanup>(|world, _| {
        world
            .get_resource_or_insert_with(ReservedRingtones::default)
            .0
            .clear();
    });
    world.add_game_systems(Update, update_ringers);
}

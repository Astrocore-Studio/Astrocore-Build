//! Торговые автоматы: запас из набора (`vendingMachineInventory`: категории с обычным,
//! взломанным и контрабандным запасом) при появлении с долей нехватки; выдача по окну — с
//! доступом, 1,2 с выдачи (окно недоступно), звук, предмет у автомата (настенный — перед
//! стеной), с перерезанным проводом выдачи — выстреливает; отказ — 2 с, звук тише; сломанный
//! не открывается и закрывает окно, лечение урона чинит; удар сильнее порога с шансом 25 %
//! выбрасывает случайный товар; ЭМИ выбрасывает товар каждые 5 выдач, пока автомат выключен;
//! пополнение набором при открытой панели за 5 с (до трёх обычных запасов); провода
//! «контрабанда» и «выдача». Образец — `SharedVendingMachineSystem` (с `.Eject`, `.Restock`),
//! `VendingMachineSystem` сервера, `VendingMachineComponent`, `VendingMachineEjectComponent`,
//! `VendingMachineRestockComponent`, `VendingMachineDispenseOnHitComponent`,
//! `VendingMachineShootComponent`, `VendingMachineInventoryPrototype`,
//! `VendingMachineInventoryEntry`, `VendingMachineEjectMessage`,
//! `VendingMachineContrabandWireAction`, `VendingMachineEjectItemWireAction` SS14 @ 2f4a2aad.
//!
//! Вид (`VendingMachineVisualState`) в SS14 считает клиент по сетевым полям; здесь — сервер,
//! значением внешнего вида; запас для окна тоже приходит состоянием окна.
//!
//! Реклама и прощания — `vocalization.rs`.
//!
//! Цена запаса — `pricing.rs`.
//!
//! Взлом электромагнитом открывает взломанный запас и снимает проверку доступа; взламывается
//! только автомат со взломанным запасом.
//!
//! Нет пока: действия
//! «выдать себе» для автомата-призрака
//! (`VendingMachineSelfDispenseEvent`, `OpenVendingUIActionEvent`) — вместе с ролями призраков.

use std::collections::BTreeMap;

use astrocore_audio::{AudioParams, AudioWorldExt, SoundSpecifier, SoundStream};
use astrocore_data::DataNode;
use astrocore_ecs::{
    ComponentStartup, EventWorldExt, GameTime, GameWorldExt, LifecycleWorldExt, MapInit,
    RegistryWorldExt, Update,
};
use astrocore_light::PointLight;
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_map::{SpawnWorldExt, TransformWorldExt};
use astrocore_math::Vec2;
use astrocore_net::AppearanceWorldExt;
use astrocore_prototypes::Prototypes;
use astrocore_ui::{BoundUiMessage, BoundUiOpened, UiWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::activatable_ui::ActivatableUiOpenAttempt;
use crate::damage::DamageChanged;
use crate::destructible::Broken;
use crate::do_after::{DoAfterArgs, DoAfterDone, DoAfterStart, DoAfterWorldExt};
use crate::emag::{EmagType, Emagged, GotEmagged, check_flag, interaction_applies};
use crate::emp::{EmpDisabled, EmpPulse};
use crate::examine::loc;
use crate::interaction::{AfterInteract, WallMount};
use crate::popups::{PopupType, PopupWorldExt};
use crate::power::PowerChanged;

/// Ключ окна (`VendingMachineUiKey.Key`).
pub const UI_KEY: &str = "enum.VendingMachineUiKey.Key";
/// Вид автомата: `Normal`, `Off`, `Broken`, `Eject`, `Deny`.
pub const VISUAL_STATE: &str = "enum.VendingMachineVisuals.VisualState";
/// Расстояние выдачи настенного автомата от стены (`WallVendEjectDistanceFromWall`).
const WALL_VEND_EJECT_DISTANCE: f32 = 1.0;

/// Вид запаса (`InventoryType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum InventoryType {
    Regular,
    Emagged,
    Contraband,
}

/// Строка запаса (`VendingMachineInventoryEntry`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VendingMachineInventoryEntry {
    #[serde(rename = "type")]
    pub kind: InventoryType,
    #[serde(rename = "id")]
    pub id: String,
    pub amount: u32,
}

/// Категория набора (`VendingMachineInventoryCategory`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct InventoryCategory {
    pub name: String,
    /// Значок: прототип сущности (`SpriteSpecifier.EntityPrototype`) или `None`.
    pub icon_entity: Option<String>,
    pub starting: Vec<(String, u32)>,
    pub emagged: Vec<(String, u32)>,
    pub contraband: Vec<(String, u32)>,
}

impl InventoryCategory {
    pub fn inventory(&self, kind: InventoryType) -> &[(String, u32)] {
        match kind {
            InventoryType::Regular => &self.starting,
            InventoryType::Emagged => &self.emagged,
            InventoryType::Contraband => &self.contraband,
        }
    }
}

fn amounts(node: Option<&DataNode>) -> Vec<(String, u32)> {
    node.and_then(DataNode::as_map)
        .map(|map| {
            map.iter()
                .filter_map(|(id, amount)| Some((id.to_owned(), amount.as_str()?.parse().ok()?)))
                .collect()
        })
        .unwrap_or_default()
}

/// Категории набора (`VendingMachineInventoryPrototype.Categories`).
pub fn inventory_categories(world: &World, pack: &str) -> Vec<InventoryCategory> {
    let Some(node) = world
        .get_resource::<Prototypes>()
        .and_then(|p| p.resolved_node("vendingMachineInventory", pack))
    else {
        return Vec::new();
    };
    let Some(list) = node.get("categories").and_then(DataNode::as_seq) else {
        return Vec::new();
    };
    list.iter()
        .map(|category| InventoryCategory {
            name: category
                .get("name")
                .and_then(DataNode::as_str)
                .unwrap_or_default()
                .to_owned(),
            icon_entity: category
                .get("icon")
                .and_then(|icon| icon.get("entity"))
                .and_then(DataNode::as_str)
                .map(str::to_owned),
            starting: amounts(category.get("startingInventory")),
            emagged: amounts(category.get("emaggedInventory")),
            contraband: amounts(category.get("contrabandInventory")),
        })
        .collect()
}

fn one() -> f32 {
    1.0
}

/// Автомат (`VendingMachineComponent`). Запас — по прототипу товара, в порядке добавления.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VendingMachine {
    #[serde(rename = "pack")]
    pub pack_prototype_id: String,
    #[serde(default)]
    pub inventory: Vec<VendingMachineInventoryEntry>,
    #[serde(default)]
    pub emagged_inventory: Vec<VendingMachineInventoryEntry>,
    #[serde(default)]
    pub contraband_inventory: Vec<VendingMachineInventoryEntry>,
    #[serde(default)]
    pub contraband: bool,
    #[serde(default)]
    pub broken: bool,
    #[serde(default = "one")]
    pub initial_stock_quality: f32,
    /// Звук начатого пополнения (`RestockStream`).
    #[serde(skip)]
    pub restock_stream: Option<SoundStream>,
}

impl VendingMachine {
    fn list_mut(&mut self, kind: InventoryType) -> &mut Vec<VendingMachineInventoryEntry> {
        match kind {
            InventoryType::Regular => &mut self.inventory,
            InventoryType::Emagged => &mut self.emagged_inventory,
            InventoryType::Contraband => &mut self.contraband_inventory,
        }
    }
}

fn deny_delay() -> f64 {
    2.0
}

fn eject_delay() -> f64 {
    1.2
}

fn vend_sound() -> Option<SoundSpecifier> {
    Some(
        SoundSpecifier::path("/Audio/Machines/machine_vend.ogg").with_params(AudioParams {
            volume: -4.0,
            variation: Some(0.15),
            ..AudioParams::default()
        }),
    )
}

fn deny_sound() -> Option<SoundSpecifier> {
    Some(SoundSpecifier::path("/Audio/Machines/custom_deny.ogg"))
}

fn eject_force() -> f32 {
    7.5
}

fn eject_range() -> f32 {
    5.0
}

/// Выдача и отказ (`VendingMachineEjectComponent`). Времена — секунды.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VendingMachineEject {
    #[serde(default = "deny_delay")]
    pub deny_delay: f64,
    #[serde(default)]
    pub deny_end: Option<f64>,
    #[serde(default = "eject_delay")]
    pub eject_delay: f64,
    #[serde(default)]
    pub eject_end: Option<f64>,
    #[serde(skip)]
    pub next_item_to_eject: Option<String>,
    #[serde(skip)]
    pub throw_next_item: bool,
    #[serde(default)]
    pub next_emp_eject: f64,
    #[serde(default = "vend_sound")]
    pub sound_vend: Option<SoundSpecifier>,
    #[serde(default = "deny_sound")]
    pub sound_deny: Option<SoundSpecifier>,
    #[serde(default = "eject_force")]
    pub non_limited_eject_force: f32,
    #[serde(default = "eject_range")]
    pub non_limited_eject_range: f32,
}

impl VendingMachineEject {
    pub fn ejecting(&self) -> bool {
        self.eject_end.is_some()
    }

    pub fn denying(&self) -> bool {
        self.deny_end.is_some()
    }
}

fn restock_delay() -> f64 {
    5.0
}

fn restock_start() -> Option<SoundSpecifier> {
    Some(
        SoundSpecifier::path("/Audio/Machines/vending_restock_start.ogg").with_params(
            AudioParams {
                volume: -2.0,
                variation: Some(0.2),
                ..AudioParams::default()
            },
        ),
    )
}

fn restock_done() -> Option<SoundSpecifier> {
    Some(
        SoundSpecifier::path("/Audio/Machines/vending_restock_done.ogg").with_params(AudioParams {
            volume: -2.0,
            variation: Some(0.2),
            ..AudioParams::default()
        }),
    )
}

/// Набор для пополнения (`VendingMachineRestockComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VendingMachineRestock {
    #[serde(default = "restock_delay")]
    pub restock_delay: f64,
    #[serde(default)]
    pub can_restock: Vec<String>,
    #[serde(default = "restock_start")]
    pub sound_restock_start: Option<SoundSpecifier>,
    #[serde(default = "restock_done")]
    pub sound_restock_done: Option<SoundSpecifier>,
}

fn dispense_delay() -> Option<f64> {
    Some(1.0)
}

fn quarter() -> f32 {
    0.25
}

fn two() -> f32 {
    2.0
}

/// Выбрасывает товар от удара (`VendingMachineDispenseOnHitComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VendingMachineDispenseOnHit {
    #[serde(default)]
    pub next_dispense_time: Option<f64>,
    #[serde(default = "dispense_delay")]
    pub next_dispense_delay: Option<f64>,
    #[serde(default = "quarter")]
    pub chance: f32,
    #[serde(default = "two")]
    pub threshold: f32,
}

/// Состояния слоёв вида (`VendingMachineVisualsComponent` клиента).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VendingMachineVisuals {
    #[serde(default)]
    pub off_state: Option<String>,
    #[serde(default)]
    pub screen_state: Option<String>,
    #[serde(default)]
    pub normal_state: Option<String>,
    #[serde(default)]
    pub eject_state: Option<String>,
    #[serde(default)]
    pub deny_state: Option<String>,
    #[serde(default)]
    pub broken_state: Option<String>,
    #[serde(default = "yes")]
    pub loop_deny_animation: bool,
}

fn yes() -> bool {
    true
}

/// Перерезан провод выдачи: товар выстреливает (`VendingMachineShootComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct VendingMachineShoot {}

/// Выдать товар (`VendingMachineEjectMessage`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VendingMachineEjectMessage {
    #[serde(rename = "type")]
    pub kind: InventoryType,
    pub id: String,
}

/// Состояние окна: весь видимый запас и доступность выдачи. В SS14 окно читает сетевой
/// компонент.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VendingMachineUiState {
    pub inventory: Vec<VendingMachineInventoryEntry>,
    pub enabled: bool,
}

/// Пополнение (`RestockDoAfterEvent`).
#[derive(Debug, Clone, Copy)]
pub struct RestockDoAfter;

fn now(world: &World) -> f64 {
    world.resource::<GameTime>().cur_time().as_secs_f64()
}

fn vending(world: &World, entity: Entity) -> Option<VendingMachine> {
    world.get::<VendingMachine>(entity).cloned()
}

/// Добавить запас из набора (`AddInventoryFromPrototype`): с долей нехватки, не больше
/// трёх запасов набора.
fn add_inventory(
    world: &mut World,
    entity: Entity,
    entries: &[(String, u32)],
    kind: InventoryType,
    quality: f32,
) {
    for (id, amount) in entries {
        let exists = world
            .get_resource::<Prototypes>()
            .is_some_and(|p| p.entity(id).is_some());
        if !exists {
            continue;
        }
        let mut restock = *amount;
        let missing = 1.0 - quality;
        let roll = crate::random::random(world).next_f32();
        if roll < missing {
            restock = (*amount as f32 * roll / missing).floor() as u32;
        }
        let Some(mut component) = world.get_mut::<VendingMachine>(entity) else {
            return;
        };
        let list = component.list_mut(kind);
        match list.iter_mut().find(|e| e.id == *id) {
            // Как в SS14: прибавляется полный запас, но предел — от урезанного.
            Some(entry) => entry.amount = (entry.amount + amount).min(3 * restock),
            None => list.push(VendingMachineInventoryEntry {
                kind,
                id: id.clone(),
                amount: restock,
            }),
        }
    }
}

/// Пополнить из набора (`RestockInventoryFromPrototype`).
pub fn restock_inventory_from_prototype(world: &mut World, entity: Entity, quality: f32) {
    let Some(pack) = world
        .get::<VendingMachine>(entity)
        .map(|v| v.pack_prototype_id.clone())
    else {
        return;
    };
    let categories = inventory_categories(world, &pack);
    for kind in [
        InventoryType::Regular,
        InventoryType::Emagged,
        InventoryType::Contraband,
    ] {
        let entries: Vec<(String, u32)> = categories
            .iter()
            .flat_map(|c| c.inventory(kind).iter().cloned())
            .collect();
        add_inventory(world, entity, &entries, kind, quality);
    }
}

/// Весь видимый запас (`GetAllInventory`): взломанный — у взломанного автомата, контрабанда —
/// при перерезанном проводе.
pub fn all_inventory(world: &World, entity: Entity) -> Vec<VendingMachineInventoryEntry> {
    let Some(component) = world.get::<VendingMachine>(entity) else {
        return Vec::new();
    };
    let mut inventory = component.inventory.clone();
    if check_flag(world, entity, EmagType::INTERACTION) {
        inventory.extend(component.emagged_inventory.iter().cloned());
    }
    if component.contraband {
        inventory.extend(component.contraband_inventory.iter().cloned());
    }
    inventory
}

/// То, что есть в наличии (`GetAvailableInventory`).
pub fn available_inventory(world: &World, entity: Entity) -> Vec<VendingMachineInventoryEntry> {
    all_inventory(world, entity)
        .into_iter()
        .filter(|e| e.amount > 0)
        .collect()
}

/// Строка запаса (`GetEntry`): взломанный запас — у взломанного (любым видом) автомата,
/// контрабанда — только при перерезанном проводе.
fn entry_amount(world: &World, entity: Entity, id: &str, kind: InventoryType) -> Option<u32> {
    let component = world.get::<VendingMachine>(entity)?;
    let list = match kind {
        InventoryType::Emagged if world.get::<Emagged>(entity).is_some() => {
            &component.emagged_inventory
        }
        InventoryType::Contraband if component.contraband => &component.contraband_inventory,
        _ => &component.inventory,
    };
    list.iter().find(|e| e.id == id).map(|e| e.amount)
}

fn take_one(world: &mut World, entity: Entity, id: &str, kind: InventoryType) {
    let emagged = world.get::<Emagged>(entity).is_some();
    let Some(mut component) = world.get_mut::<VendingMachine>(entity) else {
        return;
    };
    let contraband = component.contraband;
    let list = match kind {
        InventoryType::Emagged if emagged => &mut component.emagged_inventory,
        InventoryType::Contraband if contraband => &mut component.contraband_inventory,
        _ => &mut component.inventory,
    };
    if let Some(entry) = list.iter_mut().find(|e| e.id == id) {
        entry.amount = entry.amount.saturating_sub(1);
    }
}

/// Вид автомата (`GetVisualState`) и свет.
pub fn update_visuals(world: &mut World, entity: Entity) {
    let Some(component) = vending(world, entity) else {
        return;
    };
    let eject = world.get::<VendingMachineEject>(entity).cloned();
    let state = if component.broken {
        "Broken"
    } else if eject.as_ref().is_some_and(VendingMachineEject::ejecting) {
        "Eject"
    } else if eject.as_ref().is_some_and(VendingMachineEject::denying) {
        "Deny"
    } else if !crate::power::is_powered(world, entity) {
        "Off"
    } else {
        "Normal"
    };
    world.set_appearance(entity, VISUAL_STATE, state);
    if let Some(mut light) = world.get_mut::<PointLight>(entity) {
        let enabled = state != "Broken" && state != "Off";
        if light.enabled != enabled {
            light.enabled = enabled;
        }
    }
}

/// Окно (`UpdateUI`): выдача доступна, пока ничего не выдаётся.
pub fn update_ui(world: &mut World, entity: Entity) {
    let enabled = world
        .get::<VendingMachineEject>(entity)
        .is_some_and(|e| !e.ejecting());
    let state = VendingMachineUiState {
        inventory: all_inventory(world, entity),
        enabled,
    };
    world.set_ui_state(entity, UI_KEY, &state);
}

/// Отказ (`Deny`): звук на 2 громкости тише, вид «отказ» на время.
pub fn deny(world: &mut World, entity: Entity) {
    let Some(eject) = world.get::<VendingMachineEject>(entity).cloned() else {
        return;
    };
    if eject.denying() {
        return;
    }
    let end = now(world) + eject.deny_delay;
    if let Some(mut stored) = world.get_mut::<VendingMachineEject>(entity) {
        stored.deny_end = Some(end);
    }
    if let Some(sound) = &eject.sound_deny {
        let mut params = sound.params();
        params.volume += -2.0;
        world.play_entity(&sound.clone().with_params(params), entity, None);
    }
    update_visuals(world, entity);
}

/// Есть ли доступ (`IsAuthorized`): сам автомат и взломанный автомат — всегда.
pub fn is_authorized(world: &mut World, entity: Entity, sender: Entity) -> bool {
    if entity == sender {
        return true;
    }
    if world.get::<crate::access::AccessReader>(entity).is_none() {
        return true;
    }
    if crate::access::is_allowed(world, sender, entity) || world.get::<Emagged>(entity).is_some() {
        return true;
    }
    let text = loc(
        world,
        "vending-machine-component-try-eject-access-denied",
        &[],
    );
    world.popup_entity_for(&text, entity, sender, PopupType::Small);
    deny(world, entity);
    false
}

/// Начать выдачу (`TryEjectVendorItem`).
pub fn try_eject_vendor_item(
    world: &mut World,
    entity: Entity,
    kind: InventoryType,
    id: &str,
    throw_item: bool,
) {
    let (Some(component), Some(eject)) = (
        vending(world, entity),
        world.get::<VendingMachineEject>(entity).cloned(),
    ) else {
        return;
    };
    if eject.ejecting() || component.broken || !crate::power::is_powered(world, entity) {
        return;
    }
    let amount = entry_amount(world, entity, id, kind);
    let key = match amount {
        None => Some("vending-machine-component-try-eject-invalid-item"),
        Some(0) => Some("vending-machine-component-try-eject-out-of-stock"),
        Some(_) => None,
    };
    if let Some(key) = key {
        let text = loc(world, key, &[]);
        world.popup_entity(&text, entity, PopupType::Small);
        deny(world, entity);
        return;
    }
    let end = now(world) + eject.eject_delay;
    if let Some(mut stored) = world.get_mut::<VendingMachineEject>(entity) {
        stored.eject_end = Some(end);
        stored.next_item_to_eject = Some(id.to_owned());
        stored.throw_next_item = throw_item;
    }
    // Повод попрощаться, когда окно закроют.
    crate::vocalization::set_flag(world, entity, true);
    take_one(world, entity, id, kind);
    update_ui(world, entity);
    update_visuals(world, entity);
    if let Some(sound) = &eject.sound_vend {
        world.play_entity(sound, entity, None);
    }
}

/// С проверкой доступа (`AuthorizedVend`).
pub fn authorized_vend(
    world: &mut World,
    entity: Entity,
    sender: Entity,
    kind: InventoryType,
    id: &str,
) {
    if !is_authorized(world, entity, sender) {
        return;
    }
    if world.get::<VendingMachineEject>(entity).is_none() {
        return;
    }
    let throw = world.get::<VendingMachineShoot>(entity).is_some();
    try_eject_vendor_item(world, entity, kind, id, throw);
}

/// Выдать товар (`EjectItem`): у автомата или перед стеной, при выстреле — бросок.
fn eject_item(world: &mut World, entity: Entity) {
    let Some(eject) = world.get::<VendingMachineEject>(entity).cloned() else {
        return;
    };
    if let Some(mut stored) = world.get_mut::<VendingMachineEject>(entity) {
        stored.next_item_to_eject = None;
        stored.throw_next_item = false;
    }
    let Some(item) = eject.next_item_to_eject else {
        return;
    };
    let Some(mut at) = world.coordinates(entity) else {
        return;
    };
    if let Some(mount) = world.get::<WallMount>(entity).copied() {
        let rotation = world
            .get::<astrocore_map::Transform>(entity)
            .map(astrocore_map::Transform::local_rotation)
            .unwrap_or_default();
        let offset = astrocore_math::Angle(mount.direction.0 + rotation.0).to_world_vec()
            * WALL_VEND_EJECT_DISTANCE;
        at.position += offset;
    }
    let Ok(spawned) = world.spawn_attached(&item, at) else {
        return;
    };
    if eject.throw_next_item {
        let range = eject.non_limited_eject_range;
        let mut random = crate::random::random(world);
        let x = random.next_f32() * 2.0 * range - range;
        let y = random.next_f32() * 2.0 * range - range;
        crate::throwing::try_throw(
            world,
            spawned,
            Vec2::new(x, y),
            eject.non_limited_eject_force,
            None,
            true,
        );
    }
}

/// Случайный товар (`EjectRandom`); `force` — сразу, без проверок и выдачи.
pub fn eject_random(world: &mut World, entity: Entity, throw_item: bool, force: bool) {
    if world.get::<VendingMachineEject>(entity).is_none() {
        return;
    }
    let available = available_inventory(world, entity);
    if available.is_empty() {
        return;
    }
    let index = crate::random::random(world).range(0, available.len() as i32) as usize;
    let item = available[index].clone();
    if force {
        if let Some(mut stored) = world.get_mut::<VendingMachineEject>(entity) {
            stored.next_item_to_eject = Some(item.id.clone());
            stored.throw_next_item = throw_item;
        }
        take_one(world, entity, &item.id, item.kind);
        update_ui(world, entity);
        eject_item(world, entity);
    } else {
        try_eject_vendor_item(world, entity, item.kind, &item.id, throw_item);
    }
}

/// Перерезан или зашит провод выдачи (`SetShooting`).
pub fn set_shooting(world: &mut World, entity: Entity, shoot: bool) {
    if world.get::<VendingMachineEject>(entity).is_none() {
        return;
    }
    if shoot {
        world.entity_mut(entity).insert(VendingMachineShoot {});
    } else {
        world.entity_mut(entity).remove::<VendingMachineShoot>();
    }
}

/// Контрабанда видна или нет (`SetContraband`).
pub fn set_contraband(world: &mut World, entity: Entity, contraband: bool) {
    if let Some(mut component) = world.get_mut::<VendingMachine>(entity) {
        component.contraband = contraband;
    }
    update_ui(world, entity);
}

/// Конец выдачи и отказа (`UpdateEjectState`).
fn update(world: &mut World) {
    let time = now(world);
    let machines: Vec<Entity> = world
        .query_filtered::<Entity, (
            bevy_ecs::query::With<VendingMachine>,
            bevy_ecs::query::With<VendingMachineEject>,
        )>()
        .iter(world)
        .collect();
    for entity in machines {
        let Some(eject) = world.get::<VendingMachineEject>(entity).cloned() else {
            continue;
        };
        if let Some(end) = eject.eject_end
            && time > end
        {
            if let Some(mut stored) = world.get_mut::<VendingMachineEject>(entity) {
                stored.eject_end = None;
            }
            eject_item(world, entity);
            update_ui(world, entity);
            update_visuals(world, entity);
        }
        if let Some(end) = eject.deny_end
            && time > end
        {
            if let Some(mut stored) = world.get_mut::<VendingMachineEject>(entity) {
                stored.deny_end = None;
            }
            update_visuals(world, entity);
        }
    }
    // Перерыв выброса от удара.
    let hits: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<VendingMachineDispenseOnHit>>()
        .iter(world)
        .collect();
    for entity in hits {
        if let Some(mut hit) = world.get_mut::<VendingMachineDispenseOnHit>(entity)
            && hit.next_dispense_time.is_some_and(|next| time > next)
        {
            hit.next_dispense_time = None;
        }
    }
    // Выключенный ЭМИ выбрасывает товар каждые 5 выдач.
    let disabled: Vec<Entity> = world
        .query_filtered::<Entity, (
            bevy_ecs::query::With<EmpDisabled>,
            bevy_ecs::query::With<VendingMachine>,
            bevy_ecs::query::With<VendingMachineEject>,
        )>()
        .iter(world)
        .collect();
    for entity in disabled {
        let Some(eject) = world.get::<VendingMachineEject>(entity).cloned() else {
            continue;
        };
        if eject.next_emp_eject >= time {
            continue;
        }
        eject_random(world, entity, true, false);
        if let Some(mut stored) = world.get_mut::<VendingMachineEject>(entity) {
            stored.next_emp_eject += 5.0 * stored.eject_delay;
        }
    }
}

/// Урон и лечение (`OnDamageChanged`).
fn on_damage_changed(world: &mut World, entity: Entity, event: &mut DamageChanged) {
    let Some(component) = vending(world, entity) else {
        return;
    };
    if !event.damage_increased && component.broken {
        if let Some(mut stored) = world.get_mut::<VendingMachine>(entity) {
            stored.broken = false;
        }
        update_visuals(world, entity);
        return;
    }
    let Some(hit) = world.get::<VendingMachineDispenseOnHit>(entity).cloned() else {
        return;
    };
    let Some(delta) = &event.delta else {
        return;
    };
    if component.broken || hit.next_dispense_time.is_some() {
        return;
    }
    if !(event.damage_increased && delta.total().float() >= hit.threshold)
        || !crate::random::random(world).prob(hit.chance)
    {
        return;
    }
    if let Some(delay) = hit.next_dispense_delay {
        let next = now(world) + delay;
        if let Some(mut stored) = world.get_mut::<VendingMachineDispenseOnHit>(entity) {
            stored.next_dispense_time = Some(next);
        }
    }
    eject_random(world, entity, true, true);
}

fn on_emp_pulse(world: &mut World, entity: Entity, event: &mut EmpPulse) {
    let Some(component) = vending(world, entity) else {
        return;
    };
    if component.broken || !crate::power::is_powered(world, entity) {
        return;
    }
    if world.get::<VendingMachineEject>(entity).is_none() {
        return;
    }
    event.affected = true;
    event.disabled = true;
    let time = now(world);
    if let Some(mut eject) = world.get_mut::<VendingMachineEject>(entity) {
        eject.next_emp_eject = time;
    }
}

/// Пополнение набором (`OnAfterInteract`): подходящий набор, открытая панель, 5 с.
fn on_restock_interact(world: &mut World, kit: Entity, event: &mut AfterInteract) {
    let Some(target) = event.target else {
        return;
    };
    if !event.can_reach || event.handled {
        return;
    }
    let Some(machine) = vending(world, target) else {
        return;
    };
    let Some(restock) = world.get::<VendingMachineRestock>(kit).cloned() else {
        return;
    };
    let user = event.user;
    let args = [
        ("this", LocArg::from(world.entity_arg(kit))),
        ("user", LocArg::from(world.entity_arg(user))),
        ("target", LocArg::from(world.entity_arg(target))),
    ];
    if !restock.can_restock.contains(&machine.pack_prototype_id) {
        let text = loc(world, "vending-machine-restock-invalid-inventory", &args);
        world.popup_cursor(&text, user, PopupType::Small);
        return;
    }
    let open = world
        .get::<crate::wires::WiresPanel>(target)
        .is_some_and(|p| p.open);
    if !open {
        let text = loc(world, "vending-machine-restock-needs-panel-open", &args);
        world.popup_cursor(&text, user, PopupType::Small);
        return;
    }
    event.handled = true;
    let mut do_after = DoAfterArgs::new(
        user,
        restock.restock_delay,
        Some(target),
        Some(kit),
        Some(target),
    );
    do_after.break_on_move = true;
    do_after.break_on_damage = true;
    do_after.need_hand = true;
    if world.try_start_do_after(do_after, RestockDoAfter) == DoAfterStart::Refused {
        return;
    }
    let target_arg = LocArg::from(world.entity_arg(target));
    let user_arg = LocArg::from(world.entity_arg(user));
    let own = loc(
        world,
        "vending-machine-restock-start-self",
        &[("target", target_arg.clone())],
    );
    let others = loc(
        world,
        "vending-machine-restock-start-others",
        &[("user", user_arg), ("target", target_arg)],
    );
    world.popup_entity_split(&own, &others, target, user, PopupType::Medium);
    if let Some(stream) = world
        .get_mut::<VendingMachine>(target)
        .and_then(|mut v| v.restock_stream.take())
    {
        world.stop_net_stream(stream);
    }
    let stream = restock
        .sound_restock_start
        .as_ref()
        .and_then(|sound| world.play_entity_stream(sound, target, None));
    if let Some(mut stored) = world.get_mut::<VendingMachine>(target) {
        stored.restock_stream = stream;
    }
}

fn on_restock_done(world: &mut World, machine: Entity, event: &mut DoAfterDone<RestockDoAfter>) {
    if event.cancelled {
        if let Some(stream) = world
            .get_mut::<VendingMachine>(machine)
            .and_then(|mut v| v.restock_stream.take())
        {
            world.stop_net_stream(stream);
        }
        return;
    }
    let Some(kit) = event.used else {
        return;
    };
    let Some(restock) = world.get::<VendingMachineRestock>(kit).cloned() else {
        return;
    };
    restock_inventory_from_prototype(world, machine, 1.0);
    update_ui(world, machine);
    let user = event.user;
    let target_arg = LocArg::from(world.entity_arg(machine));
    let user_arg = LocArg::from(world.entity_arg(user));
    let own = loc(
        world,
        "vending-machine-restock-done-self",
        &[("target", target_arg.clone())],
    );
    let others = loc(
        world,
        "vending-machine-restock-done-others",
        &[("user", user_arg), ("target", target_arg)],
    );
    world.popup_entity_split(&own, &others, machine, user, PopupType::Medium);
    if let Some(sound) = &restock.sound_restock_done {
        world.play_entity(sound, machine, None);
    }
    world.queue_delete(kit);
}

/// Запас автомата для проверок: прототип → количество обычного запаса.
pub fn regular_amounts(world: &World, entity: Entity) -> BTreeMap<String, u32> {
    world
        .get::<VendingMachine>(entity)
        .map(|v| {
            v.inventory
                .iter()
                .map(|e| (e.id.clone(), e.amount))
                .collect()
        })
        .unwrap_or_default()
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<VendingMachine>();
    world.register_data_component::<VendingMachineEject>();
    world.register_data_component::<VendingMachineRestock>();
    world.register_data_component::<VendingMachineDispenseOnHit>();
    world.register_data_component::<VendingMachineVisuals>();
    world.register_ui_message::<VendingMachineEjectMessage>();
    if !side.is_server() {
        return;
    }
    // Взлом принят, только если есть взломанный запас (`OnEmagged`).
    world.subscribe::<VendingMachine, GotEmagged>(|world, entity, event| {
        if !interaction_applies(world, entity, event) {
            return;
        }
        event.handled = world
            .get::<VendingMachine>(entity)
            .is_some_and(|v| !v.emagged_inventory.is_empty());
    });
    world.subscribe::<Emagged, ComponentStartup>(|world, entity, _| {
        if world.get::<VendingMachine>(entity).is_some() {
            update_ui(world, entity);
        }
    });
    world.subscribe::<VendingMachine, MapInit>(|world, entity, _| {
        let quality = world
            .get::<VendingMachine>(entity)
            .map_or(1.0, |v| v.initial_stock_quality);
        restock_inventory_from_prototype(world, entity, quality);
        update_visuals(world, entity);
    });
    world.subscribe::<VendingMachine, BoundUiMessage<VendingMachineEjectMessage>>(
        |world, entity, event| {
            if !crate::power::is_powered(world, entity) {
                return;
            }
            let message = event.message.clone();
            authorized_vend(world, entity, event.actor, message.kind, &message.id);
        },
    );
    world.subscribe::<VendingMachine, BoundUiOpened>(|world, entity, _| update_ui(world, entity));
    world.subscribe::<VendingMachine, ActivatableUiOpenAttempt>(|world, entity, event| {
        if world
            .get::<VendingMachine>(entity)
            .is_some_and(|v| v.broken)
        {
            event.cancelled = true;
        }
    });
    world.subscribe::<VendingMachine, Broken>(|world, entity, _| {
        if let Some(mut component) = world.get_mut::<VendingMachine>(entity) {
            component.broken = true;
        }
        world.close_ui_for_all(entity, UI_KEY);
        update_visuals(world, entity);
    });
    world.subscribe::<VendingMachine, PowerChanged>(|world, entity, _| {
        update_visuals(world, entity);
    });
    world.subscribe::<VendingMachine, DamageChanged>(on_damage_changed);
    world.subscribe::<VendingMachine, EmpPulse>(on_emp_pulse);
    // Сломанный молчит (`OnTryVocalize`).
    world.subscribe::<VendingMachine, crate::vocalization::TryVocalize>(|world, entity, event| {
        event.cancelled |= world
            .get::<VendingMachine>(entity)
            .is_some_and(|v| v.broken);
    });
    world.subscribe::<VendingMachineRestock, AfterInteract>(on_restock_interact);
    world.subscribe::<VendingMachine, DoAfterDone<RestockDoAfter>>(on_restock_done);
    world.add_game_systems(Update, update);
}

#[cfg(test)]
mod tests;

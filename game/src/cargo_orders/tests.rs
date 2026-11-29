use crate::cargo::try_set_bank_account;
use crate::interaction::InteractionWorldExt;
use astrocore_ecs::GameWorldExt;
use astrocore_map::{ContainerWorldExt, MapGrid, MapWorldExt};

use super::*;
use crate::stations::{StationData, add_grid_to_station};
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r##"
- type: cargoAccount
  id: Cargo
  name: cargo-account-cargo-name
  code: cargo-account-cargo-code
  color: "#b48b57"
  radioChannel: Supply
  acquisitionSlip: Slip
- type: cargoAccount
  id: Medical
  name: cargo-account-medical-name
  code: cargo-account-medical-code
  color: "#5fa8c2"
  radioChannel: Medical
  acquisitionSlip: Slip
- type: cargoProduct
  id: CrateLamps
  name: product-lamps
  product: Lamp
  container:
    entity: Crate
    containerId: entity_storage
  cost: 300
  category: Engineering
  group: market
- type: cargoProduct
  id: LooseLamp
  product: Lamp
  cost: 100
  category: Engineering
  group: market
- type: cargoProduct
  id: SecretLamp
  product: Lamp
  cost: 100
  category: Engineering
  group: SalvageJobReward2
- type: cargoProduct
  id: AbstractLamp
  abstract: true
  product: Lamp
  cost: 1
- type: stack
  id: Credit
  name: stack-credit
  spawn: SpaceCash
  maxCount: 1000
- type: entity
  id: StationEnt
  components:
  - type: StationData
  - type: StationBankAccount
  - type: StationCargoOrderDatabase
    capacity: 5
- type: entity
  id: Console
  components:
  - type: CargoOrderConsole
    removeLimitAccess: [ Quartermaster ]
- type: entity
  id: SlipPrinter
  components:
  - type: CargoOrderConsole
    mode: PrintSlip
- type: entity
  id: LockedConsole
  components:
  - type: AccessReader
    access: [ [ Cargo ] ]
  - type: CargoOrderConsole
- type: entity
  id: SaleConsole
  components:
  - type: CargoPalletConsole
- type: entity
  id: Pallet
  components:
  - type: Transform
    anchored: true
  - type: CargoPallet
    palletType: All
- type: entity
  id: SellPallet
  components:
  - type: Transform
    anchored: true
  - type: CargoPallet
    palletType: Sell
- type: entity
  id: Lamp
  components:
  - type: Item
  - type: StaticPrice
    price: 15
  - type: Physics
    bodyType: Dynamic
  - type: Fixtures
    fixtures:
      fix1:
        shape: !type:PhysShapeAabb
          bounds: "-0.2,-0.2,0.2,0.2"
        density: 20
        mask: [ ItemMask ]
- type: entity
  id: Crate
  components:
  - type: EntityStorage
  - type: StaticPrice
    price: 50
  - type: PaperLabel
    labelSlot:
      whitelist:
        components: [ Paper ]
  - type: Physics
    bodyType: Dynamic
  - type: Fixtures
    fixtures:
      fix1:
        shape: !type:PhysShapeAabb
          bounds: "-0.4,-0.4,0.4,0.4"
        density: 50
        mask: [ MachineMask ]
- type: entity
  id: Lockbox
  parent: Crate
  components:
  - type: OverrideSell
    overrideAccount: Medical
- type: entity
  id: Contraband
  parent: Lamp
  components:
  - type: CargoSellBlacklist
- type: entity
  id: Mouse
  parent: Lamp
  components:
  - type: MobState
- type: entity
  id: PaperCargoInvoice
  components:
  - type: Item
  - type: Paper
- type: entity
  id: Slip
  components:
  - type: Item
  - type: Paper
- type: entity
  id: SpaceCash
  components:
  - type: Item
  - type: Cash
  - type: Stack
    stackType: Credit
    count: 1
  - type: StaticPrice
    price: 0
  - type: StackPrice
    price: 1
- type: entity
  id: Telepad
  components:
  - type: Transform
    anchored: true
  - type: Appearance
  - type: ApcPowerReceiver
    needsPower: false
  - type: CargoTelepad
    delay: 2
- type: entity
  id: Person
  components:
  - type: Access
    tags: [ Quartermaster ]
"##;

struct Scene {
    world: World,
    station: Entity,
    grid: Entity,
    trade: Entity,
}

/// Станция с гридом и торговой станцией; на торговой — `pallets` поддонов закупки.
fn scene(pallets: i32) -> Scene {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    // Торговая станция — меньше и на той же карте, в стороне.
    let map = world
        .get::<Transform>(grid)
        .and_then(Transform::map)
        .unwrap();
    let trade = world.create_grid(map);
    let floor = world
        .get::<MapGrid>(grid)
        .unwrap()
        .tile(TileCoord::new(0, 0, 0));
    world.set_tiles(
        trade,
        (0..10).flat_map(|x| (0..10).map(move |y| (TileCoord::new(x, y, 0), floor))),
    );
    world
        .set_world_position(trade, Vec2::new(100.0, 0.0))
        .unwrap();
    world.entity_mut(trade).insert(TradeStation::default());
    let station_entity = world.spawn_uninitialized();
    crate::job_specials::add_component_from_node(
        &mut world,
        station_entity,
        &astrocore_data::parse_yaml("type: StationData\n").unwrap(),
        false,
    );
    for text in [
        "type: StationBankAccount\n",
        "type: StationCargoOrderDatabase\ncapacity: 5\n",
    ] {
        crate::job_specials::add_component_from_node(
            &mut world,
            station_entity,
            &astrocore_data::parse_yaml(text).unwrap(),
            false,
        );
    }
    add_grid_to_station(&mut world, station_entity, grid, None);
    add_grid_to_station(&mut world, station_entity, trade, None);
    for x in 0..pallets {
        spawn_at(&mut world, "Pallet", trade, x, 0);
    }
    Scene {
        world,
        station: station_entity,
        grid,
        trade,
    }
}

fn order(world: &mut World, console: Entity, product: &str, amount: i32) {
    let user = console;
    on_add_order(
        world,
        console,
        user,
        &CargoConsoleAddOrder {
            requester: "Боб".into(),
            reason: "лампы".into(),
            cargo_product_id: product.into(),
            amount,
        },
    );
}

fn orders(world: &World, station: Entity) -> Vec<CargoOrderData> {
    world
        .get::<StationCargoOrderDatabase>(station)
        .unwrap()
        .orders
        .get("Cargo")
        .cloned()
        .unwrap_or_default()
}

fn run(world: &mut World, seconds: f32) {
    let rate = f32::from(world.resource::<GameTime>().tick_rate);
    for _ in 0..(seconds * rate).ceil() as u32 {
        world.run_tick();
    }
}

fn on_grid(world: &mut World, grid: Entity, prototype: &str) -> Vec<Entity> {
    world
        .query::<(Entity, &MetaData, &Transform)>()
        .iter(world)
        .filter(|(_, meta, transform)| {
            meta.prototype.as_deref() == Some(prototype) && transform.grid() == Some(grid)
        })
        .map(|(e, _, _)| e)
        .collect()
}

#[test]
fn products_follow_console_groups_and_station_markets() {
    let mut s = scene(0);
    let console = spawn_at(&mut s.world, "Console", s.grid, 1, 1);
    let product = cargo_product(&s.world, "CrateLamps").unwrap();
    assert_eq!(product.cost, 300);
    assert_eq!(
        product.container,
        Some(("Crate".into(), "entity_storage".into()))
    );
    // Имя без своего — от прототипа сущности.
    assert_eq!(cargo_product(&s.world, "LooseLamp").unwrap().name, "Lamp");
    assert!(cargo_product(&s.world, "AbstractLamp").is_none());
    // Награда утилизаторов — в группах консоли, но не на рынке станции.
    assert_eq!(
        available_products(&s.world, console),
        vec!["CrateLamps".to_owned(), "LooseLamp".to_owned()]
    );
    order(&mut s.world, console, "SecretLamp", 1);
    order(&mut s.world, console, "Nothing", 1);
    order(&mut s.world, console, "LooseLamp", 0);
    assert!(orders(&s.world, s.station).is_empty());
}

#[test]
fn approved_order_arrives_on_trade_pallets_in_crates_with_invoices() {
    let mut s = scene(3);
    let console = spawn_at(&mut s.world, "Console", s.grid, 1, 1);
    order(&mut s.world, console, "CrateLamps", 2);
    let placed = orders(&s.world, s.station);
    assert_eq!(placed.len(), 1);
    assert!(!placed[0].approved);
    assert_eq!(outstanding_order_count(&s.world, s.station, "Cargo"), 0);

    on_approve_order(&mut s.world, console, console, placed[0].order_id);
    assert!(orders(&s.world, s.station).is_empty());
    assert_eq!(balance(&s.world, s.station, "Cargo"), 2000 - 600);
    let crates = on_grid(&mut s.world, s.trade, "Crate");
    assert_eq!(crates.len(), 2);
    for crate_entity in crates {
        let inside = s
            .world
            .container(
                crate_entity,
                crate::entity_storage::ENTITY_STORAGE_CONTAINER,
            )
            .map(|c| c.entities().to_vec())
            .unwrap_or_default();
        assert_eq!(inside.len(), 1);
        let invoice =
            crate::item_slots::slot_item(&s.world, crate_entity, crate::labels::PAPER_LABEL_SLOT)
                .expect("накладная под этикеткой");
        assert_eq!(
            s.world
                .get::<MetaData>(invoice)
                .unwrap()
                .prototype
                .as_deref(),
            Some("PaperCargoInvoice")
        );
    }
    // Один поддон остался свободным.
    assert_eq!(free_cargo_pallets(&mut s.world, s.trade).len(), 1);
}

#[test]
fn approval_is_refused_without_access_funds_pallets_or_capacity() {
    let mut s = scene(1);
    let locked = spawn_at(&mut s.world, "LockedConsole", s.grid, 1, 1);
    order(&mut s.world, locked, "LooseLamp", 1);
    let id = orders(&s.world, s.station)[0].order_id;
    on_approve_order(&mut s.world, locked, locked, id);
    assert!(!orders(&s.world, s.station)[0].approved);
    s.world
        .entity_mut(locked)
        .remove::<crate::access::AccessReader>();

    // Денег мало.
    try_set_bank_account(&mut s.world, s.station, "Cargo", 50, false);
    on_approve_order(&mut s.world, locked, locked, id);
    assert_eq!(orders(&s.world, s.station).len(), 1);
    try_set_bank_account(&mut s.world, s.station, "Cargo", 1000, false);

    // Поддон занят — заказ не выдан и не одобрен.
    let lamp = spawn_at(&mut s.world, "Lamp", s.trade, 0, 0);
    on_approve_order(&mut s.world, locked, locked, id);
    assert!(!orders(&s.world, s.station)[0].approved);
    assert_eq!(balance(&s.world, s.station, "Cargo"), 1000);
    s.world.delete_entity(lamp);
    on_approve_order(&mut s.world, locked, locked, id);
    assert!(orders(&s.world, s.station).is_empty());
    assert_eq!(balance(&s.world, s.station, "Cargo"), 900);
}

#[test]
fn order_over_capacity_is_snipped_and_the_cut_stays() {
    let mut s = scene(0);
    let console = spawn_at(&mut s.world, "Console", s.grid, 1, 1);
    order(&mut s.world, console, "LooseLamp", 8);
    let id = orders(&s.world, s.station)[0].order_id;
    try_set_bank_account(&mut s.world, s.station, "Cargo", 10, false);
    on_approve_order(&mut s.world, console, console, id);
    // Денег не хватило, но заказ уже урезан до вместимости 5.
    assert_eq!(orders(&s.world, s.station)[0].order_quantity, 5);
}

#[test]
fn pallet_sale_pays_by_distribution_and_lockboxes_pay_their_department() {
    let mut s = scene(0);
    spawn_at(&mut s.world, "SellPallet", s.trade, 5, 5);
    spawn_at(&mut s.world, "SellPallet", s.trade, 6, 5);
    let console = spawn_at(&mut s.world, "SaleConsole", s.trade, 7, 7);
    let lamp = spawn_at(&mut s.world, "Lamp", s.trade, 5, 5);
    let lockbox = spawn_at(&mut s.world, "Lockbox", s.trade, 6, 5);
    let mouse = spawn_at(&mut s.world, "Mouse", s.trade, 5, 5);
    // Ящик с запрещённым внутри не продаётся.
    let crate_entity = spawn_at(&mut s.world, "Crate", s.trade, 6, 5);
    let contraband = spawn_at(&mut s.world, "Contraband", s.trade, 1, 1);
    s.world
        .insert_into_container(
            contraband,
            crate_entity,
            crate::entity_storage::ENTITY_STORAGE_CONTAINER,
        )
        .unwrap();
    // Не на поддоне — не продаётся.
    let away = spawn_at(&mut s.world, "Lamp", s.trade, 9, 9);

    let cargo = balance(&s.world, s.station, "Cargo");
    let medical = balance(&s.world, s.station, "Medical");
    let goods = pallet_goods(&mut s.world, s.trade);
    assert_eq!(goods.len(), 2);
    on_pallet_sale(&mut s.world, console);
    for sold in [lamp, lockbox] {
        assert!(s.world.get_entity(sold).is_err());
    }
    for kept in [mouse, crate_entity, away] {
        assert!(s.world.get_entity(kept).is_ok());
    }
    // Лампа 15: карго половина (7,5 → 8 — к чётному), медикам 15 × 0,1 = 1,5 → 2.
    // Ящик 50: медикам 75 % (37,5 → 38), карго 25 % (12,5 → 12).
    assert_eq!(balance(&s.world, s.station, "Cargo") - cargo, 8 + 12);
    assert_eq!(balance(&s.world, s.station, "Medical") - medical, 2 + 38);
}

#[test]
fn linked_telepad_takes_the_order_and_beams_one_item_per_delay() {
    let mut s = scene(0);
    let console = spawn_at(&mut s.world, "Console", s.grid, 1, 1);
    let pad = spawn_at(&mut s.world, "Telepad", s.grid, 4, 4);
    run(&mut s.world, 0.1);
    s.world
        .get_mut::<crate::device_linking::DeviceLinkSink>(pad)
        .expect("порт приёма заказов")
        .linked_sources
        .insert(console);
    set_telepad_enabled(&mut s.world, pad);
    assert_eq!(
        s.world.get::<CargoTelepad>(pad).unwrap().current_state,
        CargoTelepadState::Idle
    );
    order(&mut s.world, console, "LooseLamp", 2);
    let id = orders(&s.world, s.station)[0].order_id;
    on_approve_order(&mut s.world, console, console, id);
    assert!(orders(&s.world, s.station).is_empty());
    assert_eq!(
        s.world
            .get::<CargoTelepad>(pad)
            .unwrap()
            .current_orders
            .len(),
        1
    );
    assert!(on_grid(&mut s.world, s.grid, "Lamp").is_empty());
    run(&mut s.world, 2.2);
    assert_eq!(on_grid(&mut s.world, s.grid, "Lamp").len(), 1);
    run(&mut s.world, 2.2);
    assert_eq!(on_grid(&mut s.world, s.grid, "Lamp").len(), 2);
    assert!(
        s.world
            .get::<CargoTelepad>(pad)
            .unwrap()
            .current_orders
            .is_empty()
    );
}

#[test]
fn withdrawals_respect_the_limit_and_delay_and_cash_goes_back_in() {
    let mut s = scene(0);
    let console = spawn_at(&mut s.world, "Console", s.grid, 1, 1);
    let person = spawn_at(&mut s.world, "Person", s.grid, 1, 1);
    let withdraw = |world: &mut World, account: Option<&str>, amount: i32| {
        on_withdraw_funds(
            world,
            console,
            person,
            &CargoConsoleWithdrawFunds {
                account: account.map(str::to_owned),
                amount,
            },
        );
    };
    // Лимит — 20 % от 2000.
    withdraw(&mut s.world, None, 401);
    assert_eq!(balance(&s.world, s.station, "Cargo"), 2000);
    withdraw(&mut s.world, None, 400);
    assert_eq!(balance(&s.world, s.station, "Cargo"), 1600);
    let cash = on_grid(&mut s.world, s.grid, "SpaceCash");
    assert_eq!(cash.len(), 1);
    assert_eq!(
        crate::stack::StackWorldExt::stack_count(&s.world, cash[0]),
        400
    );
    // Минута между действиями.
    withdraw(&mut s.world, Some("Medical"), 100);
    assert_eq!(balance(&s.world, s.station, "Medical"), 1000);

    // Квартирмейстер снимает лимит: можно всё, задержка 10 с.
    on_toggle_limit(&mut s.world, console, person);
    assert!(
        s.world
            .get::<CargoOrderConsole>(console)
            .unwrap()
            .transfer_unbounded
    );
    run(&mut s.world, 60.5);
    let medical = balance(&s.world, s.station, "Medical");
    withdraw(&mut s.world, Some("Medical"), 1600);
    assert_eq!(balance(&s.world, s.station, "Cargo"), 0);
    assert_eq!(balance(&s.world, s.station, "Medical"), medical + 1600);

    // Деньги обратно в консоль.
    let at = s.world.map_coordinates(console).unwrap();
    assert!(s.world.interact_using(person, cash[0], console, at));
    assert_eq!(balance(&s.world, s.station, "Cargo"), 400);
}

#[test]
fn slip_printer_prints_and_the_slip_becomes_an_order() {
    let mut s = scene(0);
    let printer = spawn_at(&mut s.world, "SlipPrinter", s.grid, 1, 1);
    let console = spawn_at(&mut s.world, "Console", s.grid, 2, 1);
    order(&mut s.world, printer, "LooseLamp", 3);
    assert!(orders(&s.world, s.station).is_empty());
    // Пауза печати — вторая накладная не выходит.
    order(&mut s.world, printer, "LooseLamp", 3);
    let slips = on_grid(&mut s.world, s.grid, "Slip");
    assert_eq!(slips.len(), 1);
    assert_eq!(
        s.world.get::<CargoSlip>(slips[0]).unwrap().order_quantity,
        3
    );
    let at = s.world.map_coordinates(console).unwrap();
    assert!(s.world.interact_using(console, slips[0], console, at));
    let placed = orders(&s.world, s.station);
    assert_eq!(placed.len(), 1);
    assert_eq!(placed[0].order_quantity, 3);
    assert_eq!(placed[0].requester, "Боб");
    // Отмена.
    on_remove_order(&mut s.world, console, placed[0].order_id);
    assert!(orders(&s.world, s.station).is_empty());
    let _ = s.world.get::<StationData>(s.station);
}

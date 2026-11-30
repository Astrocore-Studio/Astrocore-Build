use astrocore_ecs::GameWorldExt;

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r##"
- type: cargoAccount
  id: Cargo
  name: cargo-account-cargo-name
  code: cargo-account-cargo-code
  color: "#b48b57"
  radioChannel: Supply
  acquisitionSlip: PaperCargoInvoice
- type: entity
  id: StationBank
  components:
  - type: StationBankAccount
- type: entity
  id: Appraiser
  components:
  - type: Item
  - type: UseDelay
  - type: PriceGun
- type: entity
  id: Lamp
  components:
  - type: StaticPrice
    price: 15
"##;

fn run(world: &mut World, seconds: f32) {
    let rate = f32::from(world.resource::<GameTime>().tick_rate);
    for _ in 0..(seconds * rate).ceil() as u32 {
        world.run_tick();
    }
}

#[test]
fn accounts_start_funded_and_earn_income_by_distribution() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let bank = spawn_at(&mut world, "StationBank", grid, 1, 1);
    assert_eq!(balance(&world, bank, "Cargo"), 2000);
    assert_eq!(balance(&world, bank, "Medical"), 1000);
    run(&mut world, 50.5);
    // 2 × 50 = 100: карго 0 %, остальным по 20 %.
    assert_eq!(balance(&world, bank, "Cargo"), 2000);
    assert_eq!(balance(&world, bank, "Medical"), 1020);
    assert_eq!(balance(&world, bank, "Service"), 1020);

    // Выручка: основному половина, остальное по долям.
    let distribution = create_account_distribution(world.get::<StationBankAccount>(bank).unwrap());
    assert_eq!(distribution["Cargo"], 0.5);
    assert!((distribution["Security"] - 0.1).abs() < 1e-9);
    update_bank_account(&mut world, bank, 1000, &distribution);
    assert_eq!(balance(&world, bank, "Cargo"), 2500);
    assert_eq!(balance(&world, bank, "Security"), 1120);

    assert!(!try_adjust_bank_account(
        &mut world, bank, "Clown", 5, false
    ));
    assert!(try_adjust_bank_account(&mut world, bank, "Clown", 5, true));
    assert_eq!(balance(&world, bank, "Clown"), 5);
    assert!(try_set_bank_account(&mut world, bank, "Cargo", 7, false));
    assert_eq!(balance(&world, bank, "Cargo"), 7);
    assert_eq!(
        cargo_account(&world, "Cargo").unwrap().radio_channel,
        "Supply"
    );
}

#[test]
fn price_gun_appraises_and_waits_for_its_delay() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let gun = spawn_at(&mut world, "Appraiser", grid, 1, 1);
    let lamp = spawn_at(&mut world, "Lamp", grid, 1, 1);
    let user = spawn_at(&mut world, "Lamp", grid, 1, 1);
    assert!(appraise(&mut world, gun, lamp, user));
    assert!(!appraise(&mut world, gun, lamp, user));
}

fn funding_scene() -> (World, Entity, Entity) {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let bank = world.spawn(crate::stations::StationData::default()).id();
    crate::job_specials::add_component_from_node(
        &mut world,
        bank,
        &astrocore_data::parse_yaml("type: StationBankAccount\n").unwrap(),
        false,
    );
    crate::stations::add_grid_to_station(&mut world, bank, grid, None);
    let console = spawn_at(&mut world, "Lamp", grid, 1, 1);
    world.entity_mut(console).insert(FundingAllocationConsole {
        set_distribution_sound: cargo_ping(),
    });
    (world, bank, console)
}

fn percents(list: &[(&str, i32)]) -> BTreeMap<String, i32> {
    list.iter().map(|(k, v)| ((*k).to_owned(), *v)).collect()
}

#[test]
fn funding_console_sets_shares_summing_to_one_hundred() {
    let (mut world, bank, console) = funding_scene();
    let set = |world: &mut World, list: &[(&str, i32)], primary: f64, lockbox: f64| {
        set_funding_allocation(
            world,
            console,
            console,
            &SetFundingAllocation {
                percents: percents(list),
                primary_cut: primary,
                lockbox_cut: lockbox,
            },
        );
    };
    let shares = |world: &World| world.get::<StationBankAccount>(bank).unwrap().clone();
    // Без основного счёта — пять отделов; сумма не 100 — отказ.
    set(
        &mut world,
        &[
            ("Engineering", 50),
            ("Medical", 10),
            ("Science", 10),
            ("Security", 10),
            ("Service", 10),
        ],
        0.5,
        0.75,
    );
    assert_eq!(shares(&world).revenue_distribution["Engineering"], 0.2);
    // С основным счётом при выключенной настройке — не то число счетов.
    set(
        &mut world,
        &[
            ("Cargo", 0),
            ("Engineering", 60),
            ("Medical", 10),
            ("Science", 10),
            ("Security", 10),
            ("Service", 10),
        ],
        0.5,
        0.75,
    );
    assert_eq!(shares(&world).revenue_distribution["Engineering"], 0.2);
    set(
        &mut world,
        &[
            ("Engineering", 60),
            ("Medical", 10),
            ("Science", 10),
            ("Security", 10),
            ("Service", 10),
        ],
        0.3,
        0.9,
    );
    let bank_now = shares(&world);
    assert_eq!(bank_now.revenue_distribution["Engineering"], 0.6);
    assert_eq!(bank_now.revenue_distribution["Cargo"], 0.0);
    assert_eq!(bank_now.primary_cut, 0.3);
    assert_eq!(bank_now.lockbox_cut, 0.9);
    // Долю вне 0…1 не принять, остальное — да.
    set(
        &mut world,
        &[
            ("Engineering", 20),
            ("Medical", 20),
            ("Science", 20),
            ("Security", 20),
            ("Service", 20),
        ],
        1.5,
        0.9,
    );
    let bank_now = shares(&world);
    assert_eq!(bank_now.revenue_distribution["Medical"], 0.2);
    assert_eq!(bank_now.primary_cut, 0.3);
    // Настройка запрещает менять долю основного счёта.
    world
        .set_cvar(&ALLOW_PRIMARY_CUT_ADJUSTMENT, false)
        .unwrap();
    set(
        &mut world,
        &[
            ("Engineering", 20),
            ("Medical", 20),
            ("Science", 20),
            ("Security", 20),
            ("Service", 20),
        ],
        0.1,
        0.9,
    );
    assert_eq!(shares(&world).primary_cut, 0.3);
}

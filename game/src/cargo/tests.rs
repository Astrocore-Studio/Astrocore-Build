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

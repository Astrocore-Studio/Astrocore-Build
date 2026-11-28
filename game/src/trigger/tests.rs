use astrocore_ecs::{GameWorldExt, LifecycleWorldExt};

use super::*;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: sinkPort
  id: Trigger
  name: signal-port-name-trigger
- type: sourcePort
  id: Trigger
  name: signal-port-name-trigger
- type: sinkPort
  id: Open
  name: signal-port-name-open
- type: entity
  id: SignalBomb
  components:
  - type: TriggerOnSignal
  - type: SignalOnTrigger
  - type: DeleteOnTrigger
- type: entity
  id: SignalProbe
  components:
  - type: DeviceLinkSink
    ports: [ Open ]
- type: entity
  id: Confetti
  components:
  - type: Item
- type: entity
  id: TestGrenade
  components:
  - type: Item
  - type: TriggerOnUse
  - type: TimerTrigger
    delay: 2
    delayOptions: [ 2, 3, 5 ]
  - type: DeleteOnTrigger
    keysIn: [ timer ]
  - type: SpawnOnTrigger
    keysIn: [ timer ]
    proto: Confetti
- type: entity
  id: Pulser
  components:
  - type: Damageable
  - type: Injurable
  - type: RepeatingTrigger
    delay: 1
  - type: DamageOnTrigger
    damage:
      types:
        Heat: 1
"#;

fn run(world: &mut World, seconds: f32) {
    for _ in 0..(seconds * 30.0).ceil() as u32 {
        world.run_tick();
    }
}

fn confetti(world: &mut World) -> usize {
    world
        .query::<(&crate::item::Item, &astrocore_ecs::MetaData)>()
        .iter(world)
        .filter(|(_, m)| m.prototype.as_deref() == Some("Confetti"))
        .count()
}

#[test]
fn grenade_primes_in_hand_and_goes_off_on_timer() {
    let mut world = world_with(&format!(
        "{}{PROTOTYPES}",
        crate::damage::tests::DAMAGE_PROTOTYPES
    ));
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Confetti", grid, 1, 1);
    let grenade = spawn_at(&mut world, "TestGrenade", grid, 2, 2);
    // Спуск не тем ключом таймер не трогает — и граната цела.
    trigger(&mut world, grenade, None, Some("other"));
    assert!(world.get::<ActiveTimerTrigger>(grenade).is_none());
    // Смена задержки: 2 → 3.
    cycle_delay(&mut world, grenade, None);
    assert_eq!(
        world.get::<TimerTrigger>(grenade).unwrap().delay,
        Duration::from_secs(3)
    );
    world.raise(
        grenade,
        &mut UseInHand {
            user,
            used: grenade,
            handled: false,
            apply_delay: false,
        },
    );
    assert!(world.get::<ActiveTimerTrigger>(grenade).is_some());
    // Второй раз не перезапускается.
    assert!(!activate_timer_trigger(&mut world, grenade, Some(user)));
    run(&mut world, 2.8);
    assert!(world.is_alive(grenade));
    assert!(remaining_time(&world, grenade).unwrap() > 0.0);
    let before = confetti(&mut world);
    run(&mut world, 0.4);
    assert!(!world.is_alive(grenade));
    assert_eq!(confetti(&mut world), before + 1);
}

#[test]
fn repeating_trigger_fires_every_delay() {
    let mut world = world_with(&format!(
        "{}{PROTOTYPES}",
        crate::damage::tests::DAMAGE_PROTOTYPES
    ));
    let grid = station(&mut world);
    let pulser = spawn_at(&mut world, "Pulser", grid, 2, 2);
    run(&mut world, 3.1);
    assert_eq!(world.total_damage(pulser).to_string(), "3");
}

#[test]
fn signal_triggers_and_trigger_sends_signal() {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let bomb = spawn_at(&mut world, "SignalBomb", grid, 1, 1);
    let probe = spawn_at(&mut world, "SignalProbe", grid, 2, 1);
    // Порты добавлены при появлении.
    assert!(
        world
            .get::<crate::device_linking::DeviceLinkSink>(bomb)
            .unwrap()
            .ports
            .contains("Trigger")
    );
    crate::device_linking::toggle_link(&mut world, None, bomb, probe, "Trigger", "Open");
    let heard = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = heard.clone();
    world
        .subscribe::<crate::device_linking::DeviceLinkSink, crate::device_linking::SignalReceived>(
            move |_, entity, event| seen.lock().unwrap().push((entity, event.port.clone())),
        );
    // Чужой порт — нет.
    world.raise(
        bomb,
        &mut crate::device_linking::SignalReceived {
            port: "Open".into(),
            trigger: None,
        },
    );
    assert!(world.get_entity(bomb).is_ok());
    world.raise(
        bomb,
        &mut crate::device_linking::SignalReceived {
            port: "Trigger".into(),
            trigger: None,
        },
    );
    assert!(heard.lock().unwrap().contains(&(probe, "Open".to_owned())));
}

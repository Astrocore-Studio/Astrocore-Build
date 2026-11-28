use super::*;
use crate::atmos::gas::OXYGEN;
use crate::drag_drop::{drag_drop, valid_drag_drop};
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: reagent
  id: Blood
- type: reagent
  id: Cryoxadone
  metabolisms:
    Medicine:
      effects:
      - !type:HealthChange
        conditions:
        - !type:TemperatureCondition
          max: 213.0
        damage:
          types:
            Slash: -1
- type: damageType
  id: Slash
  name: damage-type-slash
- type: entity
  id: Solution
  components:
  - type: Solution
- type: entity
  parent: Solution
  id: SolutionBeaker
  components:
  - type: Solution
    id: beaker
    solution:
      maxVol: 50
- type: entity
  parent: Solution
  id: SolutionCryoBuffer
  components:
  - type: Solution
    id: injectionBuffer
    solution:
      maxVol: 10
- type: entity
  id: Beaker
  name: beaker
  components:
  - type: Item
  - type: SolutionManager
    solutions: [ SolutionBeaker ]
  - type: FitsInDispenser
    solution: beaker
- type: entity
  id: Human
  components:
  - type: DoAfter
  - type: Hands
    startingHands:
      hand_right:
        location: Right
- type: entity
  id: Patient
  components:
  - type: Body
  - type: MobState
  - type: Damageable
  - type: Injurable
  - type: Bloodstream
- type: entity
  id: Pod
  name: cryo pod
  components:
  - type: ContainerContainer
    containers:
      scanner-body: !type:ContainerSlot
        showEnts: true
      beakerSlot: !type:ContainerSlot {}
  - type: ItemSlots
    slots:
      beakerSlot: {}
  - type: SolutionManager
    solutions: [ SolutionCryoBuffer ]
  - type: CryoPod
  - type: CryoPodAir
  - type: ContainerTemperature
    coldDamageThreshold: 213
"#;

fn n(value: i32) -> FixedPoint2 {
    FixedPoint2::new(value)
}

struct Scene {
    world: World,
    user: Entity,
    patient: Entity,
    pod: Entity,
    beaker: Entity,
}

fn scene() -> Scene {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Human", grid, 2, 2);
    let patient = spawn_at(&mut world, "Patient", grid, 3, 2);
    let pod = spawn_at(&mut world, "Pod", grid, 2, 3);
    let beaker = spawn_at(&mut world, "Beaker", grid, 2, 2);
    Scene {
        world,
        user,
        patient,
        pod,
        beaker,
    }
}

fn run_seconds(world: &mut World, seconds: f32) {
    let rate = f32::from(world.resource::<GameTime>().tick_rate);
    for _ in 0..(seconds * rate).ceil() as u32 {
        world.run_tick();
    }
}

fn quantity(world: &mut World, owner: Entity, solution: &str, reagent: &str) -> FixedPoint2 {
    let soln = containers::try_get_solution(world, owner, solution).unwrap();
    containers::solution(world, soln)
        .unwrap()
        .prototype_quantity(reagent)
}

#[test]
fn bodies_are_dragged_in_and_locked_pods_hold_them() {
    let Scene {
        mut world,
        user,
        patient,
        pod,
        beaker,
    } = scene();
    // Класть можно только тела.
    assert_eq!(valid_drag_drop(&mut world, user, patient, pod), Some(true));
    assert_eq!(valid_drag_drop(&mut world, user, beaker, pod), Some(false));
    drag_drop(&mut world, user, patient, pod);
    assert_eq!(cryo_pod_patient(&world, pod), None);
    run_seconds(&mut world, 2.5);
    assert_eq!(cryo_pod_patient(&world, pod), Some(patient));
    assert!(world.get::<InsideCryoPod>(patient).is_some());
    // Внутри стоят: лечь нельзя.
    assert!(!world.down(patient, false, false));
    // Перерезан провод замка — не выпускает.
    set_wire_lock(&mut world, pod, true);
    try_eject_body(&mut world, pod, user);
    assert_eq!(cryo_pod_patient(&world, pod), Some(patient));
    set_wire_lock(&mut world, pod, false);
    try_eject_body(&mut world, pod, user);
    assert_eq!(cryo_pod_patient(&world, pod), None);
    assert!(world.get::<InsideCryoPod>(patient).is_none());
}

fn cryo_pod_patient(world: &World, pod: Entity) -> Option<Entity> {
    patient(world, pod)
}

#[test]
fn buffer_fills_from_beaker_and_drips_into_blood_while_powered() {
    let Scene {
        mut world,
        user,
        patient,
        pod,
        beaker,
    } = scene();
    let soln = containers::try_get_solution(&mut world, beaker, "beaker").unwrap();
    containers::try_add_reagent(&mut world, soln, ReagentId::new("Cryoxadone"), n(20), None);
    assert!(crate::item_slots::insert(
        &mut world,
        pod,
        "beakerSlot",
        beaker
    ));
    // Без пациента буфер не наполняется.
    try_inject(&mut world, pod, n(5));
    assert_eq!(
        quantity(&mut world, pod, INJECTION_BUFFER, "Cryoxadone"),
        n(0)
    );
    assert!(insert_body(&mut world, pod, patient));
    try_inject(&mut world, pod, n(20));
    // Буфер вмещает 10.
    assert_eq!(
        quantity(&mut world, pod, INJECTION_BUFFER, "Cryoxadone"),
        n(10)
    );
    assert_eq!(quantity(&mut world, beaker, "beaker", "Cryoxadone"), n(10));
    world.raise(
        pod,
        &mut PowerChanged {
            powered: true,
            receiving: 0.0,
        },
    );
    assert!(world.get::<ActiveCryoPod>(pod).is_some());
    // Каждые 2 с — по единице в кровь.
    run_seconds(&mut world, 4.1);
    assert_eq!(
        quantity(&mut world, pod, INJECTION_BUFFER, "Cryoxadone"),
        n(8)
    );
    assert_eq!(
        quantity(&mut world, patient, "bloodstream", "Cryoxadone"),
        n(2)
    );
    // Тело вынули — буфер очищен.
    try_eject_body(&mut world, pod, user);
    assert_eq!(
        quantity(&mut world, pod, INJECTION_BUFFER, "Cryoxadone"),
        n(0)
    );
}

#[test]
fn patient_breathes_pod_air_and_cold_threshold_is_lowered() {
    let Scene {
        mut world,
        user,
        patient,
        pod,
        ..
    } = scene();
    assert!(insert_body(&mut world, pod, patient));
    world
        .get_mut::<CryoPodAir>(pod)
        .unwrap()
        .air
        .adjust_moles(OXYGEN, 50.0);
    let inside = crate::barotrauma::containing_mixture(&mut world, patient).unwrap();
    assert_eq!(inside.moles[OXYGEN], 50.0);
    // Правка воздуха вокруг лежащего возвращается в капсулу.
    crate::barotrauma::with_containing_mixture(&mut world, patient, false, |air| {
        air.adjust_moles(OXYGEN, -20.0)
    });
    assert_eq!(
        world.get::<CryoPodAir>(pod).unwrap().air.moles[OXYGEN],
        30.0
    );
    // Снаружи — воздух клетки, не капсулы.
    let outside = crate::barotrauma::containing_mixture(&mut world, user).unwrap();
    assert_ne!(outside.moles[OXYGEN], 30.0);
    assert_eq!(
        crate::temperature::parent_thresholds(&world, patient),
        (None, Some(213.0))
    );
    assert_eq!(
        crate::temperature::parent_thresholds(&world, user),
        (None, None)
    );
    assert_eq!(
        max_temperature_requirement(&world, "Cryoxadone"),
        Some(213.0)
    );
    assert_eq!(max_temperature_requirement(&world, "Blood"), None);
}

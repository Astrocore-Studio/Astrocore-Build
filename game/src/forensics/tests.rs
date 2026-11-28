use astrocore_ecs::GameWorldExt;

use super::*;
use crate::inventory::EquipOptions;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = r#"
- type: inventoryTemplate
  id: human
  slots:
  - name: gloves
    slotFlags: GLOVES
    uiWindowPos: 1,1
    strippingWindowPos: 1,1
    displayName: Gloves
- type: entity
  id: Detective
  components:
  - type: Hands
    startingHands:
      hand_right:
        location: Right
      hand_left:
        location: Left
  - type: Inventory
    templateId: human
  - type: Fingerprint
  - type: Dna
  - type: DoAfter
- type: entity
  id: LatexGloves
  components:
  - type: Item
  - type: Clothing
    slots: [gloves]
  - type: FingerprintMask
  - type: Fiber
    fiberMaterial: fibers-latex
- type: entity
  id: Mug
  components:
  - type: Item
- type: entity
  id: Hologram
  components:
  - type: IgnoresFingerprints
- type: entity
  id: Soap
  components:
  - type: Item
  - type: CleansForensics
    cleanDelay: 2
  - type: Residue
    residueAdjective: residue-slippery
"#;

fn scene() -> (World, Entity) {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    (world, grid)
}

fn traces(world: &World, entity: Entity) -> Forensics {
    world.get::<Forensics>(entity).cloned().unwrap_or_default()
}

#[test]
fn bodies_get_random_prints_and_dna() {
    let (mut world, grid) = scene();
    let a = spawn_at(&mut world, "Detective", grid, 1, 1);
    let b = spawn_at(&mut world, "Detective", grid, 2, 1);
    let print = fingerprint(&world, a).unwrap();
    assert_eq!(print.len(), 32);
    assert!(
        print
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_lowercase())
    );
    let code = dna(&world, a).unwrap();
    assert_eq!(code.len(), 16);
    assert!(code.chars().all(|c| "ACGT".contains(c)));
    assert_ne!(fingerprint(&world, a), fingerprint(&world, b));
}

#[test]
fn touching_leaves_prints_unless_gloved_and_gloves_leave_fibers() {
    let (mut world, grid) = scene();
    let detective = spawn_at(&mut world, "Detective", grid, 1, 1);
    let mug = spawn_at(&mut world, "Mug", grid, 1, 1);
    let hologram = spawn_at(&mut world, "Hologram", grid, 1, 1);
    crate::interaction::contact(&mut world, detective, mug);
    crate::interaction::contact(&mut world, detective, hologram);
    let print = fingerprint(&world, detective).unwrap();
    assert_eq!(traces(&world, mug).fingerprints, BTreeSet::from([print]));
    assert!(world.get::<Forensics>(hologram).is_none());
    // В перчатках с маской — только волокна.
    let gloves = spawn_at(&mut world, "LatexGloves", grid, 1, 1);
    let options = EquipOptions {
        silent: true,
        force: true,
        delay: false,
    };
    world.try_equip(detective, detective, gloves, "gloves", options);
    assert_eq!(
        can_access_fingerprint(&mut world, detective),
        (false, Some(gloves))
    );
    let cup = spawn_at(&mut world, "Mug", grid, 1, 1);
    crate::interaction::contact(&mut world, detective, cup);
    let cup = traces(&world, cup);
    assert!(cup.fingerprints.is_empty());
    assert_eq!(cup.fibers, BTreeSet::from(["forensic-fibers".to_owned()]));
}

#[test]
fn picking_up_counts_as_touching() {
    let (mut world, grid) = scene();
    let detective = spawn_at(&mut world, "Detective", grid, 1, 1);
    let mug = spawn_at(&mut world, "Mug", grid, 1, 1);
    assert!(crate::hands::HandsWorldExt::try_pickup_any_hand(
        &mut world, detective, mug, false
    ));
    assert_eq!(traces(&world, mug).fingerprints.len(), 1);
}

#[test]
fn weapons_pick_up_dna_from_brutal_hits() {
    let (mut world, grid) = scene();
    let victim = spawn_at(&mut world, "Detective", grid, 1, 1);
    let knife = spawn_at(&mut world, "Mug", grid, 2, 1);
    world.entity_mut(knife).insert(Forensics::default());
    let hit = |kind: &str| MeleeHit {
        hit_entities: vec![victim],
        user: victim,
        weapon: knife,
        base_damage: crate::damage::DamageSpecifier::new([(
            kind,
            crate::fixed_point::FixedPoint2::new(5),
        )]),
        bonus_damage: Default::default(),
        modifiers_list: Vec::new(),
        direction: None,
        hit_sound_override: None,
        handled: false,
    };
    world.raise(knife, &mut hit("Heat"));
    assert!(traces(&world, knife).dnas.is_empty());
    world.raise(knife, &mut hit("Slash"));
    assert_eq!(
        traces(&world, knife).dnas,
        BTreeSet::from([dna(&world, victim).unwrap()])
    );
}

#[test]
fn cleaning_wipes_traces_and_leaves_residue() {
    let (mut world, grid) = scene();
    let detective = spawn_at(&mut world, "Detective", grid, 1, 1);
    let soap = spawn_at(&mut world, "Soap", grid, 1, 1);
    let mug = spawn_at(&mut world, "Mug", grid, 1, 1);
    // Чистить нечего.
    assert!(!try_start_cleaning(&mut world, soap, detective, mug));
    crate::hands::HandsWorldExt::try_pickup_any_hand(&mut world, detective, soap, false);
    crate::interaction::contact(&mut world, detective, mug);
    transfer_dna(&mut world, mug, detective, false);
    // Как в SS14: конец чистки ловят следы на самом мыле — оно в отпечатках от подбора.
    assert!(world.get::<Forensics>(soap).is_some());
    assert!(try_start_cleaning(&mut world, soap, detective, mug));
    for _ in 0..(2.5 * 30.0) as u32 {
        world.run_tick();
    }
    let mug = traces(&world, mug);
    assert!(mug.fingerprints.is_empty());
    // Несмываемая ДНК остаётся, след мыла — появляется.
    assert_eq!(mug.dnas.len(), 1);
    assert_eq!(
        mug.residues,
        BTreeSet::from(["forensic-residue".to_owned()])
    );
}

#[test]
fn dna_is_found_in_solution_data() {
    let mut solution = crate::solution::Solution::default();
    let mut id = crate::solution::ReagentId::new("Blood");
    id.data = vec![ReagentData::Dna { dna: "ACGT".into() }];
    solution.add_reagent(id, crate::fixed_point::FixedPoint2::new(5));
    assert_eq!(solution_dna(&solution), ["ACGT"]);
}

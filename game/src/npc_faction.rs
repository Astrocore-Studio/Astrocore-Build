//! Фракции NPC: сущность состоит во фракциях, от них получает дружественные и враждебные
//! фракции (плюс добавочные из своих данных); фракции дружат или враждуют, только если
//! это взаимно. Образец — `NpcFactionSystem` (без исключений и поиска соседей),
//! `NpcFactionMemberComponent`, `NpcFactionPrototype` SS14 @ 2f4a2aad.
//!
//! Как в SS14: сущность враждебна фракции, если враждебны все её фракции (у сущности без
//! фракций — всегда) или фракция есть в её враждебных.
//! Нет пока: исключений вражды (`FactionException`), поиска врагов и друзей рядом, смены
//! отношений фракций во время игры (`MakeFriendly`, `MakeHostile`) — вместе с ИИ NPC.

use std::collections::{BTreeSet, HashMap};

use astrocore_ecs::{ComponentStartup, EventWorldExt, RegistryWorldExt};
use astrocore_prototypes::Prototypes;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;

/// Член фракций (`NpcFactionMemberComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NpcFactionMember {
    pub factions: BTreeSet<String>,
    /// Дружественные фракции: от своих фракций и добавочные.
    #[serde(skip)]
    pub friendly_factions: BTreeSet<String>,
    #[serde(skip)]
    pub hostile_factions: BTreeSet<String>,
    pub add_friendly_factions: Option<BTreeSet<String>>,
    pub add_hostile_factions: Option<BTreeSet<String>>,
}

/// Отношения фракции из прототипа `npcFaction` (`FactionData`).
#[derive(Debug, Clone, Default)]
struct FactionData {
    friendly: BTreeSet<String>,
    hostile: BTreeSet<String>,
}

fn list(node: Option<&astrocore_data::DataNode>) -> BTreeSet<String> {
    node.and_then(astrocore_data::DataNode::as_seq)
        .map(|seq| {
            seq.iter()
                .filter_map(|n| n.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// Все фракции (`_factions`).
fn factions(world: &World) -> HashMap<String, FactionData> {
    let Some(prototypes) = world.get_resource::<Prototypes>() else {
        return HashMap::new();
    };
    prototypes
        .ids("npcFaction")
        .filter_map(|id| {
            let node = prototypes.resolved_node("npcFaction", id)?;
            Some((
                id.to_owned(),
                FactionData {
                    friendly: list(node.get("friendly")),
                    hostile: list(node.get("hostile")),
                },
            ))
        })
        .collect()
}

fn faction_exists(world: &World, faction: &str) -> bool {
    world
        .get_resource::<Prototypes>()
        .is_some_and(|p| p.resolved_node("npcFaction", faction).is_some())
}

/// Пересчитать дружественные и враждебные фракции сущности (`RefreshFactions`).
fn refresh(world: &mut World, entity: Entity) {
    let all = factions(world);
    let Some(mut member) = world.get_mut::<NpcFactionMember>(entity) else {
        return;
    };
    let mut friendly = BTreeSet::new();
    let mut hostile = BTreeSet::new();
    for faction in &member.factions {
        if let Some(data) = all.get(faction) {
            friendly.extend(data.friendly.iter().cloned());
            hostile.extend(data.hostile.iter().cloned());
        }
    }
    friendly.extend(member.add_friendly_factions.iter().flatten().cloned());
    hostile.extend(member.add_hostile_factions.iter().flatten().cloned());
    member.friendly_factions = friendly;
    member.hostile_factions = hostile;
}

/// Состоит ли во фракции (`IsMember`).
pub fn is_member(world: &World, entity: Entity, faction: &str) -> bool {
    world
        .get::<NpcFactionMember>(entity)
        .is_some_and(|m| m.factions.contains(faction))
}

/// Состоит ли хоть в одной (`IsMemberOfAny`).
pub fn is_member_of_any<'a>(
    world: &World,
    entity: Entity,
    factions: impl IntoIterator<Item = &'a String>,
) -> bool {
    let Some(member) = world.get::<NpcFactionMember>(entity) else {
        return false;
    };
    factions.into_iter().any(|f| member.factions.contains(f))
}

/// Вступить во фракцию (`AddFaction`); `dirty` — сразу пересчитать отношения.
pub fn add_faction(world: &mut World, entity: Entity, faction: &str, dirty: bool) {
    if !faction_exists(world, faction) {
        eprintln!("нет фракции {faction}");
        return;
    }
    if world.get::<NpcFactionMember>(entity).is_none() {
        world.entity_mut(entity).insert(NpcFactionMember::default());
    }
    let added = world
        .get_mut::<NpcFactionMember>(entity)
        .is_some_and(|mut m| m.factions.insert(faction.to_owned()));
    if added && dirty {
        refresh(world, entity);
    }
}

/// Выйти из фракции (`RemoveFaction`).
pub fn remove_faction(world: &mut World, entity: Entity, faction: &str, dirty: bool) {
    if !faction_exists(world, faction) {
        eprintln!("нет фракции {faction}");
        return;
    }
    let removed = world
        .get_mut::<NpcFactionMember>(entity)
        .is_some_and(|mut m| m.factions.remove(faction));
    if removed && dirty {
        refresh(world, entity);
    }
}

/// Выйти из всех фракций (`ClearFactions`).
pub fn clear_factions(world: &mut World, entity: Entity, dirty: bool) {
    let Some(mut member) = world.get_mut::<NpcFactionMember>(entity) else {
        return;
    };
    member.factions.clear();
    if dirty {
        refresh(world, entity);
    }
}

/// Взаимно ли враждебны фракции (`IsFactionHostile(string, string)`).
pub fn are_factions_hostile(world: &World, target: &str, with: &str) -> bool {
    let all = factions(world);
    let hostile = |a: &str, b: &str| all.get(a).is_some_and(|d| d.hostile.contains(b));
    hostile(target, with) && hostile(with, target)
}

/// Взаимно ли дружественны фракции (`IsFactionFriendly(string, string)`).
pub fn are_factions_friendly(world: &World, target: &str, with: &str) -> bool {
    let all = factions(world);
    let friendly = |a: &str, b: &str| all.get(a).is_some_and(|d| d.friendly.contains(b));
    friendly(target, with) && friendly(with, target)
}

/// Враждебна ли сущность фракции (`IsFactionHostile(string, Entity)`).
pub fn is_faction_hostile(world: &World, faction: &str, entity: Entity) -> bool {
    let Some(member) = world.get::<NpcFactionMember>(entity) else {
        return false;
    };
    member
        .factions
        .iter()
        .all(|f| are_factions_hostile(world, faction, f))
        || member.hostile_factions.contains(faction)
}

/// Дружественна ли сущность фракции (`IsFactionFriendly(string, Entity)`).
pub fn is_faction_friendly(world: &World, faction: &str, entity: Entity) -> bool {
    let Some(member) = world.get::<NpcFactionMember>(entity) else {
        return false;
    };
    member
        .factions
        .iter()
        .all(|f| are_factions_friendly(world, faction, f))
        || member.friendly_factions.contains(faction)
}

pub fn install(world: &mut World, _side: Side) {
    world.register_data_component::<NpcFactionMember>();
    world
        .subscribe::<NpcFactionMember, ComponentStartup>(|world, entity, _| refresh(world, entity));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{spawn_at, station, world_with};

    const PROTOTYPES: &str = r#"
- type: npcFaction
  id: NanoTrasen
  hostile: [ Syndicate, Zombie ]
- type: npcFaction
  id: Syndicate
  hostile: [ NanoTrasen ]
- type: npcFaction
  id: Zombie
  hostile: [ NanoTrasen ]
- type: npcFaction
  id: PetsNT
  friendly: [ NanoTrasen ]
- type: entity
  id: TestStation
  components:
  - type: NpcFactionMember
    factions: [ NanoTrasen ]
    addFriendlyFactions: [ PetsNT ]
"#;

    #[test]
    fn hostility_needs_both_sides_and_every_faction() {
        let mut world = world_with(PROTOTYPES);
        let grid = station(&mut world);
        let station = spawn_at(&mut world, "TestStation", grid, 1, 1);
        assert!(is_faction_hostile(&world, "Syndicate", station));
        // Питомцы не враждуют со станцией.
        assert!(!are_factions_hostile(&world, "PetsNT", "NanoTrasen"));
        assert!(!is_faction_hostile(&world, "PetsNT", station));
        // Добавочная дружба из данных.
        assert!(is_faction_friendly(&world, "PetsNT", station));
        // Перебежчик ещё враждебен: синдикат — во врагах его фракции NanoTrasen.
        add_faction(&mut world, station, "Syndicate", true);
        assert!(is_member_of_any(&world, station, &["Syndicate".to_owned()]));
        assert!(is_faction_hostile(&world, "Syndicate", station));
        remove_faction(&mut world, station, "NanoTrasen", true);
        assert!(!is_faction_hostile(&world, "Syndicate", station));
        // Неизвестная фракция не добавляется.
        add_faction(&mut world, station, "Nobody", true);
        assert!(!is_member(&world, station, "Nobody"));
        clear_factions(&mut world, station, true);
        // Без фракций — враждебна всем (как в SS14: `All` пустого списка).
        assert!(is_faction_hostile(&world, "Syndicate", station));
    }
}

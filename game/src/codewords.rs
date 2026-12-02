//! Кодовые слова: на каждую сторону (`codewordFaction`) в раунде генерируется один набор
//! слов из наборов `localizedDataset` по генератору (`codewordGenerator`: наборы и число
//! слов); роли разума хранят свои слова с цветом для чата и окна персонажа. Образец —
//! `CodewordSystem`, `CodewordComponent`, `CodewordManagerComponent`,
//! `RoleCodewordComponent`, `CodewordFactionPrototype`, `CodewordGeneratorPrototype`
//! SS14 @ 2f4a2aad.
//!
//! Как в SS14: менеджер кодовых слов создаётся при старте раунда; без него слова не
//! генерируются (пустой список); набор стороны создаётся при первом запросе и живёт до конца
//! раунда. Слова ролей разума приходят своему игроку вместе с разумом, клиент красит их в
//! сообщениях чата (`ChatUIController.ProcessChatMessage`). Отличие: клиент берёт все роли
//! со словами в своём мире — чужие разумы ему не приходят. Нет пока: окна персонажа.

use astrocore_data::DataNode;
use astrocore_ecs::{EventWorldExt, LifecycleWorldExt, MetaData, RegistryWorldExt};
use astrocore_net::NetRegistryWorldExt;
use astrocore_prototypes::Prototypes;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::entity_effects::{number, text};
use crate::examine::loc;
use crate::game_ticker::RoundStarting;
use crate::mind::Mind;

/// Слова стороны (`CodewordComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Codeword {
    pub codewords: Vec<String>,
}

/// Наборы слов раунда по сторонам (`CodewordManagerComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq)]
pub struct CodewordManager {
    pub codewords: Vec<(String, Entity)>,
}

/// Кодовые слова роли с цветом (`RoleCodewordComponent`, `CodewordsData`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoleCodeword {
    pub color: String,
    pub codewords: Vec<String>,
}

/// Сущность вне карты с компонентом.
fn spawn_detached(world: &mut World, component: impl Component) -> Entity {
    let entity = world.spawn_uninitialized();
    world.entity_mut(entity).insert(component);
    world.initialize_and_start(entity, false);
    entity
}

/// Слова стороны (`GetCodewords`): нет — сгенерировать; без менеджера — пусто.
pub fn get_codewords(world: &mut World, faction: &str) -> Vec<String> {
    let manager = world
        .query::<(Entity, &CodewordManager)>()
        .iter(world)
        .map(|(e, m)| (e, m.clone()))
        .next();
    let Some((manager, state)) = manager else {
        eprintln!("кодовые слова: менеджера нет, пустой список");
        return Vec::new();
    };
    match state.codewords.iter().find(|(f, _)| f == faction) {
        Some((_, entity)) => world
            .get::<Codeword>(*entity)
            .map(|c| c.codewords.clone())
            .unwrap_or_default(),
        None => generate_for_faction(world, manager, faction),
    }
}

fn generate_for_faction(world: &mut World, manager: Entity, faction: &str) -> Vec<String> {
    let generator = world
        .get_resource::<Prototypes>()
        .and_then(|p| p.resolved_node("codewordFaction", faction))
        .and_then(|n| text(n, "generator"))
        .unwrap_or_default();
    let codewords = generate_codewords(world, &generator);
    let holder = spawn_detached(
        world,
        Codeword {
            codewords: codewords.clone(),
        },
    );
    if let Some(mut m) = world.get_mut::<CodewordManager>(manager) {
        m.codewords.push((faction.to_owned(), holder));
    }
    let text = format!(
        "Codewords generated for faction {faction}: {}",
        codewords.join(", ")
    );
    add_admin_log(
        world,
        LogType::EventStarted,
        LogImpact::Low,
        &text,
        &[],
        &[],
    );
    codewords
}

/// Ключи строк набора `localizedDataset` (`Values`).
pub fn dataset_keys(world: &World, dataset: &str) -> Vec<String> {
    let Some(values) = world
        .get_resource::<Prototypes>()
        .and_then(|p| p.resolved_node("localizedDataset", dataset))
        .and_then(|n| n.get("values"))
    else {
        return Vec::new();
    };
    if let Some(list) = values.as_seq() {
        return list
            .iter()
            .filter_map(|n| n.as_str().map(str::to_owned))
            .collect();
    }
    let prefix = text(values, "prefix").unwrap_or_default();
    let count = number(values, "count").unwrap_or(0.0) as i32;
    (1..=count).map(|i| format!("{prefix}{i}")).collect()
}

/// Сгенерировать слова по генератору (`GenerateCodewords`): без повторов.
pub fn generate_codewords(world: &mut World, generator: &str) -> Vec<String> {
    let node: Option<DataNode> = world
        .get_resource::<Prototypes>()
        .and_then(|p| p.resolved_node("codewordGenerator", generator))
        .cloned();
    let words = node
        .as_ref()
        .and_then(|n| n.get("words"))
        .and_then(DataNode::as_seq)
        .map(|l| {
            l.iter()
                .filter_map(|n| n.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_else(|| vec!["Adjectives".to_owned(), "Verbs".to_owned()]);
    let amount = node
        .as_ref()
        .and_then(|n| number(n, "amount"))
        .map_or(3, |a| a as usize);
    let mut pool: Vec<String> = words.iter().flat_map(|d| dataset_keys(world, d)).collect();
    let count = amount.min(pool.len());
    let mut codewords = Vec::with_capacity(count);
    for _ in 0..count {
        let index = crate::random::random(world).range(0, pool.len() as i32) as usize;
        let key = pool.remove(index);
        codewords.push(loc(world, &key, &[]));
    }
    codewords
}

/// Слова ролей разума (`GetMindCodewords`).
pub fn mind_codewords(world: &World, mind: Entity) -> Vec<RoleCodeword> {
    world
        .get::<Mind>(mind)
        .map(|m| {
            m.roles
                .iter()
                .filter_map(|r| world.get::<RoleCodeword>(*r).cloned())
                .collect()
        })
        .unwrap_or_default()
}

/// Кодовые слова своих ролей цветом роли в сообщении чата (`ChatUIController`,
/// `InjectTagAroundString`). Клиент.
pub fn color_codewords(world: &mut World, wrapped: &str) -> String {
    let roles: Vec<RoleCodeword> = world
        .query::<&RoleCodeword>()
        .iter(world)
        .cloned()
        .collect();
    let mut wrapped = wrapped.to_owned();
    for data in roles {
        let color = astrocore_math::Color::parse(&data.color)
            .map_or_else(|| data.color.clone(), astrocore_math::Color::to_hex);
        for codeword in &data.codewords {
            wrapped = crate::chat::inject_tag_around_string(&wrapped, codeword, "color", &color);
        }
    }
    wrapped
}

/// Задать слова роли (`SetRoleCodewords`).
pub fn set_role_codewords(world: &mut World, role: Entity, codewords: Vec<String>, color: &str) {
    let data = RoleCodeword {
        color: color.to_owned(),
        codewords,
    };
    match world.get_mut::<RoleCodeword>(role) {
        Some(mut c) => *c = data,
        None => {
            world.add_comp(role, data);
        }
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Codeword>();
    world.register_data_component::<RoleCodeword>();
    world.register_net_serde::<RoleCodeword>();
    if !side.is_server() {
        return;
    }
    // Менеджер раунда (`OnRoundStart`).
    world.subscribe_broadcast::<RoundStarting>(|world, _| {
        let manager = spawn_detached(world, CodewordManager::default());
        if let Some(mut meta) = world.get_mut::<MetaData>(manager) {
            meta.name = Some("codeword manager".into());
        }
    });
}

#[cfg(test)]
mod tests;

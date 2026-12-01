//! Правило «Предатель»: выбранный антагонист получает брифинг (от какой корпорации, кодовые
//! слова, где аплинк), кодовые слова стороны на роли предателя, запись в разумах правила;
//! итоги раунда начинаются с кодовых слов; предел целей между предателями. Образец —
//! `TraitorRuleSystem`, `ServerTraitorRuleSystem`, `TraitorRuleComponent`,
//! `ObjectiveLimitSystem` SS14 @ 2f4a2aad.
//!
//! Как в SS14: брифинг роли (окно персонажа) — короткий, в чат — полный; корпорация
//! выбирается из набора `TraitorCorporations` на каждого предателя; кодовые слова общие на
//! всех предателей раунда. Нет пока: аплинка (`RequestUplink`: без него в брифинге «аплинк
//! вживлён», как при неудаче выдачи в SS14) и стартового баланса, фракций NPC
//! (`NanoTrasen` → `Syndicate`), объявления о предателях (`AnnounceAt`).

use astrocore_audio::SoundSpecifier;
use astrocore_ecs::{EventWorldExt, MetaData, RegistryWorldExt};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::antag_selection::{AfterAntagEntitySelected, send_briefing_to_entity};
use crate::codewords::{get_codewords, set_role_codewords};
use crate::examine::loc;
use crate::mind::Mind;
use crate::objectives::{ObjectiveLimit, ObjectivesTextPrepend, RequirementCheck};
use crate::roles::{RoleBriefing, TraitorRole, mind_has_role};

/// Цвет кодовых слов предателя (`TraitorCodewordColor`).
pub const TRAITOR_CODEWORD_COLOR: &str = "#cc3b3b";

fn traitor() -> String {
    "Traitor".into()
}
fn nanotrasen() -> String {
    "NanoTrasen".into()
}
fn syndicate() -> String {
    "Syndicate".into()
}
fn corporations() -> String {
    "TraitorCorporations".into()
}
fn yes() -> bool {
    true
}
fn greet_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Ambience/Antag/traitor_start.ogg")
}
fn twenty() -> f32 {
    20.0
}

/// Правило предателя (`TraitorRuleComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraitorRule {
    #[serde(skip)]
    pub traitor_minds: Vec<Entity>,
    #[serde(default = "traitor")]
    pub traitor_prototype_id: String,
    #[serde(default = "traitor")]
    pub codeword_faction_prototype_id: String,
    #[serde(default = "nanotrasen")]
    pub nano_trasen_faction: String,
    #[serde(default = "syndicate")]
    pub syndicate_faction: String,
    #[serde(default = "corporations")]
    pub objective_issuers: String,
    #[serde(default = "yes")]
    pub give_uplink: bool,
    #[serde(default = "yes")]
    pub give_codewords: bool,
    #[serde(default = "yes")]
    pub give_briefing: bool,
    #[serde(default = "greet_sound")]
    pub greet_sound_notification: SoundSpecifier,
    #[serde(default = "twenty")]
    pub starting_balance: f32,
}

/// Код аплинка (`RequestUplink`): аплинка пока нет — как неудача выдачи в SS14.
fn request_uplink(
    world: &World,
    traitor: Entity,
    briefing: String,
) -> (Option<Vec<String>>, String) {
    eprintln!(
        "MakeTraitor: {} — аплинк выдать нельзя (нет аплинка)",
        world.entity_name(traitor)
    );
    (None, briefing)
}

/// Полный брифинг в чат (`GenerateBriefing`).
fn generate_briefing(
    world: &World,
    codewords: Option<&[String]>,
    uplink_code: Option<&[String]>,
    issuer: &str,
) -> String {
    let mut lines = vec![loc(
        world,
        "traitor-role-greeting",
        &[("corporation", LocArg::from(issuer.to_owned()))],
    )];
    if let Some(codewords) = codewords {
        lines.push(loc(
            world,
            "traitor-role-codewords",
            &[("codewords", LocArg::from(codewords.join(", ")))],
        ));
    }
    match uplink_code {
        Some(code) => lines.push(loc(
            world,
            "traitor-role-uplink-code",
            &[("code", LocArg::from(code.join("-").replace("sharp", "#")))],
        )),
        None => lines.push(loc(world, "traitor-role-uplink-implant", &[])),
    }
    let mut text = lines.join("\n");
    text.push('\n');
    text
}

/// Сделать предателем (`MakeTraitor`).
pub fn make_traitor(world: &mut World, traitor: Entity, rule: Entity) -> bool {
    let Some(comp) = world.get::<TraitorRule>(rule).cloned() else {
        return false;
    };
    let faction_codewords = get_codewords(world, &comp.codeword_faction_prototype_id);
    let Some(mind) = crate::mind::mind_of(world, traitor) else {
        eprintln!("MakeTraitor {}: нет разума", world.entity_name(traitor));
        return false;
    };
    let mut briefing = String::new();
    if comp.give_codewords {
        briefing = loc(
            world,
            "traitor-role-codewords-short",
            &[("codewords", LocArg::from(faction_codewords.join(", ")))],
        );
    }
    let issuer = crate::profiles::random_dataset_value(world, &comp.objective_issuers);
    let mut code = None;
    if comp.give_uplink {
        // Баланс за вычетом преимущества должности (`AntagAdvantage`) — вместе с аплинком.
        let (uplink_code, text) = request_uplink(world, traitor, briefing);
        code = uplink_code;
        briefing = text;
    }
    let codewords = comp.give_codewords.then_some(faction_codewords.as_slice());
    if comp.give_briefing {
        let text = generate_briefing(world, codewords, code.as_deref(), &issuer);
        send_briefing_to_entity(
            world,
            traitor,
            &text,
            None,
            Some(&comp.greet_sound_notification),
        );
    }
    if let Some(mut r) = world.get_mut::<TraitorRule>(rule) {
        r.traitor_minds.push(mind);
    }
    // Брифинг и слова — на сущности роли предателя.
    if let Some(role) = mind_has_role::<TraitorRole>(world, mind) {
        match world.get_mut::<RoleBriefing>(role) {
            Some(mut b) => b.briefing = briefing,
            None => {
                world.entity_mut(role).insert(RoleBriefing { briefing });
            }
        }
        set_role_codewords(world, role, faction_codewords, TRAITOR_CODEWORD_COLOR);
    }
    true
}

/// Цель есть у разума (`HasObjective`).
fn has_objective(world: &World, mind: Entity, prototype: &str) -> bool {
    world.get::<Mind>(mind).is_some_and(|m| {
        m.objectives.iter().any(|o| {
            world
                .get::<MetaData>(*o)
                .and_then(|meta| meta.prototype.as_deref())
                == Some(prototype)
        })
    })
}

/// Не больше `limit` предателей с этой целью (`ObjectiveLimitSystem`).
fn on_objective_limit(world: &mut World, objective: Entity, event: &mut RequirementCheck) {
    if event.cancelled {
        return;
    }
    let Some(prototype) = world
        .get::<MetaData>(objective)
        .and_then(|m| m.prototype.as_deref().map(str::to_owned))
    else {
        eprintln!("ObjectiveLimit у цели без прототипа");
        return;
    };
    let Some(mut remaining) = world.get::<ObjectiveLimit>(objective).map(|l| l.limit) else {
        return;
    };
    let rules: Vec<Vec<Entity>> = world
        .query::<&TraitorRule>()
        .iter(world)
        .map(|r| r.traitor_minds.clone())
        .collect();
    for minds in rules {
        for mind in minds {
            if mind == event.mind || !has_objective(world, mind, &prototype) {
                continue;
            }
            remaining = remaining.saturating_sub(1);
            if remaining == 0 {
                event.cancelled = true;
                return;
            }
        }
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<TraitorRule>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<TraitorRule, AfterAntagEntitySelected>(|world, rule, event| {
        make_traitor(world, event.entity, rule);
    });
    // Итоги начинаются с кодовых слов (`OnObjectivesTextPrepend`).
    world.subscribe::<TraitorRule, ObjectivesTextPrepend>(|world, rule, event| {
        let Some(comp) = world.get::<TraitorRule>(rule).cloned() else {
            return;
        };
        if !comp.give_codewords {
            return;
        }
        let codewords = get_codewords(world, &comp.codeword_faction_prototype_id);
        let text = loc(
            world,
            "traitor-round-end-codewords",
            &[("codewords", LocArg::from(codewords.join(", ")))],
        );
        event.text.push('\n');
        event.text.push_str(&text);
    });
    world.subscribe::<ObjectiveLimit, RequirementCheck>(on_objective_limit);
}

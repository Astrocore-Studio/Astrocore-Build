//! Правило «Предатель»: выбранный антагонист получает брифинг (от какой корпорации, кодовые
//! слова, где аплинк), кодовые слова стороны на роли предателя, запись в разумах правила;
//! итоги раунда начинаются с кодовых слов; предел целей между предателями. Образец —
//! `TraitorRuleSystem`, `ServerTraitorRuleSystem`, `TraitorRuleComponent`,
//! `ObjectiveLimitSystem` SS14 @ 2f4a2aad.
//!
//! Как в SS14: брифинг роли (окно персонажа) — короткий, в чат — полный; корпорация
//! выбирается из набора `TraitorCorporations` на каждого предателя; кодовые слова общие на
//! всех предателей раунда; аплинк — в КПК со стартовым балансом за вычетом преимущества
//! должности и скидками, код-мелодия — в брифинге; фракция NPC меняется с `NanoTrasen` на
//! `Syndicate`. Нет пока: объявления о предателях (`AnnounceAt`).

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
use crate::fixed_point::FixedPoint2;
use crate::mind::Mind;
use crate::objectives::{ObjectiveLimit, ObjectivesTextPrepend, RequirementCheck};
use crate::pda::Note;
use crate::roles::{RoleBriefing, TraitorRole, mind_has_role};
use crate::uplink::{AddUplinkResult, code_text};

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

/// Выдать аплинк (`RequestUplink`): КПК — код мелодией в коротком брифинге; имплант —
/// «вживлён»; иначе ошибка в журнал.
fn request_uplink(
    world: &mut World,
    traitor: Entity,
    starting_balance: FixedPoint2,
    mut briefing: String,
) -> (Option<Vec<Note>>, String) {
    let pda = crate::uplink::find_uplink_target(world, traitor);
    let (result, code) =
        crate::uplink::add_uplink(world, traitor, starting_balance, pda, true, false);
    if let (Some(code), AddUplinkResult::Pda) = (&code, result) {
        let text = loc(
            world,
            "traitor-role-uplink-code-short",
            &[("code", LocArg::from(code_text(code)))],
        );
        briefing = format!("{briefing}\n{text}");
        return (Some(code.clone()), briefing);
    }
    if result == AddUplinkResult::Implant {
        briefing.push('\n');
        briefing.push_str(&loc(world, "traitor-role-uplink-implant-short", &[]));
    } else {
        eprintln!(
            "MakeTraitor: {} — аплинк выдать не удалось",
            world.entity_name(traitor)
        );
    }
    (None, briefing)
}

/// Стартовый баланс за вычетом преимущества должности (`AntagAdvantage`).
fn starting_balance(world: &World, mind: Entity, balance: f32) -> FixedPoint2 {
    let balance = FixedPoint2::from_f32(balance);
    let advantage = crate::roles::mind_try_get_job_id(world, Some(mind))
        .and_then(|job| {
            let prototypes = world.get_resource::<astrocore_prototypes::Prototypes>()?;
            crate::entity_effects::number(prototypes.resolved_node("job", &job)?, "antagAdvantage")
        })
        .map(|a| FixedPoint2::new(a as i32));
    match advantage {
        Some(advantage) if balance < advantage => FixedPoint2::ZERO,
        Some(advantage) => balance - advantage,
        None => balance,
    }
}

/// Полный брифинг в чат (`GenerateBriefing`).
fn generate_briefing(
    world: &World,
    codewords: Option<&[String]>,
    uplink_code: Option<&[Note]>,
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
            &[("code", LocArg::from(code_text(code)))],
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
        let balance = starting_balance(world, mind, comp.starting_balance);
        let (uplink_code, text) = request_uplink(world, traitor, balance, briefing);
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
    // Смена фракции.
    if let Some(comp) = world.get::<TraitorRule>(rule).cloned() {
        crate::npc_faction::remove_faction(world, traitor, &comp.nano_trasen_faction, false);
        crate::npc_faction::add_faction(world, traitor, &comp.syndicate_faction, true);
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

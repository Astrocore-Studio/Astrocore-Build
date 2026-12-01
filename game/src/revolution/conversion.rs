//! Обращение в революцию: глава революции бьёт живого гуманоида вспышкой-конвертером —
//! тот становится революционером (если не защищён щитом разума, не иммунен и ещё не
//! революционер), получает роль и брифинг, у главы растёт счёт обращённых. Образец —
//! `ServerRevolutionaryRuleSystem.OnPostFlash`, `RevolutionarySystem` (`OnAttemptConvert`)
//! SS14 @ 2f4a2aad.
//!
//! Как в SS14: обращает только удар вспышкой самого главы; без разума — только
//! «всегда обращаемые»; обращённый вступает во фракцию NPC `Revolutionary`. Нет пока: значков
//! фракции.

use astrocore_ecs::{EventWorldExt, LifecycleWorldExt};
use astrocore_loc::EntityNameWorldExt;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{
    AlwaysRevolutionaryConvertible, AttemptConvertRevolutionary, HeadRevolutionary,
    REVOLUTIONARY_NPC_FACTION, Revolutionary, RevolutionaryConverter, RevolutionaryImmune,
};
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::body::HumanoidProfile;
use crate::examine::loc;
use crate::flash::AfterFlashed;
use crate::mobs::MobStateWorldExt;
use crate::roles::RevolutionaryRole;

/// Роль разума революционера.
pub const MIND_ROLE_REVOLUTIONARY: &str = "MindRoleRevolutionary";

/// Обратить ударом вспышки (`OnPostFlash`).
pub fn on_post_flash(world: &mut World, head: Entity, event: &AfterFlashed) {
    if event.user != Some(head) || !event.melee {
        return;
    }
    let target = event.target;
    let always = world
        .get::<AlwaysRevolutionaryConvertible>(target)
        .is_some();
    let mind = crate::mind::mind_of(world, target);
    if mind.is_none() && !always {
        return;
    }
    let converter = event
        .used
        .is_some_and(|u| world.get::<RevolutionaryConverter>(u).is_some());
    if (world.get::<HumanoidProfile>(target).is_none() && !always)
        || !world.is_mob_alive(target)
        || !converter
    {
        return;
    }
    let mut attempt = AttemptConvertRevolutionary::default();
    world.raise(target, &mut attempt);
    let (shielded, _) = crate::mindshield::mindshield_status(world, target);
    if attempt.cancelled || shielded {
        return;
    }
    crate::npc_faction::add_faction(world, target, REVOLUTIONARY_NPC_FACTION, true);
    world.ensure_comp::<Revolutionary>(target);
    let text = format!(
        "{} converted {} into a Revolutionary",
        world.entity_name(head),
        world.entity_name(target)
    );
    add_admin_log(world, LogType::Mind, LogImpact::Medium, &text, &[], &[]);
    if let Some(head_mind) = crate::mind::mind_of(world, head)
        && let Some(role) = crate::roles::mind_has_role::<RevolutionaryRole>(world, head_mind)
        && let Some(mut comp) = world.get_mut::<RevolutionaryRole>(role)
    {
        comp.converted_count += 1;
    }
    if let Some(mind) = mind
        && crate::roles::mind_has_role::<RevolutionaryRole>(world, mind).is_none()
    {
        crate::roles::mind_add_role(world, mind, MIND_ROLE_REVOLUTIONARY, false);
    }
    let sound = world
        .get::<Revolutionary>(target)
        .map(|r| r.rev_start_sound.clone());
    let greeting = loc(world, "rev-role-greeting", &[]);
    crate::antag_selection::send_briefing_to_entity(
        world,
        target,
        &greeting,
        Some("#ff0000".into()),
        sound.as_ref(),
    );
}

pub(super) fn install(world: &mut World) {
    world.subscribe::<HeadRevolutionary, AfterFlashed>(|world, head, event| {
        let event = *event;
        on_post_flash(world, head, &event);
    });
    world.subscribe::<Revolutionary, AttemptConvertRevolutionary>(|_, _, event| {
        event.cancelled = true;
    });
    world.subscribe::<RevolutionaryImmune, AttemptConvertRevolutionary>(|_, _, event| {
        event.cancelled = true;
    });
}

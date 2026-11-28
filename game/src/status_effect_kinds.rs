//! Мелкие статус-эффекты на сущностях: немота (`MutedStatusEffect`: не говорит, голосовые
//! эмоции без звука, не притвориться мёртвым), онемение от боли (`PainNumbnessStatusEffect`:
//! значок здоровья не меняется, нет красной пульсации), ускоренный обмен веществ
//! (`RushedMetabolismStatusEffect`: интервалы метаболизма и дыхания умножаются). Образец —
//! `MutedStatusEffectSystem`, `PainNumbnessSystem`, `MetabolizerSystem` (множитель),
//! компоненты этих эффектов SS14 @ 2f4a2aad.
//!
//! Нет пока: действий эмоций (`EmoteActionEvent`) и смены фраз от боли (`BeforeForceSayEvent`).

use astrocore_ecs::{EventWorldExt, RegistryWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::body::BodyWorldExt;
use crate::chat::{EmoteEvent, SpeakAttempt};
use crate::examine::loc;
use crate::mobs::BeforeAlertSeverityCheck;
use crate::popups::{PopupType, PopupWorldExt};
use crate::status_effect::{
    StatusEffectApplied, StatusEffectRelayed, StatusEffectRemoved, relay_event,
};

fn speech_muted() -> String {
    "speech-muted".to_owned()
}

/// Немота (`MutedStatusEffectComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MutedStatusEffect {
    #[serde(default = "speech_muted")]
    pub speak_popup: String,
    #[serde(default = "speech_muted")]
    pub action_popup: String,
}

/// Онемение от боли (`PainNumbnessStatusEffectComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PainNumbnessStatusEffect {
    #[serde(default)]
    pub force_say_numb_dataset: Option<String>,
}

/// Ускоренный обмен веществ (`RushedMetabolismStatusEffectComponent`): больше — медленнее.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct RushedMetabolismStatusEffect {
    #[serde(default)]
    pub multiplier: f32,
}

/// Сбор множителя обмена веществ (`GetMetabolicMultiplierEvent`). На теле.
#[derive(Debug, Clone, Copy)]
pub struct GetMetabolicMultiplier {
    pub multiplier: f32,
}

/// Новый множитель обмена веществ (`ApplyMetabolicMultiplierEvent`). На теле и органах.
#[derive(Debug, Clone, Copy)]
pub struct ApplyMetabolicMultiplier {
    pub multiplier: f32,
}

/// Пересчитать множитель (`UpdateMetabolicMultiplier`).
pub fn update_metabolic_multiplier(world: &mut World, uid: Entity) {
    let mut get = GetMetabolicMultiplier { multiplier: 1.0 };
    world.raise(uid, &mut get);
    let mut apply = ApplyMetabolicMultiplier {
        multiplier: get.multiplier,
    };
    world.raise(uid, &mut apply);
    // Органам тела (`BodyRelayedEvent`).
    for organ in world.organs(uid) {
        world.raise(organ, &mut apply);
    }
}

/// Немота мешает притвориться мёртвым (`OnFakeDeath`).
pub fn is_muted(world: &World, uid: Entity) -> bool {
    crate::status_effect::has_effect_comp::<MutedStatusEffect>(world, uid)
}

/// Онемение от боли (`TryEffectsWithComp<PainNumbnessStatusEffectComponent>`).
pub fn is_pain_numb(world: &World, uid: Entity) -> bool {
    crate::status_effect::has_effect_comp::<PainNumbnessStatusEffect>(world, uid)
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<MutedStatusEffect>();
    world.register_data_component::<PainNumbnessStatusEffect>();
    world.register_data_component::<RushedMetabolismStatusEffect>();
    if !side.is_server() {
        return;
    }
    // Немота.
    relay_event::<SpeakAttempt>(world);
    relay_event::<EmoteEvent>(world);
    world.subscribe::<MutedStatusEffect, StatusEffectRelayed<SpeakAttempt>>(
        |world, effect, event| {
            if event.args.cancelled {
                return;
            }
            let Some(key) = world
                .get::<MutedStatusEffect>(effect)
                .map(|m| m.speak_popup.clone())
            else {
                return;
            };
            let target = event.applied_to;
            let text = loc(world, &key, &[]);
            world.popup_entity_for(&text, target, target, PopupType::Small);
            event.args.cancelled = true;
        },
    );
    // Голосовые эмоции молча: текст остаётся, будто изображает (`OnEmote`).
    world.subscribe::<MutedStatusEffect, StatusEffectRelayed<EmoteEvent>>(|world, _, event| {
        if event.args.handled {
            return;
        }
        let vocal = world
            .get_resource::<astrocore_prototypes::Prototypes>()
            .and_then(|p| crate::chat::emote(p, &event.args.emote))
            .is_some_and(|e| e.vocal);
        if vocal {
            event.args.handled = true;
        }
    });
    // Онемение от боли.
    relay_event::<BeforeAlertSeverityCheck>(world);
    world.subscribe::<PainNumbnessStatusEffect, StatusEffectApplied>(|world, _, event| {
        crate::mobs::MobStateWorldExt::verify_thresholds(world, event.target);
    });
    world.subscribe::<PainNumbnessStatusEffect, StatusEffectRemoved>(|world, _, event| {
        crate::mobs::MobStateWorldExt::verify_thresholds(world, event.target);
    });
    world.subscribe::<PainNumbnessStatusEffect, StatusEffectRelayed<BeforeAlertSeverityCheck>>(
        |_, _, event| {
            if event.args.current_alert == "HumanHealth" {
                event.args.cancel_update = true;
            }
        },
    );
    // Ускоренный обмен веществ.
    relay_event::<GetMetabolicMultiplier>(world);
    world.subscribe::<RushedMetabolismStatusEffect, StatusEffectApplied>(|world, _, event| {
        update_metabolic_multiplier(world, event.target);
    });
    world.subscribe::<RushedMetabolismStatusEffect, StatusEffectRemoved>(|world, _, event| {
        update_metabolic_multiplier(world, event.target);
    });
    world.subscribe::<RushedMetabolismStatusEffect, StatusEffectRelayed<GetMetabolicMultiplier>>(
        |world, effect, event| {
            if let Some(component) = world.get::<RushedMetabolismStatusEffect>(effect) {
                event.args.multiplier *= component.multiplier;
            }
        },
    );
    world.subscribe::<crate::metabolism::Metabolizer, ApplyMetabolicMultiplier>(
        |world, organ, event| {
            if let Some(mut metabolizer) = world.get_mut::<crate::metabolism::Metabolizer>(organ) {
                metabolizer.update_interval_multiplier = event.multiplier;
            }
        },
    );
    world.subscribe::<crate::respiration::Respirator, ApplyMetabolicMultiplier>(
        |world, uid, event| {
            if let Some(mut respirator) = world.get_mut::<crate::respiration::Respirator>(uid) {
                respirator.update_interval_multiplier = event.multiplier;
            }
        },
    );
}

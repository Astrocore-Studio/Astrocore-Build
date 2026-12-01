//! Бумага с кодовыми словами предателей: при появлении пишет одно (или все) слова стороны;
//! если слов в раунде нет — поддельные из генератора или «кодов нет». Образец —
//! `TraitorCodePaperSystem`, `TraitorCodePaperComponent` SS14 @ 2f4a2aad.
//!
//! Как в SS14: слова перемешиваются; при пределе в одно слово счётчик доходит до двух, поэтому
//! подпись в единственном числе только когда слово всего одно.

use astrocore_ecs::{EventWorldExt, MapInit, RegistryWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::codewords::{generate_codewords, get_codewords};
use crate::examine::loc;

fn traitor() -> String {
    "Traitor".into()
}
fn generator() -> String {
    "TraitorCodewordGenerator".into()
}
fn one() -> usize {
    1
}
fn yes() -> bool {
    true
}

/// Бумага с кодовыми словами (`TraitorCodePaperComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraitorCodePaper {
    #[serde(default = "traitor")]
    pub codeword_faction: String,
    #[serde(default = "generator")]
    pub codeword_generator: String,
    #[serde(default = "one")]
    pub codeword_amount: usize,
    #[serde(default = "yes")]
    pub fake_codewords: bool,
    #[serde(default)]
    pub codeword_show_all: bool,
}

/// Текст бумаги (`TryGetTraitorCode`).
pub fn traitor_code(world: &mut World, component: &TraitorCodePaper) -> Option<String> {
    let mut codes = get_codewords(world, &component.codeword_faction);
    if codes.is_empty() {
        codes = if component.fake_codewords {
            generate_codewords(world, &component.codeword_generator)
        } else {
            vec![loc(world, "traitor-codes-none", &[])]
        };
    }
    crate::random::random(world).shuffle(&mut codes);
    let mut lines = String::new();
    let mut i = 0;
    for code in &codes {
        i += 1;
        if i > component.codeword_amount && !component.codeword_show_all {
            break;
        }
        lines.push('\n');
        lines.push_str(code);
    }
    if lines.is_empty() {
        return None;
    }
    let key = if i == 1 {
        "traitor-codes-message-singular"
    } else {
        "traitor-codes-message-plural"
    };
    Some(format!("{}{lines}", loc(world, key, &[])))
}

fn setup_paper(world: &mut World, paper: Entity) {
    let Some(component) = world.get::<TraitorCodePaper>(paper).cloned() else {
        return;
    };
    if world.get::<crate::paper::Paper>(paper).is_none() {
        return;
    }
    if let Some(content) = traitor_code(world, &component) {
        crate::paper::set_content(world, paper, &content);
    }
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<TraitorCodePaper>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<TraitorCodePaper, MapInit>(|world, paper, _| setup_paper(world, paper));
}

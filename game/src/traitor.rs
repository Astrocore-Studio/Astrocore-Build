//! Режим «Предатель»: правило, делающее выбранных антагонистов предателями (брифинг, кодовые
//! слова, цели), и бумага с кодовыми словами. Модуль разбит на части по системам SS14:
//!
//! - [`rule`] — `TraitorRuleSystem`, `ServerTraitorRuleSystem`, `TraitorRuleComponent`;
//! - [`code_paper`] — `TraitorCodePaperSystem`, `TraitorCodePaperComponent`.
//!
//! Выбор игроков — общий (`antag_selection.rs`), кодовые слова — `codewords.rs`, цели —
//! `objectives.rs`. Образец — SS14 @ 2f4a2aad.

pub mod code_paper;
pub mod rule;

pub use code_paper::TraitorCodePaper;
pub use rule::{TraitorRule, make_traitor};

use bevy_ecs::world::World;

use crate::Side;

pub fn install(world: &mut World, side: Side) {
    rule::install(world, side);
    code_paper::install(world, side);
}

#[cfg(test)]
mod tests;

//! Пристёгивание: пристёгиваемый (`Buckle`) садится или ложится на ремень (`Strap`: стул,
//! кровать, кресло пилота) — становится дочерним ремню, не ходит, не падает и не встаёт сам,
//! не сбивается с ног при прыжке шаттла; отстёгивается рукой, глаголом, значком, движением.
//! Образец — `SharedBuckleSystem` (`.Buckle`, `.Strap`, `.Interaction`), `BuckleComponent`,
//! `StrapComponent` SS14 @ 2f4a2aad.
//!
//! Нет пока: клиентской глубины отрисовки пристёгнутого за спинкой (`BuckleSystem` клиента).
//!
//! Подмодули:
//! - `components` — компоненты и события;
//! - `system` — пристегнуть, отстегнуть, проверки;
//! - `interaction` — рука, глаголы, перетаскивание, подписки на события.

pub mod components;
pub mod interaction;
pub mod system;

pub use components::{Buckle, BuckleAttempt, BuckleChanged, Strap, StrapPosition};
pub use system::{is_buckled, try_buckle, try_unbuckle, unbuckle};

use astrocore_ecs::RegistryWorldExt;
use astrocore_net::NetRegistryWorldExt;
use bevy_ecs::world::World;

use crate::Side;

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Buckle>();
    world.register_data_component::<Strap>();
    world.register_net_serde::<Buckle>();
    world.register_net_serde::<Strap>();
    if !side.is_server() {
        return;
    }
    interaction::install(world);
}

#[cfg(test)]
mod tests;

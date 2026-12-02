//! Окна КПК на клиенте: главная страница КПК и окно звонка. Образец — `PdaMenu`,
//! `PdaBoundUserInterface`, `RingtoneMenu`, `RingerBoundUserInterface` клиента
//! SS14 @ 2f4a2aad; подмодули повторяют их.

pub mod frame;
pub mod menu;
pub mod ringtone;

use astrocore_client::{UiStyle, WindowKinds};
use bevy::prelude::*;

const DISABLED: Color = Color::srgba(0.12, 0.12, 0.14, 1.0);
const DIM: Color = Color::srgb(0.6, 0.6, 0.65);

/// Недоступная кнопка: серая надпись без действия.
fn disabled_button(commands: &mut Commands, parent: Entity, style: &UiStyle, text: &str) {
    let node = commands
        .spawn((
            ChildOf(parent),
            Node {
                padding: UiRect::axes(Val::Px(10.0), Val::Px(4.0)),
                margin: UiRect::top(Val::Px(6.0)),
                ..default()
            },
            BackgroundColor(DISABLED),
        ))
        .id();
    commands
        .spawn((ChildOf(node), style.text(text, 14.0)))
        .insert(TextColor(DIM));
}

/// Окна КПК.
pub struct PdaUiPlugin;

impl Plugin for PdaUiPlugin {
    fn build(&self, app: &mut App) {
        let mut kinds = app.world_mut().resource_mut::<WindowKinds>();
        kinds.register("PdaBoundUserInterface", menu::window);
        kinds.register("RingerBoundUserInterface", ringtone::window);
        app.world_mut()
            .get_resource_or_insert_with(crate::cartridge_loader_ui::LoaderHostKinds::default)
            .register("PdaBoundUserInterface");
    }
}

#[cfg(test)]
mod tests;

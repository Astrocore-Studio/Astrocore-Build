//! Рамка окна КПК (`PdaWindow`, `PdaSheetlet`): фон рамки цветом `borderColor` (иначе
//! `#717059`), полосы-акценты по `accentHColor` и `accentVColor` (без цвета — не видны),
//! чёрная кайма и тёмное поле содержимого `#25252a`. Цвета — компонент
//! [`crate::pda::PdaBorderColor`] КПК.
//!
//! Отличие: без уголков текстуры `PdaBorderRect` и подписи внизу; рамка — внутри обычного
//! окна.

use astrocore_client::UiStyle;
use bevy::prelude::*;
use bevy_ecs::entity::Entity as GameEntity;
use bevy_ecs::world::World as GameWorld;

use crate::pda::PdaBorderColor;
use crate::research_ui::parse_color;

/// Цвет рамки по умолчанию (`PdaBackgroundRect`).
const DEFAULT_BORDER: &str = "#717059";
/// Поле содержимого (`PdaContentBackground`).
const CONTENT_BACKGROUND: Color = Color::srgb_u8(0x25, 0x25, 0x2a);

/// Рамка вокруг содержимого окна; возвращает узел для содержимого.
pub fn pda_frame(
    commands: &mut Commands,
    content: Entity,
    world: &GameWorld,
    _style: &UiStyle,
    pda: GameEntity,
) -> Entity {
    let colors = world
        .get::<PdaBorderColor>(pda)
        .cloned()
        .unwrap_or_default();
    let border = colors
        .border_color
        .as_deref()
        .and_then(parse_color)
        .or_else(|| parse_color(DEFAULT_BORDER))
        .unwrap_or(Color::WHITE);
    let frame = commands
        .spawn((
            ChildOf(content),
            Node {
                flex_direction: FlexDirection::Column,
                padding: UiRect::axes(Val::Px(18.0), Val::Px(12.0)),
                ..default()
            },
            BackgroundColor(border),
        ))
        .id();
    // Полосы-акценты (`AccentH`: поперёк окна в середине по высоте, `AccentV`: вдоль окна в
    // середине по ширине).
    let accents = [
        (
            colors.accent_h_color.as_deref(),
            UiRect {
                left: Val::Px(-1.0),
                right: Val::Px(-2.0),
                top: Val::Px(170.0),
                bottom: Val::Px(170.0),
            },
        ),
        (
            colors.accent_v_color.as_deref(),
            UiRect {
                left: Val::Px(220.0),
                right: Val::Px(220.0),
                top: Val::Px(-1.0),
                bottom: Val::Px(-1.0),
            },
        ),
    ];
    for (color, inset) in accents {
        let Some(color) = color.and_then(parse_color) else {
            continue;
        };
        commands.spawn((
            ChildOf(frame),
            Node {
                position_type: PositionType::Absolute,
                left: inset.left,
                right: inset.right,
                top: inset.top,
                bottom: inset.bottom,
                ..default()
            },
            BackgroundColor(color),
        ));
    }
    commands
        .spawn((
            ChildOf(frame),
            Node {
                flex_direction: FlexDirection::Column,
                border: UiRect::all(Val::Px(3.0)),
                padding: UiRect::all(Val::Px(6.0)),
                ..default()
            },
            BorderColor::all(Color::BLACK),
            BackgroundColor(CONTENT_BACKGROUND),
        ))
        .id()
}

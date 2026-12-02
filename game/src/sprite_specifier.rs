//! Картинка из данных (`SpriteSpecifier` Robust @ 1afd692,
//! `Robust.Shared/Utility/SpriteSpecifier.cs` и `SpriteSpecifierSerializer`): строка — путь
//! картинки; узел с `entity` — значок прототипа сущности; узел с `sprite` и `state` —
//! состояние набора RSI. На клиенте превращается в картинку узла окна (`UiTexture`).
//!
//! Как в SS14: разбор узла в том же порядке (строка, `entity`, `sprite`/`state`).
//! Нет пока: `SpriteSpecifier.Invalid` — отсутствие картинки (`None`), а не картинка ошибки.

use astrocore_data::DataNode;
use serde::{Deserialize, Serialize};

/// Картинка из данных.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpriteSpecifier {
    /// Отдельная картинка: путь из данных.
    Texture(String),
    /// Состояние набора RSI.
    Rsi { sprite: String, state: String },
    /// Значок прототипа сущности.
    EntityPrototype(String),
}

impl SpriteSpecifier {
    /// Разбор узла данных.
    pub fn parse(node: &DataNode) -> Option<Self> {
        if let Some(path) = node.as_str() {
            return Some(Self::Texture(path.to_owned()));
        }
        let text = |key: &str| node.get(key)?.as_str().map(str::to_owned);
        if let Some(entity) = text("entity") {
            return Some(Self::EntityPrototype(entity));
        }
        Some(Self::Rsi {
            sprite: text("sprite")?,
            state: text("state")?,
        })
    }

    /// Разбор необязательного поля данных (`deserialize_with`).
    pub fn deserialize_option<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Self>, D::Error> {
        let node = Option::<DataNode>::deserialize(deserializer)?;
        Ok(node.as_ref().and_then(Self::parse))
    }

    /// Картинка узла окна (`SpriteSystem.Frame0`).
    #[cfg(feature = "client")]
    pub fn ui_texture(&self) -> astrocore_client::UiTexture {
        use astrocore_client::UiTexture;
        match self {
            Self::Texture(path) => UiTexture::path(path),
            Self::Rsi { sprite, state } => UiTexture::rsi(sprite, state),
            Self::EntityPrototype(id) => UiTexture::prototype(id),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Option<SpriteSpecifier> {
        SpriteSpecifier::parse(&astrocore_data::parse_yaml(text).unwrap())
    }

    #[test]
    fn parses_like_the_serializer() {
        assert_eq!(
            parse("/Textures/a.png"),
            Some(SpriteSpecifier::Texture("/Textures/a.png".into()))
        );
        assert_eq!(
            parse("entity: Pen"),
            Some(SpriteSpecifier::EntityPrototype("Pen".into()))
        );
        assert_eq!(
            parse("sprite: Objects/a.rsi\nstate: icon"),
            Some(SpriteSpecifier::Rsi {
                sprite: "Objects/a.rsi".into(),
                state: "icon".into()
            })
        );
        assert_eq!(parse("sprite: Objects/a.rsi"), None);
    }
}

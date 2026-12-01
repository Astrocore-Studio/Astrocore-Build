//! Новости станции: статьи станции (`StationNews`), консоль редактора новостей — публикация
//! с доступом и перерывом, удаление, черновик; программа-читалка в КПК —
//! `cartridges/news_reader.rs`. Образец — `NewsSystem`, `SharedNewsSystem`,
//! `NewsWriterComponent`, `StationNewsComponent`, `NewsWriterBuiMessages` SS14 @ 2f4a2aad.
//!
//! - [`components`] — статья, статьи станции, консоль, состояние и сообщения окна, события;
//! - [`writer`] — консоль редактора: публикация, удаление, черновик, окно.
//!
//! Нет пока: отправки статей в Discord (`DiscordNewsWebhook`) — ни во время раунда, ни в
//! конце.

pub mod components;
pub mod writer;

use astrocore_ecs::RegistryWorldExt;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

pub use components::{
    MAX_CONTENT_LENGTH, MAX_TITLE_LENGTH, NEWS_WRITER_UI_KEY, NEWS_WRITER_UI_KIND, NewsArticle,
    NewsArticleDeleted, NewsArticlePublished, NewsWriter, NewsWriterMessage, NewsWriterUiState,
    StationNews,
};
pub use writer::try_add_news;

use crate::Side;

/// Статьи станции, которой принадлежит сущность (`TryGetArticles`).
pub fn articles(world: &World, entity: Entity) -> Option<Vec<NewsArticle>> {
    let station = crate::stations::owning_station(world, entity)?;
    world
        .get::<StationNews>(station)
        .map(|n| n.articles.clone())
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<StationNews>();
    world.register_data_component::<NewsWriter>();
    if !side.is_server() {
        return;
    }
    writer::install(world);
}

#[cfg(test)]
mod tests;

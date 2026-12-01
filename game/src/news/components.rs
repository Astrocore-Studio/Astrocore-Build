//! Статья, статьи станции, консоль редактора, окно консоли и события новостей. Образец —
//! `NewsArticle`, `SharedNewsSystem`, `StationNewsComponent`, `NewsWriterComponent`,
//! `NewsWriterBuiMessages`, `NewsArticlePublishedEvent`, `NewsArticleDeletedEvent` SS14
//! @ 2f4a2aad.
//!
//! Отличие: у статьи нет `AuthorStationRecordKeyIds` — в SS14 его никто не заполняет.

use std::time::Duration;

use astrocore_audio::SoundSpecifier;
use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};

/// Длина заголовка (`MaxTitleLength`).
pub const MAX_TITLE_LENGTH: usize = 25;
/// Длина текста (`MaxContentLength`).
pub const MAX_CONTENT_LENGTH: usize = 2048;

/// Ключ окна консоли (`NewsWriterUiKey.Key`).
pub const NEWS_WRITER_UI_KEY: &str = "enum.NewsWriterUiKey.Key";
/// Вид окна консоли на клиенте.
pub const NEWS_WRITER_UI_KIND: &str = "NewsWriterBoundUserInterface";

/// Статья (`NewsArticle`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NewsArticle {
    pub title: String,
    pub content: String,
    pub author: Option<String>,
    /// Когда опубликована: время от начала раунда.
    pub share_time: Duration,
}

/// Статьи станции (`StationNewsComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StationNews {
    pub articles: Vec<NewsArticle>,
}

fn default_cooldown() -> f32 {
    20.0
}

fn default_no_access_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Machines/airlock_deny.ogg")
}

fn default_confirm_sound() -> SoundSpecifier {
    SoundSpecifier::path("/Audio/Machines/scan_finish.ogg")
}

/// Консоль редактора новостей (`NewsWriterComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NewsWriter {
    pub publish_enabled: bool,
    pub next_publish: Duration,
    /// Перерыв между публикациями, секунды.
    pub publish_cooldown: f32,
    pub no_access_sound: SoundSpecifier,
    pub confirm_sound: SoundSpecifier,
    pub draft_title: String,
    pub draft_content: String,
}

impl Default for NewsWriter {
    fn default() -> Self {
        Self {
            publish_enabled: false,
            next_publish: Duration::ZERO,
            publish_cooldown: default_cooldown(),
            no_access_sound: default_no_access_sound(),
            confirm_sound: default_confirm_sound(),
            draft_title: String::new(),
            draft_content: String::new(),
        }
    }
}

/// Состояние окна консоли (`NewsWriterBoundUserInterfaceState`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NewsWriterUiState {
    pub articles: Vec<NewsArticle>,
    pub publish_enabled: bool,
    pub next_publish: Duration,
    pub draft_title: String,
    pub draft_content: String,
}

/// Сообщения окна консоли (`NewsWriterPublishMessage`, `NewsWriterDeleteMessage`,
/// `NewsWriterArticlesRequestMessage`, `NewsWriterSaveDraftMessage`,
/// `NewsWriterRequestDraftMessage`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum NewsWriterMessage {
    Publish { title: String, content: String },
    Delete(i32),
    ArticlesRequest,
    SaveDraft { title: String, content: String },
    RequestDraft,
}

/// Статья опубликована — поднимается на каждой программе-читалке
/// (`NewsArticlePublishedEvent`).
#[derive(Debug, Clone)]
pub struct NewsArticlePublished {
    pub article: NewsArticle,
}

/// Статья удалена — поднимается на каждой программе-читалке (`NewsArticleDeletedEvent`).
#[derive(Debug, Clone, Default)]
pub struct NewsArticleDeleted;

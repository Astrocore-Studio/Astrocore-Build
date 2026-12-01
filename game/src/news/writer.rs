//! Консоль редактора новостей: при появлении на карте даёт станции статьи; публикация — при
//! разрешённой публикации и доступе, затем перерыв (`publishCooldown`), подпись «имя
//! (должность)» по ID-карте, время от начала раунда, объявление администраторам; удаление —
//! по доступу, без доступа — сообщение и звук отказа; черновик хранится в консоли; окна
//! всех консолей обновляются после публикации и удаления. Образец — `NewsSystem`
//! (`OnMapInit`, `OnWriteUiDeleteMessage`, `OnWriteUiPublishMessage`, `TryAddNews`,
//! `UpdateWriterUi`, `UpdateWriterDevices`, `CanUse`, `Update`) SS14 @ 2f4a2aad.
//!
//! Как в SS14: публикация без доступа молча ничего не делает; публикация выключается и
//! перерыв начинается ещё до проверки станции; читалки узнают об удалении, даже если
//! удалить не дали; заголовок длиннее 25 и текст длиннее 2048 знаков обрезаются с «...».

use astrocore_audio::AudioWorldExt;
use astrocore_ecs::{EventWorldExt, GameTime, GameWorldExt, MapInit, Update};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_ui::{BoundUiMessage, UiWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;

use super::components::{
    MAX_CONTENT_LENGTH, MAX_TITLE_LENGTH, NEWS_WRITER_UI_KEY, NewsArticle, NewsArticleDeleted,
    NewsArticlePublished, NewsWriter, NewsWriterMessage, NewsWriterUiState, StationNews,
};
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::cartridges::NewsReaderCartridge;
use crate::examine::loc;
use crate::popups::{PopupType, PopupWorldExt};

fn now(world: &World) -> std::time::Duration {
    world
        .get_resource::<GameTime>()
        .map(GameTime::cur_time)
        .unwrap_or_default()
}

/// Обрезать до `max` знаков с «...» (`title[..MaxTitleLength]...`).
fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    format!("{}...", text.chars().take(max).collect::<String>())
}

/// Программы-читалки по порядку.
fn readers(world: &mut World) -> Vec<Entity> {
    let mut readers: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<NewsReaderCartridge>>()
        .iter(world)
        .collect();
    readers.sort();
    readers
}

fn writers(world: &mut World) -> Vec<Entity> {
    let mut writers: Vec<Entity> = world
        .query_filtered::<Entity, bevy_ecs::query::With<NewsWriter>>()
        .iter(world)
        .collect();
    writers.sort();
    writers
}

fn station_news_mut(
    world: &mut World,
    entity: Entity,
) -> Option<bevy_ecs::world::Mut<'_, StationNews>> {
    let station = crate::stations::owning_station(world, entity)?;
    world.get_mut::<StationNews>(station)
}

/// Можно ли пользоваться консолью (`CanUse`).
fn can_use(world: &mut World, user: Entity, console: Entity) -> bool {
    crate::access::is_allowed(world, user, console)
}

/// Окно консоли (`UpdateWriterUi`).
pub fn update_writer_ui(world: &mut World, writer: Entity) {
    let has_ui = world
        .get::<astrocore_ui::UserInterface>(writer)
        .is_some_and(|ui| ui.interfaces.contains_key(NEWS_WRITER_UI_KEY));
    if !has_ui {
        return;
    }
    let Some(articles) = super::articles(world, writer) else {
        return;
    };
    let Some(comp) = world.get::<NewsWriter>(writer) else {
        return;
    };
    let state = NewsWriterUiState {
        articles,
        publish_enabled: comp.publish_enabled,
        next_publish: comp.next_publish,
        draft_title: comp.draft_title.clone(),
        draft_content: comp.draft_content.clone(),
    };
    world.set_ui_state(writer, NEWS_WRITER_UI_KEY, &state);
}

/// Окна всех консолей (`UpdateWriterDevices`).
fn update_writer_devices(world: &mut World) {
    for writer in writers(world) {
        update_writer_ui(world, writer);
    }
}

/// Добавить статью станции сущности (`TryAddNews`).
pub fn try_add_news(
    world: &mut World,
    entity: Entity,
    title: &str,
    content: &str,
    author: Option<String>,
    actor: Option<Entity>,
) -> Option<NewsArticle> {
    let share_time = crate::game_ticker::round_duration(world);
    let article = NewsArticle {
        title: cut(title, MAX_TITLE_LENGTH),
        content: cut(content, MAX_CONTENT_LENGTH),
        author,
        share_time,
    };
    station_news_mut(world, entity)?
        .articles
        .push(article.clone());
    let author = article.author.clone().unwrap_or_default();
    let text = match actor {
        Some(actor) => format!(
            "{} created news article {} by {author}: {}",
            world.entity_name(actor),
            article.title,
            article.content
        ),
        None => format!(
            "Created news article {} by {author}: {}",
            article.title, article.content
        ),
    };
    add_admin_log(world, LogType::Chat, LogImpact::Medium, &text, &[], &[]);
    for reader in readers(world) {
        world.raise(
            reader,
            &mut NewsArticlePublished {
                article: article.clone(),
            },
        );
    }
    update_writer_devices(world);
    Some(article)
}

/// Удалить статью (`OnWriteUiDeleteMessage`).
fn delete(world: &mut World, writer: Entity, actor: Entity, number: i32) {
    let Some(articles) = super::articles(world, writer) else {
        return;
    };
    let Ok(index) = usize::try_from(number) else {
        return;
    };
    let Some(article) = articles.get(index).cloned() else {
        return;
    };
    let Some(comp) = world.get::<NewsWriter>(writer).cloned() else {
        return;
    };
    if can_use(world, actor, writer) {
        let text = format!(
            "{} deleted news article {} by {}: {}",
            world.entity_name(actor),
            article.title,
            article.author.clone().unwrap_or_default(),
            article.content
        );
        add_admin_log(world, LogType::Chat, LogImpact::Medium, &text, &[], &[]);
        if let Some(mut news) = station_news_mut(world, writer) {
            news.articles.remove(index);
        }
        world.play_entity(&comp.confirm_sound, writer, None);
    } else {
        let text = loc(world, "news-write-no-access-popup", &[]);
        world.popup_entity(&text, writer, PopupType::SmallCaution);
        world.play_entity(&comp.no_access_sound, writer, None);
    }
    for reader in readers(world) {
        world.raise(reader, &mut NewsArticleDeleted);
    }
    update_writer_devices(world);
}

/// Опубликовать статью (`OnWriteUiPublishMessage`).
fn publish(world: &mut World, writer: Entity, actor: Entity, title: &str, content: &str) {
    let Some(comp) = world.get::<NewsWriter>(writer).cloned() else {
        return;
    };
    if !comp.publish_enabled || !can_use(world, actor, writer) {
        return;
    }
    let next = now(world) + std::time::Duration::from_secs_f32(comp.publish_cooldown.max(0.0));
    if let Some(mut comp) = world.get_mut::<NewsWriter>(writer) {
        comp.publish_enabled = false;
        comp.next_publish = next;
    }
    let author = crate::access::identity_short_info(world, actor);
    let Some(article) = try_add_news(
        world,
        writer,
        title.trim(),
        content.trim(),
        author,
        Some(actor),
    ) else {
        return;
    };
    world.play_entity(&comp.confirm_sound, writer, None);
    let author = article
        .author
        .clone()
        .unwrap_or_else(|| loc(world, "news-read-ui-no-author", &[]));
    let actor_name = world.entity_name(actor);
    let text = loc(
        world,
        "news-publish-admin-announcement",
        &[
            ("actor", LocArg::from(actor_name)),
            ("title", LocArg::from(article.title)),
            ("author", LocArg::from(author)),
        ],
    );
    crate::chat::send_admin_announcement(world, &text);
}

pub(super) fn on_message(
    world: &mut World,
    writer: Entity,
    actor: Entity,
    message: &NewsWriterMessage,
) {
    match message {
        NewsWriterMessage::Publish { title, content } => {
            publish(world, writer, actor, title, content);
        }
        NewsWriterMessage::Delete(number) => delete(world, writer, actor, *number),
        NewsWriterMessage::ArticlesRequest | NewsWriterMessage::RequestDraft => {
            update_writer_ui(world, writer);
        }
        NewsWriterMessage::SaveDraft { title, content } => {
            if let Some(mut comp) = world.get_mut::<NewsWriter>(writer) {
                comp.draft_title = title.clone();
                comp.draft_content = content.clone();
            }
        }
    }
}

/// Конец перерыва — публикация снова разрешена (`Update`).
pub(super) fn update(world: &mut World) {
    let now = now(world);
    let ready: Vec<Entity> = world
        .query::<(Entity, &NewsWriter)>()
        .iter(world)
        .filter(|(_, c)| !c.publish_enabled && now >= c.next_publish)
        .map(|(e, _)| e)
        .collect();
    for writer in ready {
        if let Some(mut comp) = world.get_mut::<NewsWriter>(writer) {
            comp.publish_enabled = true;
        }
        update_writer_ui(world, writer);
    }
}

pub(super) fn install(world: &mut World) {
    world.register_ui_message::<NewsWriterMessage>();
    world.subscribe::<NewsWriter, MapInit>(|world, writer, _| {
        if let Some(station) = crate::stations::owning_station(world, writer)
            && world.get::<StationNews>(station).is_none()
        {
            world.entity_mut(station).insert(StationNews::default());
        }
    });
    world.subscribe::<NewsWriter, BoundUiMessage<NewsWriterMessage>>(|world, writer, event| {
        let (actor, message) = (event.actor, event.message.clone());
        on_message(world, writer, actor, &message);
    });
    world.add_game_systems(Update, update);
}

//! Читалка новостей: статьи станции КПК по одной, листание по кругу, уведомление о новой
//! статье (можно выключить); окно обновляется при публикации и удалении статей. Образец —
//! `NewsSystem` (`OnArticlePublished`, `OnArticleDeleted`, `OnReaderUiMessage`,
//! `UpdateReaderUi`, `NewsReaderLeafArticle`), `NewsReaderCartridgeComponent`,
//! `NewsReaderUiMessageEvent`, `NewsReaderBoundUserInterfaceState`,
//! `NewsReaderEmptyBoundUserInterfaceState` SS14 @ 2f4a2aad.
//!
//! Как в SS14: номер статьи не сохраняется в данных; без станции у КПК окно не
//! обновляется; переключение уведомлений тоже «листает» на 0.

use astrocore_ecs::EventWorldExt;
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::cartridge_loader::{
    Cartridge, CartridgeMessage, CartridgeUiReady, send_notification, update_cartridge_ui_state,
};
use crate::examine::loc;
use crate::news::{NewsArticle, NewsArticleDeleted, NewsArticlePublished};

fn notification_on() -> bool {
    true
}

/// Программа «Новости» (`NewsReaderCartridgeComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewsReaderCartridge {
    #[serde(skip)]
    pub article_number: i32,
    #[serde(default = "notification_on")]
    pub notification_on: bool,
}

impl Default for NewsReaderCartridge {
    fn default() -> Self {
        Self {
            article_number: 0,
            notification_on: true,
        }
    }
}

/// Действие окна (`NewsReaderUiAction`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NewsReaderUiAction {
    Next,
    Prev,
    NotificationSwitch,
}

/// Сообщение окна (`NewsReaderUiMessageEvent`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewsReaderUiMessage(pub NewsReaderUiAction);

/// Состояние окна (`NewsReaderBoundUserInterfaceState`,
/// `NewsReaderEmptyBoundUserInterfaceState`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum NewsReaderUiState {
    Article {
        article: NewsArticle,
        target_num: i32,
        total_num: i32,
        notification_on: bool,
    },
    Empty {
        notification_on: bool,
    },
}

/// Перелистнуть на `dir` статей по кругу (`NewsReaderLeafArticle`).
fn leaf_article(world: &mut World, program: Entity, dir: i32) {
    let Some(articles) = crate::news::articles(world, program) else {
        return;
    };
    let count = i32::try_from(articles.len()).unwrap_or(i32::MAX);
    let Some(mut comp) = world.get_mut::<NewsReaderCartridge>(program) else {
        return;
    };
    comp.article_number += dir;
    if comp.article_number >= count {
        comp.article_number = 0;
    }
    if comp.article_number < 0 {
        comp.article_number = count - 1;
    }
}

/// Окно программы (`UpdateReaderUi`).
fn update_reader_ui(world: &mut World, program: Entity, loader: Entity) {
    let Some(articles) = crate::news::articles(world, program) else {
        return;
    };
    leaf_article(world, program, 0);
    let Some(comp) = world.get::<NewsReaderCartridge>(program).cloned() else {
        return;
    };
    let state = match usize::try_from(comp.article_number)
        .ok()
        .and_then(|i| articles.get(i))
    {
        None => NewsReaderUiState::Empty {
            notification_on: comp.notification_on,
        },
        Some(article) => NewsReaderUiState::Article {
            article: article.clone(),
            target_num: comp.article_number + 1,
            total_num: i32::try_from(articles.len()).unwrap_or(i32::MAX),
            notification_on: comp.notification_on,
        },
    };
    update_cartridge_ui_state(world, loader, program, &state);
}

fn loader_of(world: &World, program: Entity) -> Option<Entity> {
    world.get::<Cartridge>(program)?.loader_uid
}

fn on_published(world: &mut World, program: Entity, title: &str) {
    let Some(loader) = loader_of(world, program) else {
        return;
    };
    update_reader_ui(world, program, loader);
    if !world
        .get::<NewsReaderCartridge>(program)
        .is_some_and(|c| c.notification_on)
    {
        return;
    }
    let header = loc(world, "news-pda-notification-header", &[]);
    send_notification(world, loader, &header, title);
}

fn on_message(world: &mut World, program: Entity, loader: Entity, action: NewsReaderUiAction) {
    match action {
        NewsReaderUiAction::Next => leaf_article(world, program, 1),
        NewsReaderUiAction::Prev => leaf_article(world, program, -1),
        NewsReaderUiAction::NotificationSwitch => {
            if let Some(mut comp) = world.get_mut::<NewsReaderCartridge>(program) {
                comp.notification_on = !comp.notification_on;
            }
        }
    }
    update_reader_ui(world, program, loader);
}

pub(super) fn install(world: &mut World) {
    crate::cartridge_loader::register_cartridge_message::<NewsReaderUiMessage>(world);
    world.subscribe::<NewsReaderCartridge, NewsArticlePublished>(|world, program, event| {
        let title = event.article.title.clone();
        on_published(world, program, &title);
    });
    world.subscribe::<NewsReaderCartridge, NewsArticleDeleted>(|world, program, _| {
        if let Some(loader) = loader_of(world, program) {
            update_reader_ui(world, program, loader);
        }
    });
    world.subscribe::<NewsReaderCartridge, CartridgeMessage<NewsReaderUiMessage>>(
        |world, program, event| {
            let (loader, action) = (event.loader, event.message.0);
            on_message(world, program, loader, action);
        },
    );
    world.subscribe::<NewsReaderCartridge, CartridgeUiReady>(|world, program, event| {
        update_reader_ui(world, program, event.loader);
    });
}

//! Окно консоли редактора новостей на клиенте: число статей, статьи от новых к старым
//! (заголовок, автор, время, «удалить»), кнопка «создать» (во время перерыва выключена и
//! показывает секунды до конца), редактор — поля заголовка и текста, «опубликовать»,
//! «очистить», «сохранить». Образец — `NewsWriterBoundUserInterface`, `NewsWriterMenu`,
//! `ArticleEditorPanel`, `NewsArticleCard` клиента SS14 @ 2f4a2aad.
//!
//! Как в SS14: при открытии окно просит статьи; пустые заголовок или текст не
//! публикуются; длинные обрезаются до предела с «...»; при превышении длины публиковать
//! нельзя; «создать» берёт черновик консоли; «опубликовать» и «очистить» стирают черновик.
//! Отличие: черновик сохраняется кнопкой «сохранить», а не при каждом изменении текста.
//! Нет пока: предпросмотра статьи с разметкой и подсказки о разметке.

use std::time::Duration;

use astrocore_client::{Game, UiAction, UiStyle, WindowKinds, spawn_button, spawn_label};
use astrocore_loc::LocArg;
use astrocore_ui::{OpenUi, OpenUis, UiWorldExt};
use bevy::prelude::*;
use bevy_ecs::world::World as GameWorld;

use crate::examine::loc;
use crate::forensic_scanner_ui::server_now;
use crate::news::{
    MAX_CONTENT_LENGTH, MAX_TITLE_LENGTH, NEWS_WRITER_UI_KEY, NEWS_WRITER_UI_KIND, NewsArticle,
    NewsWriterMessage, NewsWriterUiState,
};

const DISABLED: Color = Color::srgb(0.45, 0.45, 0.5);
const NEGATIVE: Color = Color::srgb(0.9, 0.2, 0.2);

const TITLE_FIELD: &str = "NewsWriterTitle";
const CONTENT_FIELD: &str = "NewsWriterContent";

/// Открыт ли редактор статьи. Ресурс мира клиента.
#[derive(bevy_ecs::resource::Resource, Debug, Clone, Copy, Default)]
pub struct NewsEditorOpen(pub bool);

/// Время статьи `чч:мм:сс`.
pub fn share_time_text(time: Duration) -> String {
    let total = time.as_secs();
    format!(
        "{:02}:{:02}:{:02}",
        total / 3600,
        total / 60 % 60,
        total % 60
    )
}

/// Обрезать до `max` знаков вместе с «...».
fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let kept: String = text.chars().take(max.saturating_sub(3)).collect();
    format!("{kept}...")
}

/// Сообщение публикации (`OnPublishButtonPressed`); пустое — не публикуется.
pub fn publish_message(title: &str, content: &str) -> Option<NewsWriterMessage> {
    let (title, content) = (title.trim(), content.trim());
    if title.is_empty() || content.is_empty() {
        return None;
    }
    Some(NewsWriterMessage::Publish {
        title: cut(title, MAX_TITLE_LENGTH),
        content: cut(content, MAX_CONTENT_LENGTH),
    })
}

/// Надпись кнопки «создать» и можно ли её нажать (`UpdateUI`, `FrameUpdate`).
pub fn create_button(world: &GameWorld, state: &NewsWriterUiState, now: f64) -> (String, bool) {
    let left = state.next_publish.as_secs_f64() - now;
    let text = if left > 0.0 {
        format!("{:02}", left as u64 % 60)
    } else {
        loc(world, "news-write-ui-create-text", &[])
    };
    (text, state.publish_enabled)
}

/// Не длиннее ли поля пределов (`OnTextChanged`).
pub fn within_limits(title: &str, content: &str) -> bool {
    title.chars().count() <= MAX_TITLE_LENGTH && content.chars().count() <= MAX_CONTENT_LENGTH
}

fn send(entity: Entity, message: NewsWriterMessage) -> UiAction {
    UiAction::new(move |world| world.send_ui_message(entity, NEWS_WRITER_UI_KEY, &message))
}

fn disabled(commands: &mut Commands, parent: Entity, style: &UiStyle, text: String) {
    commands
        .spawn((ChildOf(parent), style.text(text, 14.0)))
        .insert(TextColor(DISABLED));
}

fn row(commands: &mut Commands, parent: Entity) -> Entity {
    commands
        .spawn((
            ChildOf(parent),
            Node {
                column_gap: Val::Px(6.0),
                ..default()
            },
        ))
        .id()
}

fn article_card(
    commands: &mut Commands,
    parent: Entity,
    world: &GameWorld,
    style: &UiStyle,
    entity: Entity,
    number: usize,
    article: &NewsArticle,
) {
    let row = row(commands, parent);
    let author = article
        .author
        .clone()
        .unwrap_or_else(|| loc(world, "news-read-ui-no-author", &[]));
    spawn_label(
        commands,
        row,
        style,
        &format!(
            "{} — {author} — {}",
            article.title,
            share_time_text(article.share_time)
        ),
    );
    spawn_button(
        commands,
        row,
        style,
        &loc(world, "news-write-ui-delete-text", &[]),
        send(
            entity,
            NewsWriterMessage::Delete(i32::try_from(number).unwrap_or(i32::MAX)),
        ),
    );
}

/// Стереть поля и черновик (`Reset`) и закрыть редактор.
fn reset(world: &mut GameWorld, entity: Entity) {
    crate::text_field_ui::take_text(world, TITLE_FIELD);
    crate::text_field_ui::take_text(world, CONTENT_FIELD);
    world.insert_resource(NewsEditorOpen(false));
    world.send_ui_message(
        entity,
        NEWS_WRITER_UI_KEY,
        &NewsWriterMessage::SaveDraft {
            title: String::new(),
            content: String::new(),
        },
    );
}

fn editor(
    commands: &mut Commands,
    content: Entity,
    world: &GameWorld,
    style: &UiStyle,
    entity: Entity,
) {
    spawn_label(
        commands,
        content,
        style,
        &loc(world, "news-write-ui-article-name-label", &[]),
    );
    crate::text_field_ui::spawn_text_field_in(
        commands,
        content,
        world,
        style,
        TITLE_FIELD,
        NEWS_WRITER_UI_KIND,
        "",
    );
    crate::text_field_ui::spawn_text_field_in(
        commands,
        content,
        world,
        style,
        CONTENT_FIELD,
        NEWS_WRITER_UI_KIND,
        "",
    );
    let title = crate::text_field_ui::field(world, TITLE_FIELD).text;
    let text = crate::text_field_ui::field(world, CONTENT_FIELD).text;
    let fits = within_limits(&title, &text);
    if !fits {
        commands
            .spawn((
                ChildOf(content),
                style.text(loc(world, "news-writer-text-length-exceeded", &[]), 14.0),
            ))
            .insert(TextColor(NEGATIVE));
    }
    let buttons = row(commands, content);
    let publish = loc(world, "news-write-ui-publish-text", &[]);
    if fits {
        spawn_button(
            commands,
            buttons,
            style,
            &publish,
            UiAction::new(move |world| {
                let title = crate::text_field_ui::field(world, TITLE_FIELD).text;
                let text = crate::text_field_ui::field(world, CONTENT_FIELD).text;
                if let Some(message) = publish_message(&title, &text) {
                    world.send_ui_message(entity, NEWS_WRITER_UI_KEY, &message);
                }
                reset(world, entity);
            }),
        );
    } else {
        disabled(commands, buttons, style, publish);
    }
    spawn_button(
        commands,
        buttons,
        style,
        &loc(world, "news-write-ui-cancel-text", &[]),
        UiAction::new(move |world| reset(world, entity)),
    );
    spawn_button(
        commands,
        buttons,
        style,
        &loc(world, "news-write-ui-save-text", &[]),
        UiAction::new(move |world| {
            let title = crate::text_field_ui::field(world, TITLE_FIELD).text;
            let content = crate::text_field_ui::field(world, CONTENT_FIELD).text;
            world.send_ui_message(
                entity,
                NEWS_WRITER_UI_KEY,
                &NewsWriterMessage::SaveDraft { title, content },
            );
            world.insert_resource(NewsEditorOpen(false));
        }),
    );
}

fn window(
    commands: &mut Commands,
    content: Entity,
    ui: &OpenUi,
    world: &GameWorld,
    style: &UiStyle,
) {
    let entity = ui.entity;
    let Some(state) = ui.state::<NewsWriterUiState>() else {
        // Окно открылось — попросить статьи (`Open`).
        commands.queue(move |bevy: &mut World| {
            if let Some(mut game) = bevy.get_resource_mut::<Game>() {
                game.0.send_ui_message(
                    entity,
                    NEWS_WRITER_UI_KEY,
                    &NewsWriterMessage::ArticlesRequest,
                );
            }
        });
        return;
    };
    spawn_label(
        commands,
        content,
        style,
        &loc(
            world,
            "news-write-ui-article-count-text",
            &[("count", LocArg::from(state.articles.len() as i64))],
        ),
    );
    for (number, article) in state.articles.iter().enumerate().rev() {
        article_card(commands, content, world, style, entity, number, article);
    }
    let (create, enabled) = create_button(world, &state, server_now(world));
    if enabled {
        let (title, text) = (state.draft_title.clone(), state.draft_content.clone());
        spawn_button(
            commands,
            content,
            style,
            &create,
            UiAction::new(move |world| {
                crate::text_field_ui::set_text(world, TITLE_FIELD, &title);
                crate::text_field_ui::set_text(world, CONTENT_FIELD, &text);
                world.insert_resource(NewsEditorOpen(true));
                world.send_ui_message(entity, NEWS_WRITER_UI_KEY, &NewsWriterMessage::RequestDraft);
            }),
        );
    } else {
        disabled(commands, content, style, create);
    }
    if world.get_resource::<NewsEditorOpen>().is_some_and(|o| o.0) {
        editor(commands, content, world, style, entity);
    }
    spawn_label(
        commands,
        content,
        style,
        &loc(world, "news-write-ui-footer-text", &[]),
    );
}

/// Отсчёт перерыва перерисовывается раз в секунду.
fn tick(mut game: ResMut<Game>, mut shown: Local<u64>) {
    let world = &mut game.0;
    let open = world
        .get_resource::<OpenUis>()
        .is_some_and(|o| o.list.iter().any(|ui| ui.kind == NEWS_WRITER_UI_KIND));
    if !open {
        return;
    }
    let second = server_now(world) as u64;
    if *shown != second {
        *shown = second;
        if let Some(mut open) = world.get_resource_mut::<OpenUis>() {
            open.revision += 1;
        }
    }
}

/// Окно консоли редактора новостей.
pub struct NewsWriterUiPlugin;

impl Plugin for NewsWriterUiPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .resource_mut::<WindowKinds>()
            .register(NEWS_WRITER_UI_KIND, window);
        app.add_systems(Update, tick);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publishing_trims_and_cuts_and_skips_empty() {
        assert_eq!(publish_message("  ", "text"), None);
        assert_eq!(publish_message("title", " "), None);
        let long = "a".repeat(30);
        let Some(NewsWriterMessage::Publish { title, content }) =
            publish_message(&format!(" {long} "), "body")
        else {
            panic!("нет публикации");
        };
        assert_eq!(title, format!("{}...", "a".repeat(22)));
        assert_eq!(content, "body");
        assert!(within_limits("short", "body"));
        assert!(!within_limits(&long, "body"));
    }

    #[test]
    fn the_create_button_counts_down_during_the_cooldown() {
        let world = GameWorld::new();
        let mut state = NewsWriterUiState {
            next_publish: Duration::from_secs(30),
            ..Default::default()
        };
        assert_eq!(
            create_button(&world, &state, 18.5),
            ("11".to_owned(), false)
        );
        state.publish_enabled = true;
        assert_eq!(
            create_button(&world, &state, 31.0),
            ("news-write-ui-create-text".to_owned(), true)
        );
        assert_eq!(share_time_text(Duration::from_secs(3725)), "01:02:05");
    }
}

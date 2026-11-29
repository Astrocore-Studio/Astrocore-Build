//! Бумага: лист с текстом (до 10 000 знаков) и печатями. Ручкой (предмет с меткой `Write`)
//! лист открывается на письмо, если на нём нет печатей (кибер-ручке с `WriteIgnoreStamps`
//! печати не мешают) и правка не запрещена; неграмотный (`BlockWriting`) писать не может.
//! Печать ставится один раз на каждый вид; первая печать видна на листе. Окно открывается на
//! чтение. Случайное содержимое из набора и случайная история из шаблона — при появлении.
//! Образец — `PaperSystem`, `PaperComponent`, `StampComponent`, `StampDisplayInfo`,
//! `RandomPaperContentComponent`, `BlockWritingSystem`, `BlockWritingComponent`,
//! `ActivateOnPaperOpenedComponent`, `PaperRandomStorySystem`, `PaperRandomStoryComponent`,
//! `StoryGeneratorSystem`, `StoryTemplatePrototype` SS14 @ 2f4a2aad.

use astrocore_audio::{AudioParams, AudioWorldExt, SoundSpecifier};
use astrocore_ecs::{ComponentInit, EventWorldExt, MapInit, MetaData, RegistryWorldExt};
use astrocore_loc::{EntityNameWorldExt, LocArg};
use astrocore_math::Color;
use astrocore_net::AppearanceWorldExt;
use astrocore_prototypes::Prototypes;
use astrocore_ui::{BoundUiMessage, UiWorldExt};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::activatable_ui::BeforeActivatableUiOpen;
use crate::admin_logs::{LogImpact, LogType, add_admin_log};
use crate::examine::{Examined, loc};
use crate::interaction::{InteractUsing, InteractionWorldExt};
use crate::popups::{PopupType, PopupWorldExt};
use crate::tag::TagWorldExt;

/// Ключ окна (`PaperUiKey.Key`).
pub const UI_KEY: &str = "enum.PaperUiKey.Key";
/// Ключи вида (`PaperVisuals`) и значения (`PaperStatus`).
pub const STATUS_VISUALS: &str = "enum.PaperVisuals.Status";
pub const STAMP_VISUALS: &str = "enum.PaperVisuals.Stamp";
pub const BLANK: &str = "Blank";
pub const WRITTEN: &str = "Written";

const WRITE_TAG: &str = "Write";
const WRITE_IGNORE_STAMPS_TAG: &str = "WriteIgnoreStamps";

/// Режим окна (`PaperAction`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PaperAction {
    #[default]
    Read,
    Write,
}

/// Печать на листе (`StampDisplayInfo`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StampDisplayInfo {
    #[serde(default)]
    pub stamped_name: String,
    #[serde(default)]
    pub stamped_color: Color,
}

fn content_size() -> usize {
    10000
}

fn scribbles() -> Option<SoundSpecifier> {
    Some(
        SoundSpecifier::collection("PaperScribbles").with_params(AudioParams {
            variation: Some(0.1),
            ..AudioParams::default()
        }),
    )
}

/// Лист (`PaperComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Paper {
    #[serde(skip)]
    pub mode: PaperAction,
    #[serde(default)]
    pub content: String,
    #[serde(default = "content_size")]
    pub content_size: usize,
    #[serde(default)]
    pub stamped_by: Vec<StampDisplayInfo>,
    #[serde(default)]
    pub stamp_state: Option<String>,
    #[serde(default)]
    pub editing_disabled: bool,
    #[serde(default = "scribbles")]
    pub sound: Option<SoundSpecifier>,
}

fn default_stamp_name() -> String {
    "stamp-component-stamped-name-default".into()
}

fn generic_stamp() -> String {
    "paper_stamp-generic".into()
}

fn stamp_color() -> Color {
    Color::from_hex("#BB3232").unwrap_or_default()
}

/// Печать (`StampComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stamp {
    #[serde(default = "default_stamp_name")]
    pub stamped_name: String,
    #[serde(default = "generic_stamp")]
    pub stamp_state: String,
    #[serde(default = "stamp_color")]
    pub stamped_color: Color,
    #[serde(default)]
    pub sound: Option<SoundSpecifier>,
}

/// Случайное содержимое из набора (`RandomPaperContentComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RandomPaperContent {
    pub dataset: String,
}

fn illiterate() -> String {
    "paper-component-illiterate".into()
}

/// Не умеет писать (`BlockWritingComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockWriting {
    #[serde(default = "illiterate")]
    pub fail_write_message: String,
}

/// Включается, когда им пишут (`ActivateOnPaperOpenedComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ActivateOnPaperOpened;

/// Вид листа: надпись и печать (`PaperVisualizerComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct PaperVisualizer;

/// Случайная история (`PaperRandomStoryComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaperRandomStory {
    pub template: String,
}

/// Состояние окна (`PaperBoundUserInterfaceState`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PaperUiState {
    pub text: String,
    pub stamped_by: Vec<StampDisplayInfo>,
    pub mode: PaperAction,
    pub content_size: usize,
}

/// Новый текст из окна (`PaperInputTextMessage`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PaperInputText {
    pub text: String,
}

/// Им начали писать (`PaperWriteEvent`). На ручке.
#[derive(Debug, Clone, Copy)]
pub struct PaperWrite {
    pub user: Entity,
    pub paper: Entity,
}

/// Можно ли писать (`PaperWriteAttemptEvent`). На пишущем.
#[derive(Debug, Clone)]
pub struct PaperWriteAttempt {
    pub paper: Entity,
    pub fail_reason: Option<String>,
    pub cancelled: bool,
}

fn update_ui(world: &mut World, paper: Entity) {
    let Some(component) = world.get::<Paper>(paper).cloned() else {
        return;
    };
    let state = PaperUiState {
        text: component.content,
        stamped_by: component.stamped_by,
        mode: component.mode,
        content_size: component.content_size,
    };
    world.set_ui_state(paper, UI_KEY, &state);
}

fn set_status(world: &mut World, paper: Entity, content: &str) {
    let status = if content.trim().is_empty() {
        BLANK
    } else {
        WRITTEN
    };
    world.set_appearance(paper, STATUS_VISUALS, status);
}

/// Задать текст (`SetContent`).
pub fn set_content(world: &mut World, paper: Entity, content: &str) {
    {
        let Some(mut component) = world.get_mut::<Paper>(paper) else {
            return;
        };
        component.content = content.to_owned();
    }
    update_ui(world, paper);
    set_status(world, paper, content);
}

/// Поставить печать (`TryStamp`): каждый вид — один раз; первая видна на листе.
pub fn try_stamp(
    world: &mut World,
    paper: Entity,
    info: StampDisplayInfo,
    sprite_state: &str,
) -> bool {
    let first = {
        let Some(mut component) = world.get_mut::<Paper>(paper) else {
            return false;
        };
        if component.stamped_by.contains(&info) {
            return true;
        }
        component.stamped_by.push(info);
        let first = component.stamp_state.is_none();
        if first {
            component.stamp_state = Some(sprite_state.to_owned());
        }
        first
    };
    // Несколько печатей на листе не показать: картинки большей частью перекрываются.
    if first {
        world.set_appearance(paper, STAMP_VISUALS, sprite_state);
    }
    true
}

/// Скопировать печати с листа на лист (`CopyStamps`).
pub fn copy_stamps(world: &mut World, source: Entity, target: Entity) {
    let Some(from) = world.get::<Paper>(source).cloned() else {
        return;
    };
    {
        let Some(mut to) = world.get_mut::<Paper>(target) else {
            return;
        };
        to.stamped_by = from.stamped_by.clone();
        to.stamp_state = from.stamp_state.clone();
    }
    world.set_appearance(target, STAMP_VISUALS, from.stamp_state.unwrap_or_default());
}

fn on_init(world: &mut World, paper: Entity) {
    let (content, stamp) = {
        let Some(mut component) = world.get_mut::<Paper>(paper) else {
            return;
        };
        component.mode = PaperAction::Read;
        (component.content.clone(), component.stamp_state.clone())
    };
    update_ui(world, paper);
    if !content.is_empty() {
        world.set_appearance(paper, STATUS_VISUALS, WRITTEN);
    }
    if let Some(stamp) = stamp {
        world.set_appearance(paper, STAMP_VISUALS, stamp);
    }
}

fn on_examined(world: &mut World, paper: Entity, event: &mut Examined) {
    if !event.is_in_details_range {
        return;
    }
    let Some(component) = world.get::<Paper>(paper).cloned() else {
        return;
    };
    let paper_arg = LocArg::from(world.entity_arg(paper));
    if !component.content.is_empty() {
        let text = loc(
            world,
            "paper-component-examine-detail-has-words",
            &[("paper", paper_arg.clone())],
        );
        event.push_markup(text, 0);
    }
    if !component.stamped_by.is_empty() {
        let stamps = component
            .stamped_by
            .iter()
            .map(|s| loc(world, &s.stamped_name, &[]))
            .collect::<Vec<_>>()
            .join(", ");
        let text = loc(
            world,
            "paper-component-examine-detail-stamped-by",
            &[("paper", paper_arg), ("stamps", stamps.into())],
        );
        event.push_markup(text, 0);
    }
}

fn on_interact_using(world: &mut World, paper: Entity, event: &mut InteractUsing) {
    let Some(component) = world.get::<Paper>(paper).cloned() else {
        return;
    };
    let (user, used) = (event.user, event.used);
    // Писать можно, пока нет печатей, или кибер-ручкой.
    let editable = component.stamped_by.is_empty() || world.has_tag(used, WRITE_IGNORE_STAMPS_TAG);
    if world.has_tag(used, WRITE_TAG) {
        if editable {
            if component.editing_disabled {
                let text = loc(world, "paper-tamper-proof-modified-message", &[]);
                world.popup_entity_for(&text, paper, user, PopupType::Small);
                event.handled = true;
                return;
            }
            let mut attempt = PaperWriteAttempt {
                paper,
                fail_reason: None,
                cancelled: false,
            };
            world.raise(user, &mut attempt);
            if attempt.cancelled {
                if let Some(reason) = attempt.fail_reason {
                    let text = loc(world, &reason, &[]);
                    world.popup_entity_for(&text, paper, user, PopupType::Small);
                }
                event.handled = true;
                return;
            }
            world.raise(used, &mut PaperWrite { user, paper });
            if let Some(mut component) = world.get_mut::<Paper>(paper) {
                component.mode = PaperAction::Write;
            }
            world.open_ui(paper, UI_KEY, user);
            update_ui(world, paper);
        }
        event.handled = true;
        return;
    }
    // Печать.
    let Some(stamp) = world.get::<Stamp>(used).cloned() else {
        return;
    };
    let info = StampDisplayInfo {
        stamped_name: stamp.stamped_name.clone(),
        stamped_color: stamp.stamped_color,
    };
    if !try_stamp(world, paper, info, &stamp.stamp_state) {
        return;
    }
    let user_arg = LocArg::from(world.entity_arg(user));
    let target_arg = LocArg::from(world.entity_arg(event.target));
    let stamp_arg = LocArg::from(world.entity_arg(used));
    let others = loc(
        world,
        "paper-component-action-stamp-paper-other",
        &[
            ("user", user_arg),
            ("target", target_arg.clone()),
            ("stamp", stamp_arg.clone()),
        ],
    );
    let mine = loc(
        world,
        "paper-component-action-stamp-paper-self",
        &[("target", target_arg), ("stamp", stamp_arg)],
    );
    world.popup_entity_split(&mine, &others, user, user, PopupType::Small);
    if let Some(sound) = &stamp.sound {
        world.play_entity(sound, paper, None);
    }
    update_ui(world, paper);
}

fn on_input(world: &mut World, paper: Entity, event: &mut BoundUiMessage<PaperInputText>) {
    let actor = event.actor;
    let mut attempt = PaperWriteAttempt {
        paper,
        fail_reason: None,
        cancelled: false,
    };
    world.raise(actor, &mut attempt);
    if attempt.cancelled {
        return;
    }
    let Some(component) = world.get::<Paper>(paper).cloned() else {
        return;
    };
    let text = event.message.text.clone();
    if text.chars().count() <= component.content_size {
        set_content(world, paper, &text);
        if let Some(mut meta) = world.get_mut::<MetaData>(paper) {
            meta.description = Some(String::new());
        }
        let log = format!(
            "{} has written on {} the following text: {text}",
            world.entity_name(actor),
            world.entity_name(paper)
        );
        add_admin_log(world, LogType::Chat, LogImpact::Low, &log, &[], &[]);
        if let Some(sound) = &component.sound {
            world.play_entity(sound, paper, None);
        }
    }
    if let Some(mut component) = world.get_mut::<Paper>(paper) {
        component.mode = PaperAction::Read;
    }
    update_ui(world, paper);
}

/// Ключ строки набора `localizedDataset` без перевода (`Pick` по `Values`).
pub fn random_dataset_key(world: &mut World, dataset: &str) -> Option<String> {
    let values = world
        .get_resource::<Prototypes>()?
        .resolved_node("localizedDataset", dataset)?
        .get("values")?
        .clone();
    let prefix = crate::entity_effects::text(&values, "prefix")?;
    let count = crate::entity_effects::number(&values, "count")? as i32;
    if count <= 0 {
        return None;
    }
    let index = crate::random::random(world).range(1, count + 1);
    Some(format!("{prefix}{index}"))
}

/// История по шаблону (`TryGenerateStoryFromTemplate`).
pub fn generate_story(world: &mut World, template: &str) -> Option<String> {
    let node = world
        .get_resource::<Prototypes>()?
        .resolved_node("storyTemplate", template)?
        .clone();
    let loc_id = crate::entity_effects::text(&node, "locId")?;
    let mut variables = Vec::new();
    if let Some(map) = node
        .get("variables")
        .and_then(astrocore_data::DataNode::as_map)
    {
        for (name, list) in map.iter() {
            let Some(list) = list.as_str() else {
                continue;
            };
            // Пропущенный набор — история всё равно складывается.
            let Some(key) = random_dataset_key(world, list) else {
                continue;
            };
            variables.push((name.to_owned(), loc(world, &key, &[])));
        }
    }
    let args: Vec<(&str, LocArg)> = variables
        .iter()
        .map(|(name, value)| (name.as_str(), LocArg::from(value.clone())))
        .collect();
    Some(loc(world, &loc_id, &args))
}

fn on_random_content(world: &mut World, paper: Entity) {
    let Some(dataset) = world
        .get::<RandomPaperContent>(paper)
        .map(|r| r.dataset.clone())
    else {
        return;
    };
    world.entity_mut(paper).remove::<RandomPaperContent>();
    if world.get::<Paper>(paper).is_none() {
        eprintln!("RandomPaperContent без Paper");
        return;
    }
    let Some(pick) = random_dataset_key(world, &dataset) else {
        return;
    };
    let name = loc(world, &pick, &[]);
    let description = loc(world, &format!("{pick}.desc"), &[]);
    let content = loc(world, &format!("{pick}.content"), &[]);
    if let Some(mut meta) = world.get_mut::<MetaData>(paper) {
        meta.name = Some(name);
        meta.description = Some(description);
    }
    set_content(world, paper, &content);
}

pub fn install(world: &mut World, side: Side) {
    world.register_data_component::<Paper>();
    world.register_data_component::<Stamp>();
    world.register_data_component::<RandomPaperContent>();
    world.register_data_component::<BlockWriting>();
    world.register_data_component::<ActivateOnPaperOpened>();
    world.register_data_component::<PaperRandomStory>();
    world.register_data_component::<PaperVisualizer>();
    world.register_ui_message::<PaperInputText>();
    if !side.is_server() {
        return;
    }
    world.subscribe::<Paper, ComponentInit>(|world, paper, _| on_init(world, paper));
    world.subscribe::<Paper, MapInit>(|world, paper, _| {
        let Some(content) = world
            .get::<Paper>(paper)
            .map(|p| p.content.clone())
            .filter(|c| !c.is_empty())
        else {
            return;
        };
        let text = loc(world, &content, &[]);
        set_content(world, paper, &text);
    });
    world.subscribe::<Paper, BeforeActivatableUiOpen>(|world, paper, _| {
        if let Some(mut component) = world.get_mut::<Paper>(paper) {
            component.mode = PaperAction::Read;
        }
        update_ui(world, paper);
    });
    world.subscribe::<Paper, Examined>(on_examined);
    world.subscribe::<Paper, InteractUsing>(on_interact_using);
    world.subscribe::<Paper, BoundUiMessage<PaperInputText>>(on_input);
    world.subscribe::<RandomPaperContent, MapInit>(|world, paper, _| {
        on_random_content(world, paper);
    });
    world.subscribe::<ActivateOnPaperOpened, PaperWrite>(|world, pen, event| {
        world.use_in_hand_interaction(event.user, pen);
    });
    world.subscribe::<BlockWriting, PaperWriteAttempt>(|world, entity, event| {
        event.fail_reason = world
            .get::<BlockWriting>(entity)
            .map(|b| b.fail_write_message.clone());
        event.cancelled = true;
    });
    world.subscribe::<PaperRandomStory, MapInit>(|world, paper, _| {
        let Some(template) = world
            .get::<PaperRandomStory>(paper)
            .map(|p| p.template.clone())
        else {
            return;
        };
        if world.get::<Paper>(paper).is_none() {
            return;
        }
        if let Some(story) = generate_story(world, &template) {
            set_content(world, paper, &story);
        }
    });
}

#[cfg(test)]
mod tests;

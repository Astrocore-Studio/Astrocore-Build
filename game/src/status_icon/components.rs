//! Компоненты значков: на ком рисуются (`StatusIconComponent`), событие сбора
//! (`GetStatusIconsEvent`), значок должности носящего (`JobStatusComponent`), очки и
//! шлемы, показывающие значки (`ShowJobIconsComponent`, `ShowCrewIconsComponent`).

use std::sync::Arc;

use astrocore_math::Box2;
use bevy_ecs::component::Component;
use serde::{Deserialize, Deserializer, Serialize};

use super::data::StatusIconData;

/// Рамка из строки SS14 `"left,bottom,right,top"`.
fn box_text<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Box2>, D::Error> {
    let text = Option::<String>::deserialize(deserializer)?;
    let Some(text) = text else {
        return Ok(None);
    };
    let parts: Vec<f32> = text
        .split(',')
        .map(|p| p.trim().parse::<f32>())
        .collect::<Result<_, _>>()
        .map_err(serde::de::Error::custom)?;
    match parts[..] {
        [l, b, r, t] => Ok(Some(Box2::new(l, b, r, t))),
        _ => Err(serde::de::Error::custom("нужно четыре числа")),
    }
}

/// На сущности рисуются значки статуса (`StatusIconComponent`).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StatusIcon {
    /// Рамка раскладки; без неё — границы спрайта.
    #[serde(default, deserialize_with = "box_text")]
    pub bounds: Option<Box2>,
}

/// Сбор значков сущности на клиенте (`GetStatusIconsEvent`).
#[derive(Debug, Clone, Default)]
pub struct GetStatusIconsEvent {
    pub icons: Vec<Arc<StatusIconData>>,
}

fn no_id() -> Option<String> {
    Some("JobIconNoId".into())
}

/// Значок должности по ID-карте (`JobStatusComponent`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobStatus {
    #[serde(default = "no_id")]
    pub job_status_icon: Option<String>,
    #[serde(default)]
    pub is_crew: bool,
}

impl Default for JobStatus {
    fn default() -> Self {
        Self {
            job_status_icon: no_id(),
            is_crew: false,
        }
    }
}

/// Показывает значки должностей (`ShowJobIconsComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShowJobIcons {}

/// Показывает рамку экипажа (`ShowCrewIconsComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShowCrewIcons {
    /// Рамка «не уверен» у всех (`UncertainCrewBorder`).
    #[serde(default)]
    pub uncertain_crew_border: bool,
}

/// Показывает статус СБ (`ShowCriminalRecordIconsComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShowCriminalRecordIcons {}

/// Показывает оперативников Синдиката (`ShowSyndicateIconsComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShowSyndicateIcons {}

/// Показывает щиты разума (`ShowMindShieldIconsComponent`).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShowMindShieldIcons {}

/// Видит значки всех антагонистов (`ShowAntagIconsComponent`): проверяется белыми списками
/// `showTo` значков.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShowAntagIcons {}

fn biological() -> Vec<String> {
    vec!["Biological".into()]
}

/// Показывает здоровье (`ShowHealthIconsComponent`): у существ с этими контейнерами урона.
#[derive(Component, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShowHealthIcons {
    #[serde(default = "biological")]
    pub damage_containers: Vec<String>,
}

impl Default for ShowHealthIcons {
    fn default() -> Self {
        Self {
            damage_containers: biological(),
        }
    }
}

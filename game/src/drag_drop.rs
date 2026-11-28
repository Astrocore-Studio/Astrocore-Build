//! Перетаскивание мышью (drag-and-drop): игрок зажимает кнопку на сущности, ведёт курсор и
//! отпускает над целью — тело кладут в криокапсулу, вещь на стол и т. п. Клиент решает, что
//! нажатие начинает перетаскивание (на сущности, которую можно тащить, в досягаемости, не в
//! режиме боя), и придерживает его; короткое нажатие без движения повторяется как обычный
//! щелчок. Отпускание над подходящей целью отправляет серверу запрос; сервер проверяет
//! досягаемость и поднимает события на перетаскиваемом и на цели. Образец —
//! `DragDropSystem` клиента, `SharedDragDropSystem`, `DragDropEvents` SS14 @ 2f4a2aad.
//!
//! Как в SS14: время удержания кнопки не растёт (`_mouseDownTime` только обнуляется), поэтому
//! нажатие без движения повторяется всегда, сколько бы его ни держали.
//!
//! Нет пока: тени перетаскиваемого под курсором (`dragshadow`) и подсветки целей
//! (`HighlightTargets`).

use astrocore_console::{CVarDef, CVarFlags, ConfigWorldExt};
use astrocore_ecs::EventWorldExt;
use astrocore_input::{BoundKeyState, InputArgs, InputWorldExt};
use astrocore_math::Vec2;
use astrocore_net::{NetEntities, NetEntity, NetEvent, NetEventWorldExt};
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::Side;
use crate::action_blocker::{ActionBlockerWorldExt, GettingInteractedWithAttempt};
use crate::combat::CombatWorldExt;
use crate::examine::loc;
use crate::interaction::{INTERACTION_RANGE, InteractionWorldExt, functions};
use crate::popups::{Popup, PopupPlace, PopupQueue, PopupType, PopupWorldExt};

/// На сколько пикселей экрана сдвинуть курсор, чтобы нажатие стало перетаскиванием.
pub const DRAG_DEAD_ZONE: CVarDef<f32> = CVarDef::new(
    "control.drag_dead_zone",
    12.0,
    CVarFlags::CLIENTONLY.union(CVarFlags::ARCHIVE),
    "Сдвиг курсора в пикселях, после которого нажатие становится перетаскиванием.",
);

/// Можно ли начать тащить сущность (`CanDragEvent`). На перетаскиваемой.
#[derive(Debug, Clone, Default)]
pub struct CanDrag {
    pub handled: bool,
}

/// Можно ли бросить перетаскиваемое на цель — спрашивается у перетаскиваемого
/// (`CanDropDraggedEvent`).
#[derive(Debug, Clone)]
pub struct CanDropDragged {
    pub user: Entity,
    pub target: Entity,
    pub handled: bool,
    pub can_drop: bool,
}

/// Можно ли бросить перетаскиваемое на цель — спрашивается у цели (`CanDropTargetEvent`).
#[derive(Debug, Clone)]
pub struct CanDropTarget {
    pub user: Entity,
    pub dragged: Entity,
    pub handled: bool,
    pub can_drop: bool,
}

/// Перетаскиваемое бросили на цель — на перетаскиваемом (`DragDropDraggedEvent`).
#[derive(Debug, Clone)]
pub struct DragDropDragged {
    pub user: Entity,
    pub target: Entity,
    pub handled: bool,
}

/// Перетаскиваемое бросили на цель — на цели (`DragDropTargetEvent`).
#[derive(Debug, Clone)]
pub struct DragDropTarget {
    pub user: Entity,
    pub dragged: Entity,
    pub handled: bool,
}

/// Запрос клиента бросить сущность на цель (`DragDropRequestEvent`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DragDropRequest {
    pub dragged: NetEntity,
    pub target: NetEntity,
}

/// Курсор для перетаскивания: точка экрана и сущности под курсором сверху вниз. Слой окна
/// клиента обновляет его каждый кадр. Ресурс `World` клиента.
#[derive(Resource, Debug, Clone, Default)]
pub struct DragPointer {
    pub screen: Option<Vec2>,
    pub hovered: Vec<Entity>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DragPhase {
    #[default]
    NotDragging,
    /// Кнопка зажата на сущности, курсор ещё не вышел из мёртвой зоны.
    MouseDown,
    Dragging,
}

/// Состояние перетаскивания клиента. Ресурс `World` клиента.
#[derive(Resource, Debug, Clone, Default)]
pub struct DragState {
    pub phase: DragPhase,
    pub dragged: Option<Entity>,
    mouse_down_screen: Option<Vec2>,
    /// Придержанное нажатие: точка и сущность под курсором.
    saved: Option<(Option<Vec2>, Option<Entity>)>,
}

fn exists(world: &World, entity: Entity) -> bool {
    world.get_entity(entity).is_ok()
}

/// Можно ли бросить `dragged` на `target`: `None` — цели всё равно (`ValidDragDrop`).
pub fn valid_drag_drop(
    world: &mut World,
    user: Entity,
    dragged: Entity,
    target: Entity,
) -> Option<bool> {
    if !world.can_interact(user, Some(target)) {
        return None;
    }
    // Проверка взаимодействия со второй сущностью — вручную, как в SS14.
    let mut attempt = GettingInteractedWithAttempt {
        user,
        target: dragged,
        cancelled: false,
    };
    world.raise(dragged, &mut attempt);
    if attempt.cancelled {
        return Some(false);
    }
    let mut dragged_event = CanDropDragged {
        user,
        target,
        handled: false,
        can_drop: false,
    };
    world.raise(dragged, &mut dragged_event);
    if dragged_event.handled && !dragged_event.can_drop {
        return Some(false);
    }
    let mut target_event = CanDropTarget {
        user,
        dragged,
        handled: false,
        can_drop: false,
    };
    world.raise(target, &mut target_event);
    if target_event.handled {
        return Some(target_event.can_drop);
    }
    if dragged_event.handled && dragged_event.can_drop {
        return Some(true);
    }
    None
}

/// Сервер: игрок бросил `dragged` на `target` (`OnDragDropRequestEvent`).
pub fn drag_drop(world: &mut World, user: Entity, dragged: Entity, target: Entity) {
    if !exists(world, dragged) || !exists(world, target) {
        return;
    }
    if !world.can_interact(user, Some(target)) {
        return;
    }
    // В досягаемости и перетаскиваемого, и цели; клиент проверяет это же.
    for checked in [dragged, target] {
        if !world.in_range_unobstructed(user, checked, INTERACTION_RANGE) {
            let text = loc(
                world,
                "interaction-system-user-interaction-cannot-reach",
                &[],
            );
            world.popup_entity_for(&text, user, user, PopupType::Small);
            return;
        }
    }
    let mut dragged_event = DragDropDragged {
        user,
        target,
        handled: false,
    };
    world.raise(dragged, &mut dragged_event);
    if dragged_event.handled {
        return;
    }
    let mut target_event = DragDropTarget {
        user,
        dragged,
        handled: false,
    };
    world.raise(target, &mut target_event);
}

fn receive(world: &mut World, event: &mut NetEvent<DragDropRequest>) {
    let Some(user) = crate::hands::player(world, event.session) else {
        return;
    };
    let resolve = |net: NetEntity| world.get_resource::<NetEntities>()?.entity(net);
    let (Some(dragged), Some(target)) = (resolve(event.event.dragged), resolve(event.event.target))
    else {
        return;
    };
    drag_drop(world, user, dragged, target);
}

fn end_drag(world: &mut World) {
    *world.get_resource_or_insert_with(DragState::default) = DragState::default();
}

fn pointer(world: &World) -> DragPointer {
    world
        .get_resource::<DragPointer>()
        .cloned()
        .unwrap_or_default()
}

/// Нажатие: начать перетаскивание, если сущность можно тащить (`OnUseMouseDown`).
fn mouse_down(world: &mut World, args: &InputArgs) -> bool {
    let Some(dragger) = args.player.filter(|p| exists(world, *p)) else {
        return false;
    };
    if world.is_in_combat_mode(dragger) {
        return false;
    }
    end_drag(world);
    let Some(entity) = args.target.filter(|e| exists(world, *e)) else {
        return false;
    };
    if !world.in_range_unobstructed(dragger, entity, INTERACTION_RANGE) {
        return false;
    }
    let mut can_drag = CanDrag::default();
    world.raise(entity, &mut can_drag);
    if !can_drag.handled {
        return false;
    }
    let screen = pointer(world).screen;
    // Нажатие придерживается: если перетаскивание не начнётся, оно повторится как щелчок.
    *world.resource_mut::<DragState>() = DragState {
        phase: DragPhase::MouseDown,
        dragged: Some(entity),
        mouse_down_screen: screen,
        saved: Some((args.coordinates.map(|c| c.position), args.target)),
    };
    true
}

/// Отпускание: щелчок без движения повторяется, перетаскивание бросается на цель под
/// курсором (`OnUseMouseUp`).
fn mouse_up(world: &mut World, args: &InputArgs) -> bool {
    let state = world
        .get_resource::<DragState>()
        .cloned()
        .unwrap_or_default();
    if state.phase == DragPhase::MouseDown {
        if let Some((position, target)) = state.saved {
            world.replay_input(functions::USE, BoundKeyState::Down, position, target);
        }
        end_drag(world);
        return false;
    }
    let (Some(user), Some(dragged)) = (args.player, state.dragged.filter(|d| exists(world, *d)))
    else {
        end_drag(world);
        return false;
    };
    let mut out_of_range = false;
    for entity in pointer(world).hovered {
        if entity == dragged || !exists(world, entity) {
            continue;
        }
        if valid_drag_drop(world, user, dragged, entity) != Some(true) {
            continue;
        }
        if !world.in_range_unobstructed(user, entity, INTERACTION_RANGE)
            || !world.in_range_unobstructed(user, dragged, INTERACTION_RANGE)
        {
            out_of_range = true;
            continue;
        }
        if let (Some(dragged), Some(target)) = (
            world.get::<NetEntity>(dragged).copied(),
            world.get::<NetEntity>(entity).copied(),
        ) {
            world.send_net_event_to_server(&DragDropRequest { dragged, target });
        }
        end_drag(world);
        return true;
    }
    if out_of_range {
        let text = loc(world, "drag-drop-system-out-of-range-text", &[]);
        world
            .get_resource_or_insert_with(PopupQueue::default)
            .0
            .push(Popup {
                message: text,
                kind: PopupType::Small,
                place: PopupPlace::Entity(dragged),
            });
    }
    end_drag(world);
    false
}

/// Клиент, каждый кадр: курсор вышел из мёртвой зоны — перетаскивание началось; пропал
/// перетаскиваемый или включён бой — оно кончилось (`Update`).
pub fn update_client(world: &mut World) {
    let Some(state) = world.get_resource::<DragState>().cloned() else {
        return;
    };
    match state.phase {
        DragPhase::NotDragging => {}
        DragPhase::MouseDown => {
            let (Some(from), Some(now)) = (state.mouse_down_screen, pointer(world).screen) else {
                return;
            };
            if from.distance(now) <= world.cvar(&DRAG_DEAD_ZONE) {
                return;
            }
            // Перетаскиваемый пропал — нажатие так и остаётся придержанным (`StartDrag`).
            if state.dragged.is_some_and(|d| exists(world, d)) {
                world.resource_mut::<DragState>().phase = DragPhase::Dragging;
            }
        }
        DragPhase::Dragging => {
            let player = world
                .get_resource::<astrocore_net::ClientNet>()
                .and_then(|net| net.attached);
            if !state.dragged.is_some_and(|d| exists(world, d))
                || player.is_some_and(|p| world.is_in_combat_mode(p))
            {
                end_drag(world);
            }
        }
    }
}

/// Клиент: обработчик кнопки «Use» для перетаскивания.
pub fn bind_client(world: &mut World) {
    world.init_resource::<DragState>();
    world.init_resource::<DragPointer>();
    world.bind_input(functions::USE, |world, args| {
        // Повтор придержанного нажатия — обычный щелчок.
        if args.replay {
            return false;
        }
        match args.state {
            BoundKeyState::Down => mouse_down(world, args),
            BoundKeyState::Up => mouse_up(world, args),
        }
    });
}

pub fn install(world: &mut World, side: Side) {
    world.register_net_event::<DragDropRequest>();
    world.register_cvar(&DRAG_DEAD_ZONE);
    // Тела можно тащить (`BodySystem.OnCanDrag`).
    world.subscribe::<crate::body::Body, CanDrag>(|_, _, event| event.handled = true);
    if side.is_server() {
        world.subscribe_net_event::<DragDropRequest>(receive);
    } else {
        bind_client(world);
    }
}

#[cfg(test)]
mod tests;

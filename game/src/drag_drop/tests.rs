use astrocore_ecs::{EventWorldExt, GameWorldExt};
use astrocore_net::ClientNet;
use bevy_ecs::resource::Resource;

use super::*;
use crate::labels::Label;
use crate::testing::{spawn_at, station, world_with};

const PROTOTYPES: &str = "
- type: entity
  id: Thing
- type: entity
  id: Corpse
  components:
  - type: Body
- type: entity
  id: Pod
  components:
  - type: Label
";

#[derive(Resource, Default)]
struct Dropped(Vec<(Entity, Entity)>);

struct Scene {
    world: World,
    user: Entity,
    corpse: Entity,
    pod: Entity,
}

fn scene() -> Scene {
    let mut world = world_with(PROTOTYPES);
    let grid = station(&mut world);
    let user = spawn_at(&mut world, "Thing", grid, 1, 1);
    let corpse = spawn_at(&mut world, "Corpse", grid, 2, 1);
    let pod = spawn_at(&mut world, "Pod", grid, 1, 2);
    world.init_resource::<Dropped>();
    // Сетевые номера сущностей раздаются в такте.
    world.run_tick();
    // Капсула принимает всё и запоминает брошенное.
    world.subscribe::<Label, CanDropTarget>(|_, _, event| {
        event.handled = true;
        event.can_drop = true;
    });
    world.subscribe::<Label, DragDropTarget>(|world, target, event| {
        world
            .resource_mut::<Dropped>()
            .0
            .push((event.dragged, target));
    });
    Scene {
        world,
        user,
        corpse,
        pod,
    }
}

#[test]
fn bodies_can_be_dragged_and_targets_decide_drops() {
    let Scene {
        mut world,
        user,
        corpse,
        pod,
    } = scene();
    let mut event = CanDrag::default();
    world.raise(corpse, &mut event);
    assert!(event.handled);
    let mut event = CanDrag::default();
    world.raise(user, &mut event);
    assert!(!event.handled);
    assert_eq!(valid_drag_drop(&mut world, user, corpse, pod), Some(true));
    // Цели без мнения — `None`: бросать нельзя.
    assert_eq!(valid_drag_drop(&mut world, user, pod, corpse), None);
}

#[test]
fn server_drops_only_within_reach() {
    let Scene {
        mut world,
        user,
        corpse,
        pod,
    } = scene();
    drag_drop(&mut world, user, corpse, pod);
    assert_eq!(world.resource::<Dropped>().0, vec![(corpse, pod)]);
    // Перетаскиваемое сам обработал бросок — цель о нём не узнаёт.
    world.subscribe::<crate::body::Body, DragDropDragged>(|_, _, event| event.handled = true);
    drag_drop(&mut world, user, corpse, pod);
    assert_eq!(world.resource::<Dropped>().0.len(), 1);
    // Далеко — бросок не состоялся.
    let grid = station(&mut world);
    let far = spawn_at(&mut world, "Pod", grid, 10, 10);
    let other = spawn_at(&mut world, "Thing", grid, 1, 1);
    drag_drop(&mut world, other, far, pod);
    assert_eq!(world.resource::<Dropped>().0.len(), 1);
}

fn use_input(world: &mut World, state: BoundKeyState, player: Entity, target: Entity) -> bool {
    world.handle_input(&InputArgs {
        function: functions::USE.to_owned(),
        state,
        session: None,
        player: Some(player),
        coordinates: None,
        target: Some(target),
        replay: false,
    })
}

#[derive(Resource, Default)]
struct Replays(usize);

#[test]
fn client_replays_short_clicks_and_requests_drops() {
    let Scene {
        mut world,
        user,
        corpse,
        pod,
    } = scene();
    bind_client(&mut world);
    world.init_resource::<Replays>();
    world.bind_input(functions::USE, |world, args| {
        if args.replay {
            world.resource_mut::<Replays>().0 += 1;
        }
        false
    });
    let mut net = ClientNet::default();
    net.attached = Some(user);
    world.insert_resource(net);
    world.resource_mut::<DragPointer>().screen = Some(Vec2::new(100.0, 100.0));

    // Нажатие на то, что не тащат, — обычный щелчок.
    assert!(!use_input(&mut world, BoundKeyState::Down, user, pod));
    assert_eq!(world.resource::<DragState>().phase, DragPhase::NotDragging);

    // Нажатие на тело придерживается; отпускание без движения повторяет его.
    assert!(use_input(&mut world, BoundKeyState::Down, user, corpse));
    assert_eq!(world.resource::<DragState>().phase, DragPhase::MouseDown);
    world.resource_mut::<DragPointer>().screen = Some(Vec2::new(105.0, 100.0));
    update_client(&mut world);
    assert_eq!(world.resource::<DragState>().phase, DragPhase::MouseDown);
    assert!(!use_input(&mut world, BoundKeyState::Up, user, corpse));
    assert_eq!(world.resource::<Replays>().0, 1);
    assert_eq!(world.resource::<DragState>().phase, DragPhase::NotDragging);

    // Сдвиг дальше мёртвой зоны — перетаскивание; отпускание над капсулой — запрос серверу.
    world.resource_mut::<DragPointer>().screen = Some(Vec2::new(100.0, 100.0));
    assert!(use_input(&mut world, BoundKeyState::Down, user, corpse));
    world.resource_mut::<DragPointer>().screen = Some(Vec2::new(100.0, 130.0));
    update_client(&mut world);
    assert_eq!(world.resource::<DragState>().phase, DragPhase::Dragging);
    world.resource_mut::<DragPointer>().hovered = vec![corpse, pod];
    world.resource_mut::<ClientNet>().outgoing.clear();
    assert!(use_input(&mut world, BoundKeyState::Up, user, pod));
    assert_eq!(world.resource::<ClientNet>().outgoing.len(), 1);
    assert_eq!(world.resource::<Replays>().0, 1);
    assert_eq!(world.resource::<DragState>().phase, DragPhase::NotDragging);
}

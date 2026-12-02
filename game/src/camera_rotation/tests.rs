use astrocore_movement::InputMover;

use super::*;

fn args(player: bevy_ecs::entity::Entity, state: BoundKeyState) -> InputArgs {
    InputArgs {
        function: functions::CAMERA_ROTATE_LEFT.into(),
        state,
        session: None,
        player: Some(player),
        coordinates: None,
        target: None,
        replay: false,
    }
}

fn target(world: &World, entity: bevy_ecs::entity::Entity) -> Angle {
    world
        .get::<InputMover>(entity)
        .unwrap()
        .target_relative_rotation
}

#[test]
fn keys_turn_on_release_unless_locked() {
    let mut world = World::new();
    world.insert_resource(CameraRotationLocked(false));
    let mob = world.spawn(InputMover::default()).id();
    // Нажатие не поворачивает, отпускание — на 90°.
    on_rotate(
        &mut world,
        &args(mob, BoundKeyState::Down),
        Angle::degrees(90.0),
    );
    assert_eq!(target(&world, mob), Angle::ZERO);
    assert!(!on_rotate(
        &mut world,
        &args(mob, BoundKeyState::Up),
        Angle::degrees(90.0)
    ));
    assert!(target(&world, mob).equals_approx(Angle::degrees(90.0), 0.001));
    // Под запретом — ни поворота, ни сброса.
    let mut shell = ConsoleShell::default();
    lock_eyes_command(&mut world, &mut shell, &["True".into()]);
    assert!(shell.errors.is_empty());
    on_rotate(
        &mut world,
        &args(mob, BoundKeyState::Up),
        Angle::degrees(90.0),
    );
    on_reset(&mut world, &args(mob, BoundKeyState::Up));
    assert!(target(&world, mob).equals_approx(Angle::degrees(90.0), 0.001));
    lock_eyes_command(&mut world, &mut shell, &["false".into()]);
    on_reset(&mut world, &args(mob, BoundKeyState::Up));
    assert_eq!(target(&world, mob), Angle::ZERO);
    // Ошибки команды.
    lock_eyes_command(&mut world, &mut shell, &["maybe".into()]);
    lock_eyes_command(&mut world, &mut shell, &[]);
    assert_eq!(shell.errors.len(), 2);
}

//! Программы в окне хозяина загрузчика на клиенте (ADR-0025): последнее состояние хозяина и
//! последнее состояние запущенной программы запоминаются по окну; список программ с
//! кнопками «запустить», «установить», «удалить»; запущенная программа — заголовок с
//! кнопкой «закрыть» и фрагмент её вида из списка видов фрагментов. Образец —
//! `CartridgeLoaderBoundUserInterface`, `UIFragment`, `PdaMenu` (вкладка программ) клиента
//! SS14 @ 2f4a2aad.
//!
//! Как в SS14: устанавливается только программа с картриджа, которой ещё нет на диске;
//! удаляется только установленная.
//! Отличие: значков программ в списке нет — только названия.

use std::collections::HashMap;

use astrocore_client::{Game, UiAction, UiStyle, spawn_button, spawn_label};
use astrocore_net::NetEntity;
use astrocore_ui::{OpenUis, UiWorldExt};
use bevy::prelude::*;
use bevy_ecs::world::World as GameWorld;

use crate::cartridge_loader::{
    CartridgeLoaderUiMessage, CartridgeLoaderUiState, CartridgeUiMessageAction, InstallationStatus,
    LoaderUiState, ProgramInfo, ProgramUiState,
};
use crate::examine::loc;

/// Фрагмент окна программы: рисует её состояние (`UIFragment.Setup`, `UpdateState`).
pub type FragmentFn = fn(&mut Commands, Entity, &FragmentContext, &GameWorld, &UiStyle);

/// Что знает фрагмент: окно хозяина, программа и байты её последнего состояния.
#[derive(Debug, Clone)]
pub struct FragmentContext {
    pub loader: Entity,
    pub key: String,
    pub program: NetEntity,
    pub data: Option<Vec<u8>>,
}

impl FragmentContext {
    /// Состояние программы как значение типа `T`.
    pub fn state<T: serde::de::DeserializeOwned>(&self) -> Option<T> {
        postcard::from_bytes(self.data.as_deref()?).ok()
    }

    /// Отправить сообщение программе через окно хозяина.
    pub fn send<M: serde::Serialize + Send + Sync + 'static>(&self, message: M) -> UiAction {
        let (loader, key) = (self.loader, self.key.clone());
        UiAction::new(move |world| world.send_ui_message(loader, &key, &message))
    }
}

/// Виды фрагментов программ по имени вида (`UIFragment` прототипа). Ресурс клиента.
#[derive(Resource, Default)]
pub struct ProgramFragments(HashMap<&'static str, FragmentFn>);

impl ProgramFragments {
    pub fn register(&mut self, kind: &'static str, fragment: FragmentFn) {
        self.0.insert(kind, fragment);
    }
}

/// Виды окон хозяев загрузчика (окно КПК и др.).
#[derive(Resource, Default)]
pub struct LoaderHostKinds(Vec<&'static str>);

impl LoaderHostKinds {
    pub fn register(&mut self, kind: &'static str) {
        self.0.push(kind);
    }
}

/// Последние состояния окна хозяина: хозяина и программы.
#[derive(bevy_ecs::resource::Resource, Debug, Default)]
pub struct LoaderUiCache(HashMap<Entity, (Option<Vec<u8>>, Option<ProgramUiState>)>);

/// Последнее состояние хозяина окна как значение типа `H`.
pub fn host_state<H: serde::de::DeserializeOwned>(world: &GameWorld, loader: Entity) -> Option<H> {
    let bytes = world
        .get_resource::<LoaderUiCache>()?
        .0
        .get(&loader)?
        .0
        .clone()?;
    match postcard::from_bytes::<LoaderUiState<H>>(&bytes).ok()? {
        LoaderUiState::Host(state) => Some(state),
        LoaderUiState::Program(_) => None,
    }
}

fn program_state(world: &GameWorld, loader: Entity, program: NetEntity) -> Option<Vec<u8>> {
    let cached = world
        .get_resource::<LoaderUiCache>()?
        .0
        .get(&loader)?
        .1
        .clone()?;
    (cached.program == program).then_some(cached.data)
}

/// Разложить состояния открытых окон хозяев по видам: хозяин или программа.
fn cache_states(mut game: ResMut<Game>, kinds: Res<LoaderHostKinds>) {
    let world = &mut game.0;
    let Some(open) = world.get_resource::<OpenUis>() else {
        return;
    };
    let states: Vec<(Entity, Vec<u8>)> = open
        .list
        .iter()
        .filter(|ui| kinds.0.contains(&ui.kind.as_str()))
        .filter_map(|ui| Some((ui.entity, ui.state.clone()?)))
        .collect();
    let mut cache = world.get_resource_or_insert_with(LoaderUiCache::default);
    cache.0.retain(|e, _| states.iter().any(|(s, _)| s == e));
    for (entity, bytes) in states {
        let entry = cache.0.entry(entity).or_default();
        // Вариант «программа» читается одинаково при любом типе хозяина.
        match postcard::from_bytes::<LoaderUiState<()>>(&bytes) {
            Ok(LoaderUiState::Program(program)) => entry.1 = Some(program),
            _ => entry.0 = Some(bytes),
        }
    }
}

fn send(
    loader: Entity,
    key: &str,
    cartridge: NetEntity,
    action: CartridgeUiMessageAction,
) -> UiAction {
    let key = key.to_owned();
    UiAction::new(move |world| {
        world.send_ui_message(
            loader,
            &key,
            &CartridgeLoaderUiMessage { cartridge, action },
        );
    })
}

/// Можно ли установить программу картриджа (`InstallButton`): такой на диске ещё нет.
pub fn can_install(state: &CartridgeLoaderUiState, program: &ProgramInfo) -> bool {
    program.status == InstallationStatus::Cartridge
        && !state
            .programs
            .iter()
            .any(|p| p.status != InstallationStatus::Cartridge && p.name == program.name)
}

/// Список программ (`UpdateAvailablePrograms`).
pub fn spawn_programs(
    commands: &mut Commands,
    parent: Entity,
    world: &GameWorld,
    style: &UiStyle,
    loader: Entity,
    key: &str,
    state: &CartridgeLoaderUiState,
) {
    for program in &state.programs {
        let row = commands
            .spawn((
                ChildOf(parent),
                Node {
                    column_gap: Val::Px(6.0),
                    ..default()
                },
            ))
            .id();
        let name = loc(world, &program.name, &[]);
        spawn_button(
            commands,
            row,
            style,
            &name,
            send(
                loader,
                key,
                program.entity,
                CartridgeUiMessageAction::Activate,
            ),
        );
        if can_install(state, program) {
            spawn_button(
                commands,
                row,
                style,
                &loc(world, "cartridge-bound-user-interface-install-button", &[]),
                send(
                    loader,
                    key,
                    program.entity,
                    CartridgeUiMessageAction::Install,
                ),
            );
        }
        if program.status == InstallationStatus::Installed {
            spawn_button(
                commands,
                row,
                style,
                &loc(
                    world,
                    "cartridge-bound-user-interface-uninstall-button",
                    &[],
                ),
                send(
                    loader,
                    key,
                    program.entity,
                    CartridgeUiMessageAction::Uninstall,
                ),
            );
        }
    }
}

/// Запущенная программа: заголовок, «закрыть» и фрагмент. `false` — программы нет.
pub fn spawn_active_program(
    commands: &mut Commands,
    parent: Entity,
    world: &GameWorld,
    style: &UiStyle,
    loader: Entity,
    key: &str,
    state: &CartridgeLoaderUiState,
) -> bool {
    let Some(active) = state.active_ui else {
        return false;
    };
    let Some(program) = state.programs.iter().find(|p| p.entity == active) else {
        return false;
    };
    let row = commands
        .spawn((
            ChildOf(parent),
            Node {
                column_gap: Val::Px(6.0),
                ..default()
            },
        ))
        .id();
    spawn_label(commands, row, style, &loc(world, &program.name, &[]));
    spawn_button(
        commands,
        row,
        style,
        "X",
        send(loader, key, active, CartridgeUiMessageAction::Deactivate),
    );
    let data = program_state(world, loader, active);
    // Нет состояния — попросить его (`UIReady`).
    if data.is_none() {
        let (key, loader) = (key.to_owned(), loader);
        commands.queue(move |bevy: &mut World| {
            if let Some(mut game) = bevy.get_resource_mut::<Game>() {
                game.0.send_ui_message(
                    loader,
                    &key,
                    &CartridgeLoaderUiMessage {
                        cartridge: active,
                        action: CartridgeUiMessageAction::UiReady,
                    },
                );
            }
        });
    }
    let context = FragmentContext {
        loader,
        key: key.to_owned(),
        program: active,
        data,
    };
    let fragment = program.fragment.as_deref().and_then(|kind| {
        world
            .get_resource::<ProgramFragments>()
            .and_then(|f| f.0.get(kind).copied())
    });
    if let Some(fragment) = fragment {
        fragment(commands, parent, &context, world, style);
    }
    true
}

/// Программы в окнах хозяев загрузчика.
pub struct CartridgeLoaderUiPlugin;

impl Plugin for CartridgeLoaderUiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<LoaderHostKinds>();
        app.add_systems(PreUpdate, cache_states);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(name: &str, status: InstallationStatus) -> ProgramInfo {
        ProgramInfo {
            entity: NetEntity(1),
            name: name.into(),
            status,
            fragment: None,
        }
    }

    #[test]
    fn a_cartridge_installs_only_once() {
        let mut state = CartridgeLoaderUiState {
            programs: vec![program("notes", InstallationStatus::Cartridge)],
            active_ui: None,
        };
        assert!(can_install(&state, &state.programs[0].clone()));
        state
            .programs
            .push(program("notes", InstallationStatus::Installed));
        assert!(!can_install(&state, &state.programs[0].clone()));
    }

    #[test]
    fn program_states_decode_whatever_the_host_is() {
        let program = LoaderUiState::<()>::Program(ProgramUiState {
            program: NetEntity(3),
            data: vec![1, 2],
        });
        let bytes = postcard::to_allocvec(&program).unwrap();
        let read: LoaderUiState<crate::pda::system::PdaUpdateState> =
            postcard::from_bytes(&bytes).unwrap();
        assert!(matches!(read, LoaderUiState::Program(p) if p.program == NetEntity(3)));
    }
}

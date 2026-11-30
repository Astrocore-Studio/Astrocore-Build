//! Проверка систем контента на данных SS14: загружает все прототипы референса, создаёт по
//! одной сущности каждого прототипа и печатает, что из компонентов игры не разобралось.
//!
//! `cargo run --release -p astrocore-game --example check_content`
//!
//! Каталог `Resources` SS14 — как у игры: `ASTRO_SS14_RESOURCES` или референс рядом с Build.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use astrocore_ecs::{ComponentRegistry, GameWorldExt};
use astrocore_game::{Side, content, install_content};
use astrocore_map::{MapCoordinates, SpawnWorldExt};
use astrocore_math::Vec2;
use astrocore_movement::MovementServerPlugin;
use astrocore_net::NetServerPlugin;
use astrocore_physics::PhysicsPlugin;
use astrocore_prototypes::Prototypes;

fn main() -> Result<(), String> {
    content::register_names();
    let (resources, ss14) = content::mount_resources()?;
    let mut world = bevy_ecs::world::World::new();
    world.add_plugin(NetServerPlugin);
    world.add_plugin(PhysicsPlugin::SERVER);
    world.add_plugin(MovementServerPlugin);
    world.add_plugin(astrocore_audio::AudioPlugin);
    world.add_plugin(astrocore_light::LightPlugin);
    install_content(&mut world, Side::Server);
    let started = Instant::now();
    let report = content::load_content(&mut world, &resources, &ss14);
    println!(
        "Прототипы: {} файлов за {:.1?}, ошибок {}",
        report.files,
        started.elapsed(),
        report.errors.len()
    );
    for error in report.errors.iter().take(10) {
        println!(
            "  ошибка: {}:{}: {}",
            error.source, error.line, error.message
        );
    }

    // Поля компонентов игры и движка, которые данные задают, а мы не читаем.
    let ours: Vec<String> = world
        .resource::<ComponentRegistry>()
        .iter()
        .map(|info| info.name.to_string())
        .collect();
    let mut unknown: Vec<(&String, &usize)> = report
        .unknown_fields
        .iter()
        .filter(|(field, _)| {
            ours.iter()
                .any(|name| field.split('.').next() == Some(name.as_str()))
        })
        .collect();
    unknown.sort_by(|a, b| b.1.cmp(a.1));
    println!("Непрочитанные поля наших компонентов: {}", unknown.len());
    for (field, count) in unknown.iter().take(40) {
        println!("  {field}: {count}");
    }

    // Каждый прототип сущности создаётся на пустой карте.
    let (_, map) = astrocore_map::MapWorldExt::create_map(&mut world, true);
    let ids: Vec<String> = world
        .resource::<Prototypes>()
        .entities()
        .map(|proto| proto.id.to_string())
        .collect();
    let started = Instant::now();
    let mut failed: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (index, id) in ids.iter().enumerate() {
        let at = MapCoordinates::new(
            map,
            Vec2::new((index % 200) as f32 * 2.0, (index / 200) as f32 * 2.0),
        );
        if let Err(error) = world.spawn_on_map(id, at) {
            failed
                .entry(error.to_string())
                .or_default()
                .push(id.clone());
        }
    }
    world.run_tick();
    println!(
        "Сущности: создано {} из {} за {:.1?}",
        ids.len() - failed.values().map(Vec::len).sum::<usize>(),
        ids.len(),
        started.elapsed()
    );
    for (error, protos) in failed.iter().take(10) {
        println!(
            "  {} × {error}: {}",
            protos.len(),
            protos
                .iter()
                .take(3)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        );
    }

    // Реакции, метаболизм реагентов и виды эффектов (ADR-0018): каких видов ещё нет.
    let reactions = astrocore_game::reactions::reactions(&mut world);
    let mut reagent_ids: Vec<String> = astrocore_game::solution::reagents(&mut world)
        .ids()
        .map(str::to_owned)
        .collect();
    reagent_ids.sort();
    let mut stages = 0;
    for id in &reagent_ids {
        stages += astrocore_game::metabolism::reagent_metabolisms(&mut world, id)
            .stages
            .len();
    }
    let mut effects: Vec<(String, usize)> = world
        .resource::<astrocore_game::entity_effects::EffectRegistry>()
        .unknown
        .iter()
        .map(|(name, count)| (name.clone(), *count))
        .collect();
    effects.sort_by_key(|e| std::cmp::Reverse(e.1));
    println!(
        "Реакции: {}, реагенты: {} (стадий метаболизма {stages}), неперенесённых видов \
         эффектов и условий: {}",
        reactions.reactions.len(),
        reagent_ids.len(),
        effects.len()
    );
    for (name, count) in effects.iter().take(80) {
        println!("  нет: {name}: {count}");
    }

    // Реакции реагентов на тайле: каких видов ещё нет.
    for id in &reagent_ids {
        astrocore_game::tile_reactions::reactions_of(&mut world, id);
    }
    let mut tile_kinds: Vec<(String, usize)> = world
        .get_resource::<astrocore_game::tile_reactions::TileReactionRegistry>()
        .map(|r| r.unknown.iter().map(|(n, c)| (n.clone(), *c)).collect())
        .unwrap_or_default();
    tile_kinds.sort_by_key(|e| std::cmp::Reverse(e.1));
    println!(
        "Неперенесённых видов реакций на тайле: {}",
        tile_kinds.len()
    );
    for (name, count) in &tile_kinds {
        println!("  нет: {name}: {count}");
    }

    let audit = astrocore_game::construction::audit(&mut world);
    println!(
        "Строительство: графов {}, рецептов {}, без пути {}",
        audit.graphs,
        audit.recipes,
        audit.broken_recipes.len()
    );
    for id in audit.broken_recipes.iter().take(10) {
        println!("  без пути: {id}");
    }
    let mut unknown: Vec<_> = audit.unknown.iter().collect();
    unknown.sort_by(|a, b| b.1.cmp(a.1));
    for (what, count) in unknown.iter().take(30) {
        println!("  нет: {what}: {count}");
    }

    // Рецепты фабрикаторов: наборы, результаты, материалы, машины.
    let recipes = astrocore_game::lathe::lathe_recipes(&mut world).clone();
    let prototypes = world.resource::<Prototypes>();
    let mut problems: Vec<String> = Vec::new();
    for (pack, list) in &recipes.packs {
        for id in list {
            if !recipes.recipes.contains_key(id) {
                problems.push(format!("набор {pack}: нет рецепта {id}"));
            }
        }
    }
    for recipe in recipes.recipes.values() {
        if let Some(result) = &recipe.result
            && prototypes.entity(result).is_none()
        {
            problems.push(format!("рецепт {}: нет сущности {result}", recipe.id));
        }
        for material in recipe.materials.keys() {
            if prototypes.resolved_node("material", material).is_none() {
                problems.push(format!("рецепт {}: нет материала {material}", recipe.id));
            }
        }
    }
    let mut machines = 0;
    for proto in prototypes.entities() {
        let Some(component) = proto.component("Lathe") else {
            continue;
        };
        machines += 1;
        for key in ["staticPacks", "dynamicPacks"] {
            for pack in component
                .node
                .get(key)
                .and_then(astrocore_data::DataNode::as_seq)
                .into_iter()
                .flatten()
                .filter_map(astrocore_data::DataNode::as_str)
            {
                if !recipes.packs.contains_key(pack) {
                    problems.push(format!("машина {}: нет набора {pack}", proto.id));
                }
            }
        }
    }
    println!(
        "Фабрикаторы: машин {machines}, рецептов {}, наборов {}, ошибок {}",
        recipes.recipes.len(),
        recipes.packs.len(),
        problems.len()
    );
    for problem in problems.iter().take(10) {
        println!("  {problem}");
    }

    // Технологии: дисциплины, предпосылки, рецепты.
    let research = astrocore_game::research::research_prototypes(&mut world).clone();
    let recipes = astrocore_game::lathe::lathe_recipes(&mut world).clone();
    let mut problems: Vec<String> = Vec::new();
    for tech in &research.technologies {
        if !research.disciplines.contains_key(&tech.discipline) {
            problems.push(format!("{}: нет дисциплины {}", tech.id, tech.discipline));
        }
        for prereq in &tech.technology_prerequisites {
            if !research.by_id.contains_key(prereq) {
                problems.push(format!("{}: нет предпосылки {prereq}", tech.id));
            }
        }
        for recipe in &tech.recipe_unlocks {
            if !recipes.recipes.contains_key(recipe) {
                problems.push(format!("{}: нет рецепта {recipe}", tech.id));
            }
        }
    }
    println!(
        "Исследования: технологий {}, дисциплин {}, ошибок {}",
        research.technologies.len(),
        research.disciplines.len(),
        problems.len()
    );
    for problem in problems.iter().take(10) {
        println!("  {problem}");
    }

    // Ксеноартефакты: граф узлов на реальных таблицах.
    let artifacts: Vec<String> = world
        .resource::<Prototypes>()
        .entities()
        .filter(|p| p.component("XenoArtifact").is_some())
        .map(|p| p.id.to_string())
        .collect();
    let (_, artifact_map) = astrocore_map::MapWorldExt::create_map(&mut world, true);
    let mut node_counts = Vec::new();
    for id in artifacts.iter().take(5) {
        let Ok(artifact) = world.spawn_on_map(id, MapCoordinates::new(artifact_map, Vec2::ZERO))
        else {
            continue;
        };
        let nodes = astrocore_game::xeno_artifact::all_nodes(&world, artifact);
        let effects = nodes
            .iter()
            .filter_map(|n| world.get::<astrocore_ecs::MetaData>(*n))
            .filter_map(|m| m.prototype.as_deref().map(str::to_owned))
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        node_counts.push(format!(
            "{id}: узлов {}, разных эффектов {effects}",
            nodes.len()
        ));
    }
    // Триггеры и эффекты узлов: все компоненты XAT и XAE разобраны; компоненты, которые
    // эффекты добавляют артефакту, ещё не перенесённые в Astrocore, — списком.
    for prefix in ["XAT", "XAE"] {
        let mut count = 0;
        let mut unparsed = BTreeSet::new();
        let mut not_ported = BTreeSet::new();
        for prototype in world.resource::<Prototypes>().entities() {
            let own: Vec<_> = prototype
                .components
                .iter()
                .filter(|c| c.name.starts_with(prefix))
                .collect();
            if own.is_empty() {
                continue;
            }
            count += 1;
            for component in own {
                if component.parsed.is_none() {
                    unparsed.insert(component.name.to_string());
                }
                if let Some(list) = component.node.get("components").and_then(|n| n.as_seq()) {
                    for entry in list {
                        let name = entry.get("type").and_then(|t| t.as_str()).unwrap_or("?");
                        match world
                            .resource::<astrocore_ecs::ComponentRegistry>()
                            .get(name)
                        {
                            None => {
                                not_ported.insert(name.to_owned());
                            }
                            Some(info) => {
                                if let Err(error) = info.parse(entry) {
                                    unparsed.insert(format!("{name}: {error}"));
                                }
                            }
                        }
                    }
                }
            }
        }
        println!("Узлы ксеноартефактов {prefix}: прототипов {count}, не разобраны: {unparsed:?}");
        if !not_ported.is_empty() {
            println!("  добавляемые компоненты не перенесены: {not_ported:?}");
        }
    }
    println!("Ксеноартефакты: прототипов {}", artifacts.len());
    for line in node_counts {
        println!("  {line}");
    }

    // Астероиды и мусор магнита утиля — на своих гридах.
    let started = Instant::now();
    let mut lines = Vec::new();
    for id in astrocore_game::salvage_magnet::ASTEROID_CONFIGS
        .iter()
        .chain(astrocore_game::salvage_magnet::DEBRIS_CONFIGS.iter())
    {
        let Some(config) = astrocore_game::procedural::dungeon_config(&world, id) else {
            lines.push(format!("  ошибка: нет dungeonConfig {id}"));
            continue;
        };
        let skipped: Vec<String> = config
            .layers
            .iter()
            .filter_map(|l| match l {
                astrocore_game::procedural::DunGenLayer::Unsupported(kind) => Some(kind.clone()),
                _ => None,
            })
            .collect();
        let (map_entity, _) = astrocore_map::MapWorldExt::create_map(&mut world, true);
        let grid = astrocore_map::MapWorldExt::create_grid(&mut world, map_entity);
        astrocore_game::procedural::generate_dungeon(&mut world, &config, grid, (0, 0), 12345);
        // Спавнеры удаляются в конце тика.
        astrocore_ecs::LifecycleWorldExt::flush_deletions(&mut world);
        let tiles = astrocore_game::docking::grid_tiles(&world, grid).len();
        let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
        for (meta, transform) in world
            .query::<(&astrocore_ecs::MetaData, &astrocore_map::Transform)>()
            .iter(&world)
        {
            if transform.grid() == Some(grid) {
                let name = meta.prototype.as_deref().unwrap_or("?").to_owned();
                *kinds.entry(name).or_default() += 1;
            }
        }
        let mut kinds: Vec<(String, usize)> = kinds.into_iter().collect();
        kinds.sort_by_key(|k| std::cmp::Reverse(k.1));
        let total: usize = kinds.iter().map(|k| k.1).sum();
        kinds.truncate(6);
        lines.push(format!(
            "  {id}: тайлов {tiles}, сущностей {total} {kinds:?}, пропущено слоёв {skipped:?}"
        ));
    }
    println!("Подземелья магнита за {:.1?}:", started.elapsed());
    for line in lines {
        println!("{line}");
    }
    Ok(())
}

//! Игра Astrocore на ядре сущностей движка (ADR-0015): сервер и клиент читают прототипы,
//! карты и картинки Space Station 14 из каталога ресурсов.
//!
//! Сейчас игрок входит на карту, ходит и видит станцию. Игровые системы SS14 переезжают
//! сюда по плану `docs/ROADMAP.md` (фазы 3–7); сценарий Relay Two на первой 2D-основе живёт
//! в каталоге `2d/` до конца переезда.

pub mod absorbent;
pub mod access;
pub mod action_blocker;
pub mod action_grant;
pub mod action_relay;
pub mod actions;
pub mod activatable_ui;
pub mod admin_commands;
pub mod admin_fax;
pub mod admin_logs;
pub mod admin_logs_eui;
pub mod admin_manager;
pub mod admin_system;
pub mod admins;
pub mod airtight;
pub mod alert_level;
pub mod alerts;
pub mod ambient_sound;
pub mod ame;
pub mod anchorable;
pub mod anomaly;
pub mod anomaly_effects;
pub mod anomaly_equipment;
pub mod antag_selection;
pub mod arrivals;
pub mod atmos;
pub mod atmos_alarms;
pub mod atmos_alerts;
pub mod atmos_devices;
pub mod atmos_monitoring;
pub mod atmos_portables;
pub mod bans;
pub mod barotrauma;
pub mod battery;
pub mod bloodstream;
pub mod blueprint;
pub mod body;
pub mod botany;
pub mod buckle;
pub mod bwoink;
pub mod cables;
pub mod camera_rotation;
pub mod cargo;
pub mod cargo_bounty;
#[cfg(feature = "client")]
pub mod cargo_funding_ui;
pub mod cargo_orders;
#[cfg(feature = "client")]
pub mod cargo_ui;
pub mod cartridge_loader;
#[cfg(feature = "client")]
pub mod cartridge_loader_ui;
pub mod cartridges;
#[cfg(feature = "client")]
pub mod cartridges_ui;
pub mod chameleon_clothing;
pub mod changeling;
pub mod character_editor;
pub mod chat;
pub mod chem_machines;
pub mod chem_master;
pub mod cloning;
pub mod cloning_machines;
pub mod cloning_settings;
pub mod clumsy;
pub mod codewords;
pub mod color_naming;
pub mod combat;
pub mod communications;
pub mod confirmable_action;
pub mod connection;
pub mod construction;
pub mod container_fill;
pub mod containment;
pub mod content;
pub mod content_eye;
pub mod conveyor;
pub mod crew_manifest;
pub mod crew_monitoring;
pub mod criminal_records;
pub mod crit_actions;
pub mod cryo_pod;
pub mod cuffs;
pub mod damage;
pub mod damage_other_on_hit;
pub mod damage_overlay;
pub mod database;
pub mod decals;
pub mod defibrillator;
pub mod destructible;
pub mod device_linking;
pub mod device_network;
pub mod devour;
pub mod do_after;
pub mod docking;
pub mod doors;
pub mod drag_drop;
pub mod dragon;
pub mod drain;
pub mod drink_extras;
pub mod drunk;
pub mod electrocution;
pub mod emag;
pub mod emergency_shuttle;
pub mod emit_sound;
pub mod emitter;
pub mod emp;
pub mod entity_effects;
pub mod entity_storage;
pub mod envelope;
pub mod examine;
pub mod explosion;
pub mod fax;
pub mod firelock;
pub mod fixed_point;
pub mod flammable;
pub mod flash;
pub mod flatpack;
pub mod floor_tile;
pub mod foldable;
pub mod footsteps;
pub mod forensic_scanner;
pub mod forensics;
pub mod friction;
pub mod fulton;
pub mod game_maps;
pub mod game_ticker;
pub mod gas_analyzer;
pub mod gas_tank;
pub mod ghost;
pub mod ghost_roles;
pub mod gibbing;
pub mod global_sound;
pub mod gps;
pub mod gravity;
pub mod grid_spawn;
pub mod gun_ammo;
pub mod gun_battery;
pub mod gun_magazine;
pub mod guns;
pub mod hands;
pub mod healing;
pub mod health_analyzer;
pub mod health_examinable;
pub mod hitscan;
pub mod id_console;
#[cfg(feature = "client")]
pub mod iff_console_ui;
pub mod implants;
pub mod ingestion;
pub mod injector;
pub mod input_contexts;
pub mod interaction;
pub mod internals;
pub mod inventory;
pub mod item;
pub mod item_slots;
pub mod item_toggle;
pub mod jittering;
pub mod job_specials;
pub mod kitchen_spike;
pub mod labels;
pub mod lathe;
pub mod library;
pub mod lights;
pub mod limited_charges;
pub mod load_map_rule;
pub mod lock;
pub mod map_commands;
pub mod mapping_autosave;
pub mod markings;
pub mod material_reclaimer;
pub mod materials;
pub mod melee;
pub mod metabolism;
pub mod microwave;
pub mod mime;
pub mod mind;
pub mod mindshield;
pub mod mobs;
pub mod mouse_rotator;
pub mod movement_mod;
pub mod movement_speed;
pub mod multipart;
pub mod name_identifier;
pub mod name_modifier;
pub mod nav_map;
pub mod network_configurator;
pub mod news;
pub mod ninja;
pub mod node_container;
pub mod npc_faction;
pub mod nuke;
pub mod nukeops;
pub mod objective_conditions;
pub mod objectives;
pub mod openable;
pub mod ordered;
pub mod paper;
pub mod particle_accelerator;
pub mod pda;
pub mod pinpointer;
pub mod pipe_color;
pub mod pipes;
pub mod placeable;
pub mod placement;
pub mod popups;
pub mod power;
pub mod power_cell;
pub mod power_monitoring;
pub mod preferences;
pub mod pressurized_solution;
pub mod pricing;
pub mod procedural;
pub mod profiles;
pub mod projectiles;
pub mod puddle;
pub mod pulling;
pub mod quick_dialog;
pub mod radiation;
pub mod radio;
pub mod random;
pub mod rate_limit;
pub mod reactions;
pub mod reactive;
pub mod reagent_dispenser;
pub mod reagent_grinder;
pub mod reagent_speed;
pub mod reflect;
pub mod research;
pub mod research_disk;
pub mod respawn;
pub mod respiration;
pub mod return_to_body;
pub mod revolution;
pub mod roles;
pub mod round_end;
pub mod rule_grids;
pub mod salvage_jobs;
pub mod salvage_magnet;
#[cfg(feature = "client")]
pub mod salvage_magnet_ui;
pub mod screens;
pub mod server;
pub mod shakeable;
pub mod shuttles;
pub mod signal_devices;
pub mod signal_timer;
pub mod singularity;
pub mod slippery;
pub mod smoke;
pub mod solution;
pub mod solution_container;
pub mod solution_dumping;
pub mod solution_regeneration;
pub mod solution_transfer;
pub mod spawners;
pub mod speed_modifier_contacts;
pub mod spillable;
pub mod spray;
pub mod spreader;
pub mod sprite_specifier;
pub mod stack;
pub mod stamina;
pub mod standing;
pub mod station_events;
pub mod station_records;
pub mod station_spawning;
pub mod stations;
pub mod status_effect;
pub mod status_effect_kinds;
pub mod status_effects;
pub mod status_icon;
#[cfg(feature = "client")]
pub mod status_icon_view;
pub mod stealth;
pub mod step_trigger;
pub mod stethoscope;
pub mod sticky;
pub mod storage;
pub mod store;
pub mod stun;
pub mod suit_sensors;
pub mod surveillance_camera;
pub mod tag;
pub mod teleport_action;
pub mod temperature;
pub mod throwing;
pub mod tile_reaction_kinds;
pub mod tile_reactions;
pub mod toggle_clothing;
pub mod tool_refinable;
pub mod tools;
pub mod traitor;
pub mod transformable_container;
pub mod trigger;
pub mod turf;
pub mod uplink;
pub mod use_delay;
pub mod vapor;
pub mod vending;
pub mod verbs;
pub mod virtual_item;
pub mod vocalization;
pub mod voting;
pub mod weldable;
pub mod welder;
pub mod whitelist;
pub mod wires;
pub mod xeno_artifact;
pub mod xeno_effects;
pub mod xeno_equipment;
pub mod xeno_triggers;
pub mod zombies;

#[cfg(test)]
pub(crate) mod testing;

#[cfg(feature = "client")]
pub mod action_bar;
#[cfg(feature = "client")]
pub mod admin_fax_ui;
#[cfg(feature = "client")]
pub mod admin_ui;
#[cfg(feature = "client")]
pub mod ahelp_ui;
#[cfg(feature = "client")]
pub mod alarm_visuals;
#[cfg(feature = "client")]
pub mod alert_level_view;
#[cfg(feature = "client")]
pub mod alerts_ui;
#[cfg(feature = "client")]
pub mod anomaly_view;
#[cfg(feature = "client")]
pub mod atmos_alerts_ui;
#[cfg(feature = "client")]
pub mod atmos_monitoring_ui;
#[cfg(feature = "client")]
pub mod body_visuals;
#[cfg(feature = "client")]
pub mod botany_ui;
#[cfg(feature = "client")]
pub mod cable_visuals;
#[cfg(feature = "client")]
pub mod chameleon_ui;
#[cfg(feature = "client")]
pub mod changeling_ui;
#[cfg(feature = "client")]
pub mod character_ui;
#[cfg(feature = "client")]
pub mod chat_ui;
#[cfg(feature = "client")]
pub mod chem_master_ui;
#[cfg(feature = "client")]
pub mod client;
#[cfg(feature = "client")]
pub mod cloning_ui;
#[cfg(feature = "client")]
pub mod clothing_visuals;
#[cfg(feature = "client")]
pub mod communications_ui;
#[cfg(feature = "client")]
pub mod construction_ui;
#[cfg(feature = "client")]
pub mod content_eye_view;
#[cfg(feature = "client")]
pub mod crew_monitoring_ui;
#[cfg(feature = "client")]
pub mod cryo_pod_ui;
#[cfg(feature = "client")]
pub mod cuffs_view;
#[cfg(feature = "client")]
pub mod damage_overlay_view;
#[cfg(feature = "client")]
pub mod decal_visuals;
#[cfg(feature = "client")]
pub mod dev_console;
#[cfg(feature = "client")]
pub mod door_visuals;
#[cfg(feature = "client")]
pub mod drag_drop_view;
#[cfg(feature = "client")]
pub mod dragon_view;
#[cfg(feature = "client")]
pub mod drunk_view;
#[cfg(feature = "client")]
pub mod explosion_visuals;
#[cfg(feature = "client")]
pub mod fax_ui;
#[cfg(feature = "client")]
pub mod fire_visuals;
#[cfg(feature = "client")]
pub mod flash_view;
#[cfg(feature = "client")]
pub mod forensic_scanner_ui;
#[cfg(feature = "client")]
pub mod gas_overlay_visuals;
#[cfg(feature = "client")]
pub mod ghost_ui;
#[cfg(feature = "client")]
pub mod guns_view;
#[cfg(feature = "client")]
pub mod hand_labeler_ui;
#[cfg(feature = "client")]
pub mod hands_hud;
#[cfg(feature = "client")]
pub mod health_analyzer_ui;
#[cfg(feature = "client")]
pub mod implants_ui;
#[cfg(feature = "client")]
pub mod inhands;
#[cfg(feature = "client")]
pub mod inventory_hud;
#[cfg(feature = "client")]
pub mod item_status;
#[cfg(feature = "client")]
pub mod jitter_view;
#[cfg(feature = "client")]
pub mod lathe_ui;
#[cfg(feature = "client")]
pub mod lathe_view;
#[cfg(feature = "client")]
pub mod library_view;
#[cfg(feature = "client")]
pub mod light_visuals;
#[cfg(feature = "client")]
pub mod lobby_ui;
#[cfg(feature = "client")]
pub mod mapping_ui;
#[cfg(feature = "client")]
pub mod melee_view;
#[cfg(feature = "client")]
pub mod microwave_ui;
#[cfg(feature = "client")]
pub mod microwave_view;
#[cfg(feature = "client")]
pub mod mob_visuals;
#[cfg(feature = "client")]
pub mod mouse_rotator_view;
#[cfg(feature = "client")]
pub mod network_configurator_ui;
#[cfg(feature = "client")]
pub mod news_writer_ui;
#[cfg(feature = "client")]
pub mod nuke_ui;
#[cfg(feature = "client")]
pub mod overlays;
#[cfg(feature = "client")]
pub mod paper_ui;
#[cfg(feature = "client")]
pub mod pda_ui;
#[cfg(feature = "client")]
pub mod pinpointer_view;
#[cfg(feature = "client")]
pub mod pipe_color_view;
#[cfg(feature = "client")]
pub mod plant_view;
#[cfg(feature = "client")]
pub mod power_monitoring_ui;
#[cfg(feature = "client")]
pub mod power_ui;
#[cfg(feature = "client")]
pub mod puddle_view;
#[cfg(feature = "client")]
pub mod quick_dialog_ui;
#[cfg(feature = "client")]
pub mod reagent_dispenser_ui;
#[cfg(feature = "client")]
pub mod reagent_grinder_ui;
#[cfg(feature = "client")]
pub mod records_ui;
#[cfg(feature = "client")]
pub mod recycler_visuals;
#[cfg(feature = "client")]
pub mod research_ui;
#[cfg(feature = "client")]
pub mod return_to_body_ui;
#[cfg(feature = "client")]
pub mod revolution_ui;
#[cfg(feature = "client")]
pub mod shuttle_console_ui;
#[cfg(feature = "client")]
pub mod shuttle_map_ui;
#[cfg(feature = "client")]
pub mod signal_timer_ui;
#[cfg(feature = "client")]
pub mod smoke_view;
#[cfg(feature = "client")]
pub mod smooth;
#[cfg(feature = "client")]
pub mod solution_transfer_ui;
#[cfg(feature = "client")]
pub mod solution_visuals;
#[cfg(feature = "client")]
pub mod stack_visuals;
#[cfg(feature = "client")]
pub mod station_map_ui;
#[cfg(feature = "client")]
pub mod stealth_view;
#[cfg(feature = "client")]
pub mod storage_hud;
#[cfg(feature = "client")]
pub mod storage_visuals;
#[cfg(feature = "client")]
pub mod store_ui;
#[cfg(feature = "client")]
pub mod stun_visuals;
#[cfg(feature = "client")]
pub mod surveillance_camera_ui;
#[cfg(feature = "client")]
pub mod surveillance_camera_view;
#[cfg(feature = "client")]
pub mod text_field_ui;
#[cfg(feature = "client")]
pub mod text_screen_view;
#[cfg(feature = "client")]
pub mod vapor_view;
#[cfg(feature = "client")]
pub mod vending_ui;
#[cfg(feature = "client")]
pub mod vote_ui;
#[cfg(feature = "client")]
pub mod war_declarator_ui;
#[cfg(feature = "client")]
pub mod wires_ui;
#[cfg(feature = "client")]
pub mod xeno_equipment_ui;

use bevy_ecs::world::World;

/// Сторона, на которой работает мир игры.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// Решает исход действий.
    Server,
    /// Показывает мир и передаёт намерения игрока.
    Client,
}

impl Side {
    pub fn is_server(self) -> bool {
        self == Side::Server
    }
}

/// Системы контента SS14 (ADR-0005): компоненты регистрируются одинаково на обеих сторонах,
/// логика, меняющая мир, — только на сервере.
pub fn install_content(world: &mut World, side: Side) {
    tag::install(world);
    item::install(world);
    entity_effects::install(world);
    use_delay::install(world, side);
    item_toggle::install(world, side);
    action_blocker::install(world);
    interaction::install(world, side);
    activatable_ui::install(world, side);
    hands::install(world, side);
    throwing::install(world, side);
    friction::install(world, side);
    popups::install(world);
    do_after::install(world, side);
    verbs::install(world);
    examine::install(world, side);
    inventory::install(world, side);
    storage::install(world, side);
    entity_storage::install(world, side);
    damage::install(world, side);
    standing::install(world, side);
    mobs::install(world, side);
    healing::install(world, side);
    bloodstream::install(world, side);
    forensics::install(world, side);
    forensic_scanner::install(world, side);
    health_examinable::install(world, side);
    health_analyzer::install(world, side);
    stethoscope::install(world, side);
    battery::install(world, side);
    power_cell::install(world, side);
    solution_container::install(world, side);
    solution_transfer::install(world, side);
    // До еды: использование в руке сначала открывает.
    openable::install(world, side);
    reactions::install(world, side);
    reactive::install(world, side);
    injector::install(world, side);
    drag_drop::install(world, side);
    cryo_pod::install(world, side);
    labels::install(world, side);
    cloning::install(world, side);
    cloning_machines::install(world, side);
    welder::install(world, side);
    ingestion::install(world, side);
    placeable::install(world, side);
    chem_machines::install(world, side);
    reagent_dispenser::install(world, side);
    chem_master::install(world, side);
    defibrillator::install(world, side);
    return_to_body::install(world, side);
    stack::install(world, side);
    tools::install(world, side);
    virtual_item::install(world, side);
    pulling::install(world, side);
    actions::install(world, side);
    combat::install(world, side);
    melee::install(world, side);
    mouse_rotator::install(world, side);
    body::install(world, side);
    damage_other_on_hit::install(world, side);
    map_commands::install(world, side);
    mapping_autosave::install(world, side);
    placement::install(world, side);
    decals::install(world, side);
    node_container::install(world, side);
    power::install(world, side);
    power_monitoring::install(world, side);
    container_fill::install(world, side);
    conveyor::install(world, side);
    item_slots::install(world, side);
    flatpack::install(world, side);
    ame::install(world, side);
    cables::install(world, side);
    access::install(world, side);
    limited_charges::install(world, side);
    emag::install(world, side);
    lock::install(world, side);
    lights::install(world, side);
    gravity::install(world, side);
    projectiles::install(world, side);
    guns::install(world, side);
    trigger::install(world, side);
    flash::install(world, side);
    cuffs::install(world, side);
    emp::install(world, side);
    alert_level::install(world, side);
    containment::install(world, side);
    gas_tank::install(world, side);
    radiation::install(world, side);
    singularity::install(world, side);
    destructible::install(world, side);
    explosion::install(world, side);
    multipart::install(world, side);
    particle_accelerator::install(world, side);
    id_console::install(world, side);
    airtight::install(world, side);
    atmos::install(world, side);
    barotrauma::install(world, side);
    temperature::install(world, side);
    flammable::install(world, side);
    metabolism::install(world, side);
    respiration::install(world, side);
    internals::install(world, side);
    pipe_color::install(world, side);
    pipes::install(world, side);
    database::install(world, side);
    bans::install(world);
    admin_logs::install(world, side);
    rate_limit::install(world, side);
    admin_manager::install(world, side);
    admin_commands::install(world, side);
    admin_system::install(world, side);
    admin_logs_eui::install(world, side);
    bwoink::install(world, side);
    profiles::install(world);
    markings::install(world);
    preferences::install(world, side);
    stations::install(world, side);
    station_spawning::install(world);
    game_maps::install(world, side);
    game_ticker::install(world, side);
    voting::install(world, side);
    round_end::install(world, side);
    emergency_shuttle::install(world, side);
    arrivals::install(world, side);
    communications::install(world, side);
    station_records::install(world, side);
    criminal_records::install(world, side);
    alerts::install(world, side);
    content_eye::install(world, side);
    camera_rotation::install(world, side);
    status_icon::install(world, side);
    quick_dialog::install(world, side);
    crit_actions::install(world, side);
    damage_overlay::install(world, side);
    mind::install(world, side);
    roles::install(world, side);
    objectives::install(world, side);
    npc_faction::install(world, side);
    antag_selection::install(world, side);
    codewords::install(world, side);
    store::install(world, side);
    implants::install(world, side);
    cartridge_loader::install(world, side);
    cartridges::install(world, side);
    news::install(world, side);
    gps::install(world);
    nav_map::install(world, side);
    suit_sensors::install(world, side);
    crew_monitoring::install(world, side);
    crew_manifest::install(world, side);
    pda::install(world, side);
    uplink::install(world, side);
    mindshield::install(world, side);
    revolution::install(world, side);
    zombies::install(world, side);
    rule_grids::install(world, side);
    load_map_rule::install(world, side);
    station_events::install(world, side);
    devour::install(world, side);
    dragon::install(world, side);
    stealth::install(world, side);
    toggle_clothing::install(world, side);
    action_grant::install(world, side);
    teleport_action::install(world, side);
    objective_conditions::install(world, side);
    sticky::install(world, side);
    ninja::install(world, side);
    action_relay::install(world, side);
    confirmable_action::install(world, side);
    buckle::install(world, side);
    chameleon_clothing::install(world, side);
    changeling::install(world, side);
    traitor::install(world, side);
    ghost::install(world, side);
    global_sound::install(world, side);
    nuke::install(world, side);
    nukeops::install(world, side);
    pinpointer::install(world, side);
    ghost_roles::install(world, side);
    respawn::install(world, side);
    chat::install(world, side);
    radio::install(world, side);
    connection::install(world, side);
    device_network::install(world, side);
    surveillance_camera::install(world, side);
    device_linking::install(world, side);
    network_configurator::install(world, side);
    signal_devices::install(world, side);
    signal_timer::install(world, side);
    screens::install(world, side);
    atmos_devices::install(world, side);
    atmos_portables::install(world, side);
    gas_analyzer::install(world, side);
    atmos_alarms::install(world, side);
    atmos_alerts::install(world, side);
    atmos_monitoring::install(world, side);
    firelock::install(world, side);
    weldable::install(world, side);
    status_effect::install(world, side);
    status_effects::install(world, side);
    jittering::install(world, side);
    status_effect_kinds::install(world, side);
    movement_mod::install(world, side);
    stun::install(world, side);
    step_trigger::install(world, side);
    slippery::install(world, side);
    speed_modifier_contacts::install(world, side);
    spreader::install(world, side);
    puddle::install(world, side);
    // После закрытых ёмкостей: закрытым не брызгают.
    spillable::install(world, side);
    absorbent::install(world, side);
    solution_regeneration::install(world, side);
    solution_dumping::install(world, side);
    drain::install(world, side);
    vapor::install(world, side);
    spray::install(world, side);
    smoke::install(world, side);
    drunk::install(world, side);
    name_modifier::install(world, side);
    name_identifier::install(world, side);
    transformable_container::install(world, side);
    shakeable::install(world, side);
    pressurized_solution::install(world, side);
    drink_extras::install(world, side);
    microwave::install(world, side);
    reagent_grinder::install(world, side);
    tool_refinable::install(world, side);
    kitchen_spike::install(world, side);
    botany::install(world, side);
    paper::install(world, side);
    envelope::install(world, side);
    library::install(world, side);
    fax::install(world, side);
    admin_fax::install(world, side);
    vending::install(world, side);
    vocalization::install(world, side);
    emit_sound::install(world, side);
    job_specials::install(world);
    clumsy::install(world, side);
    mime::install(world, side);
    footsteps::install(world, side);
    pricing::install(world, side);
    cargo::install(world, side);
    grid_spawn::install(world, side);
    cargo_orders::install(world, side);
    cargo_bounty::install(world, side);
    salvage_magnet::install(world, side);
    salvage_jobs::install(world, side);
    spawners::install(world, side);
    foldable::install(world, side);
    fulton::install(world, side);
    materials::install(world, side);
    material_reclaimer::install(world, side);
    reagent_speed::install(world);
    research::install(world, side);
    lathe::install(world, side);
    research_disk::install(world, side);
    blueprint::install(world, side);
    anomaly::install(world, side);
    anomaly_equipment::install(world, side);
    anomaly_effects::install(world, side);
    xeno_artifact::install(world, side);
    xeno_effects::install(world, side);
    xeno_equipment::install(world, side);
    xeno_triggers::install(world, side);
    tile_reaction_kinds::install(world, side);
    stamina::install(world, side);
    electrocution::install(world, side);
    doors::install(world, side);
    docking::install(world, side);
    shuttles::install(world, side);
    wires::install(world, side);
    construction::install(world, side);
    anchorable::install(world, side);
    floor_tile::install(world, side);
}

/// Адрес сервера по умолчанию.
pub const DEFAULT_ADDRESS: &str = "127.0.0.1:7783";

/// Адрес из переменной окружения `ASTRO_ADDR` или адрес по умолчанию.
pub fn configured_address() -> Result<std::net::SocketAddr, String> {
    let text = std::env::var("ASTRO_ADDR").unwrap_or_else(|_| DEFAULT_ADDRESS.to_owned());
    text.parse()
        .map_err(|_| format!("ASTRO_ADDR: «{text}» — не адрес вида 127.0.0.1:7783"))
}

/// Ключ соединений из переменной окружения `ASTRO_KEY` (64 шестнадцатеричных символа).
/// Без переменной — общеизвестный ключ для игры на своём компьютере.
pub fn configured_key() -> Result<[u8; 32], String> {
    match std::env::var("ASTRO_KEY") {
        Ok(text) => astrocore_transport::parse_hex32(&text)
            .ok_or_else(|| "ASTRO_KEY: нужны 64 шестнадцатеричных символа".to_owned()),
        Err(_) => Ok([0x41; 32]),
    }
}

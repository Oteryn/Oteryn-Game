use crate::combat_input::{CombatCommand, CombatReport};
use crate::play::{mailbox::lock, play_channel};
use oteryn_client_ui::battle::Action;
use oteryn_session::{ActorCombatState, AttackIntentDisposition, FightModes};

#[test]
fn named_battle_lists_filter_sort_save_and_attack_live_entities()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::feature_0017_attack::view::{BattleListPreferences, BattleSort};
    use crate::play::{PreferenceStore, ReferencePreferences};
    use oteryn_session::{
        ActorPosition, EntityDetail, EntityKind, EntityRef, StepDirection, WorldSpatialEntity,
    };
    let (link, mut commands, outbox) = play_channel();
    let creature = |id, health| WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: EntityKind::Creature,
        entity: EntityRef {
            identity: [id; 16],
            generation: 1,
        },
        position: ActorPosition {
            x: i32::from(id) * 2,
            y: 2,
            floor: 7,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: health,
        },
    };
    let low = creature(1, 20);
    let high = WorldSpatialEntity {
        display_name: Some(
            oteryn_session::EntityDisplayName::new("River wolf")
                .map_err(|e| std::io::Error::other(format!("{e:?}")))?,
        ),
        detail: EntityDetail::ActorWithIcons {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 75,
            icons: Default::default(),
        },
        ..creature(2, 90)
    };
    let player = WorldSpatialEntity {
        kind: EntityKind::Player,
        ..creature(3, 50)
    };
    outbox.battle_publish(
        Some(ActorCombatState {
            target: None,
            modes: FightModes::DEFAULT,
            in_fight: false,
        }),
        Some(7),
        &[high, player, low],
    );
    let mut preferences = ReferencePreferences {
        battle_lists: vec![
            BattleListPreferences {
                name: "Wounded".into(),
                players: false,
                max_health: 50,
                sort: BattleSort::HealthAscending,
                ..Default::default()
            },
            BattleListPreferences {
                name: "Players".into(),
                creatures: false,
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    assert!(
        link.sync_battle_lists(&mut preferences.battle_lists, 0)
            .is_none()
    );
    lock(&link.mailbox).wire.observe_wire(low.position);
    for (order, expected) in [
        ("AppearanceDescending", vec![low, player, high]),
        ("DistanceAscending", vec![low, high, player]),
        ("DistanceDescending", vec![player, high, low]),
        ("NameDescending", vec![high, low, player]),
    ] {
        let mut lists = vec![serde_json::from_value(serde_json::json!({"sort": order}))?];
        link.sync_battle_lists(&mut lists, 0);
        assert_eq!(link.filtered_battle_rows(0), expected);
    }
    link.sync_battle_lists(&mut preferences.battle_lists, 0);
    let sorted = BattleListPreferences {
        sort: BattleSort::HealthAscending,
        ..Default::default()
    };
    assert_eq!(
        sorted.rows(&link.battle_panel().rows),
        vec![low, player, high]
    );
    let search = BattleListPreferences {
        search: "WOLF".into(),
        ..Default::default()
    };
    assert_eq!(search.rows(&link.battle_panel().rows), vec![high]);
    let rows = preferences.battle_lists[0].rows(&link.battle_panel().rows);
    assert_eq!(rows, vec![low]);
    assert_eq!(link.filtered_battle_rows(0), vec![low]);
    assert_eq!(
        preferences.battle_lists[1].rows(&link.battle_panel().rows),
        vec![player]
    );
    link.battle_request(Action::Attack(rows[0].entity));
    assert!(
        matches!(commands.try_recv()?, crate::combat_input::PlayCommand::Battle(CombatCommand::Attack(target)) if target == low.entity)
    );
    outbox.battle_result(
        CombatReport::Attack(AttackIntentDisposition::Ok),
        link.battle_panel().combat,
        Some(CombatCommand::Attack(low.entity)),
    );
    outbox.battle_publish(link.battle_panel().combat, Some(7), &[high]);
    link.battle_request(Action::Attack(low.entity));
    assert!(commands.try_recv().is_err());
    {
        let mut mailbox = lock(&link.mailbox);
        mailbox.battle_lists.preferences[0].name = "Low health".into();
        mailbox.battle_lists.dirty = true;
        mailbox.battle_lists.edit = crate::play::feature_0017_attack::view::next_edit();
    }
    assert!(
        link.sync_battle_lists(&mut preferences.battle_lists, 0)
            .is_some()
    );
    assert_eq!(preferences.battle_lists[0].name, "Low health");
    assert!(
        link.sync_battle_lists(&mut preferences.battle_lists, 0)
            .is_none()
    );
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("clientgap-battle.json");
    let mut store = PreferenceStore::defaults(path.clone());
    store.apply(preferences.clone())?;
    // No window shows the limit of the health, so it does not come back with the next start.
    let mut kept = preferences.clone();
    kept.battle_lists[0].max_health = 100;
    assert_eq!(PreferenceStore::load(path.clone())?.preferences(), &kept);
    let original = std::fs::read(&path)?;
    preferences.battle_lists[1].name = " ".into();
    assert!(store.apply(preferences).is_err());
    assert_eq!(std::fs::read(&path)?, original);
    let mut settings = crate::play::SettingsState::new(Some(path.clone()));
    settings.sync_battle_lists(&link);
    {
        let mut mailbox = lock(&link.mailbox);
        mailbox.battle_lists.preferences[0].name = "Earlier edit".into();
        mailbox.battle_lists.edit = crate::play::feature_0017_attack::view::next_edit();
        mailbox.battle_lists.dirty = true;
    }
    settings.reset_defaults()?;
    settings.sync_battle_lists(&link);
    assert_eq!(settings.preferences, ReferencePreferences::default());
    assert_eq!(
        lock(&link.mailbox).battle_lists.preferences,
        settings.preferences.battle_lists
    );
    {
        let mut mailbox = lock(&link.mailbox);
        mailbox.battle_lists.preferences[0].name = "After reset".into();
        mailbox.battle_lists.edit = crate::play::feature_0017_attack::view::next_edit();
        mailbox.battle_lists.dirty = true;
    }
    settings.sync_battle_lists(&link);
    assert_eq!(
        PreferenceStore::load(path.clone())?
            .preferences()
            .battle_lists[0]
            .name,
        "After reset"
    );
    std::fs::remove_file(path.with_extension("backup.json"))?;
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn world_click_report_does_not_unlock_a_pending_panel_command() {
    let (link, _commands, outbox) = play_channel();
    let state = ActorCombatState {
        target: None,
        modes: FightModes::DEFAULT,
        in_fight: false,
    };
    lock(&link.mailbox).battle.combat = Some(state);
    link.battle_request(Action::Stop);
    assert!(link.battle_panel().pending);
    outbox.battle_result(
        CombatReport::Attack(AttackIntentDisposition::Ok),
        Some(state),
        None,
    );
    assert!(link.battle_panel().pending);
    // The panel's matching stop response releases the controls.
    outbox.battle_result(
        CombatReport::Stop(AttackIntentDisposition::Ok),
        Some(state),
        Some(CombatCommand::Stop),
    );
    assert!(!link.battle_panel().pending);
    assert_eq!(link.battle_panel().feedback, Some("Attack stopped"));
}

#[test]
fn feedback_matches_both_panel_origin_and_command_kind() {
    let (link, _commands, outbox) = play_channel();
    let command = CombatCommand::Attack(oteryn_session::EntityRef {
        identity: [9; 16],
        generation: 1,
    });
    {
        let mut mailbox = lock(&link.mailbox);
        mailbox.battle.pending = true;
        mailbox.battle.pending_command = Some(command);
    }
    // An earlier world click can answer with the same report kind as a panel attack.
    outbox.battle_result(
        CombatReport::Attack(AttackIntentDisposition::Ok),
        None,
        None,
    );
    assert!(link.battle_panel().pending);
    // Even a panel-origin report must answer the pending command kind.
    outbox.battle_result(
        CombatReport::Modes(AttackIntentDisposition::Ok),
        None,
        Some(command),
    );
    assert!(link.battle_panel().pending);
    outbox.battle_result(
        CombatReport::Attack(AttackIntentDisposition::Ok),
        None,
        Some(command),
    );
    assert!(!link.battle_panel().pending);
    assert_eq!(link.battle_panel().pending_command, None);
}

#[test]
fn failed_panel_send_releases_pending_controls() {
    let (link, commands, _outbox) = play_channel();
    drop(commands);
    lock(&link.mailbox).battle.combat = Some(ActorCombatState {
        target: None,
        modes: FightModes::DEFAULT,
        in_fight: false,
    });
    link.battle_request(Action::Stop);
    assert!(!link.battle_panel().pending);
    assert_eq!(link.battle_panel().pending_command, None);
}

#[test]
fn active_named_battle_list_survives_character_switches() -> Result<(), Box<dyn std::error::Error>>
{
    use crate::play::feature_0017_attack::view::BattleListPreferences;
    use crate::play::{PreferenceStore, SettingsState};
    let fixture = tempfile::tempdir()?;
    let root = fixture.path().join("active-battle-list");
    let base = root.join("preferences.json");
    let mut settings = SettingsState::new(Some(base.clone()));
    settings.select_character(Some([15; 16]));
    let mut preferences = settings.preferences.clone();
    preferences.battle_lists.push(BattleListPreferences {
        name: "Targets".into(),
        ..Default::default()
    });
    settings.apply(preferences);
    let (link, _, _) = play_channel();
    settings.sync_battle_lists(&link);
    assert!(link.battle_select_list(1));
    settings.sync_battle_lists(&link);
    assert_eq!(
        PreferenceStore::load(PreferenceStore::character_path(&base, [15; 16]))?
            .preferences()
            .active_battle_list,
        1
    );
    settings.select_character(Some([40; 16]));
    settings.sync_battle_lists(&link);
    assert_eq!(link.active_battle_list(), 0);
    settings.select_character(Some([15; 16]));
    settings.sync_battle_lists(&link);
    assert_eq!(link.active_battle_list(), 1);
    assert!(!link.battle_select_list(2));
    assert_eq!(link.active_battle_list(), 1);
    Ok(())
}

#[path = "batch11_filters.rs"]
#[cfg(bevy_shell)]
mod batch11_filters;
#[path = "metadata.rs"]
mod metadata;

#[test]
fn o014_battle_list_filters_by_type_and_sorts_by_each_choice() {
    use crate::play::feature_0017_attack::view::{BattleListPreferences, BattleSort};
    use oteryn_session::{
        ActorPosition, EntityDetail, EntityKind, EntityRef, StepDirection, WorldSpatialEntity,
    };
    let row = |id, kind, health| WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind,
        entity: EntityRef {
            identity: [id; 16],
            generation: 1,
        },
        position: ActorPosition {
            x: 1,
            y: 2,
            floor: 7,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: health,
        },
    };
    let mut creature = row(1, EntityKind::Creature, 80);
    creature.detail = EntityDetail::ActorWithIcons {
        direction: StepDirection::South,
        appearance_ref: 1,
        health_percent: 75,
        icons: Default::default(),
    };
    assert!(
        BattleListPreferences {
            max_health: 20,
            ..Default::default()
        }
        .rows(&[creature])
        .is_empty()
    );
    let player = row(2, EntityKind::Player, 30);
    let rows = [creature, player];
    let list = |players, creatures, sort| BattleListPreferences {
        players,
        creatures,
        sort,
        ..Default::default()
    };
    assert_eq!(
        list(true, false, BattleSort::Name).rows(&rows),
        vec![player]
    );
    assert_eq!(
        list(false, true, BattleSort::Name).rows(&rows),
        vec![creature]
    );
    assert_eq!(
        list(true, true, BattleSort::HealthAscending).rows(&rows),
        vec![player, creature]
    );
    assert_eq!(
        list(true, true, BattleSort::HealthDescending).rows(&rows),
        vec![creature, player]
    );
    assert_eq!(
        list(true, true, BattleSort::Identity).rows(&rows),
        vec![creature, player]
    );
    // Tibia's default list: no kind filter, sorted by display time (the order the creatures
    // appeared in the session's battle rows).
    let tibia = BattleListPreferences::default();
    assert_eq!(tibia.sort, BattleSort::Appearance);
    assert!(tibia.players && tibia.creatures && tibia.search.is_empty());
    assert_eq!(tibia.max_health, 100);
    assert_eq!(tibia.rows(&[player, creature]), vec![player, creature]);
    assert_eq!(tibia.rows(&rows), vec![creature, player]);
    let dead = row(3, EntityKind::Creature, 0);
    assert_eq!(tibia.rows(&[dead, player]), vec![player]);
}

#[test]
fn a_list_without_players_asks_nothing_about_them() {
    let mut list = crate::play::feature_0017_attack::view::BattleListPreferences {
        vocation: Some(1),
        ..Default::default()
    };
    assert!(list.needs_metadata());
    list.players = false;
    assert!(!list.needs_metadata());
}

#[test]
fn n004_alt_click_attacks_a_creature_then_stops_when_it_is_the_target()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::PlayView;
    use oteryn_renderer::TileCoord;
    use oteryn_session::{
        ActorPosition, EntityDetail, EntityKind, EntityRef, StepDirection, WorldSpatialEntity,
    };
    let (link, mut commands, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(1, 1), 0, &[])?;
    let creature = EntityRef {
        identity: [7; 16],
        generation: 1,
    };
    view.entities = vec![WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: EntityKind::Creature,
        entity: creature,
        position: ActorPosition {
            x: 2,
            y: 1,
            floor: 0,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
    }];
    let tile = TileCoord::new(2, 1);
    let target = crate::input::Targetable {
        tile,
        kind: crate::input::TargetKind::Entity,
        glyph: true,
        entity: Some(creature),
        item: None,
    };
    view.scene = crate::scene::Scene::centered_with(
        std::sync::Arc::new(crate::map::World::builtin()?),
        None,
        TileCoord::new(1, 1),
        crate::input::StepDir::South,
        &[],
        &[target],
    )?;
    assert!(!view.attack_toggle_click(TileCoord::new(0, 0), &link));
    assert_eq!(view.attack_context(tile, &link), Some(false));
    assert!(view.attack_toggle_click(tile, &link));
    assert!(matches!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::Combat(CombatCommand::Attack(attacked))
            if attacked == creature
    ));
    assert!(!link.attack_confirmed(creature), "only clicked so far");
    lock(&link.mailbox).battle.combat = Some(ActorCombatState {
        target: Some(creature),
        modes: FightModes::DEFAULT,
        in_fight: true,
    });
    assert!(link.attack_confirmed(creature));
    // The context menu then offers Stop Attack on the current target.
    assert_eq!(view.attack_context(tile, &link), Some(true));
    assert!(view.attack_toggle_click(tile, &link));
    let mut commands = outbox.record_queued_combat_wire_for_test(&mut commands)?;
    assert!(matches!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::Combat(CombatCommand::Stop)
    ));
    // An NPC is never attackable, so its menu has no Attack.
    view.entities[0].kind = EntityKind::Npc;
    assert_eq!(view.attack_context(tile, &link), None);
    assert!(!view.attack_toggle_click(tile, &link));
    Ok(())
}

#[test]
fn alt_click_attacks_a_player_but_not_the_local_actor_and_honours_the_world_input_guard()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::PlayView;
    use oteryn_renderer::TileCoord;
    use oteryn_session::{
        ActorPosition, EntityDetail, EntityKind, EntityRef, StepDirection, WorldSpatialEntity,
    };
    let (link, mut commands, _) = play_channel();
    let mut view = PlayView::new(TileCoord::new(1, 1), 0, &[])?;
    let entity = |id: u8, x: i32| {
        (
            EntityRef {
                identity: [id; 16],
                generation: 1,
            },
            x,
        )
    };
    let (other, other_x) = entity(8, 2);
    let (own, own_x) = entity(9, 3);
    view.entities = [(other, other_x), (own, own_x)]
        .into_iter()
        .map(|(entity, x)| WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind: EntityKind::Player,
            entity,
            position: ActorPosition { x, y: 1, floor: 0 },
            detail: EntityDetail::Actor {
                direction: StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
        })
        .collect();
    let targets = [(other, other_x), (own, own_x)].map(|(entity, x)| crate::input::Targetable {
        tile: TileCoord::new(x, 1),
        kind: crate::input::TargetKind::Entity,
        glyph: true,
        entity: Some(entity),
        item: None,
    });
    view.scene = crate::scene::Scene::centered_with(
        std::sync::Arc::new(crate::map::World::builtin()?),
        None,
        TileCoord::new(1, 1),
        crate::input::StepDir::South,
        &[],
        &targets,
    )?;
    view.set_own_identity(own.identity);
    assert_eq!(view.attack_context(TileCoord::new(3, 1), &link), None);
    assert!(!view.attack_toggle_click(TileCoord::new(3, 1), &link));
    assert!(commands.try_recv().is_err());
    assert!(view.attack_toggle_click(TileCoord::new(2, 1), &link));
    assert!(matches!(
        commands.try_recv()?,
        crate::combat_input::PlayCommand::Combat(crate::combat_input::CombatCommand::Attack(attacked))
            if attacked == other
    ));
    lock(&link.mailbox).death.dead = true;
    assert!(!view.attack_toggle_click(TileCoord::new(2, 1), &link));
    assert!(commands.try_recv().is_err());
    Ok(())
}

// Bevy caller tests feed the existing mailbox owner through test-only publication.
#[cfg(bevy_shell)]
impl crate::play::Outbox {
    pub fn bevy_hud_target(&self, target: oteryn_session::EntityRef) {
        if let Some(combat) = &mut crate::play::mailbox::lock(&self.0).battle.combat {
            combat.target = Some(target);
        }
    }
    /// The server accepts the attack the battle list sent.
    pub fn bevy_hud_attack_reply(&self, target: oteryn_session::EntityRef) {
        self.battle_result(
            CombatReport::Attack(AttackIntentDisposition::Ok),
            Some(ActorCombatState {
                target: Some(target),
                modes: FightModes::DEFAULT,
                in_fight: true,
            }),
            Some(CombatCommand::Attack(target)),
        );
    }
    pub fn bevy_hud_fixture(
        &self,
        rows: &[oteryn_session::WorldSpatialEntity],
        vitals: Option<oteryn_session::ActorVitals>,
    ) {
        self.battle_publish(
            Some(ActorCombatState {
                target: None,
                modes: FightModes::DEFAULT,
                in_fight: false,
            }),
            Some(7),
            rows,
        );
        self.vitals(vitals);
        let mut mailbox = crate::play::mailbox::lock(&self.0);
        mailbox.analyser.selected = true;
        mailbox.analyser.kills = 23;
    }
}

#[cfg(bevy_shell)]
impl crate::play::Outbox {
    pub fn bevy_hud_skills_fixture(&self) -> Result<(), &'static str> {
        use oteryn_session::skill_display::SkillDisplay;
        use oteryn_session::skill_progress::{SkillProgress, SkillProgressSnapshot};
        self.skill_display_initialize(true);
        let snapshot = SkillDisplay {
            trained: SkillProgressSnapshot {
                skills: [SkillProgress {
                    level: 20,
                    progress: 450,
                    required: 1000,
                    percent: 4500,
                }; 8],
            },
            level: 30,
            experience: 100_000,
            level_percent: 2345,
            loyalty_bonus_percent: 10,
            loyalty_levels: [23; 8],
            current_levels: Some([24; 8]),
        };
        self.skill_progress_result(&oteryn_session::GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_session::CommandStatus::Accepted,
            payload: snapshot.encode().ok_or("skill fixture encode")?,
        });
        Ok(())
    }
}

#[test]
fn a_cleared_secondary_list_starts_again_and_leaves_the_first_alone()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, _commands, _outbox) = play_channel();
    link.battle_list_add();
    let mut lists = link.battle_list_preferences();
    let fresh = lists[1].clone();
    for list in &mut lists {
        list.name = "Hunt".into();
        list.search = "dragon".into();
        list.filters_collapsed = true;
    }
    lock(&link.mailbox)
        .battle_lists
        .preferences
        .clone_from(&lists);
    link.battle_list_clear(0);
    assert_eq!(
        link.battle_list_preferences(),
        lists,
        "the first list has no such entry"
    );
    link.battle_list_clear(1);
    assert_eq!(link.battle_list_preferences(), [lists[0].clone(), fresh]);
    Ok(())
}

#[test]
fn a_battle_list_name_is_cut_and_an_empty_one_is_reset() {
    let (link, _commands, _outbox) = play_channel();
    for (answer, name) in [
        (Some("  Żółte smoki  ".to_owned()), "Żółte smoki".to_owned()),
        (None, "Żółte smoki".to_owned()),
        (Some("ż".repeat(300)), "ż".repeat(255)),
        (Some("  ".to_owned()), "Battle List".to_owned()),
    ] {
        link.battle_list_name_edit();
        assert!(link.battle_list_naming().is_some());
        link.battle_list_named(answer.as_deref());
        assert!(link.battle_list_naming().is_none());
        assert_eq!(link.battle_list_preferences()[0].name, name);
    }
    // An answer nobody asked for changes nothing.
    link.battle_list_named(Some("Hunt"));
    assert_eq!(link.battle_list_preferences()[0].name, "Battle List");
}

#[test]
fn battle_rows_follow_camera_edges_without_a_new_entity_snapshot() {
    use oteryn_session::{
        ActorPosition, EntityDetail, EntityKind, EntityRef, StepDirection, WorldSpatialEntity,
    };
    let (link, _commands, outbox) = play_channel();
    let center = ActorPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let actor = |id, kind, x, y| WorldSpatialEntity {
        entity: EntityRef {
            identity: [id; 16],
            generation: 1,
        },
        kind,
        position: ActorPosition { x, y, ..center },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
        },
        display_name: None,
        motion: None,
    };
    let npc = actor(1, EntityKind::Npc, 93, 105);
    let enemy = actor(2, EntityKind::Creature, 108, 94);
    let nearby = actor(3, EntityKind::Creature, 101, 100);
    lock(&link.mailbox).wire.observe_wire(center);
    outbox.battle_publish(None, Some(7), &[npc, enemy, nearby]);
    assert_eq!(link.filtered_battle_rows(0), [npc, nearby]);
    lock(&link.mailbox).wire.observe_wire(ActorPosition {
        x: 101,
        y: 99,
        ..center
    });
    assert_eq!(link.filtered_battle_rows(0), [enemy, nearby]);
    lock(&link.mailbox)
        .wire
        .observe_wire(ActorPosition { floor: 6, ..center });
    assert!(link.filtered_battle_rows(0).is_empty());
}

#[test]
fn visible_npc_can_be_shown_or_hidden_without_becoming_attackable()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::{
        ActorPosition, EntityDetail, EntityKind, EntityRef, StepDirection, WorldSpatialEntity,
    };
    let (link, mut commands, outbox) = play_channel();
    let npc = WorldSpatialEntity {
        position: ActorPosition {
            x: 1,
            y: 1,
            floor: 7,
        },
        kind: EntityKind::Npc,
        entity: EntityRef {
            identity: [8; 16],
            generation: 1,
        },
        detail: EntityDetail::Actor {
            health_percent: 100,
            appearance_ref: 2,
            direction: StepDirection::South,
        },
        display_name: None,
        motion: None,
    };
    outbox.battle_publish(
        Some(ActorCombatState {
            target: None,
            modes: FightModes::DEFAULT,
            in_fight: false,
        }),
        Some(7),
        &[npc],
    );
    for hidden in [false, true] {
        let mut lists = vec![serde_json::from_value(
            serde_json::json!({"hide_npcs":hidden}),
        )?];
        link.sync_battle_lists(&mut lists, 0);
        assert_eq!(link.filtered_battle_rows(0).contains(&npc), !hidden);
        link.battle_request(Action::Attack(npc.entity));
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}

#[cfg(bevy_shell)]
impl crate::play::Outbox {
    pub fn battle_marks_fixture(&self, entity: oteryn_session::EntityRef) {
        use oteryn_session::guild_emblem::{Emblem, GuildEmblem};
        lock(&self.0).properties.party_skull.icons =
            vec![oteryn_client_runtime::party_skull::PartyIcon {
                entity,
                shield: 0,
                skull: 3,
            }];
        self.push(vec![oteryn_session::SessionEvent::GuildEmblems(
            oteryn_session::AppliedDelta {
                server_sequence: 1,
                base_revision: 0,
                new_revision: 1,
                value: vec![GuildEmblem {
                    entity,
                    emblem: Emblem::Enemy,
                }],
            },
        )]);
    }
}

#[cfg(bevy_shell)]
impl crate::play::Outbox {
    pub fn bevy_battle_filter_facts(
        &self,
        rows: &[oteryn_session::WorldSpatialEntity],
        non_skull: oteryn_session::EntityRef,
        party: oteryn_session::EntityRef,
        guild: oteryn_session::EntityRef,
        summon: oteryn_session::EntityRef,
        unknown_guild: oteryn_session::EntityRef,
    ) {
        use oteryn_client_runtime::{
            cui3::battle_metadata::PlayerMetadata, party_skull::PartyIcon,
        };
        use oteryn_session::EntityKind;

        let mut mailbox = crate::play::mailbox::lock(&self.0);
        for row in rows.iter().filter(|row| row.kind == EntityKind::Player) {
            mailbox.properties.party_skull.icons.push(PartyIcon {
                entity: row.entity,
                shield: if row.entity == party { 4 } else { 0 },
                skull: u8::from(row.entity != non_skull),
            });
            mailbox.battle.metadata.values.insert(
                row.entity,
                PlayerMetadata {
                    entity: row.entity,
                    vocation: (row.entity == guild).then_some(4),
                    same_guild: (row.entity != unknown_guild).then_some(row.entity == guild),
                },
            );
        }
        std::sync::Arc::make_mut(&mut mailbox.party_summons).insert(summon, party);
    }
}

#[test]
fn hiding_actors_without_a_vocation_is_saved() -> Result<(), Box<dyn std::error::Error>> {
    use crate::play::{PreferenceStore, ReferencePreferences};
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("battle-none.json");
    let mut preferences = ReferencePreferences::default();
    preferences.battle_lists[0].hidden_vocations = [0, 5].into();
    let mut store = PreferenceStore::defaults(path.clone());
    store.apply(preferences.clone())?;
    assert_eq!(
        PreferenceStore::load(path)?.preferences().battle_lists,
        preferences.battle_lists
    );
    preferences.battle_lists[0].hidden_vocations = [6].into();
    assert!(store.apply(preferences).is_err());
    Ok(())
}

#[test]
fn filters_of_an_older_client_do_not_hide_anything() -> Result<(), Box<dyn std::error::Error>> {
    use crate::play::{PreferenceStore, ReferencePreferences};
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("battle-old.json");
    let mut preferences = ReferencePreferences::default();
    let list = &mut preferences.battle_lists[0];
    list.hidden_vocations = [0, 5].into();
    list.hide_party = true;
    let shown = preferences.battle_lists.clone();
    let list = &mut preferences.battle_lists[0];
    list.search = "rat".into();
    list.max_health = 40;
    list.vocation = Some(4);
    list.guild = crate::play::feature_0017_attack::view::GuildFilter::SameGuild;
    PreferenceStore::defaults(path.clone()).apply(preferences)?;
    // What the buttons of the list show stays as it was.
    assert_eq!(
        PreferenceStore::load(path)?.preferences().battle_lists,
        shown
    );
    Ok(())
}

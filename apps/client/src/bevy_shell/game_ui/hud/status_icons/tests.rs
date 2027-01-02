use crate::bevy_shell::hints::Hint;
use crate::bevy_shell::owner::HostOwner;
use bevy::prelude::*;
use oteryn_client_ui::{
    battle_instinct_status::*, condition_status::*, mechanics_status::*, rest_status::*,
};

#[path = "tests/batch14_resting.rs"]
mod batch14_resting;
#[path = "tests/pictures.rs"]
mod pictures;
#[path = "tests/session.rs"]
mod session;
#[path = "tests/shrink.rs"]
mod shrink;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn conditions(entries: &[(u8, u8)]) -> ConditionStatusPanel {
    ConditionStatusPanel {
        selected: true,
        snapshot: Some(ConditionStatus {
            conditions: entries
                .iter()
                .map(|&(icon, sub_id)| ActiveCondition {
                    icon,
                    sub_id,
                    remaining_ms: -1,
                })
                .collect(),
        }),
        ..default()
    }
}
fn publish(
    app: &App,
    conditions: ConditionStatusPanel,
    rest: RestStatusPanel,
    battle: BattleInstinctStatusPanel,
    mechanics: MechanicsStatusPanel,
) -> TestResult {
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .bevy_status_fixture(conditions, rest, battle, mechanics);
    Ok(())
}
fn row(app: &mut App) -> Result<Entity, Box<dyn std::error::Error>> {
    app.world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(entity, name)| (name.as_str() == "Status icons").then_some(entity))
        .ok_or_else(|| "status row missing".into())
}
fn keys(app: &mut App) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let row = row(app)?;
    for icon in app.world().get::<Children>(row).into_iter().flatten() {
        let children = app
            .world()
            .get::<Children>(*icon)
            .ok_or("icon art missing")?;
        assert!(
            children.iter().any(|entity| app
                .world()
                .get::<crate::bevy_shell::game_ui::art::ArtSlot>(entity)
                .is_some_and(|slot| slot.key.starts_with("condition-")
                    || slot.key.starts_with("player-state-flags-"))
                && app
                    .world()
                    .get::<Node>(entity)
                    .is_some_and(|node| { (node.width, node.height) == (px(9.), px(9.)) })),
            "each state is a 9x9 condition art slot"
        );
    }
    Ok(app
        .world()
        .get::<Children>(row)
        .into_iter()
        .flatten()
        .filter_map(|entity| app.world().get::<Name>(*entity))
        .map(|name| name.as_str().to_owned())
        .collect())
}

#[test]
fn status_icons_show_only_active_in_order() -> TestResult {
    let (mut app, _commands, _outbox) = super::super::tests::app()?;
    publish(
        &app,
        conditions(&[(27, 0), (1, 0), (13, 0), (20, 1), (20, 0)]),
        default(),
        default(),
        default(),
    )?;
    app.update();
    // Tibia strip conditions come first in state-bit order, the rest in catalogue order.
    assert_eq!(keys(&mut app)?, ["Poison", "Haste", "Skill bonus", "Agony"]);
    // The box of the row is centred under the status bar over the game window.
    let status_row = row(&mut app)?;
    let sunken = app
        .world()
        .get::<ChildOf>(status_row)
        .ok_or("row parent")?
        .parent();
    let parent = app
        .world()
        .get::<ChildOf>(sunken)
        .ok_or("box parent")?
        .parent();
    assert_eq!(
        app.world()
            .get::<Node>(parent)
            .ok_or("centre node")?
            .justify_content,
        JustifyContent::Center
    );
    publish(&app, default(), default(), default(), default())?;
    app.update();
    assert!(keys(&mut app)?.is_empty());
    assert_eq!(
        app.world()
            .get::<Node>(status_row)
            .ok_or("row node")?
            .display,
        Display::None
    );
    Ok(())
}

#[test]
fn the_states_stand_below_the_equipment_in_a_box_that_stays() -> TestResult {
    let (mut app, _commands, _outbox) = super::super::tests::app()?;
    let boxes = |app: &mut App| {
        app.world_mut()
            .query::<(&Name, &Node, &Children)>()
            .iter(app.world())
            .filter(|(name, ..)| name.as_str() == "States bar")
            .map(|(_, node, children)| {
                let row = children.first().copied();
                (node.display, node.position_type, row)
            })
            .collect::<Vec<_>>()
    };
    for shown in [0, 2] {
        let active: &[(u8, u8)] = if shown == 0 { &[] } else { &[(1, 0), (13, 0)] };
        publish(&app, conditions(active), default(), default(), default())?;
        app.update();
        let boxes = boxes(&mut app);
        assert_eq!(boxes.len(), 2);
        assert!(
            boxes
                .iter()
                .any(|(_, place, _)| *place == PositionType::Absolute)
        );
        for (display, _, row) in boxes {
            assert_ne!(display, Display::None);
            let row = row.ok_or("no row")?;
            let icons = app
                .world()
                .get::<Children>(row)
                .map_or(0, |icons| icons.len());
            assert_eq!(icons, shown);
        }
    }
    Ok(())
}

fn art_keys(app: &mut App) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let row = row(app)?;
    let mut out = Vec::new();
    for icon in app.world().get::<Children>(row).into_iter().flatten() {
        for child in app.world().get::<Children>(*icon).into_iter().flatten() {
            if let Some(slot) = app
                .world()
                .get::<crate::bevy_shell::game_ui::art::ArtSlot>(*child)
            {
                out.push(slot.key.clone());
            }
        }
    }
    Ok(out)
}

#[test]
fn conditions_use_the_tibia_state_flag_cells_in_bit_order() -> TestResult {
    let (mut app, _commands, _outbox) = super::super::tests::app()?;
    // Agony, Feared, Bleeding, Paralysed, Drunk, Poison, Mana Shield, Attributes and Skill
    // bonus, which are one state; Tibia has no picture for Invisible.
    publish(
        &app,
        conditions(&[
            (27, 0),
            (12, 0),
            (4, 0),
            (14, 0),
            (10, 0),
            (1, 0),
            (17, 0),
            (9, 0),
            (20, 0),
            (19, 0),
        ]),
        default(),
        default(),
        default(),
    )?;
    app.update();
    assert_eq!(
        keys(&mut app)?,
        [
            "Poison",
            "Drunk",
            "Paralysed",
            "Attributes",
            "Bleeding",
            "Feared",
            "Mana Shield",
            "Agony",
        ]
    );
    assert_eq!(
        art_keys(&mut app)?,
        [
            "player-state-flags-0",
            "player-state-flags-3",
            "player-state-flags-5",
            "player-state-flags-12",
            "player-state-flags-15",
            "player-state-flags-20",
            "player-state-flags-26",
            "player-state-flags-27",
        ]
    );
    Ok(())
}

#[test]
fn status_icons_include_rest_but_no_state_that_tibia_has_no_picture_of() -> TestResult {
    let (mut app, _commands, _outbox) = super::super::tests::app()?;
    let rest = RestStatusPanel {
        selected: true,
        snapshot: Some(RestStatus {
            inside_resting_area: true,
            food_remaining_ms: 0,
            ..default()
        }),
        ..default()
    };
    let battle = BattleInstinctStatusPanel {
        selected: true,
        snapshot: Some(BattleInstinctStatus {
            active: true,
            melee: 4,
            shielding: 24,
        }),
        ..default()
    };
    let mechanics = MechanicsStatusPanel {
        selected: true,
        snapshot: Some(MechanicsStatus {
            observed_unix_ms: 100,
            dust: 0,
            dust_limit: 100,
            deaths: vec![],
            members: vec![],
            timers: vec![EffectTimer {
                key: "wealth_duplex".into(),
                remaining_ms: 1000,
                online_only: true,
            }],
        }),
        ..default()
    };
    publish(&app, conditions(&[(1, 0)]), rest, battle, mechanics)?;
    app.update();
    assert_eq!(keys(&mut app)?, ["Poison", "Resting Area", "Hungry"]);
    publish(&app, conditions(&[]), default(), default(), default())?;
    app.update();
    assert!(keys(&mut app)?.is_empty());
    Ok(())
}

#[test]
fn activity_scope_handoff_clears_delayed_supplemental_status() -> TestResult {
    // audit row L12-188
    let (mut app, _commands, _outbox) = super::super::tests::app()?;
    publish(
        &app,
        conditions(&[(1, 0), (17, 0)]),
        default(),
        default(),
        default(),
    )?;
    app.update();
    assert_eq!(keys(&mut app)?, ["Poison", "Mana Shield"]);
    app.world_mut().non_send_mut::<HostOwner>().close();
    app.update();
    assert!(
        keys(&mut app)?.is_empty(),
        "old-scope icons cannot survive handoff"
    );
    Ok(())
}

#[test]
fn status_icon_badge_only_above_one() -> TestResult {
    let (mut app, _commands, _outbox) = super::super::tests::app()?;
    for (entries, expected) in [
        (vec![], vec![]),
        (vec![(20, 0)], vec![]),
        (vec![(20, 0), (20, 1)], vec!["2"]),
        (vec![(20, 0), (20, 1), (20, 2)], vec!["3"]),
        (vec![(20, 0)], vec![]),
    ] {
        publish(&app, conditions(&entries), default(), default(), default())?;
        app.update();
        row(&mut app)?;
        let badges = app
            .world_mut()
            .query::<(&Name, &Text)>()
            .iter(app.world())
            .filter(|(name, _)| name.as_str() == "Status count")
            .map(|(_, text)| text.0.as_str())
            .collect::<Vec<_>>();
        // The bar at the top and the box below the equipment show the same states.
        assert_eq!(badges, expected.repeat(2));
    }
    Ok(())
}

#[test]
fn status_icons_update_through_live_hud_system() -> TestResult {
    let (mut app, _commands, _outbox) = super::super::tests::app()?;
    for entries in [vec![(1, 0)], vec![(2, 0)], vec![]] {
        publish(&app, conditions(&entries), default(), default(), default())?;
        app.update();
        let expected = entries
            .iter()
            .map(|(icon, _)| icon_key(*icon))
            .collect::<Vec<_>>();
        assert_eq!(keys(&mut app)?, expected);
    }
    publish(&app, conditions(&[(1, 0)]), default(), default(), default())?;
    app.update();
    app.world_mut().non_send_mut::<HostOwner>().play = None;
    app.update();
    assert!(keys(&mut app)?.is_empty(), "logout clears confirmed icons");
    Ok(())
}

#[test]
fn status_icons_hide_unavailable_and_hidden_observations() -> TestResult {
    let (mut app, _commands, _outbox) = super::super::tests::app()?;
    let mut panel = conditions(&[(1, 0), (2, 0), (13, 0)]);
    panel.hidden = vec![2];
    panel.order = vec![13, 1];
    publish(&app, panel.clone(), default(), default(), default())?;
    app.update();
    assert_eq!(
        keys(&mut app)?,
        ["Poison", "Haste"],
        "fixed catalogue order"
    );
    panel.error = Some("Session ended");
    publish(&app, panel.clone(), default(), default(), default())?;
    app.update();
    assert!(keys(&mut app)?.is_empty());
    panel.error = None;
    panel.selected = false;
    publish(&app, panel, default(), default(), default())?;
    app.update();
    assert!(keys(&mut app)?.is_empty());
    Ok(())
}

#[test]
fn status_icons_request_the_existing_view_models() -> TestResult {
    use crate::combat_input::PlayCommand;
    let (mut app, mut commands, _outbox) = super::super::tests::app()?;
    while commands.try_recv().is_ok() {}
    publish(
        &app,
        ConditionStatusPanel {
            selected: true,
            ..default()
        },
        RestStatusPanel {
            selected: true,
            ..default()
        },
        BattleInstinctStatusPanel {
            selected: true,
            ..default()
        },
        MechanicsStatusPanel {
            selected: true,
            ..default()
        },
    )?;
    app.update();
    let mut requests = Vec::new();
    while let Ok(command) = commands.try_recv() {
        if let PlayCommand::Feature(feature) = command {
            requests.push((feature.capability, feature.kind));
        }
    }
    requests.sort();
    assert_eq!(requests, [(276, 492), (277, 493), (278, 494), (384, 669)]);
    app.update();
    assert!(
        commands.try_recv().is_err(),
        "pending requests are not duplicated"
    );
    Ok(())
}

#[test]
fn status_icons_follow_only_the_status_bar_column_for_every_condition() -> TestResult {
    let (mut app, _commands, _outbox) = super::super::tests::app()?;
    let rest = RestStatusPanel {
        selected: true,
        snapshot: Some(RestStatus {
            inside_resting_area: true,
            food_remaining_ms: 1000,
            ..default()
        }),
        ..default()
    };
    publish(
        &app,
        conditions(&[(1, 0)]),
        rest.clone(),
        default(),
        default(),
    )?;
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .bevy_taints_fixture(oteryn_client_runtime::boss_encounter::Taints {
            soul_war: 3,
            rotten_blood: 2,
            rotten_blood_flags: 0,
            rotten_blood_final: false,
        });
    let everything = ["Poison", "Resting Area", "Soul War", "Rotten Blood"];
    let hide = |app: &mut App, hud: bool, keys: &[&str]| -> TestResult {
        let mut host = app.world_mut().non_send_mut::<HostOwner>();
        let play = host.play.as_mut().ok_or("play")?;
        let mut preferences = play.view.preferences().clone();
        preferences.condition_hud_hidden.clear();
        preferences.condition_status_hidden.clear();
        for key in keys {
            preferences.set_condition_visible(key, hud, false);
        }
        play.view.set_preferences(preferences)?;
        Ok(())
    };
    app.update();
    assert_eq!(keys(&mut app)?, everything);
    // Hiding every HUD column leaves the status bar untouched.
    hide(&mut app, true, &everything)?;
    app.update();
    assert_eq!(keys(&mut app)?, everything);
    // Each Status Bar column hides exactly its own icon.
    for key in everything {
        hide(&mut app, false, &[key])?;
        app.update();
        let expected: Vec<_> = everything
            .into_iter()
            .filter(|other| *other != key)
            .collect();
        assert_eq!(keys(&mut app)?, expected, "{key}");
    }
    hide(&mut app, false, &[])?;
    {
        let mut host = app.world_mut().non_send_mut::<HostOwner>();
        let play = host.play.as_mut().ok_or("play")?;
        let mut prefs = play.view.preferences().clone();
        prefs.special_condition_order = prefs.ordered_condition_keys();
        prefs.special_condition_order.reverse();
        play.view.set_preferences(prefs)?;
    }
    app.update();
    assert_eq!(
        keys(&mut app)?,
        ["Rotten Blood", "Soul War", "Resting Area", "Poison"]
    );
    Ok(())
}

#[test]
fn review_hud_conditions_follow_independent_visibility() -> TestResult {
    let (mut app, _commands, _outbox) = super::super::tests::app()?;
    publish(&app, conditions(&[(1, 0)]), default(), default(), default())?;
    for enabled in [true, false, true] {
        let mut host = app.world_mut().non_send_mut::<HostOwner>();
        let play = host.play.as_mut().ok_or("play")?;
        let mut prefs = play.view.preferences().clone();
        prefs.conditions_hud_enabled = enabled;
        play.view.set_preferences(prefs)?;
        app.update();
        let hud = app
            .world_mut()
            .query::<(Entity, &Name)>()
            .iter(app.world())
            .find(|(_, name)| name.as_str() == "HUD condition icons")
            .ok_or("missing HUD condition icons")?
            .0;
        assert_eq!(
            app.world()
                .get::<Children>(hud)
                .into_iter()
                .flatten()
                .count(),
            usize::from(enabled)
        );
        assert_eq!(keys(&mut app)?, ["Poison"]);
    }
    let mut excluded = conditions(&[(1, 0)]);
    excluded.hidden.push(1);
    publish(&app, excluded, default(), default(), default())?;
    app.update();
    assert!(keys(&mut app)?.is_empty());
    let hud = app
        .world_mut()
        .query::<(&Name, &Children)>()
        .iter(app.world())
        .find(|(name, _)| name.as_str() == "HUD condition icons")
        .ok_or("HUD row lost its condition")?;
    assert_eq!(hud.1.len(), 1);
    Ok(())
}

#[test]
fn server_in_fight_flag_projects_and_clears_crossed_swords() -> TestResult {
    use oteryn_session::{ActorCombatState, FightModes};

    let (mut app, _commands, outbox) = super::super::tests::app()?;
    assert!(art_keys(&mut app)?.is_empty());
    for (in_fight, expected) in [(true, &["player-state-flags-7"][..]), (false, &[][..])] {
        outbox.battle_publish(
            Some(ActorCombatState {
                target: None,
                modes: FightModes::DEFAULT,
                in_fight,
            }),
            Some(7),
            &[],
        );
        app.update();
        assert_eq!(art_keys(&mut app)?, expected);
        // The row of the option page switches it, as `statusiconbar.lua` does.
        for visible in [false, true] {
            let mut host = app.world_mut().non_send_mut::<HostOwner>();
            let play = host.play.as_mut().ok_or("play")?;
            let mut preferences = play.view.preferences().clone();
            preferences.set_condition_visible("In Fight", false, visible);
            play.view.set_preferences(preferences)?;
            app.update();
            let shown = if visible { expected } else { &[][..] };
            assert_eq!(art_keys(&mut app)?, shown);
        }
    }
    Ok(())
}

#[test]
fn taint_icons_carry_their_level_as_a_badge() -> TestResult {
    let (mut app, _commands, _outbox) = super::super::tests::app()?;
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .bevy_taints_fixture(oteryn_client_runtime::boss_encounter::Taints {
            soul_war: 3,
            rotten_blood: 2,
            rotten_blood_flags: 0,
            rotten_blood_final: false,
        });
    app.update();
    let row = row(&mut app)?;
    let mut badges = Vec::new();
    for icon in app.world().get::<Children>(row).into_iter().flatten() {
        for child in app.world().get::<Children>(*icon).into_iter().flatten() {
            if let Some(text) = app.world().get::<Text>(*child) {
                badges.push(text.0.clone());
            }
        }
    }
    badges.sort();
    assert_eq!(badges, ["2", "3"]);
    Ok(())
}

#[test]
fn rest_icons_follow_the_rest_option() -> TestResult {
    let (mut app, _commands, _outbox) = super::super::tests::app()?;
    let rest = RestStatusPanel {
        selected: true,
        snapshot: Some(RestStatus {
            inside_resting_area: true,
            food_remaining_ms: 0,
            ..default()
        }),
        ..default()
    };
    publish(&app, default(), rest, default(), default())?;
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let view = &mut owner.play.as_mut().ok_or("play")?.view;
        let mut preferences = view.preferences().clone();
        preferences.resource_hud.rest = false;
        view.set_preferences(preferences)?;
    }
    app.update();
    assert!(keys(&mut app)?.is_empty());
    Ok(())
}

#[test]
fn a_state_icon_tells_its_name_beside_the_pointer() -> TestResult {
    use crate::bevy_shell::click_harness::{Client, SIZES, scenario};
    use oteryn_client_ui::localization::{Language, with_language};
    scenario(|| {
        for (language, text) in [
            (Language::En, "You are poisoned"),
            (Language::Pl, "Trucizna działa na ciebie"),
        ] {
            with_language(language, || -> TestResult {
                let mut client = Client::new(SIZES[1], |owner, _| {
                    owner.settings.preferences.tooltips_enabled = true;
                    Ok(())
                })?;
                client.link()?.bevy_status_fixture(
                    conditions(&[(1, 0), (13, 0)]),
                    default(),
                    default(),
                    default(),
                );
                let icon = |name: &'static str| {
                    move |app: &mut App| {
                        let row = row(app).ok()?;
                        let world = app.world();
                        world.get::<Children>(row)?.iter().find(|icon| {
                            world
                                .get::<Name>(*icon)
                                .is_some_and(|shown| shown.as_str() == name)
                        })
                    }
                };
                client.wait("the icons", |app| icon("Poison")(app).is_some())?;
                assert_eq!(client.tooltip_of("the poison icon", icon("Poison"))?, text);
                Ok(())
            })?;
        }
        Ok(())
    })
}

/// The icons over the map tell their name too, and a click on them still reaches the map.
#[test]
fn a_state_icon_over_the_map_tells_its_name_and_lets_clicks_through() -> TestResult {
    use crate::bevy_shell::click_harness::{Client, SIZES, scenario};
    scenario(|| {
        let mut client = Client::new(SIZES[1], |owner, _| {
            let mut preferences = owner.settings.preferences.clone();
            preferences.tooltips_enabled = true;
            preferences.player_hud_enabled = true;
            preferences.conditions_hud_enabled = true;
            preferences.resource_hud.conditions = true;
            owner.settings.apply(preferences.clone());
            let play = owner.play.as_mut().ok_or("play")?;
            play.view
                .set_preferences(preferences)
                .map_err(|_| "the settings are refused")?;
            Ok(())
        })?;
        client
            .link()?
            .bevy_status_fixture(conditions(&[(1, 0)]), default(), default(), default());
        let icon = |app: &mut App| {
            let strip = app
                .world_mut()
                .query_filtered::<Entity, With<super::HudConditions>>()
                .iter(app.world())
                .next()?;
            app.world().get::<Children>(strip)?.iter().next()
        };
        client.wait("the icon over the map", |app| icon(app).is_some())?;
        assert_eq!(
            client.tooltip_of("the icon over the map", icon)?,
            "You are poisoned"
        );
        let entity = icon(&mut client.app).ok_or("the icon")?;
        let pickable = client.app.world().get::<Pickable>(entity);
        assert!(pickable.is_some_and(|pickable| !pickable.should_block_lower));
        Ok(())
    })
}

/// Lost health asks for the conditions again. That took the turns of all the other states.
#[test]
fn a_long_fight_leaves_the_other_states_their_turns() -> TestResult {
    use crate::combat_input::PlayCommand;
    use std::time::Duration;
    let (mut app, mut commands, outbox) = super::super::tests::app()?;
    app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
        Duration::from_millis(250),
    ));
    while commands.try_recv().is_ok() {}
    let mut asked = Vec::new();
    for health in (100..160).rev() {
        outbox.bevy_hud_fixture(
            &[],
            Some(oteryn_session::ActorVitals {
                health,
                max_health: 200,
                ..default()
            }),
        );
        // Every read is answered at once.
        publish(
            &app,
            ConditionStatusPanel {
                selected: true,
                ..default()
            },
            RestStatusPanel {
                selected: true,
                ..default()
            },
            BattleInstinctStatusPanel {
                selected: true,
                ..default()
            },
            MechanicsStatusPanel {
                selected: true,
                ..default()
            },
        )?;
        app.update();
        while let Ok(command) = commands.try_recv() {
            if let PlayCommand::Feature(feature) = command {
                asked.push(feature.kind);
            }
        }
    }
    let count = |kind: u32| asked.iter().filter(|asked| **asked == kind).count();
    assert!(
        count(492) > 6,
        "the fight still asks for the conditions: {asked:?}"
    );
    assert!(count(493) > 1, "the resting state is read again: {asked:?}");
    assert!(count(669) > 1, "the mechanics are read again: {asked:?}");
    // The play tick reads Battle Instinct again.
    assert_eq!(count(494), 1, "{asked:?}");
    Ok(())
}

#[test]
fn the_own_skull_stands_among_the_states_with_its_words() -> TestResult {
    use oteryn_client_runtime::party_skull::PartyIcon;
    use oteryn_session::{AppliedDelta, EntityRef, SessionEvent};

    const OWN: [u8; 16] = [7; 16];
    let (mut app, _commands, outbox) = super::super::tests::app()?;
    outbox.bevy_pvp_initialize();
    outbox.bevy_own_identity(OWN);
    for (revision, (own, other, told)) in [
        (3, 4, Some("You have attacked an unmarked player")),
        (4, 0, Some("You have killed too many unmarked players")),
        (0, 3, None),
    ]
    .into_iter()
    .enumerate()
    {
        let revision = revision as u64;
        let icon = |identity, skull| PartyIcon {
            entity: EntityRef {
                identity,
                generation: 1,
            },
            shield: 0,
            skull,
        };
        outbox.push(vec![SessionEvent::PartyIcons(AppliedDelta {
            server_sequence: revision + 1,
            base_revision: revision,
            new_revision: revision + 1,
            value: vec![icon([8; 16], other), icon(OWN, own)],
        })]);
        {
            let mut host = app.world_mut().non_send_mut::<HostOwner>();
            let play = host.play.as_mut().ok_or("play")?;
            play.view.tick(&play.link).map_err(|_| "tick")?;
        }
        app.update();
        let world = app.world_mut();
        // The two boxes of the side panel; the strip over the map lets an old icon shrink away.
        let mut hints: Vec<_> = world
            .query_filtered::<(&Name, &Hint), Without<Pickable>>()
            .iter(world)
            .filter(|(name, _)| name.as_str().starts_with("Skull "))
            .map(|(_, hint)| hint.0.clone())
            .collect();
        hints.dedup();
        assert_eq!(hints, told.into_iter().collect::<Vec<_>>());
    }
    Ok(())
}

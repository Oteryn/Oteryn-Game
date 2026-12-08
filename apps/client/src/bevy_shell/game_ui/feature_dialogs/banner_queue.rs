//! Session-local FIFO for confirmed progression and unlock banners.
use super::*;
use oteryn_client_ui::lfmt;
use std::{
    collections::{BTreeSet, VecDeque},
    time::Duration,
};

// OTClient infobanner.lua: FADE_IN_MS, DEFAULT_HOLD_MS and FADE_OUT_MS.
const FADE_IN: Duration = Duration::from_millis(400);
const HOLD: Duration = Duration::from_millis(3000);
const FADE_OUT: Duration = Duration::from_millis(300);

#[derive(Component)]
struct Banner;
#[derive(Resource, Default)]
struct Queue {
    generation: Option<u64>,
    message_namespace: u64,
    leader_kill_sequence: Option<u64>,
    learned_spells: Option<BTreeSet<u32>>,
    pending: VecDeque<String>,
    current: Option<(String, Duration)>,
}
impl Queue {
    fn next(&mut self, now: Duration) {
        self.current = self.pending.pop_front().map(|text| (text, now));
    }
}

pub(super) fn install(app: &mut App) {
    app.init_resource::<Queue>()
        .add_systems(Startup, setup.after(super::super::setup))
        .add_systems(Update, (feed, project).chain());
}
fn setup(mut commands: Commands, skins: Res<Skins>) {
    spawn_banner(&mut commands, skins.font.clone());
}
fn spawn_banner(commands: &mut Commands, font: Handle<Font>) {
    commands
        .spawn((
            Banner,
            bevy::ui_widgets::Button,
            oteryn_client_ui_bevy::text("", oteryn_client_ui_bevy::font(font, false)),
            Node {
                position_type: PositionType::Absolute,
                top: px(110.),
                left: percent(20.),
                max_width: percent(55.),
                display: Display::None,
                ..default()
            },
            GlobalZIndex(31),
        ))
        .insert((Pickable::default(), TextLayout::default()))
        .observe(click);
}
fn feed(mut owner: NonSendMut<HostOwner>, time: Res<Time>, mut queue: ResMut<Queue>) {
    let generation = owner.play.as_ref().map(|_| owner.generation());
    if queue.generation != generation {
        *queue = Queue {
            generation,
            ..default()
        };
    }
    if let Some(play) = &owner.play {
        let mut notices = play.link.take_achievement_banners();
        let (screen_banners, _, _, namespace) = play.view.screen_message_controls();
        let banners_enabled = owner.settings.preferences.game_window.banner && screen_banners;
        if queue.message_namespace != namespace {
            queue.message_namespace = namespace;
            queue.leader_kill_sequence = None;
        }
        let mut capture = false;
        for notice in play.view.server_messages() {
            if let oteryn_session::ServerMessage::LeaderMonsterKilled {
                creature,
                charm_points,
            } = &notice.value
                && queue
                    .leader_kill_sequence
                    .is_none_or(|last| notice.server_sequence > last)
            {
                let name = oteryn_client_ui::prey::creature_label(creature);
                notices.push_back(lfmt!(
                    "Echo Warden Killed — {}. You received {} Charm Points.",
                    name,
                    charm_points
                ));
                queue.leader_kill_sequence = Some(notice.server_sequence);
                capture = true;
            }
        }
        let spells = play.link.spell_catalog_panel();
        if spells.selected {
            let initial_catalogue = queue.learned_spells.is_none();
            let learned = queue.learned_spells.get_or_insert_default();
            for spell in spells.catalog.entries() {
                if spell.learned && learned.insert(spell.cast_index) && !initial_catalogue {
                    notices.push_back(format!("Unlocked spell: {}", spell.name));
                    capture = true;
                }
            }
        } else {
            queue.learned_spells = None;
        }
        let preferences = &owner.settings.preferences.screenshots;
        if capture && preferences.on_achievement && !preferences.automatic_disabled {
            owner.settings.request_screenshot();
        }
        if !banners_enabled {
            queue.pending.clear();
            queue.current = None;
            return;
        }
        queue.pending.extend(notices);
        if queue.current.is_none() {
            queue.next(time.elapsed());
        }
    }
}
fn click(
    event: On<Activate>,
    banners: Query<(), With<Banner>>,
    owner: NonSend<HostOwner>,
    time: Res<Time>,
    mut queue: ResMut<Queue>,
) {
    if banners.contains(event.entity)
        && owner.play.is_some()
        && queue.generation == Some(owner.generation())
    {
        queue.next(time.elapsed());
    }
}
fn project(
    time: Res<Time>,
    mut queue: ResMut<Queue>,
    mut banners: Query<(&mut Text, &mut TextColor, &mut Node), With<Banner>>,
) {
    if queue.current.as_ref().is_some_and(|(_, start)| {
        time.elapsed().saturating_sub(*start) >= FADE_IN + HOLD + FADE_OUT
    }) {
        queue.next(time.elapsed());
    }
    for (mut text, mut color, mut node) in &mut banners {
        let (value, alpha) = queue.current.as_ref().map_or(("", 0.), |(text, start)| {
            let elapsed = time.elapsed().saturating_sub(*start);
            let alpha = if elapsed < FADE_IN {
                elapsed.as_secs_f32() / FADE_IN.as_secs_f32()
            } else if elapsed <= FADE_IN + HOLD {
                1.
            } else {
                1. - (elapsed - FADE_IN - HOLD).as_secs_f32() / FADE_OUT.as_secs_f32()
            };
            (text.as_str(), alpha)
        });
        if text.0 != value {
            text.0 = value.to_owned();
        }
        color.0.set_alpha(alpha);
        node.display = if queue.current.is_some() {
            Display::Flex
        } else {
            Display::None
        };
    }
}

#[cfg(test)]
#[test]
fn leader_monster_killed_reaches_banner_fifo_and_capture_once() -> tests::Result {
    use oteryn_session::{AppliedDelta, SessionEvent};
    use tests::{advance, app, send, text};

    let (mut app, outbox) = app()?;
    let wire = b"\x3a\x17\x0a\x13oteryn:creature.rat\x10\x02";
    let value = oteryn_protocol_oteryn::zones_nologout::decode_server_message(wire)
        .map_err(|error| format!("{error:?}"))?;
    let deliver = |app: &mut App, sequence| -> tests::Result {
        outbox.push(vec![SessionEvent::ServerMessage(AppliedDelta {
            server_sequence: sequence,
            base_revision: sequence - 1,
            new_revision: sequence,
            value: value.clone(),
        })]);
        {
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            let play = owner.play.as_mut().ok_or("play")?;
            play.view.tick(&play.link).map_err(|_| "tick")?;
        }
        app.update();
        Ok(())
    };
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .screenshots
        .on_achievement = true;
    send(&outbox, 1);
    deliver(&mut app, 2)?;
    assert!(text(&mut app).contains("Earned 1"));
    advance(&mut app, 3700);
    assert_eq!(
        text(&mut app),
        "Echo Warden Killed — rat. You received 2 Charm Points."
    );
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        assert!(owner.settings.manual_capture_requested());
        owner.settings.cancel_screenshot();
    }
    deliver(&mut app, 2)?;
    assert!(
        !app.world()
            .non_send::<HostOwner>()
            .settings
            .manual_capture_requested()
    );
    advance(&mut app, 3700);
    assert!(text(&mut app).is_empty());

    for (sequence, on_achievement, automatic_disabled, show_banner) in [
        (3, false, false, true),
        (4, true, true, true),
        (5, true, false, false),
    ] {
        {
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            let preferences = &mut owner.settings.preferences;
            preferences.screenshots.on_achievement = on_achievement;
            preferences.screenshots.automatic_disabled = automatic_disabled;
            preferences.game_window.banner = show_banner;
        }
        deliver(&mut app, sequence)?;
        assert_eq!(!text(&mut app).is_empty(), show_banner);
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        assert_eq!(
            owner.settings.manual_capture_requested(),
            on_achievement && !automatic_disabled
        );
        owner.settings.cancel_screenshot();
        advance(&mut app, 3700);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::{PlayView, play_channel};
    use oteryn_renderer::TileCoord;
    use oteryn_session::{
        AppliedDelta, SessionEvent,
        achievement_notices::{AchievementEarned, AchievementWatermark},
    };
    pub(super) type Result = std::result::Result<(), Box<dyn std::error::Error>>;

    pub(super) fn app()
    -> std::result::Result<(App, crate::play::Outbox), Box<dyn std::error::Error>> {
        let mut owner = HostOwner::new(None)?;
        let (link, _, outbox) = play_channel();
        outbox.achievement_notices_select_for_test();
        owner.play = Some(crate::bevy_shell::owner::ActivePlay {
            view: PlayView::new(TileCoord::new(100, 100), 7, &[])?,
            link,
        });
        let mut app = App::new();
        app.insert_non_send(owner)
            .init_resource::<Time>()
            .init_resource::<Queue>()
            .add_systems(Update, (feed, project).chain());
        spawn_banner(&mut app.world_mut().commands(), Handle::default());
        Ok((app, outbox))
    }
    #[test]
    fn cosmetic_catalogue_unlock_reaches_banner() -> Result {
        use oteryn_client_runtime::appearance::{Catalogue, Context};
        let (mut app, outbox) = app()?;
        outbox.bevy_outfit_test_panel(oteryn_client_ui::appearance::Panel {
            selected: true,
            ..default()
        });
        for rev in [1, 2] {
            let catalogue = Catalogue {
                context: Context {
                    content_generation: [1; 32],
                    cosmetics_digest: [2; 32],
                },
                root_revision: rev,
                selected: None,
                palette: vec![[0; 3]],
                outfits: vec![],
                mounts: if rev == 2 {
                    vec!["horse".into()]
                } else {
                    vec![]
                },
            };
            outbox.push(vec![SessionEvent::Appearance(AppliedDelta {
                server_sequence: rev,
                base_revision: rev - 1,
                new_revision: rev,
                value: oteryn_session::AppearanceUpdate::Catalogue(catalogue),
            })]);
            app.update();
        }
        assert_eq!(
            app.world_mut()
                .query_filtered::<&Text, With<Banner>>()
                .single(app.world())?
                .0,
            "Unlocked mount: horse"
        );
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .settings
            .preferences
            .game_window
            .banner = false;
        app.update();
        assert!(
            text(&mut app).is_empty(),
            "disabling banners clears the active unlock"
        );
        Ok(())
    }
    #[test]
    fn confirmed_spell_learning_reaches_banner_and_capture() -> Result {
        use oteryn_session::{
            GatedSnapshot,
            spell_catalog::{STATE_DOMAIN_ACTOR_SPELL_CATALOG, SpellCatalogEntry, encode_catalog},
        };
        let (mut app, outbox) = app()?;
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .settings
            .preferences
            .screenshots
            .on_achievement = true;
        let mut spell = SpellCatalogEntry {
            cast_index: 1,
            name: "Light Healing".into(),
            words: "exura".into(),
            level: 8,
            mana: 20,
            mana_percent: false,
            soul: 0,
            learned: false,
            available: false,
            cooldown_groups: vec![1],
            rune_item: None,
            needs_direction: None,
            target_or_direction: None,
        };
        let encode = |spell: &SpellCatalogEntry| {
            encode_catalog(std::slice::from_ref(spell)).map_err(|error| format!("{error:?}"))
        };
        crate::play::feature_0287_actor_spell_catalog::protocol::bevy_catalog_fixture(
            &outbox,
            encode(&spell)?,
        )?;
        app.update();
        assert!(text(&mut app).is_empty());

        spell.learned = true;
        for revision in [2, 3] {
            outbox.push(vec![SessionEvent::GatedSnapshotReplaced(AppliedDelta {
                server_sequence: revision,
                base_revision: revision - 1,
                new_revision: revision,
                value: GatedSnapshot {
                    domain_id: STATE_DOMAIN_ACTOR_SPELL_CATALOG,
                    revision,
                    snapshot_type: 1,
                    payload: encode(&spell)?,
                },
            })]);
            app.update();
            if revision == 2 {
                assert_eq!(text(&mut app), "Unlocked spell: Light Healing");
                let mut owner = app.world_mut().non_send_mut::<HostOwner>();
                assert!(owner.settings.manual_capture_requested());
                owner.settings.cancel_screenshot();
            } else {
                assert!(
                    !app.world()
                        .non_send::<HostOwner>()
                        .settings
                        .manual_capture_requested()
                );
                advance(&mut app, 3700);
                assert!(text(&mut app).is_empty());
            }
        }
        Ok(())
    }

    #[test]
    fn confirmed_quest_completion_reaches_banner() -> Result {
        use oteryn_client_runtime::quest_log::{
            QuestListEntry, QuestLog, QuestLogView, QuestState,
        };
        let (mut app, outbox) = app()?;
        outbox.bevy_journal_quest_state(QuestState {
            selected: true,
            revision: Some(0),
            list: vec![QuestListEntry {
                quest_index: 1,
                completed: false,
            }],
            ..default()
        });
        outbox.push(vec![SessionEvent::QuestLog(AppliedDelta {
            server_sequence: 1,
            base_revision: 0,
            new_revision: 1,
            value: QuestLog {
                map_marks: vec![],
                tracked: vec![],
                view: Some(QuestLogView::List(vec![QuestListEntry {
                    quest_index: 1,
                    completed: true,
                }])),
            },
        })]);
        app.update();
        assert_eq!(
            app.world_mut()
                .query_filtered::<&Text, With<Banner>>()
                .single(app.world())?
                .0,
            "Quest completed: Quest 1"
        );
        Ok(())
    }
    pub(super) fn send(outbox: &crate::play::Outbox, count: u32) {
        outbox.push(vec![SessionEvent::AchievementEarned(AppliedDelta {
            server_sequence: count.into(),
            base_revision: (count - 1).into(),
            new_revision: count.into(),
            value: AchievementEarned {
                key: format!("achievement/{count}"),
                name: format!("Earned {count}"),
                watermark: AchievementWatermark {
                    fact_count: count,
                    total_points: count,
                },
            },
        })]);
    }
    pub(super) fn advance(app: &mut App, millis: u64) {
        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(std::time::Duration::from_millis(millis));
        app.update();
    }
    pub(super) fn text(app: &mut App) -> String {
        app.world_mut()
            .query_filtered::<&Text, With<Banner>>()
            .iter(app.world())
            .map(|t| t.0.clone())
            .collect()
    }
    fn alpha(app: &mut App) -> f32 {
        app.world_mut()
            .query_filtered::<&TextColor, With<Banner>>()
            .iter(app.world())
            .map(|t| t.0.alpha())
            .sum()
    }
    #[test]
    fn banner_queue_fifo() -> Result {
        let (mut app, outbox) = app()?;
        for n in 1..=40 {
            send(&outbox, n);
        }
        app.update();
        for n in 1..=40 {
            assert_eq!(
                text(&mut app),
                oteryn_client_ui::achievement_notices::advancement_text(&format!("Earned {n}"))
            );
            advance(&mut app, 3700);
        }
        assert!(text(&mut app).is_empty());
        Ok(())
    }
    #[test]
    fn banner_fade_timeline() -> Result {
        let (mut app, outbox) = app()?;
        send(&outbox, 1);
        app.update();
        assert_eq!(alpha(&mut app), 0.);
        advance(&mut app, 200);
        assert_eq!(alpha(&mut app), 0.5);
        advance(&mut app, 200);
        assert_eq!(alpha(&mut app), 1.);
        advance(&mut app, 3000);
        assert_eq!(alpha(&mut app), 1.);
        advance(&mut app, 150);
        assert!((alpha(&mut app) - 0.5).abs() < 0.001);
        advance(&mut app, 150);
        assert!(text(&mut app).is_empty());
        Ok(())
    }
    #[test]
    fn banner_click_advances() -> Result {
        let (mut app, outbox) = app()?;
        send(&outbox, 1);
        send(&outbox, 2);
        app.update();
        let entity = app
            .world_mut()
            .query_filtered::<Entity, With<Banner>>()
            .single(app.world())?;
        assert_ne!(app.world().get::<Pickable>(entity), Some(&Pickable::IGNORE));
        app.world_mut().trigger(Activate { entity });
        app.update();
        assert!(text(&mut app).contains("Earned 2"));
        assert_eq!(alpha(&mut app), 0.);
        Ok(())
    }
    #[test]
    fn banner_achievement_feed_once_and_session_cleanup() -> Result {
        let (mut app, outbox) = app()?;
        send(&outbox, 1);
        app.update();
        app.update();
        assert!(text(&mut app).contains("Earned 1"));
        advance(&mut app, 3700);
        assert!(text(&mut app).is_empty());
        send(&outbox, 2);
        app.update();
        app.world_mut().non_send_mut::<HostOwner>().close();
        app.update();
        assert!(text(&mut app).is_empty());
        Ok(())
    }

    #[test]
    fn banner_and_notice_queue_expires_transients_without_reconnect_duplicates() -> Result {
        // audit row L12-197
        let (mut app, outbox) = app()?;
        send(&outbox, 1);
        send(&outbox, 2);
        app.update();
        assert!(text(&mut app).contains("Earned 1"));
        advance(&mut app, 3700);
        assert!(text(&mut app).contains("Earned 2"));
        app.world_mut().non_send_mut::<HostOwner>().close();
        app.update();
        assert!(
            text(&mut app).is_empty(),
            "disconnect clears transient queue"
        );
        let queue = app.world().resource::<Queue>();
        assert!(queue.current.is_none() && queue.pending.is_empty());
        Ok(())
    }

    #[test]
    // DEFECT L13-314: expected Promotion, death, and weekly frames retain typed subtype and queue by accepted arrival; this test pins the observed behaviour and must be inverted when the defect is fixed.
    fn typed_banners_retain_subtype_and_queue_in_accepted_arrival_order_once_observed_defect_l13_314()
    -> Result {
        // audit row L13-314
        let (mut app, outbox) = app()?;
        // The current client exposes only the generic achievement frame to this queue. Drive the
        // real reducer in reordered accepted-arrival order and pin that observed lack of subtype.
        for value in [3, 1, 2] {
            send(&outbox, value);
        }
        app.update();
        for value in [3, 1, 2] {
            assert!(text(&mut app).contains(&format!("Earned {value}")));
            advance(&mut app, 3700);
        }
        assert!(text(&mut app).is_empty());
        Ok(())
    }

    #[test]
    // DEFECT L13-315: expected Owned-gallery refresh recovers the typed unlock with correct artwork and at most one capture; this test pins the observed behaviour and must be inverted when the defect is fixed.
    fn cosmetic_unlocks_converge_with_owned_gallery_after_dropped_banner_observed_defect_l13_315()
    -> Result {
        // audit row L13-315
        use oteryn_client_runtime::appearance::{Catalogue, Context};
        let (mut app, outbox) = app()?;
        outbox.bevy_outfit_test_panel(oteryn_client_ui::appearance::Panel {
            selected: true,
            ..default()
        });
        let catalogue = |revision, mounts| Catalogue {
            context: Context {
                content_generation: [1; 32],
                cosmetics_digest: [2; 32],
            },
            root_revision: revision,
            selected: None,
            palette: vec![[0; 3]],
            outfits: vec![],
            mounts,
        };
        // Initial owned-gallery state followed by the refresh whose first banner was lost.
        for (sequence, value) in [
            (1, catalogue(1, vec![])),
            (2, catalogue(2, vec!["horse".into()])),
        ] {
            outbox.push(vec![SessionEvent::Appearance(AppliedDelta {
                server_sequence: sequence,
                base_revision: sequence - 1,
                new_revision: sequence,
                value: oteryn_session::AppearanceUpdate::Catalogue(value),
            })]);
        }
        // Simulate loss at the actual banner handoff while preserving the owned-gallery reducer.
        let owner = app.world().non_send::<HostOwner>();
        let play = owner.play.as_ref().ok_or("play")?;
        assert_eq!(play.link.take_achievement_banners().len(), 1);
        app.update();
        // Observed defect: gallery refresh does not recover the dropped typed unlock banner.
        assert!(text(&mut app).is_empty());
        Ok(())
    }

    #[test]
    // DEFECT L13-320: expected XP to stay at 25 and each crossed threshold to produce a notice.
    fn weapon_proficiency_reordering_retains_highest_threshold_and_notices_once_observed_defect_l13_320()
    -> Result {
        // audit row L13-320
        use crate::combat_input::PlayCommand;
        use oteryn_client_runtime::{
            raw_feature::{CommandStatus, GatedCommandResult},
            weapon_proficiency::{
                COMMAND_TYPE_PROFICIENCY_CATALOGUE, ProficiencyCatalogueEntry,
                ProficiencyCatalogueLevel, ProficiencyCataloguePage,
            },
        };
        let (mut app, _) = app()?;
        let (link, mut commands, outbox) = play_channel();
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .play
            .as_mut()
            .ok_or("play")?
            .link = link;
        outbox.achievement_notices_select_for_test();
        outbox.bevy_proficiency_initialize();
        let frame =
            |sequence: u64,
             experience: u32|
             -> std::result::Result<GatedCommandResult, Box<dyn std::error::Error>> {
                let page = ProficiencyCataloguePage {
                    offset: 0,
                    total: 1,
                    entries: vec![ProficiencyCatalogueEntry {
                        definition: 1,
                        weapon: "oteryn:item.sword".into(),
                        name: "Sword".into(),
                        experience,
                        thresholds: [10, 20, 30, 40, 50, 60, 70, 80, 90],
                        levels: vec![
                            ProficiencyCatalogueLevel {
                                selected: None,
                                perks: vec!["Damage: 1".into()],
                            };
                            7
                        ],
                    }],
                };
                Ok(GatedCommandResult {
                    command_id: sequence,
                    server_sequence: sequence,
                    status: CommandStatus::Accepted,
                    payload: page.encode().ok_or("proficiency frame")?,
                })
            };
        for (sequence, experience) in [(1, 5), (3, 25), (2, 15)] {
            let owner = app.world().non_send::<HostOwner>();
            let link = &owner.play.as_ref().ok_or("play")?.link;
            link.weapon_proficiency_request(
                oteryn_client_ui::weapon_proficiency::Intent::Catalogue,
            );
            assert!(
                matches!(commands.try_recv()?, PlayCommand::Feature(command) if command.kind == COMMAND_TYPE_PROFICIENCY_CATALOGUE)
            );
            outbox.bevy_proficiency_result(&frame(sequence, experience)?);
            let panel = link.weapon_proficiency_panel();
            assert_eq!(
                panel.catalogue.ok_or("catalogue")?.entries[0].experience,
                experience
            );
        }
        app.update();
        assert_eq!(text(&mut app), "Weapon proficiency improved: Sword");
        advance(&mut app, 3700);
        assert!(text(&mut app).is_empty());
        Ok(())
    }
}

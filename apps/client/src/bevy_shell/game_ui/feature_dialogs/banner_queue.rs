//! Session-local FIFO for confirmed progression and unlock banners.
use super::*;
use oteryn_client_runtime::character_info_panel::CharacterTitle;
use oteryn_client_ui::task_board::{creature_name, task_board::full};
use std::{
    collections::{BTreeSet, VecDeque},
    time::Duration,
};

// OTClient infobanner.lua: FADE_IN_MS, DEFAULT_HOLD_MS and FADE_OUT_MS.
const FADE_IN: Duration = Duration::from_millis(400);
const HOLD: Duration = Duration::from_millis(3000);
const FADE_OUT: Duration = Duration::from_millis(300);
const TITLE_REFRESH: Duration = Duration::from_secs(10);

#[derive(Component)]
struct Banner;
#[derive(Resource, Default)]
struct Queue {
    generation: Option<u64>,
    message_namespace: u64,
    leader_kill_sequence: Option<u64>,
    learned_spells: Option<BTreeSet<u32>>,
    earned_titles: Option<Vec<CharacterTitle>>,
    next_title_refresh: Option<Duration>,
    task_board: Option<full::Reply>,
    pending: VecDeque<String>,
    current: Option<(String, Duration)>,
}
impl Queue {
    fn observe_titles(&mut self, earned: Vec<CharacterTitle>, notices: &mut VecDeque<String>) {
        if let Some(previous) = &self.earned_titles {
            for title in earned.iter().filter(|title| !previous.contains(title)) {
                notices.push_back(format!(
                    "{} {}",
                    oteryn_client_ui::localization::tr("Unlocked title:"),
                    title.name()
                ));
            }
        }
        self.earned_titles = Some(earned);
    }

    fn observe_tasks(&mut self, board: full::Reply, notices: &mut VecDeque<String>) {
        if let Some(previous) = self.task_board.replace(board)
            && let Some(board) = &self.task_board
            && previous.period == board.period
        {
            let (before, after) = (&previous.bounty, &board.bounty);
            if before.state == 2
                && after.state == 3
                && before.active == after.active
                && let Some(task) = &after.active
            {
                notices.push_back(format!(
                    "{} {}",
                    oteryn_client_ui::localization::tr("Bounty task completed:"),
                    creature_name(&task.race),
                ));
            }
            if previous.weekly.started && board.weekly.started {
                for (before, after) in previous.weekly.kills.iter().zip(&board.weekly.kills) {
                    if !after.race.is_empty()
                        && before.race == after.race
                        && before.required == after.required
                        && before.current < before.required
                        && after.current >= after.required
                    {
                        notices.push_back(format!(
                            "{} {}",
                            oteryn_client_ui::localization::tr("Weekly task completed:"),
                            creature_name(&after.race),
                        ));
                    }
                }
            }
        }
    }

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
        let existing_notices = notices.len();
        let titles = play.link.character_info_panel();
        if titles.selected {
            let now = time.elapsed();
            if let Some(titles) = titles.own_titles {
                queue.observe_titles(titles.earned, &mut notices);
                queue.next_title_refresh.get_or_insert(now + TITLE_REFRESH);
            }
            if !titles.pending
                && queue.next_title_refresh.is_none_or(|next| now >= next)
                && !play.view.gameplay_input_blocked(&play.link)
            {
                play.link.request_own_character_title();
                queue.next_title_refresh = Some(now + TITLE_REFRESH);
            }
        }
        if let Some(board) = play
            .link
            .task_board_panel()
            .weekly
            .filter(|board| board.refusal == 0)
        {
            queue.observe_tasks(board, &mut notices);
        }
        if queue.message_namespace != namespace {
            queue.message_namespace = namespace;
            queue.leader_kill_sequence = None;
        }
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
                notices.push_back(format!(
                    "Echo Warden Killed — {name}. You received {charm_points} Charm Points."
                ));
                queue.leader_kill_sequence = Some(notice.server_sequence);
            }
        }
        let spells = play.link.spell_catalog_panel();
        if spells.selected {
            let initial_catalogue = queue.learned_spells.is_none();
            let learned = queue.learned_spells.get_or_insert_default();
            for spell in spells.catalog.entries() {
                if spell.learned && learned.insert(spell.cast_index) && !initial_catalogue {
                    notices.push_back(format!("Unlocked spell: {}", spell.name));
                }
            }
        } else {
            queue.learned_spells = None;
        }
        let preferences = &owner.settings.preferences.screenshots;
        if notices.len() > existing_notices
            && preferences.on_achievement
            && !preferences.automatic_disabled
        {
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
        let (app, outbox, _) = app_with_commands()?;
        Ok((app, outbox))
    }

    type Fixture = (
        App,
        crate::play::Outbox,
        tokio::sync::mpsc::UnboundedReceiver<crate::combat_input::PlayCommand>,
    );

    fn app_with_commands() -> std::result::Result<Fixture, Box<dyn std::error::Error>> {
        let mut owner = HostOwner::new(None)?;
        let (link, commands, outbox) = play_channel();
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
        Ok((app, outbox, commands))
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
                matches!(outbox.fixture_feature_command(commands.try_recv()?), Some(command) if command.kind == COMMAND_TYPE_PROFICIENCY_CATALOGUE)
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

    #[test]
    fn audit_lane02_new_earned_title_reaches_banner_and_capture() -> Result {
        use crate::combat_input::PlayCommand;
        use oteryn_client_runtime::{
            character_info_panel::CharacterTitle,
            raw_feature::{CommandStatus, GatedCommandResult},
        };
        let (mut app, outbox, mut commands) = app_with_commands()?;
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .settings
            .preferences
            .screenshots
            .on_achievement = true;
        outbox.bevy_character_info_selected();
        let [initial, unlocked, ..] = CharacterTitle::ALL;
        for (sequence, titles) in [
            (1, vec![initial]),
            (2, vec![initial, unlocked]),
            (3, vec![initial, unlocked]),
        ] {
            let owner = app.world().non_send::<HostOwner>();
            owner
                .play
                .as_ref()
                .ok_or("play")?
                .link
                .request_own_character_title();
            let PlayCommand::Feature(query) = commands.try_recv()? else {
                return Err("self query missing".into());
            };
            let mut payload = vec![0; 69];
            payload.push(u8::try_from(titles.len())?);
            payload.extend(titles.iter().map(|title| title.id()));
            payload.push(0);
            outbox.bevy_properties_result(
                &query,
                &GatedCommandResult {
                    command_id: sequence,
                    server_sequence: sequence,
                    status: CommandStatus::Accepted,
                    payload,
                },
            );
            app.update();
            if sequence == 1 {
                assert!(text(&mut app).is_empty());
            }
        }
        assert_eq!(
            text(&mut app),
            format!("Unlocked title: {}", unlocked.name())
        );
        assert!(
            app.world()
                .non_send::<HostOwner>()
                .settings
                .manual_capture_requested()
        );
        advance(&mut app, 3700);
        assert!(text(&mut app).is_empty());
        Ok(())
    }

    #[test]
    fn title_earned_before_opening_catalogue_reaches_banner_and_capture() -> Result {
        use crate::combat_input::PlayCommand;
        use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};

        let (mut app, outbox, mut commands) = app_with_commands()?;
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .settings
            .preferences
            .screenshots
            .on_achievement = true;
        outbox.bevy_character_info_selected();
        let [initial, unlocked, ..] = CharacterTitle::ALL;
        for (sequence, titles) in [(1, vec![initial]), (2, vec![initial, unlocked])] {
            advance(&mut app, 10_000);
            let Ok(PlayCommand::Feature(query)) = commands.try_recv() else {
                return Err("play must refresh own titles without opening the catalogue".into());
            };
            let mut payload = vec![0; 69];
            payload.push(u8::try_from(titles.len())?);
            payload.extend(titles.iter().map(|title| title.id()));
            payload.push(0);
            outbox.bevy_properties_result(
                &query,
                &GatedCommandResult {
                    command_id: sequence,
                    server_sequence: sequence,
                    status: CommandStatus::Accepted,
                    payload,
                },
            );
            app.update();
            if sequence == 1 {
                assert!(text(&mut app).is_empty());
            }
        }
        assert_eq!(
            text(&mut app),
            format!("Unlocked title: {}", unlocked.name())
        );
        assert!(
            app.world()
                .non_send::<HostOwner>()
                .settings
                .manual_capture_requested()
        );
        Ok(())
    }

    fn task_reply() -> oteryn_session::task_board::full::Reply {
        use oteryn_session::task_board::full::*;
        Reply {
            refusal: 0,
            period: 1,
            points: 0,
            bounty_points: 0,
            soulseals: 0,
            weekly: Weekly {
                started: true,
                difficulty: 1,
                expanded: false,
                multiplier: 1,
                kill_experience: 0,
                delivery_experience: 0,
                pending_points: 0,
                pending_soulseals: 0,
                kills: vec![KillTask {
                    race: "oteryn:creature.rat".into(),
                    required: 10,
                    current: 9,
                }],
                deliveries: vec![],
            },
            weekly_results: None,
            bounty: Bounty {
                elite: false,
                state: 2,
                difficulty: 1,
                selected: 1,
                current: 9,
                rerolls: 0,
                daily_reroll_at: 0,
                daily_bounty_claimed_for_committed_reset: false,
                offers: vec![],
                active: Some(BountyOffer {
                    elite: false,
                    dust: 0,
                    race: "oteryn:creature.rat".into(),
                    required: 10,
                    experience: 0,
                    points: 0,
                    grade: 0,
                }),
                lists: vec![],
            },
            talisman: [TalismanPath::default(); 4],
            shop: vec![],
        }
    }

    fn publish_task_reply(
        app: &mut App,
        outbox: &crate::play::Outbox,
        commands: &mut tokio::sync::mpsc::UnboundedReceiver<crate::combat_input::PlayCommand>,
        reply: &oteryn_session::task_board::full::Reply,
        sequence: u64,
    ) -> Result {
        use crate::combat_input::PlayCommand;
        use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
        let owner = app.world().non_send::<HostOwner>();
        owner
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .task_board_full_request(oteryn_client_ui::task_board::FullIntent::Refresh);
        assert!(matches!(commands.try_recv()?, PlayCommand::Feature(_)));
        outbox.bevy_task_board_full_result(&GatedCommandResult {
            command_id: sequence,
            server_sequence: sequence,
            status: CommandStatus::Accepted,
            payload: oteryn_session::task_board::full::encode_reply(reply)
                .map_err(|e| format!("{e:?}"))?,
        });
        app.update();
        Ok(())
    }

    #[test]
    fn audit_lane02_bounty_completion_reaches_banner_and_capture() -> Result {
        let (mut app, outbox, mut commands) = app_with_commands()?;
        outbox.bevy_task_board_fixture(oteryn_client_ui::task_board::TaskBoardPanel {
            selected: true,
            ..Default::default()
        });
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .settings
            .preferences
            .screenshots
            .on_achievement = true;
        let mut reply = task_reply();
        publish_task_reply(&mut app, &outbox, &mut commands, &reply, 1)?;
        assert!(text(&mut app).is_empty());
        reply.bounty.state = 3;
        reply.bounty.current = 10;
        for sequence in [2, 3] {
            publish_task_reply(&mut app, &outbox, &mut commands, &reply, sequence)?;
        }
        assert_eq!(text(&mut app), "Bounty task completed: rat");
        assert!(
            app.world()
                .non_send::<HostOwner>()
                .settings
                .manual_capture_requested()
        );
        advance(&mut app, 3700);
        assert!(text(&mut app).is_empty());
        Ok(())
    }

    #[test]
    fn audit_lane02_specific_weekly_task_reaches_banner_and_capture() -> Result {
        let (mut app, outbox, mut commands) = app_with_commands()?;
        outbox.bevy_task_board_fixture(oteryn_client_ui::task_board::TaskBoardPanel {
            selected: true,
            ..Default::default()
        });
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .settings
            .preferences
            .screenshots
            .on_achievement = true;
        let mut reply = task_reply();
        publish_task_reply(&mut app, &outbox, &mut commands, &reply, 1)?;
        assert!(text(&mut app).is_empty());
        reply.weekly.kills[0].current = 10;
        for sequence in [2, 3] {
            publish_task_reply(&mut app, &outbox, &mut commands, &reply, sequence)?;
        }
        assert_eq!(text(&mut app), "Weekly task completed: rat");
        assert!(
            app.world()
                .non_send::<HostOwner>()
                .settings
                .manual_capture_requested()
        );
        advance(&mut app, 3700);
        assert!(text(&mut app).is_empty());
        Ok(())
    }
}

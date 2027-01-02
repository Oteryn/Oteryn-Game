use super::*;
use crate::play::{PlayView, play_channel};
use oteryn_renderer::TileCoord;
use oteryn_session::{
    AppliedDelta, SessionEvent,
    achievement_notices::{AchievementEarned, AchievementWatermark},
};
pub(super) type Result = std::result::Result<(), Box<dyn std::error::Error>>;

pub(super) fn app() -> std::result::Result<(App, crate::play::Outbox), Box<dyn std::error::Error>> {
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
        .add_systems(Update, (feed, paper::project).chain());
    paper::spawn(&mut app.world_mut().commands(), Handle::default(), None);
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
    assert_eq!(text(&mut app), "You have unlocked 'horse'");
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
            advance(&mut app, SHOWN);
            assert!(text(&mut app).is_empty());
        }
    }
    Ok(())
}

#[test]
fn confirmed_quest_completion_reaches_banner() -> Result {
    use oteryn_client_runtime::quest_log::{QuestListEntry, QuestLog, QuestLogView, QuestState};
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
    assert_eq!(text(&mut app), "Quest completed: Quest 1");
    advance(&mut app, 90);
    assert_eq!(mark(&mut app).as_deref(), Some("control-quest-log"));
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
/// How long one banner takes, with the paper that rolls open and up.
pub(super) const SHOWN: u64 = 4420;
/// The title and the words of the banner, as "title: words".
pub(super) fn text(app: &mut App) -> String {
    let world = app.world_mut();
    let mut texts = world.query::<(&Text, Has<paper::Title>, Has<paper::Words>)>();
    let mut of = |title: bool| {
        texts
            .iter(world)
            .find(|(_, is_title, words)| if title { *is_title } else { *words })
            .map(|(text, ..)| text.0.clone())
            .unwrap_or_default()
    };
    [of(true), of(false)]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(": ")
}
/// The picture beside the words, while it is in view.
pub(super) fn mark(app: &mut App) -> Option<String> {
    let world = app.world_mut();
    world
        .query_filtered::<(&crate::bevy_shell::game_ui::art::ArtSlot, &Visibility), With<paper::Mark>>()
        .iter(world)
        .find(|(_, visibility)| **visibility != Visibility::Hidden)
        .map(|(slot, _)| slot.key.clone())
}
pub(super) fn alpha(app: &mut App) -> f32 {
    app.world_mut()
        .query_filtered::<&TextColor, With<paper::Title>>()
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
            format!("New Achievement: You have earned 'Earned {n}'")
        );
        advance(&mut app, SHOWN);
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
    advance(&mut app, 360);
    assert_eq!(alpha(&mut app), 0., "the paper is open, the words come now");
    advance(&mut app, 200);
    assert_eq!(alpha(&mut app), 0.5);
    advance(&mut app, 200);
    assert_eq!(alpha(&mut app), 1.);
    advance(&mut app, 3000);
    assert_eq!(alpha(&mut app), 1.);
    advance(&mut app, 150);
    assert!((alpha(&mut app) - 0.5).abs() < 0.001);
    advance(&mut app, 150);
    assert_eq!(alpha(&mut app), 0., "the paper rolls up without words");
    assert!(!text(&mut app).is_empty());
    advance(&mut app, 360);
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
    advance(&mut app, SHOWN);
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
    advance(&mut app, SHOWN);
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
        advance(&mut app, SHOWN);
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
    let frame = |sequence: u64,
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
        link.weapon_proficiency_request(oteryn_client_ui::weapon_proficiency::Intent::Catalogue);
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
    advance(&mut app, SHOWN);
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
        format!("Title Gained: You have earned '{}'", unlocked.name())
    );
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .settings
            .manual_capture_requested()
    );
    advance(&mut app, SHOWN);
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
        format!("Title Gained: You have earned '{}'", unlocked.name())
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
    advance(&mut app, SHOWN);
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
    advance(&mut app, SHOWN);
    assert!(text(&mut app).is_empty());
    Ok(())
}

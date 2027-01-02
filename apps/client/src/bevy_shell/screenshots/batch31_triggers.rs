//! The automatic screenshots of a death, an achievement, a boss reward and a player kill, each
//! from the server's frame to the file.
use super::tests::{TestResult, app, frame, wait_for_writes};
use super::*;
use crate::{
    bevy_shell::{click_harness::scenario, game_ui::live_client_tests::Server},
    play::{PlayLink, screenshot::TestDir},
};
use oteryn_client_ui::boss_rewards::Intent;
use oteryn_session::{
    ActorVitals,
    achievement_notices::{
        AchievementEarned, AchievementWatermark, CAPABILITY_ACHIEVEMENT_NOTICES_V1,
        DELTA_TYPE_ACHIEVEMENT_EARNED_V1, SNAPSHOT_TYPE_ACHIEVEMENT_NOTICES_V1,
        STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES, encode_achievement_earned,
    },
    boss_rewards::{
        BossRewardStatus, CAPABILITY_BOSS_REWARDS_V1, COMMAND_TYPE_BOSS_REWARD_COLLECT_ALL,
        CollectAllRequest, CollectReply, encode_collect_all_request, encode_collect_reply,
    },
    character_info::PageRequest,
    cyclopedia_character::kill_credits::{
        COMMAND_TYPE_PLAYER_KILL_CREDITS, PlayerKillCredit, encode_reply, encode_request,
    },
    death_protection::{CAPABILITY_COMBAT_OCCURRENCES_V1, COMMAND_TYPE_DEATH_PROTECTION_QUERY},
    test_support::wire::{DomainSnapshot, actor_spell, item_view},
};
use std::time::{Duration, Instant};

type Fault = Box<dyn std::error::Error>;

fn fault(error: impl std::fmt::Debug) -> Fault {
    format!("{error:?}").into()
}

fn link(app: &App) -> Option<&PlayLink> {
    let owner = app.world().non_send::<HostOwner>();
    owner.play.as_ref().map(|play| &play.link)
}

fn until(app: &mut App, what: &str, done: impl Fn(&PlayLink) -> bool) -> TestResult {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !link(app).is_some_and(&done) {
        if Instant::now() >= deadline {
            return Err(format!("{what} did not come").into());
        }
        app.update();
        std::thread::yield_now();
    }
    // The frame that sees the change, and one more.
    app.update();
    app.update();
    Ok(())
}

fn asked(app: &mut App) -> Vec<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<Entity, With<Screenshot>>()
        .iter(world)
        .collect()
}

/// The client of one event with only its own option on, and the folder of its screenshots.
struct Case {
    folder: TestDir,
    app: App,
    server: Server,
}

impl Case {
    fn new(
        capabilities: &[u32],
        domains: &[DomainSnapshot<'_>],
        enable: impl FnOnce(&mut crate::play::ScreenshotPreferences),
    ) -> Result<Self, Fault> {
        let folder = TestDir::new()?;
        let (play, server) = Server::admit(capabilities, domains)?;
        let mut app = app(folder.path(), false)?;
        {
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            enable(&mut owner.settings.preferences.screenshots);
            owner.play = Some(play);
        }
        app.update();
        app.update();
        Ok(Self {
            folder,
            app,
            server,
        })
    }

    fn quiet(&mut self, what: &str) -> TestResult {
        if asked(&mut self.app).is_empty() {
            Ok(())
        } else {
            Err(format!("{what} asked for a screenshot").into())
        }
    }

    /// The renderer delivers the one picture that the event asked for. Later frames ask for no
    /// other one, and the folder holds one file.
    fn one_file(&mut self, what: &str) -> TestResult {
        let [entity] = asked(&mut self.app)[..] else {
            return Err(format!("{what} did not ask for one screenshot").into());
        };
        self.app.world_mut().trigger(ScreenshotCaptured {
            entity,
            image: frame(),
        });
        self.app.world_mut().despawn(entity);
        wait_for_writes(&mut self.app)?;
        for _ in 0..5 {
            self.app.update();
        }
        self.quiet("a frame after the event")?;
        let files = std::fs::read_dir(self.folder.path())?
            .map(|entry| std::fs::read(entry?.path()))
            .collect::<io::Result<Vec<_>>>()?;
        let [file] = files.as_slice() else {
            return Err(format!("{what} wrote {} files", files.len()).into());
        };
        crate::play::screenshot::saved_pixels(file).map_err(|error| format!("{what}: {error}"))?;
        Ok(())
    }
}

fn vitals(health: u32) -> Result<Vec<u8>, Fault> {
    actor_spell::encode_actor_vitals(&ActorVitals {
        health,
        max_health: 200,
        mana: 40,
        max_mana: 40,
        ..default()
    })
    .map_err(fault)
}

/// The game server's vitals delta after the last blow.
#[test]
fn a_death_writes_one_screenshot() -> TestResult {
    scenario(|| {
        let full = vitals(200)?;
        let inventory =
            item_view::encode_character_inventory(&item_view::CharacterInventory::default())
                .map_err(fault)?;
        let container = item_view::encode_open_container(&item_view::OpenContainer::default())
            .map_err(fault)?;
        let domains =
            [(3, &full), (9, &inventory), (11, &container)].map(|(domain_id, payload)| {
                DomainSnapshot {
                    domain_id,
                    revision: 1,
                    snapshot_type: 1,
                    payload,
                }
            });
        let mut case = Case::new(&[4, 6, 15], &domains, |options| options.on_death = true)?;
        case.quiet("the full health")?;
        case.server.push(
            actor_spell::STATE_DOMAIN_ACTOR_VITALS,
            1,
            actor_spell::DELTA_TYPE_ACTOR_VITALS_V1,
            &vitals(0)?,
        )?;
        until(&mut case.app, "the death", |link| {
            link.screenshot_facts().deaths == 1
        })?;
        case.one_file("the death")
    })
}

/// The account's achievement delta after its commit.
#[test]
fn an_achievement_writes_one_screenshot() -> TestResult {
    scenario(|| {
        let mut case = Case::new(
            &[6, CAPABILITY_ACHIEVEMENT_NOTICES_V1],
            &[DomainSnapshot {
                domain_id: STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES,
                revision: 0,
                snapshot_type: SNAPSHOT_TYPE_ACHIEVEMENT_NOTICES_V1,
                payload: &[],
            }],
            |options| options.on_achievement = true,
        )?;
        let earned = |link: &PlayLink| link.screenshot_facts().achievement;
        until(&mut case.app, "the first count", |link| {
            earned(link) == Some(0)
        })?;
        case.quiet("the first count")?;
        let delta = encode_achievement_earned(&AchievementEarned {
            key: "oteryn:achievement/first".into(),
            name: "First Steps".into(),
            watermark: AchievementWatermark {
                fact_count: 1,
                total_points: 1,
            },
        })
        .map_err(fault)?;
        case.server.push(
            STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES,
            0,
            DELTA_TYPE_ACHIEVEMENT_EARNED_V1,
            &delta,
        )?;
        until(&mut case.app, "the achievement", |link| {
            earned(link) == Some(1)
        })?;
        case.one_file("the achievement")
    })
}

/// The answers of the game server to "Collect all" at the reward chest.
#[test]
fn a_collected_boss_reward_writes_one_screenshot_and_an_empty_chest_none() -> TestResult {
    scenario(|| {
        let mut case = Case::new(&[4, 6, 117, CAPABILITY_BOSS_REWARDS_V1], &[], |options| {
            options.reward_chest = true;
        })?;
        until(&mut case.app, "the session", |link| {
            link.boss_rewards_panel().selected
        })?;
        let request =
            encode_collect_all_request(&CollectAllRequest { death: None }).map_err(fault)?;
        for (id, status, moved) in [
            (1, BossRewardStatus::Empty, 0),
            (2, BossRewardStatus::Ok, 3),
        ] {
            link(&case.app)
                .ok_or("play")?
                .boss_rewards_request(Intent::CollectAll);
            case.server
                .command(id, COMMAND_TYPE_BOSS_REWARD_COLLECT_ALL, &request)?;
            let reply = encode_collect_reply(&CollectReply {
                status,
                moved,
                remaining: 0,
            })
            .map_err(fault)?;
            case.server.accept(id, &reply)?;
            until(&mut case.app, "the answer of the chest", |link| {
                !link.boss_rewards_panel().pending
            })?;
            if moved == 0 {
                case.quiet("the empty chest")?;
            }
        }
        case.one_file("the reward")
    })
}

fn credit(id: u8, at_unix_ms: i64) -> PlayerKillCredit {
    PlayerKillCredit {
        occurrence: [id, 7, 7, 7, 7, 7, 0x70, 7, 0x80, 7, 7, 7, 7, 7, 7, 7],
        victim: [9; 16],
        at_unix_ms,
        final_blow: true,
    }
}

/// The client asks for its kill credits every five seconds; an old credit is no new kill.
#[test]
fn a_player_kill_writes_one_screenshot_and_an_old_credit_none() -> TestResult {
    scenario(|| {
        let mut case = Case::new(
            &[6, 199, 382, CAPABILITY_COMBAT_OCCURRENCES_V1],
            &[],
            |options| options.on_player_kill = true,
        )?;
        let old = credit(1, 1_700_000_000_000);
        let new = credit(2, 1_700_000_060_000);
        // Capability 382 asks once for the protection of the last death; there is none.
        case.server
            .command(1, COMMAND_TYPE_DEATH_PROTECTION_QUERY, &[])?;
        case.server.accept(1, &[0])?;
        for (id, rows) in [(2, vec![old]), (3, vec![new, old]), (4, vec![new, old])] {
            until(&mut case.app, "the question for the kills", |link| {
                link.cyclopedia_character_panel().pending
            })?;
            let page = PageRequest::new(0, 20).ok_or("page")?;
            case.server
                .command(id, COMMAND_TYPE_PLAYER_KILL_CREDITS, &encode_request(page))?;
            case.server
                .accept(id, &encode_reply(&rows).ok_or("credits")?)?;
            until(&mut case.app, "the kills", |link| {
                !link.cyclopedia_character_panel().pending
            })?;
            if id == 3 {
                case.one_file("the kill")?;
            } else {
                case.quiet("an old credit")?;
            }
            let mut clock = case.app.world_mut().resource_mut::<Time<Real>>();
            let now = clock.last_update().ok_or("clock")?;
            clock.update_with_instant(now + Duration::from_secs(6));
        }
        Ok(())
    })
}

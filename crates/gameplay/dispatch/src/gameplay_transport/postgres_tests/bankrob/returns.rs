use super::*;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::{
    ChannelId, MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements,
};
use crate::gameplay_transport::connection::{AdmittedSession, FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::npc_command::NpcTalkOutcome;
use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::sync::Arc;

pub(super) const BOARD: &str = "oteryn:item.tibia.i19236";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Case {
    Announcements,
    DisplacedGreeting,
    Rewards,
    Fifth,
    LostAck,
    Second,
    Synchronized,
    Stale,
    PayoutFailure,
    ThawingActive,
    ThawingInactive,
    ThawingStale,
}

impl Case {
    pub(super) fn uses_board(self) -> bool {
        self == Self::Announcements || self.thawing().is_some()
    }

    pub(super) fn thawing(self) -> Option<(bool, bool)> {
        match self {
            Self::ThawingActive => Some((true, false)),
            Self::ThawingInactive => Some((false, false)),
            Self::ThawingStale => Some((true, true)),
            _ => None,
        }
    }

    pub(super) fn double_loot(self) -> bool {
        matches!(self, Self::Second | Self::Synchronized)
    }
}
macro_rules! case {
    ($name:ident, $case:ident) => {
        #[test]
        fn $name() -> TestResult {
            let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
                return Ok(());
            };
            super::super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |_| {
                let h = Harness::create_with_admission_seed(admin, "bankrob_return", false, false)
                    .await?;
                eprintln!(concat!("bankrob-marker: ", stringify!($name), " db ready"));
                let result = exercise(&h, Case::$case).await;
                h.cleanup().await?;
                result
            })
        }
    };
}

case!(bankrob_announcements_and_bank_suspension, Announcements);
case!(bankrob_greeting_cannot_reopen_after_displacement, DisplacedGreeting);
#[test]
fn bankrob_hand_in_rewards() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |_| {
        for case in [Case::Rewards, Case::Fifth] {
            let h =
                Harness::create_with_admission_seed(admin.clone(), "bankrob_rewards", false, false)
                    .await?;
            eprintln!("bankrob-marker: bankrob_hand_in_rewards db ready");
            let result = exercise(&h, case).await;
            h.cleanup().await?;
            result?;
        }
        Ok(())
    })
}
case!(bankrob_replay_after_lost_ack, LostAck);
case!(bankrob_second_hand_in, Second);
case!(bankrob_synchronized_distinct_bags, Synchronized);
case!(bankrob_stale_session, Stale);
case!(bankrob_failed_payout_rolls_back, PayoutFailure);

#[test]
fn thawing_active_day_announces_on_board_and_towncryer() -> TestResult {
    run_thawing(Case::ThawingActive)
}

#[test]
fn thawing_inactive_day_is_silent_on_board_and_towncryer() -> TestResult {
    run_thawing(Case::ThawingInactive)
}

#[test]
fn thawing_stale_epoch_is_refused_on_board_and_towncryer() -> TestResult {
    run_thawing(Case::ThawingStale)
}

fn run_thawing(case: Case) -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |_| {
        let h = Harness::create_with_admission_seed(admin, "thawing_announcement", false, false)
            .await?;
        let result = exercise(&h, case).await;
        h.cleanup().await?;
        result
    })
}

async fn exercise(h: &Harness, case: Case) -> TestResult {
    use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};
    let schedule = Schedule::parse(r#"{"events":[{"name":"double","startdate":"01/01/2030","enddate":"01/02/2030","ingame":{"lootrate":200}}]}"#).map_err(debug)?;
    let _clock = case
        .double_loot()
        .then(|| test_clock::set(schedule, 1_893_456_000));
    scenario(h, &bank_robbery::cities()?[0], false, Some(case)).await
}

pub(super) struct Bank {
    pub(super) runtime: tokio::sync::Mutex<ChannelRuntimeV1>,
    actor: ExactActorRef,
    admitted: AdmittedSession,
    naji: EntityRef,
    suzy: EntityRef,
    origin: MovementLocalPosition,
}

impl Bank {
    pub(super) fn new(
        scope: RuntimeScopeRefV1,
        pin: ChannelContentPin,
        mut admitted: AdmittedSession,
        origin: MovementLocalPosition,
    ) -> TestResult<Self> {
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            scope.world_id(),
            scope.channel_id().ok_or("channel")?,
            NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            16,
            pin,
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(admitted.game_session_id)
            .map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        admitted.runtime_actor = Some(actor);
        runtime
            .initialize_pinned_test_position(actor, origin)
            .map_err(debug)?;
        let keys = [
            "oteryn:npc.naji",
            "oteryn:npc.suzy",
            bank_robbery::TOWNCRYER,
        ];
        let npcs = keys
            .iter()
            .enumerate()
            .map(|(i, key)| {
                Ok(NpcPlacements {
                    key: (*key).into(),
                    placements: vec![NpcPlacement {
                        x: u16::try_from(origin.x + i32::try_from(i)? + 1)?,
                        y: u16::try_from(origin.y)?,
                        floor: i8::try_from(-origin.floor)?,
                        direction: MovementFacing::South,
                    }],
                })
            })
            .collect::<TestResult<Vec<_>>>()?;
        let placed = runtime
            .place_npcs(&NpcPlacementTable { npcs }, |_| true, true)
            .map_err(debug)?;
        let entity = |index: usize| EntityRef {
            identity: placed.actors[index].placement_identity(),
            generation: placed.actors[index].actor_local_generation(),
        };
        Ok(Self {
            runtime: tokio::sync::Mutex::new(runtime),
            actor,
            admitted,
            naji: entity(0),
            suzy: entity(1),
            origin,
        })
    }

    pub(super) fn install(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        session: GameSessionId,
    ) -> TestResult {
        use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
        use crate::gameplay_transport::npc_talk::NpcTalkBook;
        let catalogue = NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            npc_catalogue_preproduction_limits(),
        )
        .map_err(debug)?;
        let model = catalogue.service_model_for_project().map_err(debug)?;
        let mut talk = NpcTalkBook::from_model(&model);
        talk.bind_source_voices(&catalogue, &model, |text| {
            crate::chat::ChatText::parse(text)
                .ok()
                .map(|text| text.as_str().to_owned())
        })
        .map_err(debug)?;
        owner.states.chat.install_npc_talk(Arc::new(talk));
        owner
            .states
            .chat
            .admit(session, "Fixture Hero", owner.owner_now());
        owner.states.chat.set_npc_service(session);
        Ok(())
    }

    pub(super) async fn before_robbery(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        fence: CurrentCharacterItemFence,
    ) -> TestResult {
        assert_eq!(
            self.talk(owner, fence, self.naji, 10, "hi")
                .await
                .disposition,
            NpcIntentDisposition::Ok
        );
        let prompt = self
            .talk(owner, fence, self.naji, 11, "withdraw 1 gold")
            .await;
        assert!(line(&prompt).contains('?'), "{}", line(&prompt));
        let completed = self.talk(owner, fence, self.naji, 27, "yes").await;
        assert!(
            !completed.unknown && line(&completed).contains("enough gold"),
            "{}",
            line(&completed)
        );
        let fresh = self
            .talk(owner, fence, self.naji, 28, "withdraw 1 gold")
            .await;
        assert!(line(&fresh).contains('?'), "{}", line(&fresh));
        // Park a second accepted confirmation at the native Bank settlement boundary.
        // Its durable resume must recheck closure even though enqueue happened while open.
        use crate::durability::bank::BankNpcSource;
        let conversations = &owner.states.npc_conversations;
        let pending = conversations
            .take_bank(fence.game_session_id)
            .ok_or("withdraw prompt")?;
        let request = crate::gameplay_transport::npc_command::bank_request(
            &crate::gameplay_transport::bank_npc::BankNpcOperation::Withdraw(1),
            pending.coins.clone(),
            fence.game_session_id,
            26,
        )
        .ok_or("withdraw request")?;
        let source = BankNpcSource {
            command: CommandRef::new(fence.game_session_id, CommandId::new(26).map_err(debug)?),
            npc_identity: self.naji.identity,
            npc_key: "oteryn:npc.naji".into(),
            npc_generation: self.naji.generation,
            catalogue_revision: pending.catalogue_revision,
            prompt_generation: owner
                .states
                .chat
                .npc_conversation_generation(fence.game_session_id)
                .ok_or("prompt generation")?,
            recipient_name: None,
        };
        owner
            .root
            .enqueue_npc_bank(owner.character, owner.holder, fence, source, request)
            .await?;
        assert!(conversations.prompt_bank(fence.game_session_id, pending));
        Ok(())
    }

    pub(super) async fn exercise(
        &self,
        case: Case,
        owner: &mut ComposedFreshAdmission<'_, '_, '_>,
        fence: CurrentCharacterItemFence,
        h: &Harness,
        first_bag: [u8; 16],
        second_bag: Option<[u8; 16]>,
    ) -> TestResult {
        owner.clock_origin -= std::time::Duration::from_secs(2);
        if case == Case::Announcements {
            return self.announcements(owner, fence, h).await;
        }
        if case == Case::DisplacedGreeting {
            return self.displaced_greeting(owner, fence).await;
        }
        if case == Case::Fifth {
            seed_return_count(h, fence).await?;
        }
        if case == Case::PayoutFailure {
            full_backpack(h, first_bag).await?;
        }
        if case == Case::Synchronized {
            return self
                .synchronized(owner, fence, h, first_bag, second_bag.ok_or("second bag")?)
                .await;
        }
        let hi = self.talk(owner, fence, self.naji, 20, "hi").await;
        assert!(line(&hi).contains("what's that bag?"), "{}", line(&hi));
        if case == Case::Stale {
            sqlx::query("UPDATE game_durability_reconnect_sessions SET current_generation=current_generation+1
                        WHERE game_session_id=encode($1,'hex')::uuid")
                .bind(fence.game_session_id.as_bytes().as_slice()).execute(&h.pool).await?;
        }
        if case == Case::LostAck {
            owner
                .states
                .npc_conversations
                .fixture_lose_robbery_ack(fence.game_session_id, 21)?;
        }
        let yes = self.talk(owner, fence, self.naji, 21, "yes").await;
        match case {
            Case::Stale | Case::PayoutFailure => {
                assert!(!yes.unknown && !yes.inventory_changed, "{}", line(&yes));
                assert_eq!(return_facts(h, first_bag).await?, (2, 1, 0, 0, 0));
                return Ok(());
            }
            Case::LostAck => {
                assert!(yes.unknown, "{}", line(&yes));
                sqlx::query("ALTER TABLE game_bank_robbery_returns RENAME TO bankrob_test_returns")
                    .execute(&h.pool)
                    .await?;
                let unavailable = self.talk(owner, fence, self.naji, 21, "yes").await;
                sqlx::query("ALTER TABLE bankrob_test_returns RENAME TO game_bank_robbery_returns")
                    .execute(&h.pool)
                    .await?;
                assert!(unavailable.unknown);
                assert!(!unavailable.inventory_changed);
                let replay = owner
                    .resume_npc_bank(self.actor, command(fence, 21))
                    .await
                    .ok_or("return receipt replay")?;
                assert!(
                    replay.inventory_changed && line(&replay).contains("Good job"),
                    "{}",
                    line(&replay)
                );
                let mismatch = self.talk(owner, fence, self.naji, 21, "YES").await;
                assert_eq!(mismatch.disposition, NpcIntentDisposition::Rejected);
            }
            _ => assert!(
                yes.inventory_changed && line(&yes).contains("Good job"),
                "{}",
                line(&yes)
            ),
        }
        if case == Case::Fifth {
            let (count, goldhunter): (i64, bool) = sqlx::query_as("SELECT return_count,
                EXISTS(SELECT 1 FROM game_account_achievements WHERE achievement_key='oteryn:achievement/goldhunter')
                FROM game_bank_robbery_returns WHERE bag_id=encode($1,'hex')::uuid")
                .bind(first_bag.as_slice()).fetch_one(&h.pool).await?;
            assert_eq!((count, goldhunter), (5, true));
            assert_eq!(return_facts(h, first_bag).await?, (3, 2, 5, 10, 0));
            return Ok(());
        }
        assert_eq!(return_facts(h, first_bag).await?, (3, 2, 1, 10, 1));
        if case == Case::Second {
            owner.clock_origin -= std::time::Duration::from_secs(2);
            let again = self.talk(owner, fence, self.naji, 22, "yes").await;
            assert!(!again.inventory_changed, "{}", line(&again));
            let hi = self.talk(owner, fence, self.suzy, 23, "hi").await;
            assert!(line(&hi).contains("back in business"), "{}", line(&hi));
            let balance = self.talk(owner, fence, self.suzy, 25, "balance").await;
            assert!(
                line(&balance).contains("account balance"),
                "{}",
                line(&balance)
            );
            let read = owner
                .world_event(command(fence, 24))
                .await
                .ok_or("query outcome")?
                .map_err(|()| "event query rejected")?;
            let state = oteryn_protocol_oteryn::world_event::decode_world_event_state(&read)
                .map_err(debug)?;
            assert!(!state.announcement.contains(bank_robbery::BOARD_LINE));
            assert_eq!(return_facts(h, first_bag).await?, (3, 2, 1, 10, 1));
        }
        if case == Case::Rewards {
            sqlx::query("UPDATE game_bank_robbery_occurrences SET boot_ms=boot_ms-3600000")
                .execute(&h.pool)
                .await?;
            assert!(
                bank_robbery::with_test_roll(
                    "carlin",
                    h.root.poll_bank_robbery(
                        owner.character,
                        &h.node,
                        fence.runtime_scope,
                        fence.scope_ownership_generation,
                        0,
                        [true; 4],
                    )
                )
                .await?
                .is_none()
            );
            assert_eq!(return_facts(h, first_bag).await?.0, 3);
        }
        Ok(())
    }

    async fn displaced_greeting(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        fence: CurrentCharacterItemFence,
    ) -> TestResult {
        use crate::gameplay_transport::npc_command::ROBBERY_DIALOGUE_OBSERVED;
        use oteryn_protocol_oteryn::npc_service::TALK_RANGE_TILES;
        let range = i32::try_from(TALK_RANGE_TILES)?;
        {
            let mut runtime = self.runtime.lock().await;
            let mut movement = runtime.borrow_movement_position();
            let mut at = movement.read(self.actor).map_err(debug)?;
            for offset in 1..range {
                at = movement
                    .commit_cardinal(
                        at,
                        MovementLocalPosition {
                            x: self.origin.x - offset,
                            ..self.origin
                        },
                    )
                    .map_err(debug)?;
            }
        }
        let observed = Arc::new(tokio::sync::Notify::new());
        let displaced = Arc::new(tokio::sync::Notify::new());
        let (greeting, movement) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            tokio::join!(
                ROBBERY_DIALOGUE_OBSERVED.scope(
                    (Arc::clone(&observed), Arc::clone(&displaced)),
                    self.talk(owner, fence, self.naji, 20, "hi"),
                ),
                async {
                    observed.notified().await;
                    let mut runtime = self.runtime.lock().await;
                    let mut movement = runtime.borrow_movement_position();
                    let before = movement.read(self.actor).map_err(debug)?;
                    let result = movement
                        .commit_cardinal(
                            before,
                            MovementLocalPosition {
                                x: self.origin.x - range,
                                ..self.origin
                            },
                        )
                        .map_err(debug);
                    displaced.notify_one();
                    result?;
                    TestResult::Ok(())
                }
            )
        })
        .await?;
        movement?;
        assert!(!greeting.unknown);
        assert_eq!(greeting.disposition, NpcIntentDisposition::Rejected);
        assert!(
            greeting
                .conversation
                .and_then(|conversation| conversation.open)
                .is_none()
        );
        Ok(())
    }

    async fn announcements(
        &self,
        owner: &mut ComposedFreshAdmission<'_, '_, '_>,
        fence: CurrentCharacterItemFence,
        h: &Harness,
    ) -> TestResult {
        let blocked = self.talk(owner, fence, self.naji, 12, "yes").await;
        assert!(
            line(&blocked).contains("Ancient Temple"),
            "{}",
            line(&blocked)
        );
        for (index, banker) in [self.naji, self.suzy].into_iter().enumerate() {
            owner.clock_origin -= std::time::Duration::from_secs(2);
            let hi = self
                .talk(owner, fence, banker, 13 + u64::try_from(index)? * 2, "hi")
                .await;
            assert!(line(&hi).contains("Ancient Temple"), "{}", line(&hi));
            let closed = self
                .talk(
                    owner,
                    fence,
                    banker,
                    14 + u64::try_from(index)? * 2,
                    "balance",
                )
                .await;
            assert!(
                line(&closed).contains("Ancient Temple"),
                "{}",
                line(&closed)
            );
        }
        for key in ["oteryn:npc.naji", "oteryn:npc.suzy"] {
            assert!(matches!(
                owner
                    .root
                    .preview_named_npc_bank(
                        owner.character,
                        owner.holder,
                        fence,
                        None,
                        None,
                        key.into()
                    )
                    .await,
                Err(crate::durability::bank::BankError::Suspended)
            ));
        }
        let committed = owner
            .resume_npc_bank(self.actor, command(fence, 27))
            .await
            .ok_or("committed Bank receipt")?;
        assert!(
            !committed.unknown && line(&committed).contains("enough gold"),
            "{}",
            line(&committed)
        );
        let parked = owner
            .resume_npc_bank(self.actor, command(fence, 26))
            .await
            .ok_or("parked Bank confirmation")?;
        assert!(!parked.unknown && parked.disposition == NpcIntentDisposition::Ok);
        assert!(line(&parked).contains("Ancient Temple"));
        owner.npc_session_open(fence.game_session_id).await;
        assert!(owner.states.chat.engaged(fence.game_session_id).is_none());
        let replay = owner
            .resume_npc_bank(self.actor, command(fence, 26))
            .await
            .ok_or("suspended Bank replay")?;
        assert_eq!(replay.disposition, parked.disposition);
        assert_eq!(line(&replay), line(&parked));
        assert!(replay.conversation.ok_or("retained clue")?.open.is_none());
        let suspended: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_npc_bank_robbery_suspensions")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(suspended, 1);
        assert_other_channel_announcement(owner, fence, h).await?;
        let operations: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_account_bank_operations")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(operations, 1);
        let result = owner
            .world_event(command(fence, 17))
            .await
            .ok_or("query outcome")?
            .map_err(|()| "event query rejected")?;
        let state = oteryn_protocol_oteryn::world_event::decode_world_event_state(&result)
            .map_err(debug)?;
        assert_eq!(state.reset_epoch, 0);
        assert!(!state.active);
        assert!(state.announcement.is_empty());
        owner.reset_epoch = seed_december_robbery(h, fence.runtime_scope.world_id()).await?;
        // Seasonal notices now fit the announcement budget, so the Christmas
        // reset with all three daily changes is answered, not refused.
        let december = owner
            .world_event(command(fence, 19))
            .await
            .ok_or("December query outcome")?
            .map_err(|()| "December event query rejected")?;
        let state = oteryn_protocol_oteryn::world_event::decode_world_event_state(&december)
            .map_err(debug)?;
        assert_eq!(state.reset_epoch, owner.reset_epoch);
        for name in ["Christmas", "Fury Gates", "Grimvale", "Their Master's Voice"] {
            assert!(state.announcement.contains(name), "{}", state.announcement);
        }
        owner.states.chat.drain(fence.game_session_id);
        assert_eq!(
            self.use_board(owner, fence).await?,
            oteryn_protocol_oteryn::world_object::UseDisposition::Committed
        );
        let board_lines = self.board_lines(owner).await?;
        assert!(
            board_lines
                .iter()
                .any(|value| format!("{value:?}").contains(bank_robbery::BOARD_LINE))
        );
        let world = fence.runtime_scope.world_id();
        let day = h
            .root
            .world_changes(world, owner.reset_epoch)
            .await?
            .ok_or("World Board day")?;
        let nightmare = match day.nightmare_isles {
            "nightmare_isle/ankrahmun-north" => "Avoid the Ankhramun tar pits!.",
            "nightmare_isle/darashia-north" => "Avoid the northernmost coast!",
            "nightmare_isle/darashia-west" => "Avoid the river near Drefia!",
            _ => return Err("unknown Nightmare Isles variant".into()),
        };
        let nightmare = format!("A sandstorm travels through Darama, leading to isles full of deadly creatures inside a nightmare. {nightmare}");
        let mut expected = vec![
            bank_robbery::BOARD_LINE,
            "Granary Watch: defeat rats anywhere on this world before the next save. Cleared 0/3.",
            "A fiery fury gate has opened near one of the major cities somewhere in Tibia.",
            "The full moon has a strange impact on the island of Grimvale. The small forest there seems darker, filled with nightly howls.",
            &nightmare,
            "Oriental ships sighted! A trader for exotic creature products may currently be visiting Carlin, Ankrahmun or Liberty Bay.",
        ];
        if oteryn_gameplay_world_change::owner::is_active(&day, "fire_from_the_earth") {
            expected.push("The volcano on Goroma sends its fiery message into the sky. A lot of creatures are flooding the lands together with its lava.");
        }
        if h.root.world_change_active(world, "lumberjack").await? {
            expected.push("Looks like the Queen's own royal trees are being cut down! The lumberjacks responsible shall be put to justice.");
        }
        let poachers = oteryn_gameplay_world_change::counter::CounterKind::PoacherCaves;
        if day.counter_enabled(poachers) {
            assert_eq!(day.counter_stages[poachers.index()], 1, "fresh December cycle");
            expected.push("Poachers are ravaging the wildlife north of the Green Claw Swamp. But the animals seem to fight back!");
        }
        if day.stampede {
            expected.push("Stampede! The Ape God has stirred up Tiquanda's elephants again!");
        }
        if day.thawing {
            expected.push("Judging by the unnerved mammoths in Svargrond, enough snow has melted away to reveal some very special flora.");
        }
        for (key, line) in [
            (
                "river_runs_deep",
                "The river in Zao Steppe runs deep, there may be more fish than usual!",
            ),
            (
                "down_the_drain",
                "The river south of the outlaw camp is flooding. A small island there should now be reachable safely.",
            ),
            (
                "chakoya_iceberg",
                "A big iceberg has been washed up at the coast north of Port Hope. It seems to be inhabited by strange white furballs.",
            ),
        ] {
            if oteryn_gameplay_world_change::owner::is_active(&day, key) {
                expected.push(line);
            }
        }
        let mut actual: Vec<&str> = board_lines
            .iter()
            .filter_map(|line| match line {
                oteryn_protocol_oteryn::chat::ChatLine::System { text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        expected.sort_unstable();
        actual.sort_unstable();
        assert_eq!(actual, expected);
        eprintln!("N19_WORLD_BOARD_USE_EXECUTED");
        let mut cycle = {
            let runtime = self.runtime.lock().await;
            let talk = owner.states.chat.npc_talk().ok_or("Towncryer voice book")?;
            crate::gameplay_transport::npc_voice::NpcVoiceCycle::new(&runtime, talk)
        };
        // Crystal's Towncryer rolls a 50% chance every 15 seconds. Check
        // the first actual speech turn, including the identity of its speaker.
        use oteryn_protocol_oteryn::chat::ChatLine;
        for tick in 1..=900 {
            owner.emit_npc_voices(&mut cycle, tick * 1_000_000).await;
            let lines = owner.states.chat.drain(fence.game_session_id);
            if let Some(speaker) = lines.iter().find_map(|line| match line {
                ChatLine::Local { speaker, speaker_name, text, .. }
                    if speaker_name == "Towncryer" && text != bank_robbery::TOWNCRYER_LINE => Some(speaker),
                _ => None,
            }) {
                assert!(lines.iter().any(|line| matches!(line,
                    ChatLine::Local { speaker: announcer, text, .. }
                        if announcer == speaker && text == bank_robbery::TOWNCRYER_LINE
                )));
                return Ok(());
            }
        }
        Err("Towncryer never spoke during the active robbery".into())
    }

    pub(super) async fn thawing_announcements(
        &self,
        owner: &mut ComposedFreshAdmission<'_, '_, '_>,
        fence: CurrentCharacterItemFence,
        h: &Harness,
        active: bool,
        stale: bool,
    ) -> TestResult {
        use oteryn_protocol_oteryn::chat::ChatLine;
        use oteryn_protocol_oteryn::world_object::UseDisposition;
        const BOARD_LINE: &str = "Judging by the unnerved mammoths in Svargrond, enough snow has melted away to reveal some very special flora.";
        use crate::durability::world_event::THAWING_TOWNCRYER_LINE;

        let world = fence.runtime_scope.world_id();
        let day = seed_thawing_day(h, world, active, 0).await?;
        owner.reset_epoch = day.reset_epoch;
        if stale {
            seed_thawing_day(h, world, true, day.reset_epoch).await?;
        }
        assert_eq!(
            self.use_board(owner, fence).await?,
            if stale {
                UseDisposition::Rejected
            } else {
                UseDisposition::Committed
            },
        );
        let board = self.board_lines(owner).await?;
        assert_eq!(
            board
                .iter()
                .any(|line| matches!(line, ChatLine::System { text } if text == BOARD_LINE)),
            active && !stale,
        );
        let mut cycle = {
            let runtime = self.runtime.lock().await;
            let talk = owner.states.chat.npc_talk().ok_or("Towncryer voice book")?;
            crate::gameplay_transport::npc_voice::NpcVoiceCycle::new(&runtime, talk)
        };
        for tick in 1..=900 {
            owner.emit_npc_voices(&mut cycle, tick * 1_000_000).await;
            let lines = owner.states.chat.drain(fence.game_session_id);
            if let Some(speaker) = lines.iter().find_map(|line| match line {
                ChatLine::Local {
                    speaker,
                    speaker_name,
                    text,
                    ..
                } if speaker_name == "Towncryer" && text != THAWING_TOWNCRYER_LINE => Some(speaker),
                _ => None,
            }) {
                assert_eq!(
                    lines.iter().any(|line| matches!(line,
                        ChatLine::Local { speaker: announcer, text, .. }
                            if announcer == speaker && text == THAWING_TOWNCRYER_LINE
                    )),
                    active && !stale
                );
                return Ok(());
            }
        }
        Err("Towncryer never spoke during the Thawing case".into())
    }

    async fn board_lines(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
    ) -> TestResult<Vec<oteryn_protocol_oteryn::chat::ChatLine>> {
        use oteryn_protocol_oteryn::chat::{CAPABILITY_CHAT_SYSTEM_MESSAGE_V1, CAPABILITY_CHAT_V1};
        let mut admitted = self.admitted;
        admitted.continuity.selected_capabilities =
            crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                owner.offered_capabilities(),
                &[CAPABILITY_CHAT_V1, CAPABILITY_CHAT_SYSTEM_MESSAGE_V1],
            )
            .ok_or("World Board chat capabilities")?;
        let mut lines = Vec::new();
        let mut remaining = 64;
        while let Some(line) = owner.chat_next_bound(admitted, &mut remaining).await {
            lines.push(line);
            owner.chat_delivered(admitted.game_session_id).await;
        }
        Ok(lines)
    }

    async fn use_board(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        fence: CurrentCharacterItemFence,
    ) -> TestResult<oteryn_protocol_oteryn::world_object::UseDisposition> {
        let map = owner.bundle_map().ok_or("World Board map")?;
        let pos = crate::map::overlay::TilePos {
            x: u16::try_from(self.origin.x)?,
            y: u16::try_from(self.origin.y + 1)?,
            floor: i8::try_from(-self.origin.floor)?,
        };
        let placement = crate::map::view::placement_key(pos, 1).ok_or("Board placement")?;
        Ok(owner
            .use_object(
                self.actor,
                command(fence, 18),
                oteryn_protocol_oteryn::world_object::WorldObjectTarget {
                    placement: [
                        map.overlay.base().digest().as_slice(),
                        &placement.to_be_bytes(),
                    ]
                    .concat(),
                    expected_revision: 0,
                },
            )
            .await
            .disposition)
    }

    async fn talk(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        fence: CurrentCharacterItemFence,
        banker: EntityRef,
        id: u64,
        text: &str,
    ) -> NpcTalkOutcome {
        owner
            .npc_talk(
                self.actor,
                command(fence, id),
                NpcTalkIntent {
                    npc_actor: banker,
                    text: text.into(),
                },
            )
            .await
    }
}

async fn seed_thawing_day(
    h: &Harness,
    world: crate::foundation::WorldId,
    active: bool,
    after: u64,
) -> TestResult<oteryn_gameplay_world_change::daily::DailyWorldChanges> {
    let world_id = world.as_bytes().as_slice();
    // Berlin noon makes the UTC preview and the committed server-save day agree.
    let activated_ms: i64 = sqlx::query_scalar(
        "SELECT (EXTRACT(EPOCH FROM (make_timestamp(
             EXTRACT(YEAR FROM activated_at AT TIME ZONE 'Europe/Berlin')::int + 1,
             3, $2, 12, 0, 0
         ) AT TIME ZONE 'Europe/Berlin')) * 1000)::bigint
         FROM game_world_reset_epochs
         WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=0",
    )
    .bind(world_id)
    .bind(if after == 0 { 15 } else { 16 })
    .fetch_one(&h.pool)
    .await?;
    let epoch = (after + 1..=after + 2048)
        .find(|&epoch| {
            crate::durability::world_event::changes::roll(world, epoch, activated_ms)
                .is_ok_and(|day| day.thawing == active)
        })
        .ok_or("bounded Thawing day draw")?;
    let epoch_id = epoch.to_string();
    sqlx::query("INSERT INTO game_world_reset_epochs
        (world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month)
        SELECT world_id,$2::text::numeric,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,
               to_timestamp($3::bigint / 1000.0),to_char(to_timestamp($3::bigint / 1000.0) AT TIME ZONE 'Europe/Berlin','YYYY-MM')
        FROM game_world_reset_epochs WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=0")
        .bind(world_id).bind(&epoch_id).bind(activated_ms).execute(&h.pool).await?;
    sqlx::query("UPDATE game_world_reset_active SET reset_epoch=$2::text::numeric WHERE world_id=encode($1,'hex')::uuid")
        .bind(world_id).bind(&epoch_id).execute(&h.pool).await?;
    let day = h
        .root
        .world_changes(world, epoch)
        .await?
        .ok_or("committed Thawing day")?;
    assert_eq!(day.thawing, active);
    Ok(day)
}

async fn seed_december_robbery(h: &Harness, world: crate::foundation::WorldId) -> TestResult<u64> {
    // Use an odd epoch with the daily changes from the real, independent draws.
    let epoch = (1..=255)
        .step_by(2)
        .find(|&epoch| {
            let day =
                oteryn_gameplay_world_change::daily::roll_calendar(world.as_bytes(), epoch, 12, 13);
            day.fury_gates.is_some()
                && day.grimvale_full_moon
                && day.their_masters_voice
                && day.oriental_trader.is_some()
                && day.stampede
        })
        .ok_or("December 13 with Fury Gates, Grimvale, Their Master's Voice, Yasir and Stampede")?;
    let epoch_id = epoch.to_string();
    let world_id = world.as_bytes().as_slice();
    // Epoch zero uses the database clock. Pick a December 13 that follows it
    // even when the test runs after the end of the current year's event.
    sqlx::query("INSERT INTO game_world_reset_epochs
        (world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month)
        SELECT world_id,$2::text::numeric,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,
               december.local_time AT TIME ZONE 'Europe/Berlin',to_char(december.local_time,'YYYY-MM')
        FROM game_world_reset_epochs
        CROSS JOIN LATERAL (
            SELECT make_timestamp(EXTRACT(YEAR FROM activated_at AT TIME ZONE 'Europe/Berlin')::int+1,12,13,10,0,0) AS local_time
        ) december
        WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=0")
        .bind(world_id).bind(&epoch_id).execute(&h.pool).await?;
    sqlx::query("UPDATE game_world_reset_active SET reset_epoch=$2::text::numeric WHERE world_id=encode($1,'hex')::uuid")
        .bind(world_id).bind(&epoch_id).execute(&h.pool).await?;
    let base = oteryn_gameplay_world_change::scheduled::announcement_for_epoch(epoch)
        .ok_or("odd epoch announcement")?;
    let seasonal =
        oteryn_gameplay_foundation::scheduled_events::content_schedule().seasonal_at(12, 13);
    sqlx::query(
        "INSERT INTO game_world_event_epochs
        (world_id,reset_epoch,active,announcement,seasonal_calendar_revision,seasonal_event_keys)
        VALUES(encode($1,'hex')::uuid,$2::text::numeric,true,$3,1,$4)",
    )
    .bind(world_id)
    .bind(&epoch_id)
    .bind(base)
    .bind(&seasonal)
    .execute(&h.pool)
    .await?;
    assert_eq!(h.root.world_change_calendar(world, epoch).await?, (12, 13));
    let (fury, grimvale, voice) = h
        .root
        .world_change_snapshot(world, epoch)
        .await
        .map(|day| {
            (
                day.fury_gates.is_some(),
                day.grimvale_full_moon,
                day.their_masters_voice,
            )
        })?;
    assert!(fury && grimvale && voice);
    sqlx::query("INSERT INTO game_bank_robbery_occurrences
        (world_id,reset_epoch,boot_ms,last_checked_hour,state,city,robber,firing_id,channel_id)
        SELECT world_id,$2::text::numeric,boot_ms,last_checked_hour,1,city,robber,uuidv7(),channel_id
        FROM game_bank_robbery_occurrences WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=0")
        .bind(world_id).bind(&epoch_id).execute(&h.pool).await?;
    Ok(epoch)
}

async fn assert_other_channel_announcement(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    fence: CurrentCharacterItemFence,
    h: &Harness,
) -> TestResult {
    use crate::durability::runtime_scope_assignment::{
        AssignmentCommand, AssignmentOutcome, AssignmentRequest, ControlActor, OperationKey,
        RuntimeScopeAssignmentWriter,
    };
    let world = fence.runtime_scope.world_id();
    let channel = ChannelId::decode(&id(84)).map_err(debug)?;
    let scope = RuntimeScopeRefV1::channel(world, channel);
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,1)")
        .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice()).execute(&h.pool).await?;
    let writer = RuntimeScopeAssignmentWriter::open(h.root.clone(), "sequencer-writer")
        .await
        .map_err(debug)?;
    assert!(matches!(
        writer
            .submit(&AssignmentRequest {
                operation_key: OperationKey::from_bytes([84; 32]),
                actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
                command: AssignmentCommand::Assign {
                    scope,
                    target: h.node.fact()
                },
            })
            .await
            .map_err(debug)?,
        AssignmentOutcome::Committed(_)
    ));
    crate::bestiary_postgres_harness::publish_readiness_for_scope(
        &h.pool, &h.root, &h.node, 1, scope,
    )
    .await?;
    assert!(
        h.root
            .bank_robbery_announcement(
                owner.character,
                &h.node,
                scope,
                ScopeOwnershipGeneration::new(1).map_err(debug)?,
                0,
            )
            .await?
    );
    Ok(())
}

fn command(fence: CurrentCharacterItemFence, command_id: u64) -> UseCommand {
    UseCommand {
        game_session_id: fence.game_session_id,
        command_id,
        item_fence: Some(fence),
    }
}

fn line(outcome: &NpcTalkOutcome) -> String {
    super::super::npc_paid_travel_fixtures::line(outcome)
}

async fn return_facts(h: &Harness, bag: [u8; 16]) -> TestResult<(i16, i16, i64, i64, i64)> {
    Ok(sqlx::query_as("SELECT o.state, i.lifecycle, (SELECT count(*) FROM game_bank_robbery_returns),
        (SELECT coalesce(sum(r.quantity),0)::bigint FROM game_reward_claim_mint_receipts r JOIN game_bank_robbery_returns USING(game_session_id,command_id)),
        (SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/honest_finder')
        FROM game_bank_robbery_bags b JOIN game_bank_robbery_occurrences o USING(world_id,reset_epoch)
        JOIN game_item_instances i USING(item_instance_id) WHERE b.item_instance_id=encode($1,'hex')::uuid")
        .bind(bag.as_slice()).fetch_one(&h.pool).await?)
}

async fn seed_return_count(h: &Harness, fence: CurrentCharacterItemFence) -> TestResult {
    // Import the count history without manufacturing a current bag or a payout.
    // The fifth return still goes through the real NPC and native MINT writers.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for count in 1..=4i64 {
        let bag = id(u8::try_from(130 + count)?);
        let epoch = count + 10;
        sqlx::query("INSERT INTO game_bank_robbery_returns(game_session_id,command_id,world_id,reset_epoch,
            bag_id,character_id,npc_identity,npc_generation,npc_key,prompt_generation,request_text,return_count)
            VALUES(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid,$4,encode($5,'hex')::uuid,
                encode($6,'hex')::uuid,$5,1,'oteryn:npc.naji',1,'yes',$2)")
            .bind(id(129).as_slice()).bind(count).bind(fence.runtime_scope.world_id().as_bytes().as_slice()).bind(epoch)
            .bind(bag.as_slice()).bind(fence.character_id.as_bytes().as_slice()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn full_backpack(h: &Harness, bag: [u8; 16]) -> TestResult {
    // Fixture setup fills all twenty slots while leaving the credited bag nested
    // in one existing slot. Native hand-in and payout use normal PostgreSQL guards.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let parent: String = sqlx::query_scalar("SELECT parent_item_instance_id::text FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(bag.as_slice()).fetch_one(&mut *tx).await?;
    sqlx::query(
        "DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(bag.as_slice())
    .execute(&mut *tx)
    .await?;
    for index in 1..=20i64 {
        let fixture = id(u8::try_from(100 + index)?);
        let key = if index == 1 {
            "oteryn:item.tibia.i2854"
        } else {
            "oteryn:item.tibia.i3031"
        };
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
            SELECT encode($1,'hex')::uuid, world_id, 'Item',$3,'definition-r1',1,1,encode($1,'hex')::uuid
            FROM game_item_instances WHERE item_instance_id=$2::uuid")
            .bind(fixture.as_slice()).bind(&parent).bind(key).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_container_entries(character_id,world_id,parent_item_instance_id,item_instance_id,placement_ordinal,placed_transaction_id)
            SELECT character_id,world_id,item_instance_id,encode($1,'hex')::uuid,$3,encode($1,'hex')::uuid
            FROM game_item_container_slots WHERE item_instance_id=$2::uuid")
            .bind(fixture.as_slice()).bind(&parent).bind(index).execute(&mut *tx).await?;
    }
    sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id)
        SELECT item_instance_id,world_id,encode($2,'hex')::uuid,1,encode($2,'hex')::uuid
        FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(bag.as_slice()).bind(id(101).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

impl Bank {
    async fn synchronized(
        &self,
        owner: &mut ComposedFreshAdmission<'_, '_, '_>,
        fence: CurrentCharacterItemFence,
        h: &Harness,
        first_bag: [u8; 16],
        second_bag: [u8; 16],
    ) -> TestResult {
        let now: i64 =
            sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
                .fetch_one(&h.pool)
                .await?;
        use crate::world_party_runtime_postgres_cases::{
            FreshPlayerOwners, committed_fresh_player_from_source_owned,
        };
        let (peer, _) = committed_fresh_player_from_source_owned(
            &FreshPlayerOwners {
                root: h.root.clone(),
                node: h.node.clone(),
                recovery: &h.recovery,
            },
            61,
            64,
            71,
            now,
            Some("platform-test"),
        )
        .await
        .map_err(|error| format!("Bank Robbery peer Fresh admission: {error}"))?;
        let peer_fence = crate::gameplay_transport::item_fence_of(peer).ok_or("peer fence")?;
        initialize_peer_progression(owner, peer_fence).await?;
        super::super::player_trade_fixtures::seed_trade_backpack(
            &h.pool,
            *peer.commit().character_id().as_bytes(),
            92,
            93,
            "oteryn:item.tibia.i3031",
            1,
        )
        .await?;
        let peer_actor = {
            let mut runtime = self.runtime.lock().await;
            runtime
                .bind_attacker_lease(
                    self.actor,
                    fence.game_session_id,
                    crate::foundation::CharacterLease::new(
                        crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                            .map_err(debug)?,
                        fence.character_lease_generation,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
            let reservation = runtime
                .reserve_fresh_session(peer_fence.game_session_id)
                .map_err(debug)?;
            let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime
                .bind_attacker_lease(
                    actor,
                    peer_fence.game_session_id,
                    peer.current_character_lease(),
                )
                .map_err(debug)?;
            runtime
                .initialize_pinned_test_position(
                    actor,
                    MovementLocalPosition {
                        y: self.origin.y - 1,
                        ..self.origin
                    },
                )
                .map_err(debug)?;
            actor
        };
        owner
            .states
            .chat
            .admit(peer_fence.game_session_id, "Peer Hero", owner.owner_now());
        owner
            .states
            .chat
            .set_npc_service(peer_fence.game_session_id);
        swap_bag(
            owner,
            [(self.actor, fence), (peer_actor, peer_fence)],
            first_bag,
        )
        .await?;

        let ask = |actor, fence, npc, id, text: &str| {
            owner.npc_talk(
                actor,
                command(fence, id),
                NpcTalkIntent {
                    npc_actor: npc,
                    text: text.into(),
                },
            )
        };
        assert!(
            line(&ask(self.actor, fence, self.naji, 20, "hi").await).contains("what's that bag?")
        );
        assert!(
            line(&ask(peer_actor, peer_fence, self.suzy, 20, "hi").await)
                .contains("what's that bag?")
        );
        assert!(
            ask(self.actor, fence, self.naji, 21, "yes")
                .await
                .inventory_changed
        );
        assert!(
            ask(peer_actor, peer_fence, self.suzy, 21, "yes")
                .await
                .inventory_changed
        );
        for bag in [first_bag, second_bag] {
            assert_eq!(return_facts(h, bag).await?, (3, 2, 2, 20, 2));
        }
        let credited: Vec<(Vec<u8>, Vec<u8>)> = sqlx::query_as(
            "SELECT uuid_send(bag_id),uuid_send(character_id) FROM game_bank_robbery_returns ORDER BY character_id"
        ).fetch_all(&h.pool).await?;
        let mut expected = [
            (second_bag.to_vec(), fence.character_id.as_bytes().to_vec()),
            (first_bag.to_vec(), peer_fence.character_id.as_bytes().to_vec()),
        ];
        expected.sort_unstable_by(|(_, left), (_, right)| left.cmp(right));
        assert_eq!(credited, expected);
        Ok(())
    }
}

async fn initialize_peer_progression(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    item: CurrentCharacterItemFence,
) -> TestResult {
    use crate::domain::progression::{FiniteProgressionPolicy, LevelThreshold};
    use crate::durability::character_progression::{
        CurrentCharacterGameplayFence, ProgressionInitializationRequest,
    };
    use oteryn_simulation_determinism::{ExactI64, RoundingMode};
    let context = crate::bestiary_postgres_harness::context();
    owner
        .root
        .initialize_character_progression(
            owner.character,
            owner.holder,
            CurrentCharacterGameplayFence {
                character_id: item.character_id,
                game_session_id: item.game_session_id,
                connection_generation: item.connection_generation,
                character_lease_generation: item.character_lease_generation,
                runtime_scope: item.runtime_scope,
                scope_ownership_generation: item.scope_ownership_generation,
                expected_character_revision: crate::domain::CharacterRevision::new(1)
                    .map_err(debug)?,
            },
            ProgressionInitializationRequest {
                context: context.clone(),
                policy_revision: "policy-1".into(),
                reward_revision: "reward-1".into(),
                policy: FiniteProgressionPolicy {
                    context,
                    policy_revision: "policy-1".into(),
                    reward_revision: "reward-1".into(),
                    death_policy_revision: "death-1".into(),
                    declared_difference_revision: "declaration-1".into(),
                    thresholds: [
                        LevelThreshold {
                            level: 1,
                            minimum_experience: ExactI64::new(0),
                        },
                        LevelThreshold {
                            level: 2,
                            minimum_experience: ExactI64::new(100),
                        },
                    ],
                    terminal_exclusive_experience: ExactI64::new(200),
                    death_loss_numerator: 1,
                    death_loss_denominator: 10,
                    death_loss_rounding: RoundingMode::Floor,
                },
            },
        )
        .await?;
    Ok(())
}

async fn swap_bag(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    parties: [(ExactActorRef, CurrentCharacterItemFence); 2],
    bag: [u8; 16],
) -> TestResult {
    use crate::durability::fresh_admission::FreshAdmissionStore;
    use crate::gameplay_transport::connection::{
        AdmittedSession, ControllerBinding, FirstEntryOutcome, SessionContinuity,
    };
    use crate::gameplay_transport::session_ingress::SessionCommandStream;
    use oteryn_protocol_oteryn::player_trade::{Intent, ResultCode};
    let mut sessions = Vec::new();
    let store = FreshAdmissionStore::from_root(owner.root.clone());
    for ((actor, fence), account) in parties.into_iter().zip([40, 64]) {
        let current = store
            .current_session(fence.game_session_id)
            .await
            .map_err(debug)?;
        let admitted = AdmittedSession {
            game_session_id: fence.game_session_id,
            world_id: owner.world_id,
            channel_id: owner.channel_id,
            runtime_actor: Some(actor),
            first_entry: FirstEntryOutcome::Positioned,
            controller: Some(ControllerBinding {
                account_id: id(account),
                transport: current.current_transport().ok_or("trade controller")?,
            }),
            continuity: SessionContinuity {
                connection_generation: fence.connection_generation.get(),
                ..SessionContinuity::FRESH
            },
            item_fence: Some(fence),
        };
        owner.trade_open(admitted).await.ok_or("trade open")?;
        let stream = SessionCommandStream::open(Some(&owner.states.command_ingress), &admitted)
            .ok_or("trade stream")?;
        sessions.push((admitted, stream));
    }
    for (at, item) in [bag, id(93)].into_iter().enumerate() {
        let partner = parties[1 - at].0;
        let (admitted, stream) = &mut sessions[at];
        let outcome = trade(
            owner,
            *admitted,
            stream,
            1,
            Intent::Offer {
                partner: EntityRef {
                    identity: partner.placement_identity(),
                    generation: partner.actor_local_generation(),
                },
                item: 1,
            },
            Some(item),
        )
        .await?;
        assert_eq!(outcome, ResultCode::Offered);
    }
    let (_, state, _) = owner
        .trade_observation(parties[0].1.game_session_id)
        .await
        .ok_or("trade state")?;
    let trade_id = state.trade_id.ok_or("trade id")?;
    for ((admitted, stream), expected) in sessions
        .iter_mut()
        .zip([ResultCode::Accepted, ResultCode::Completed])
    {
        assert_eq!(
            trade(
                owner,
                *admitted,
                stream,
                2,
                Intent::Accept { trade_id },
                None
            )
            .await?,
            expected
        );
    }
    Ok(())
}

async fn trade(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    stream: &mut crate::gameplay_transport::session_ingress::SessionCommandStream,
    id: u64,
    intent: oteryn_protocol_oteryn::player_trade::Intent,
    item: Option<[u8; 16]>,
) -> TestResult<oteryn_protocol_oteryn::player_trade::ResultCode> {
    use crate::gameplay_transport::{item_view::ItemKey, session_ingress::CommandAction};
    assert!(matches!(
        stream.begin(id, 1, id - 1, false),
        Ok(CommandAction::Execute)
    ));
    let result = owner
        .trade_command(admitted, id, intent, item.map(ItemKey::Instance))
        .await
        .ok_or("trade command")?;
    let frame = oteryn_protocol_oteryn::encode_command_result(
        1,
        id,
        id,
        oteryn_protocol_oteryn::CommandStatus::Accepted,
        &result.payload(),
    )?;
    stream
        .terminalize_with(id, &frame, || {
            owner.player_trade_terminalized(admitted.game_session_id, id);
        })
        .ok_or("trade terminalization")?;
    Ok(result)
}

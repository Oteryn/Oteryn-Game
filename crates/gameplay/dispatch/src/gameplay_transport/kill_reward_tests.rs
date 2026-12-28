#![allow(
    clippy::expect_used,
    clippy::panic,
    reason = "test fixtures fail loudly on an impossible setup"
)]

use std::cell::{Cell, RefCell};

use oteryn_simulation_determinism::ExactI64;

use super::*;
use crate::combat::{
    LootDefinitionRef, LootSelectionAlgorithm, LootTableDefinition, LootTableEntry,
};
use crate::foundation::CharacterId;
use crate::foundation::{ChannelId, CombatDeathFixture, ScopeOwnershipGeneration, WorldId};

fn id(seed: u8) -> [u8; 16] {
    [
        seed, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, seed,
    ]
}

fn session(seed: u8) -> GameSessionId {
    GameSessionId::decode(&id(seed)).expect("session")
}

#[test]
fn p12a_completion_refreshes_titles_on_commit_and_reconciliation_only() {
    use crate::domain::{CharacterId, CharacterRevision};
    use crate::durability::bestiary_progress::{BestiaryKillOccurrence, CommittedBestiaryKill};
    let mut kill = CommittedBestiaryKill {
        occurrence: BestiaryKillOccurrence::from_bytes(id(11)).expect("occurrence"),
        character_id: CharacterId::from_bytes(id(12)).expect("character"),
        race_key: "oteryn:creature.rat".into(),
        race_definition_revision: "definition-r1".into(),
        original_character_revision: CharacterRevision::new(1).expect("revision"),
        committed_character_revision: CharacterRevision::new(2).expect("revision"),
        final_kill_threshold: 25,
        kill_count_before: 23,
        kill_count_after: 24,
    };
    assert!(!bestiary_completion_affects_titles(
        &BestiaryKillOutcome::Committed(kill.clone())
    ));
    kill.kill_count_before = 24;
    kill.kill_count_after = 25;
    assert!(bestiary_completion_affects_titles(
        &BestiaryKillOutcome::Committed(kill.clone())
    ));
    assert!(bestiary_completion_affects_titles(
        &BestiaryKillOutcome::AlreadyCommitted(kill)
    ));
    assert!(!bestiary_completion_affects_titles(
        &BestiaryKillOutcome::Saturated {
            race_key: "oteryn:creature.rat".into(),
            kill_count: 25,
        }
    ));
}

/// A loot table whose every one of `drops` entries always drops: `drops` planned MINTs.
fn row(drops: usize) -> Arc<CreatureRewardRow> {
    let item = |key: String| LootDefinitionRef::new("Item", key, "definition-r1");
    Arc::new(CreatureRewardRow {
        xp_amount: ExactI64::new(5),
        corpse_item: Some(item("oteryn:item.corpse".into())),
        loot_table_ref: Some(LootDefinitionRef::new(
            "Loot",
            "oteryn:loot.test",
            "definition-r1",
        )),
        loot_table: LootTableDefinition {
            algorithm: LootSelectionAlgorithm::IndependentBernoulliPpm,
            entries: (0..drops)
                .map(|index| LootTableEntry {
                    item: item(format!("oteryn:item.drop-{index}")),
                    min_count: 1,
                    max_count: 1,
                    probability_ppm: Some(1_000_000),
                    details: Default::default(),
                })
                .collect(),
        },
        race: None,
        boss: None,
    })
}

#[test]
fn final_fourteen_stamina_hours_remove_every_planned_monster_drop() {
    for minutes in [0, 1, 839, 840] {
        let mut table = row(3).loot_table.clone();
        apply_hunting_stamina_to_loot(&mut table, Some(minutes));
        assert!(table.entries.is_empty(), "stamina minute {minutes}");
    }
    for minutes in [841, 2_340, 2_341, 2_520] {
        let mut table = row(3).loot_table.clone();
        apply_hunting_stamina_to_loot(&mut table, Some(minutes));
        assert_eq!(table.entries.len(), 3, "stamina minute {minutes}");
    }
    let mut table = row(3).loot_table.clone();
    apply_hunting_stamina_to_loot(&mut table, None);
    assert_eq!(
        table.entries.len(),
        3,
        "an absent live owner remains fail-neutral"
    );
}

/// One projected death on its own Channel (`channel` keys it), principal `session_seed` at
/// lease generation `lease`.
fn pending(channel: u8, session_seed: u8, lease: u64, drops: usize) -> PendingKillSettlement {
    let mut fixture = CombatDeathFixture::new(
        WorldId::decode(&id(1)).expect("world"),
        ChannelId::decode(&id(channel)).expect("channel"),
        ScopeOwnershipGeneration::new(1).expect("generation"),
    )
    .expect("fixture");
    fixture
        .strike(
            "fixture:kill-reward-tests.strike",
            CombatDeathFixture::HEALTH,
        )
        .expect("lethal strike");
    fixture.project_death().expect("projected death");
    let actor = fixture.actor();
    let principal = CapturedRewardPrincipal {
        character: CharacterId::decode(&id(41)).expect("character"),
        lease_generation: lease,
        session: session(session_seed),
        actor,
    };
    let facts = capture_projected_death_facts(
        &mut fixture.borrow_combat_death(),
        actor,
        principal,
        None,
        1_000,
    )
    .expect("facts");
    PendingKillSettlement {
        spider_death: None,
        mummy_death: None,
        seasonal_boss: None,
        world_change: None,
        world_encounter: None,
        forge: None,
        corpse_bonus_loot: None,
        // W06 callbacks are absent for this ordinary-kill fixture.
        echo: None,
        callback_loot: Vec::new(),
        tutorial_loot: Arc::default(),
        source_callback_loot: None,
        task_board_recipients: Arc::default(),
        talisman: Arc::default(),
        boss_reward: None,
        activity_death: None,
        grizzly: None,
        objectives: None,
        damage_shares: Vec::new(),
        death_outfit_grant: None,
        boss_achievements: None,
        death_outfit: None,
        prey_checkpoint: None,
        late_prey: None,
        activity_observed_at: None,
        activity_at_death: Some(Vec::new()),
        facts,
        creature: "fixture:rat".into(),
        soulpit_experience: None,
        row: Some(row(drops)),
        world_loot_exclusion: None,
        encounter_experience: None,
        bosstiary_only: None,
        boss_slot_bonuses: std::sync::Arc::new(std::sync::OnceLock::new()),
        boss_pity: std::sync::Arc::new(std::sync::OnceLock::new()),
        boss_reward_plan: std::sync::Arc::default(),
        ground: DeathGroundContext {
            boss_spawn: None,
            map_revision: "map-1".into(),
            content_revision: "content-1".into(),
            ruleset_revision: "ruleset-1".into(),
            sim_revision: "sim-1".into(),
            native_room_placement_context: b"room".to_vec(),
        },
        target: actor,
        source_death_pending: false,
        source_drop_rates: None,
        prepared_experience: Arc::default(),
        prepared_loot: Arc::default(),
        loot_words: Arc::default(),
        experience_route: Arc::default(),
        recorded_corpse: Arc::default(),
        boss_clock_settled: Arc::default(),
        boss_clock_only: false,
        source_completion: None,
        no_progression_logged: false,
    }
}

/// A kill whose Prey is only late waits for it, and then has its slot and its loot roll. A read
/// that stays broken holds the kills of a session once, and no longer than the bound.
#[test]
fn a_reward_waits_for_a_late_prey_and_not_for_ever() {
    use crate::durability::prey::PreyCheckpoint;
    use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::late_prey::{
        LatePrey, PreyAtDeath,
    };
    use std::time::{Duration, Instant};
    let late = |channel| {
        let mut entry = pending(channel, 50, 3, 2);
        entry.late_prey = Some(LatePrey::new("fixture:rat", entry.row.as_deref()));
        (entry.facts.death, entry)
    };
    let queue = KillSettlementQueue::default();
    let (first, entry) = late(2);
    assert_eq!(queue.append(entry), AppendOutcome::Queued);
    let start = Instant::now();
    let at = |seconds| start + Duration::from_secs(seconds);
    assert!(!queue.settle_late_prey(first, at(0), |_| PreyAtDeath::Late));
    assert!(!queue.settle_late_prey(first, at(9), |_| PreyAtDeath::Late));
    let checkpoint = PreyCheckpoint {
        slot: 1,
        creature: "fixture:rat".into(),
        selection_epoch: 1,
        seconds: 0,
        kills: 1,
        loot_gold: 0,
    };
    assert!(
        queue.settle_late_prey(first, at(9), |_| PreyAtDeath::Known {
            checkpoint: Some(checkpoint),
            loot_percent: 100,
        })
    );
    {
        let state = queue.state();
        let entry = &state.queued[0];
        assert!(entry.late_prey.is_none() && entry.prey_checkpoint.is_some());
        let row = entry.row.as_ref().expect("reward row");
        assert_eq!(row.loot_table.entries.len(), 4, "two entries, rolled twice");
        assert!(state.prey_waits.is_empty());
    }
    entry_words_name_the_prey(&queue);

    let queue = KillSettlementQueue::default();
    let ((first, entry), (second, next)) = (late(2), late(3));
    assert_eq!(queue.append(entry), AppendOutcome::Queued);
    assert_eq!(queue.append(next), AppendOutcome::Queued);
    assert!(!queue.settle_late_prey(first, at(0), |_| PreyAtDeath::Late));
    assert!(queue.settle_late_prey(first, at(10), |_| PreyAtDeath::Late));
    assert!(
        queue.settle_late_prey(second, at(11), |_| PreyAtDeath::Late),
        "the next kill does not wait again"
    );
}

fn entry_words_name_the_prey(queue: &KillSettlementQueue) {
    let state = queue.state();
    let words = &state.queued[0].loot_words;
    words.settle(true, false);
    assert_eq!(words.text(), "active prey bonus");
}

fn pending_with_ordinary_surprise_bag() -> PendingKillSettlement {
    let mut pending = pending(2, 50, 3, 0);
    let row = Arc::make_mut(pending.row.as_mut().expect("reward row"));
    row.loot_table_ref = Some(LootDefinitionRef::new(
        "Loot",
        "oteryn:loot.creature.rat",
        "definition-r1",
    ));
    row.loot_table.entries.push(LootTableEntry {
        item: LootDefinitionRef::new("Item", "oteryn:item.tibia.i6570", "definition-r1"),
        min_count: 1,
        max_count: 1,
        probability_ppm: Some(1_000_000),
        details: Default::default(),
    });
    pending
}

fn taken(outcome: TakeOutcome) -> TakenKillSettlement {
    match outcome {
        TakeOutcome::Taken(taken) => *taken,
        TakeOutcome::Empty => panic!("expected an entry, found none"),
        TakeOutcome::CapacityWait => panic!("expected an entry, found capacity_wait"),
    }
}

#[test]
fn newhaven_cached_plan_reserves_only_shortfall_and_releases_it() {
    let queue = KillSettlementQueue::default();
    let entry = pending(2, 50, 3, 30);
    let death = entry.facts.death;
    assert_eq!(queue.append(entry), AppendOutcome::Queued);
    let in_flight = taken(queue.take(session(50), 3));
    let initial = in_flight.loot_mints;
    assert!((28..64).contains(&initial));
    assert!(queue.ensure_loot_mint_reservation(death, initial, 28));
    assert_eq!(queue.counts().2, initial);
    assert!(queue.ensure_loot_mint_reservation(death, initial, initial + 1));
    assert_eq!(queue.counts().2, initial + 1);
    assert!(queue.ensure_loot_mint_reservation(death, initial, initial + 1));
    assert_eq!(
        queue.counts().2,
        initial + 1,
        "same plan never double reserves"
    );
    assert!(!queue.ensure_loot_mint_reservation(death, initial, 65));
    assert_eq!(queue.counts().2, initial + 1);
    in_flight.finish();
    assert_eq!(queue.counts(), (0, 0, 0));
}

#[test]
fn a_death_is_queued_once() {
    let queue = KillSettlementQueue::default();
    assert_eq!(queue.append(pending(2, 50, 3, 0)), AppendOutcome::Queued);
    assert_eq!(queue.append(pending(2, 50, 3, 0)), AppendOutcome::Duplicate);
    let in_flight = taken(queue.take(session(50), 3));
    // In flight still deduplicates.
    assert_eq!(queue.append(pending(2, 50, 3, 0)), AppendOutcome::Duplicate);
    in_flight.finish();
    assert_eq!(queue.counts(), (0, 0, 0));
}

/// A copy of the entry settles the same death, so both have the same route.
#[test]
fn the_route_of_the_experience_of_a_death_is_chosen_once() {
    let listed = || ExperienceRoute::Listed(Default::default());
    let committed = pending(2, 50, 3, 0);
    assert!(committed.commits_experience());
    assert!(committed.clone().experience_route.set(listed()).is_err());
    assert!(committed.commits_experience());

    let entry = pending(3, 50, 3, 0);
    entry.experience_route.set(listed()).expect("first choice");
    assert!(!entry.commits_experience());
    assert!(!entry.clone().commits_experience());
}

#[test]
fn ordered_drain_keeps_interleaved_principals_behind_the_oldest_retry() {
    let queue = KillSettlementQueue::default();
    let entries = [
        pending(2, 50, 3, 0),
        pending(3, 51, 3, 0),
        pending(4, 50, 3, 0),
    ];
    let deaths = entries.each_ref().map(|entry| entry.facts.death);
    for entry in entries {
        assert_eq!(queue.append(entry), AppendOutcome::Queued);
    }
    assert!(matches!(
        queue.take_ordered(session(51), 3),
        TakeOutcome::CapacityWait
    ));
    let first = taken(queue.take_ordered(session(50), 3));
    assert_eq!(first.entry().expect("first").facts.death, deaths[0]);
    assert_eq!(queue.ordered_principal(), Err(()));
    assert!(matches!(
        queue.take_ordered(session(51), 3),
        TakeOutcome::CapacityWait
    ));
    first.requeue();
    assert_eq!(queue.ordered_principal(), Ok(Some((session(50), 3))));
    taken(queue.take_ordered(session(50), 3)).finish();
    assert!(matches!(
        queue.take_ordered(session(50), 3),
        TakeOutcome::CapacityWait
    ));
    let second = taken(queue.take_ordered(session(51), 3));
    assert_eq!(second.entry().expect("second").facts.death, deaths[1]);
    second.finish();
    let third = taken(queue.take_ordered(session(50), 3));
    assert_eq!(third.entry().expect("third").facts.death, deaths[2]);
    third.finish();
    assert_eq!(queue.ordered_principal(), Ok(None));
    assert!(queue.state().accepted_order.is_empty());
}

#[test]
fn ordered_drain_retains_admission_order_when_a_sealed_park_returns_at_the_back() {
    let queue = KillSettlementQueue::default();
    let principal = (session(50), 3);
    let Seal::Sealed(hold) = queue.seal(principal) else {
        panic!("sealed");
    };
    assert_eq!(
        queue.append(pending(2, 50, 3, 0)),
        AppendOutcome::Parked(ReleasePhase::Sealed)
    );
    assert_eq!(queue.append(pending(3, 51, 3, 0)), AppendOutcome::Queued);
    assert_eq!(queue.ordered_principal(), Err(()));
    assert!(!queue.prepare_ordered_release(principal));
    assert!(
        !queue.commit_point(hold),
        "old hold was revoked before draining the sealed park"
    );
    assert_eq!(queue.ordered_principal(), Ok(Some(principal)));
    assert!(matches!(
        queue.take_ordered(session(51), 3),
        TakeOutcome::CapacityWait
    ));
    taken(queue.take_ordered(session(50), 3)).finish();
    taken(queue.take_ordered(session(51), 3)).finish();
    assert_eq!(queue.ordered_principal(), Ok(None));
}

#[test]
fn ordered_release_reconciles_committing_before_its_later_park_can_drain() {
    let queue = KillSettlementQueue::default();
    let principal = (session(50), 3);
    let Seal::Sealed(hold) = queue.seal(principal) else {
        panic!("sealed");
    };
    assert!(queue.commit_point(hold));
    assert_eq!(
        queue.append(pending(2, 50, 3, 0)),
        AppendOutcome::Parked(ReleasePhase::Committing)
    );
    queue.append(pending(3, 51, 3, 0));
    assert!(queue.prepare_ordered_release(principal));
    assert_eq!(queue.ordered_principal(), Err(()));
    hold.settle(&queue, ReleaseEnd::Retryable);
    assert_eq!(queue.ordered_principal(), Ok(Some(principal)));
    taken(queue.take_ordered(session(50), 3)).finish();
    taken(queue.take_ordered(session(51), 3)).finish();
    assert_eq!(queue.ordered_principal(), Ok(None));
}

#[test]
fn production_kill_settlement_does_not_reserve_an_all_year_surprise_bag_mint() {
    let queue = KillSettlementQueue::default();
    assert_eq!(
        queue.append(pending_with_ordinary_surprise_bag()),
        AppendOutcome::Queued
    );

    let in_flight = taken(queue.take(session(50), 3));

    assert_eq!(in_flight.loot_mints, 0);
    in_flight.finish();
}

#[test]
fn killrw_rl_01_bounds_queued_plus_in_flight() {
    let queue = KillSettlementQueue::default();
    let in_flight = {
        assert_eq!(queue.append(pending(2, 50, 3, 0)), AppendOutcome::Queued);
        taken(queue.take(session(50), 3))
    };
    for channel in 3..(2 + KILLRW_RL_01_UNSETTLED_ENTRIES_PER_CHANNEL_MAX as u8) {
        assert_eq!(
            queue.append(pending(channel, 50, 3, 0)),
            AppendOutcome::Queued
        );
    }
    assert_eq!(queue.counts(), (63, 1, 0));
    // The 65th unsettled death is refused while one is in flight.
    assert_eq!(queue.append(pending(200, 50, 3, 0)), AppendOutcome::Full);
    in_flight.finish();
    assert_eq!(queue.append(pending(200, 50, 3, 0)), AppendOutcome::Queued);
}

#[test]
fn w22a_reservation_counts_nested_children() {
    let queue = KillSettlementQueue::default();
    let mut entry = pending(2, 50, 3, 1);
    let table = &mut Arc::make_mut(entry.row.as_mut().expect("reward row")).loot_table;
    let mut child = table.entries[0].clone();
    child.details.container_capacity = Some(1);
    child.details.children = vec![child.clone()];
    table.entries[0].details.container_capacity = Some(2);
    table.entries[0].details.children = vec![child];
    queue.append(entry);
    let held = taken(queue.take(session(50), 3));
    assert_eq!(queue.counts(), (0, 1, 3));
    held.finish();
    assert_eq!(queue.counts(), (0, 0, 0));
}

#[test]
fn w22a_intrinsically_oversized_plan_reserves_nothing_and_reaches_settle() {
    let queue = KillSettlementQueue::default();
    queue.append(pending(
        3,
        50,
        3,
        crate::combat::COMBAT01_INFLIGHT_LOOT_MINTS_PER_SCOPE_MAX + 1,
    ));
    let held = taken(queue.take(session(50), 3));
    assert_eq!(
        queue.counts(),
        (0, 1, 0),
        "settle will reject an intrinsically oversized plan before minting"
    );
    held.finish();
}

#[test]
fn orc_sam_backpack_reserves_only_one_mint_during_double_loot() {
    use oteryn_gameplay_foundation::scheduled_events::EventRates;

    let queue = KillSettlementQueue::default();
    let mut entry = pending(2, 50, 3, 2);
    entry.creature = "oteryn:creature.orc_sambackpack".into();
    entry.source_drop_rates = Some(EventRates {
        loot: 200,
        ..EventRates::default()
    });
    let reward = Arc::make_mut(entry.row.as_mut().expect("reward row"));
    reward.loot_table.entries[1].item.production_key = "oteryn:item.tibia.i3244".into();

    queue.append(entry);
    let held = taken(queue.take(session(50), 3));
    assert_eq!(
        queue.counts(),
        (0, 1, 3),
        "two ordinary rolls and one backpack"
    );
    held.finish();
}

#[test]
fn take_reserves_planned_loot_mints_and_waits_for_capacity() {
    let queue = KillSettlementQueue::default();
    for channel in 2..7 {
        queue.append(pending(
            channel,
            50,
            3,
            crate::combat::COMBAT01_INFLIGHT_LOOT_MINTS_PER_SCOPE_MAX / 4,
        ));
    }
    let held: Vec<_> = (0..4).map(|_| taken(queue.take(session(50), 3))).collect();
    assert_eq!(held[3].inflight_before(), 48);
    assert_eq!(queue.counts(), (1, 4, 64));
    assert!(matches!(
        queue.take(session(50), 3),
        TakeOutcome::CapacityWait
    ));
    // Finishing one gives its reservation back.
    let mut held = held.into_iter();
    held.next().expect("held").finish();
    assert_eq!(queue.counts(), (1, 3, 48));
    let fifth = taken(queue.take(session(50), 3));
    assert_eq!(fifth.inflight_before(), 48);
}

#[test]
fn a_dropped_or_requeued_entry_returns_to_the_front_and_frees_its_reservation() {
    let queue = KillSettlementQueue::default();
    queue.append(pending(2, 50, 3, 2));
    queue.append(pending(3, 50, 3, 1));
    let first = taken(queue.take(session(50), 3));
    let death = first.entry().expect("entry").facts.death;
    assert_eq!(queue.counts(), (1, 1, 2));
    first.requeue();
    assert_eq!(queue.counts(), (2, 0, 0));
    let again = taken(queue.take(session(50), 3));
    assert_eq!(again.entry().expect("entry").facts.death, death);
    drop(again);
    assert_eq!(queue.counts(), (2, 0, 0));
}

#[test]
fn take_matches_session_and_lease_generation() {
    let queue = KillSettlementQueue::default();
    queue.append(pending(2, 50, 3, 0));
    queue.append(pending(3, 51, 3, 0));
    assert!(queue.has_session(session(51)));
    assert!(!queue.has_session(session(52)));
    assert!(matches!(queue.take(session(50), 4), TakeOutcome::Empty));
    assert!(matches!(queue.take(session(52), 3), TakeOutcome::Empty));
    let other = taken(queue.take(session(51), 3));
    assert_eq!(
        other.entry().expect("entry").facts.principal.session,
        session(51)
    );
}

/// Asserts no `attack` guard is held while it settles, and replays scripted reports.
struct ScriptedSettle<'a> {
    attack: &'a AsyncMutex<ChannelAttackStates>,
    reports: RefCell<VecDeque<SettleReport>>,
    calls: Cell<usize>,
}

impl KillSettle for ScriptedSettle<'_> {
    async fn settle(
        &self,
        entry: &PendingKillSettlement,
        _: usize,
    ) -> Result<SettleReport, DurabilityError> {
        assert!(
            self.attack.try_lock().is_ok(),
            "a channel guard is held across the settle"
        );
        assert_eq!(entry.creature, "fixture:rat");
        self.calls.set(self.calls.get() + 1);
        Ok(self
            .reports
            .borrow_mut()
            .pop_front()
            .expect("scripted report"))
    }
}

fn report(verdict: SettleVerdict, no_progression: bool) -> SettleReport {
    SettleReport {
        verdict,
        no_progression,
    }
}

fn run(test: impl Future<Output = ()>) {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("runtime")
        .block_on(test);
}

#[test]
fn the_drain_settles_with_no_guard_held_and_stops_on_an_unknown_outcome() {
    run(async {
        let attack = AsyncMutex::new(ChannelAttackStates::default());
        for channel in 2..5 {
            attack
                .lock()
                .await
                .kills()
                .append(pending(channel, 50, 3, 1));
        }
        attack.lock().await.kills().append(pending(5, 51, 3, 1));
        let settler = ScriptedSettle {
            attack: &attack,
            reports: RefCell::new(VecDeque::from([
                report(SettleVerdict::Final, true),
                report(SettleVerdict::Retry, true),
            ])),
            calls: Cell::new(0),
        };
        assert_eq!(
            drain_session_kills(&attack, session(50), 3, &settler).await,
            DrainOutcome::Deferred
        );
        assert_eq!(settler.calls.get(), 2);
        // One settled; the unknown one is requeued with its reservation given back.
        assert_eq!(attack.lock().await.kills().counts(), (3, 0, 0));
        // The requeued entry keeps its logged flag, so `no_progression_binding` is logged once.
        let requeued = taken(attack.lock().await.kills().take(session(50), 3));
        assert!(requeued.entry().expect("entry").no_progression_logged);
        requeued.requeue();

        settler.reports.borrow_mut().extend([
            report(SettleVerdict::Final, true),
            report(SettleVerdict::Final, false),
        ]);
        assert_eq!(
            drain_session_kills(&attack, session(50), 3, &settler).await,
            DrainOutcome::Drained
        );
        assert_eq!(settler.calls.get(), 4);
        // The other session's entry is untouched.
        assert_eq!(attack.lock().await.kills().counts(), (1, 0, 0));
    });
}

#[test]
fn the_drain_defers_on_capacity_wait() {
    run(async {
        let attack = AsyncMutex::new(ChannelAttackStates::default());
        let blocker = {
            let states = attack.lock().await;
            for channel in 2..7 {
                states.kills().append(pending(
                    channel,
                    50,
                    3,
                    crate::combat::COMBAT01_INFLIGHT_LOOT_MINTS_PER_SCOPE_MAX / 4,
                ));
            }
            (0..4)
                .map(|_| taken(states.kills().take(session(50), 3)))
                .collect::<Vec<_>>()
        };
        let settler = ScriptedSettle {
            attack: &attack,
            reports: RefCell::new(VecDeque::new()),
            calls: Cell::new(0),
        };
        assert_eq!(
            drain_session_kills(&attack, session(50), 3, &settler).await,
            DrainOutcome::Deferred
        );
        assert_eq!(settler.calls.get(), 0);
        drop(blocker);
    });
}

#[test]
fn an_unknown_reward_table_row_is_no_loot_binding() {
    let mut table = CreatureRewardTable::default();
    assert_eq!(
        table.row("fixture:rat").err(),
        Some(crate::content::creature_reward::NoSettlementReason::NoLootBinding)
    );
    table.insert(
        "fixture:rat",
        Err(crate::content::creature_reward::NoSettlementReason::LootTableMissing),
    );
    assert_eq!(
        table.row("fixture:rat").err().map(|reason| reason.as_str()),
        Some("loot_table_missing")
    );
}

fn final_settles(attack: &AsyncMutex<ChannelAttackStates>, count: usize) -> ScriptedSettle<'_> {
    ScriptedSettle {
        attack,
        reports: RefCell::new(
            (0..count)
                .map(|_| report(SettleVerdict::Final, false))
                .collect(),
        ),
        calls: Cell::new(0),
    }
}

fn mark(outcome: KillRelease) -> KillReleaseMark {
    match outcome {
        KillRelease::Send(Some(mark)) => mark,
        other => panic!("expected a committing mark, found {other:?}"),
    }
}

#[test]
fn the_seal_finds_an_append_after_the_last_take() {
    let queue = KillSettlementQueue::default();
    let principal = (session(50), 3);
    // An append after the drain's last take and before the seal.
    assert_eq!(queue.append(pending(2, 50, 3, 0)), AppendOutcome::Queued);
    assert_eq!(queue.seal(principal), Seal::Queued);
    assert_eq!(queue.parked(principal), None);
    // An in-flight settle of the principal also holds the seal back.
    let in_flight = taken(queue.take(session(50), 3));
    assert_eq!(queue.seal(principal), Seal::InFlight);
    in_flight.finish();
    // Another principal's entry does not.
    assert_eq!(queue.append(pending(3, 51, 3, 0)), AppendOutcome::Queued);
    assert_eq!(queue.append(pending(4, 50, 4, 0)), AppendOutcome::Queued);
    assert!(matches!(queue.seal(principal), Seal::Sealed(_)));
    assert_eq!(
        queue.parked(principal),
        Some((ReleasePhase::Sealed, vec![]))
    );
}

#[test]
fn the_handshake_settles_every_own_entry_before_it_marks_committing() {
    run(async {
        let attack = AsyncMutex::new(ChannelAttackStates::default());
        for channel in 2..4 {
            attack
                .lock()
                .await
                .kills()
                .append(pending(channel, 50, 3, 1));
        }
        let settler = final_settles(&attack, 2);
        let mark = mark(release_handshake(&attack, session(50), 3, &settler).await);
        assert_eq!(settler.calls.get(), 2);
        let kills = attack.lock().await;
        assert_eq!(kills.kills().counts(), (0, 0, 0));
        assert_eq!(
            kills.kills().parked((session(50), 3)),
            Some((ReleasePhase::Committing, vec![]))
        );
        mark.settle(kills.kills(), ReleaseEnd::Committed);
        mark.forget(kills.kills());
        assert_eq!(kills.kills().parked((session(50), 3)), None);
    });
}

#[test]
fn a_deferred_drain_marks_nothing() {
    run(async {
        let attack = AsyncMutex::new(ChannelAttackStates::default());
        attack.lock().await.kills().append(pending(2, 50, 3, 1));
        let settler = ScriptedSettle {
            attack: &attack,
            reports: RefCell::new(VecDeque::from([report(SettleVerdict::Retry, false)])),
            calls: Cell::new(0),
        };
        assert_eq!(
            release_handshake(&attack, session(50), 3, &settler).await,
            KillRelease::Deferred
        );
        let kills = attack.lock().await;
        assert_eq!(kills.kills().counts(), (1, 0, 0));
        assert_eq!(kills.kills().parked((session(50), 3)), None);
    });
}

/// Another drain owns the principal's only entry: the release defers once instead of
/// spinning on the queue until that settle ends.
#[test]
fn an_entry_another_drain_settles_defers_the_release() {
    run(async {
        let attack = AsyncMutex::new(ChannelAttackStates::default());
        attack.lock().await.kills().append(pending(2, 50, 3, 0));
        let other = taken(attack.lock().await.kills().take(session(50), 3));
        let settler = final_settles(&attack, 0);
        assert_eq!(
            release_handshake(&attack, session(50), 3, &settler).await,
            KillRelease::Deferred
        );
        assert_eq!(settler.calls.get(), 0);
        assert_eq!(attack.lock().await.kills().parked((session(50), 3)), None);
        // Once the other drain finishes, the retry seals and commits.
        other.finish();
        let mark = mark(release_handshake(&attack, session(50), 3, &settler).await);
        mark.settle(attack.lock().await.kills(), ReleaseEnd::Committed);
    });
}

/// One kill parked on each side of the step 4 critical section.
#[test]
fn a_park_before_the_commit_point_aborts_and_one_after_it_is_committing() {
    run(async {
        let attack = AsyncMutex::new(ChannelAttackStates::default());
        let principal = (session(50), 3);
        // Sealed by an earlier pass; a kill whose D132 winner is the releasing session is
        // parked before the commit point, with its winner unchanged.
        assert!(matches!(
            attack.lock().await.kills().seal(principal),
            Seal::Sealed(_)
        ));
        assert_eq!(
            attack.lock().await.kills().append(pending(2, 50, 3, 1)),
            AppendOutcome::Parked(ReleasePhase::Sealed)
        );
        assert_eq!(attack.lock().await.kills().counts(), (0, 0, 0));
        // The commit point aborts, the parked entry returns to the drain and is settled for
        // its winner before the mark moves to `committing`.
        let settler = final_settles(&attack, 1);
        let mark = mark(release_handshake(&attack, session(50), 3, &settler).await);
        assert_eq!(settler.calls.get(), 1);
        // After the commit point a park is in phase `committing`.
        assert_eq!(
            attack.lock().await.kills().append(pending(3, 50, 3, 1)),
            AppendOutcome::Parked(ReleasePhase::Committing)
        );
        let kills = attack.lock().await;
        assert_eq!(
            kills.kills().parked(principal),
            Some((ReleasePhase::Committing, vec![ReleasePhase::Committing]))
        );
        // A committing park does not abort a second commit point.
        assert!(kills.kills().commit_point(mark));
        // Committed: the late kill is `principal_gone`, credited to no one, and nothing for
        // the released identity is left queued or parked.
        mark.settle(kills.kills(), ReleaseEnd::Committed);
        assert_eq!(kills.kills().counts(), (0, 0, 0));
        assert_eq!(
            kills.kills().parked(principal),
            Some((ReleasePhase::Committing, vec![]))
        );
        assert!(!kills.kills().has_session(session(50)));
    });
}

#[test]
fn a_retryable_release_failure_requeues_the_parked_entries() {
    run(async {
        let attack = AsyncMutex::new(ChannelAttackStates::default());
        let settler = final_settles(&attack, 2);
        let mark = mark(release_handshake(&attack, session(50), 3, &settler).await);
        attack.lock().await.kills().append(pending(2, 50, 3, 1));
        mark.settle(attack.lock().await.kills(), ReleaseEnd::Retryable);
        assert_eq!(attack.lock().await.kills().parked((session(50), 3)), None);
        assert_eq!(attack.lock().await.kills().counts(), (1, 0, 0));
        // The resumed session settles it, and its next kill enqueues for it.
        assert_eq!(
            drain_session_kills(&attack, session(50), 3, &settler).await,
            DrainOutcome::Drained
        );
        assert_eq!(settler.calls.get(), 1);
        assert_eq!(
            attack.lock().await.kills().append(pending(3, 50, 3, 1)),
            AppendOutcome::Queued
        );
    });
}

#[test]
fn an_unknown_release_keeps_the_mark_until_the_retry_reconciles() {
    run(async {
        for (end, queued) in [(ReleaseEnd::Retryable, 1), (ReleaseEnd::Committed, 0)] {
            let attack = AsyncMutex::new(ChannelAttackStates::default());
            let principal = (session(50), 3);
            let settler = final_settles(&attack, 0);
            let first = mark(release_handshake(&attack, session(50), 3, &settler).await);
            attack.lock().await.kills().append(pending(2, 50, 3, 1));
            first.settle(attack.lock().await.kills(), ReleaseEnd::Unknown);
            assert_eq!(
                attack.lock().await.kills().parked(principal),
                Some((ReleasePhase::Committing, vec![ReleasePhase::Committing]))
            );
            // The next attempt runs the handshake again; the committing park does not abort.
            let retry = mark(release_handshake(&attack, session(50), 3, &settler).await);
            assert_eq!(settler.calls.get(), 0);
            // The retried transaction reads the row: non-terminal requeues, terminal frees.
            retry.settle(attack.lock().await.kills(), end);
            assert_eq!(attack.lock().await.kills().counts(), (queued, 0, 0));
        }
    });
}

#[test]
fn concurrent_releases_share_the_mark_until_the_last_settles() {
    run(async {
        for (end, queued) in [(ReleaseEnd::Retryable, 2), (ReleaseEnd::Committed, 0)] {
            let attack = AsyncMutex::new(ChannelAttackStates::default());
            let principal = (session(50), 3);
            let settler = final_settles(&attack, 0);
            // A grace expiry and a mismatch release of one lost epoch hold the same mark.
            let expiry = mark(release_handshake(&attack, session(50), 3, &settler).await);
            let mismatch = mark(release_handshake(&attack, session(50), 3, &settler).await);
            assert_eq!(attack.lock().await.kills().holders(principal), Some(2));
            attack.lock().await.kills().append(pending(2, 50, 3, 1));
            // One reconciles as lifted while the other is still in flight: the mark stays.
            mismatch.settle(attack.lock().await.kills(), ReleaseEnd::Retryable);
            assert_eq!(attack.lock().await.kills().holders(principal), Some(1));
            assert_eq!(
                attack.lock().await.kills().append(pending(3, 50, 3, 1)),
                AppendOutcome::Parked(ReleasePhase::Committing)
            );
            assert!(!attack.lock().await.kills().has_session(session(50)));
            expiry.settle(attack.lock().await.kills(), end);
            assert_eq!(attack.lock().await.kills().counts(), (queued, 0, 0));
        }
    });
}

/// Codex 4202610727: a hold whose mark another holder's abort cleared acts on nothing, even
/// under the principal's next mark.
#[test]
fn a_hold_of_a_cleared_mark_does_not_touch_the_next_mark() {
    let queue = KillSettlementQueue::default();
    let principal = (session(50), 3);
    let sealed = |seal| match seal {
        Seal::Sealed(hold) => hold,
        other => panic!("expected a seal, found {other:?}"),
    };
    // A grace expiry and a mismatch release seal the same mark.
    let first = sealed(queue.seal(principal));
    let second = sealed(queue.seal(principal));
    assert_eq!(queue.holders(principal), Some(2));
    // A kill parks before the commit point: the first commit point aborts and clears the mark.
    assert_eq!(
        queue.append(pending(2, 50, 3, 1)),
        AppendOutcome::Parked(ReleasePhase::Sealed)
    );
    assert!(!queue.commit_point(first));
    assert_eq!(queue.parked(principal), None);
    // The first release drains the entry and seals again: a new mark of the principal.
    taken(queue.take(session(50), 3)).finish();
    let replacement = sealed(queue.seal(principal));
    assert_eq!(queue.holders(principal), Some(1));
    // The second release's hold commits nothing and settles nothing on the new mark.
    assert!(!queue.commit_point(second));
    second.settle(&queue, ReleaseEnd::Retryable);
    second.settle(&queue, ReleaseEnd::Committed);
    second.reconcile(&queue, ReleaseEnd::Retryable);
    second.forget(&queue);
    assert_eq!(
        queue.parked(principal),
        Some((ReleasePhase::Sealed, vec![]))
    );
    assert_eq!(queue.hold_slots(), vec![replacement.slot]);
    // The replacement goes through, and at quiescence no hold is counted.
    assert!(queue.commit_point(replacement));
    replacement.settle(&queue, ReleaseEnd::Committed);
    replacement.forget(&queue);
    assert_eq!(queue.hold_slots(), Vec::<u64>::new());
    assert_eq!(queue.parked(principal), None);
}

/// Every hold counted on a mark is a live hold: settles and stale holds leave none behind.
#[test]
fn the_holder_count_matches_the_live_holds_at_quiescence() {
    run(async {
        for end in [
            ReleaseEnd::Retryable,
            ReleaseEnd::Unknown,
            ReleaseEnd::Committed,
        ] {
            let attack = AsyncMutex::new(ChannelAttackStates::default());
            let settler = final_settles(&attack, 0);
            let expiry = mark(release_handshake(&attack, session(50), 3, &settler).await);
            let mismatch = mark(release_handshake(&attack, session(50), 3, &settler).await);
            assert_eq!(attack.lock().await.kills().hold_slots().len(), 2);
            expiry.settle(attack.lock().await.kills(), end);
            // A hold settled twice is not counted off twice.
            expiry.settle(attack.lock().await.kills(), end);
            assert_eq!(attack.lock().await.kills().hold_slots().len(), 1);
            mismatch.settle(attack.lock().await.kills(), end);
            assert_eq!(attack.lock().await.kills().hold_slots(), Vec::<u64>::new());
        }
    });
}

#[test]
fn a_committed_release_is_not_undone_by_a_retryable_one() {
    run(async {
        let attack = AsyncMutex::new(ChannelAttackStates::default());
        let principal = (session(50), 3);
        let settler = final_settles(&attack, 0);
        let expiry = mark(release_handshake(&attack, session(50), 3, &settler).await);
        let mismatch = mark(release_handshake(&attack, session(50), 3, &settler).await);
        expiry.settle(attack.lock().await.kills(), ReleaseEnd::Committed);
        attack.lock().await.kills().append(pending(2, 50, 3, 1));
        mismatch.settle(attack.lock().await.kills(), ReleaseEnd::Retryable);
        assert_eq!(attack.lock().await.kills().counts(), (0, 0, 0));
        assert_eq!(
            attack.lock().await.kills().parked(principal),
            Some((ReleasePhase::Committing, vec![ReleasePhase::Committing]))
        );
        expiry.forget(attack.lock().await.kills());
        assert_eq!(attack.lock().await.kills().parked(principal), None);
    });
}

#[test]
fn a_resumed_epoch_clears_a_mark_an_unknown_outcome_left() {
    run(async {
        let attack = AsyncMutex::new(ChannelAttackStates::default());
        let principal = (session(50), 3);
        let settler = final_settles(&attack, 1);
        let lost = mark(release_handshake(&attack, session(50), 3, &settler).await);
        attack.lock().await.kills().append(pending(2, 50, 3, 1));
        lost.settle(attack.lock().await.kills(), ReleaseEnd::Unknown);
        assert_eq!(attack.lock().await.kills().holders(principal), Some(0));
        // Only parked: a drain of the live session would not see it.
        assert!(!attack.lock().await.kills().has_session(session(50)));
        attack.lock().await.kills().release_orphaned(session(50));
        assert_eq!(attack.lock().await.kills().parked(principal), None);
        assert!(attack.lock().await.kills().has_session(session(50)));
        assert_eq!(
            drain_session_kills(&attack, session(50), 3, &settler).await,
            DrainOutcome::Drained
        );
        assert_eq!(
            attack.lock().await.kills().append(pending(3, 50, 3, 1)),
            AppendOutcome::Queued
        );
    });
}

#[test]
fn a_held_mark_is_not_an_orphan() {
    run(async {
        let attack = AsyncMutex::new(ChannelAttackStates::default());
        let principal = (session(50), 3);
        let settler = final_settles(&attack, 0);
        let _held = mark(release_handshake(&attack, session(50), 3, &settler).await);
        attack.lock().await.kills().append(pending(2, 50, 3, 1));
        attack.lock().await.kills().release_orphaned(session(50));
        assert_eq!(
            attack.lock().await.kills().parked(principal),
            Some((ReleasePhase::Committing, vec![ReleasePhase::Committing]))
        );
    });
}

#[test]
fn task_board_gate_includes_queued_inflight_and_parked_deaths() {
    let queue = KillSettlementQueue::default();
    assert_eq!(queue.pending_principals(), Some(Vec::new()));
    assert!(!queue.has_pending());
    queue.append(pending(3, 50, 3, 0));
    queue.append(pending(4, 51, 3, 0));
    assert!(matches!(queue.seal((session(52), 3)), Seal::Sealed(_)));
    assert_eq!(
        queue.append(pending(5, 52, 3, 0)),
        AppendOutcome::Parked(ReleasePhase::Sealed)
    );
    let TakeOutcome::Taken(taken) = queue.take(session(50), 3) else {
        panic!("the first queued death must enter settlement");
    };
    assert_eq!(
        queue.pending_principals(),
        Some(vec![session(50), session(51), session(52)])
    );
    assert!(
        queue.has_pending(),
        "a command cannot pass while another drain holds an entry"
    );
    taken.finish();
    queue.discard_gone(session(51), None);
    assert!(
        !queue.has_session(session(52)),
        "parked entries are invisible to the ordinary session drain"
    );
    assert_eq!(queue.pending_principals(), Some(vec![session(52)]));
    assert!(
        queue.has_pending(),
        "the post-lane recheck must also reject parked work"
    );
    queue.discard_gone(session(52), None);
    assert!(!queue.has_pending());
}

#[test]
fn an_entry_whose_principal_has_no_live_session_is_freed() {
    let queue = KillSettlementQueue::default();
    queue.append(pending(3, 50, 3, 0));
    queue.append(pending(4, 51, 2, 0));
    assert!(matches!(queue.seal((session(50), 2)), Seal::Sealed(_)));
    queue.append(pending(5, 50, 2, 0));
    // Lease generation 3 is live: generation 2's parked entry and its mark are gone.
    queue.discard_gone(session(50), Some(3));
    assert_eq!(queue.counts(), (2, 0, 0));
    assert_eq!(queue.parked((session(50), 2)), None);
    // So is a queued entry of generation 2.
    assert_eq!(queue.append(pending(2, 50, 2, 0)), AppendOutcome::Queued);
    queue.discard_gone(session(50), Some(3));
    assert_eq!(queue.counts(), (2, 0, 0));
    // The session is over: nothing of it is left; the other session's entry stays.
    queue.discard_gone(session(50), None);
    assert_eq!(queue.counts(), (1, 0, 0));
    assert!(!queue.has_session(session(50)));
}

#[test]
fn parked_entries_count_toward_killrw_rl_01() {
    let queue = KillSettlementQueue::default();
    assert!(matches!(queue.seal((session(50), 3)), Seal::Sealed(_)));
    for channel in 2..(2 + KILLRW_RL_01_UNSETTLED_ENTRIES_PER_CHANNEL_MAX as u8) {
        assert_eq!(
            queue.append(pending(channel, 50, 3, 0)),
            AppendOutcome::Parked(ReleasePhase::Sealed)
        );
    }
    assert_eq!(queue.append(pending(200, 51, 3, 0)), AppendOutcome::Full);
    // A parked death is deduplicated like a queued one.
    assert_eq!(queue.append(pending(2, 50, 3, 0)), AppendOutcome::Duplicate);
}

/// LOOT-LIVE-1: a pinned Channel runtime with one creature at (101, 100, 7) that a 20-point lab
/// hit has killed, its death projected as `record_creature_kill` leaves it.
fn runtime_with_killed_creature() -> (ChannelRuntimeV1, ExactActorRef) {
    let world = WorldId::decode(&id(1)).expect("world");
    let pin =
        oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin::from_activation(
            world,
            1,
            [1; 32],
            [2; 32],
            [3; 32],
            [4; 32],
            (100, 100, 7),
        );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        ChannelId::decode(&id(0x61)).expect("channel"),
        crate::foundation::NodeId::decode(&id(0x62)).expect("node"),
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        4,
        pin,
    )
    .expect("runtime");
    let creature = runtime
        .admit_pinned_test_creature(crate::foundation::MovementLocalPosition {
            x: 101,
            y: 100,
            floor: 7,
        })
        .expect("creature");
    runtime
        .commit_monster_lab_damage(creature, b"loot-live-1", 20)
        .expect("lethal hit");
    let mut death = runtime.borrow_combat_death();
    let receipt = death.committed_lethal_receipt(creature).expect("receipt");
    death
        .project_committed_lethal(receipt)
        .expect("projected death");
    (runtime, creature)
}

/// A settled entry whose killed actor is `creature`: the runtime's projected corpse.
fn entry_for(creature: ExactActorRef) -> PendingKillSettlement {
    let mut entry = pending(2, 50, 3, 1);
    entry.target = creature;
    entry
}

fn mint(seed: u8) -> crate::durability::item_mint::CommittedItemMint {
    crate::durability::item_mint::CommittedItemMint {
        transaction_id: id(seed),
        event_id: id(seed.wrapping_add(1)),
        item_instance_id: id(seed.wrapping_add(2)),
        occurred_at_unix_ms: 1_000,
        envelope_sha256: [seed; 32],
    }
}

fn committed(corpse: u8) -> Result<Option<CommittedCorpseLoot>, CombatDeathRewardLootError> {
    Ok(Some(CommittedCorpseLoot {
        corpse: mint(corpse),
        entries: vec![mint(corpse.wrapping_add(10))],
    }))
}

#[test]
fn a_committed_corpse_binds_to_the_killed_actors_projection() {
    let (mut runtime, creature) = runtime_with_killed_creature();
    let entry = entry_for(creature);
    assert!(runtime.visible_corpses().is_empty());
    assert_eq!(
        bind_settled_corpse(&mut runtime, &entry, &committed(20)),
        CorpseBind::Bound
    );
    let corpse = runtime
        .bound_corpse(creature.corpse_identity())
        .expect("a visible corpse");
    assert_eq!(corpse.item.item_instance_id, mint(20).item_instance_id);
    assert_eq!(corpse.item.family, "Item");
    assert_eq!(corpse.item.production_key, "oteryn:item.corpse");
    assert_eq!(corpse.item.revision_ref, "definition-r1");
    assert_eq!(
        corpse.position,
        crate::foundation::MovementLocalPosition {
            x: 101,
            y: 100,
            floor: 7
        }
    );
    assert_eq!(runtime.visible_corpses().len(), 1);
}

#[test]
fn a_replayed_settle_binds_the_same_corpse_once() {
    let (mut runtime, creature) = runtime_with_killed_creature();
    let entry = entry_for(creature);
    assert_eq!(
        bind_settled_corpse(&mut runtime, &entry, &committed(20)),
        CorpseBind::Bound
    );
    let before = runtime.visible_corpses();
    // A Retry settle replays the same committed corpse MINT (`AlreadyCommitted`).
    assert_eq!(
        bind_settled_corpse(&mut runtime, &entry, &committed(20)),
        CorpseBind::Bound
    );
    assert_eq!(runtime.visible_corpses(), before);
}

#[test]
fn another_item_never_rebinds_a_bound_corpse() {
    let (mut runtime, creature) = runtime_with_killed_creature();
    let entry = entry_for(creature);
    assert_eq!(
        bind_settled_corpse(&mut runtime, &entry, &committed(20)),
        CorpseBind::Bound
    );
    assert_eq!(
        bind_settled_corpse(&mut runtime, &entry, &committed(40)),
        CorpseBind::Refused(CarrierError::CorpseProjectionConflict)
    );
    let corpse = runtime
        .bound_corpse(creature.corpse_identity())
        .expect("a visible corpse");
    assert_eq!(corpse.item.item_instance_id, mint(20).item_instance_id);
}

#[test]
fn no_committed_corpse_binds_nothing() {
    let (mut runtime, creature) = runtime_with_killed_creature();
    let entry = entry_for(creature);
    let refused = Err(CombatDeathRewardLootError::Corpse(
        ItemMintError::CapacityExceeded,
    ));
    assert_eq!(
        bind_settled_corpse(&mut runtime, &entry, &refused),
        CorpseBind::NoCorpse
    );
    assert!(runtime.visible_corpses().is_empty());
}

#[test]
fn a_corpse_committed_before_a_refused_loot_entry_still_binds() {
    let (mut runtime, creature) = runtime_with_killed_creature();
    let entry = entry_for(creature);
    // A later entry's MINT was refused finally; the corpse it went into is committed (D52).
    let partial = Err(CombatDeathRewardLootError::Mint(
        ItemMintError::AuthorityRejected,
        mint(20),
    ));
    assert_eq!(
        bind_settled_corpse(&mut runtime, &entry, &partial),
        CorpseBind::Bound
    );
    let corpse = runtime
        .bound_corpse(creature.corpse_identity())
        .expect("a visible corpse");
    assert_eq!(corpse.item.item_instance_id, mint(20).item_instance_id);
    // A Retry settle that later commits every entry replays the same corpse.
    assert_eq!(
        bind_settled_corpse(&mut runtime, &entry, &committed(20)),
        CorpseBind::Bound
    );
    assert_eq!(runtime.visible_corpses().len(), 1);
}

#[test]
fn a_corpse_of_another_channel_generation_is_refused() {
    let (mut runtime, _) = runtime_with_killed_creature();
    // The entry's actor belongs to another Channel's scope generation (D52).
    let foreign = pending(2, 50, 3, 1);
    assert!(matches!(
        bind_settled_corpse(&mut runtime, &foreign, &committed(20)),
        CorpseBind::Refused(_)
    ));
    assert!(runtime.visible_corpses().is_empty());
}

#[test]
fn a_live_actor_without_a_projected_death_is_refused() {
    let (mut runtime, _) = runtime_with_killed_creature();
    let living = runtime
        .admit_pinned_test_creature(crate::foundation::MovementLocalPosition {
            x: 102,
            y: 100,
            floor: 7,
        })
        .expect("creature");
    let mut entry = pending(2, 50, 3, 1);
    entry.target = living;
    assert_eq!(
        bind_settled_corpse(&mut runtime, &entry, &committed(20)),
        CorpseBind::Refused(CarrierError::CommittedLethalUnavailable)
    );
    assert!(runtime.visible_corpses().is_empty());
}

/// Kill another creature of `runtime` standing at `position` and project its death.
fn kill_creature_at(
    runtime: &mut ChannelRuntimeV1,
    position: crate::foundation::MovementLocalPosition,
    occurrence: &[u8],
) -> ExactActorRef {
    let creature = runtime
        .admit_pinned_test_creature(position)
        .expect("creature");
    runtime
        .commit_monster_lab_damage(creature, occurrence, 20)
        .expect("lethal hit");
    let mut death = runtime.borrow_combat_death();
    let receipt = death.committed_lethal_receipt(creature).expect("receipt");
    death
        .project_committed_lethal(receipt)
        .expect("projected death");
    creature
}

const SECOND_CREATURE: crate::foundation::MovementLocalPosition =
    crate::foundation::MovementLocalPosition {
        x: 102,
        y: 100,
        floor: 7,
    };

/// Codex 4248192466: an accepted kill pins its corpse projection against eviction until its
/// settle is final; a Retry keeps the pin, and a final settle releases it after the bind.
#[test]
fn an_accepted_kill_pins_its_corpse_until_its_settle_is_final() {
    let (mut runtime, creature) = runtime_with_killed_creature();
    let queue = KillSettlementQueue::default();
    assert!(!runtime.corpse_projection_pinned(creature));
    assert_eq!(
        accept_kill(&mut runtime, &queue, entry_for(creature)),
        AppendOutcome::Queued
    );
    assert!(runtime.corpse_projection_pinned(creature));
    // A replayed append of the same death keeps its one pin.
    assert_eq!(
        accept_kill(&mut runtime, &queue, entry_for(creature)),
        AppendOutcome::Duplicate
    );
    assert!(runtime.corpse_projection_pinned(creature));
    let in_flight = taken(queue.take(session(50), 3));
    let entry = in_flight.entry().expect("entry");
    release_settled_corpse(&mut runtime, entry, SettleVerdict::Retry);
    assert!(runtime.corpse_projection_pinned(creature));
    assert_eq!(
        bind_settled_corpse(&mut runtime, entry, &committed(20)),
        CorpseBind::Bound
    );
    release_settled_corpse(&mut runtime, entry, SettleVerdict::Final);
    assert!(!runtime.corpse_projection_pinned(creature));
    in_flight.finish();
    // Only the protection from eviction is released: the bound corpse stays visible.
    assert!(runtime.retains_corpse_projection(creature));
    assert_eq!(runtime.visible_corpses().len(), 1);
}

/// Codex 4248192466: a kill parked under a `releasing` mark is accepted and pins its corpse.
#[test]
fn a_parked_kill_pins_its_corpse() {
    let (mut runtime, creature) = runtime_with_killed_creature();
    let queue = KillSettlementQueue::default();
    assert!(matches!(queue.seal((session(50), 3)), Seal::Sealed(_)));
    assert_eq!(
        accept_kill(&mut runtime, &queue, entry_for(creature)),
        AppendOutcome::Parked(ReleasePhase::Sealed)
    );
    assert!(runtime.corpse_projection_pinned(creature));
}

/// Codex 4248192466: a kill the full queue refuses pins nothing and leaves the accepted kills'
/// pins in place, so its projection can evict only unpinned ones.
#[test]
fn a_kill_the_full_queue_refuses_pins_nothing() {
    let (mut runtime, first) = runtime_with_killed_creature();
    let queue = KillSettlementQueue::default();
    assert_eq!(
        accept_kill(&mut runtime, &queue, entry_for(first)),
        AppendOutcome::Queued
    );
    for channel in 3..(2 + KILLRW_RL_01_UNSETTLED_ENTRIES_PER_CHANNEL_MAX as u8) {
        assert_eq!(
            queue.append(pending(channel, 50, 3, 0)),
            AppendOutcome::Queued
        );
    }
    let second = kill_creature_at(&mut runtime, SECOND_CREATURE, b"loot-live-1-second");
    let mut late = pending(200, 51, 3, 0);
    late.target = second;
    assert_eq!(accept_kill(&mut runtime, &queue, late), AppendOutcome::Full);
    assert!(runtime.corpse_projection_pinned(first));
    assert!(!runtime.corpse_projection_pinned(second));
}

/// Codex 4248192466: an entry freed without a settle (`principal_gone`) loses its pin at the
/// next accepted kill, so the pins stay those of held entries and never leak.
#[test]
fn the_pin_of_an_entry_freed_without_a_settle_is_released() {
    let (mut runtime, first) = runtime_with_killed_creature();
    let queue = KillSettlementQueue::default();
    assert_eq!(
        accept_kill(&mut runtime, &queue, entry_for(first)),
        AppendOutcome::Queued
    );
    queue.discard_gone(session(50), None);
    let second = kill_creature_at(&mut runtime, SECOND_CREATURE, b"loot-live-1-second");
    let mut next = pending(3, 51, 3, 0);
    next.target = second;
    assert_eq!(
        accept_kill(&mut runtime, &queue, next),
        AppendOutcome::Queued
    );
    assert!(!runtime.corpse_projection_pinned(first));
    assert!(runtime.corpse_projection_pinned(second));
}

/// Codex 4248192466: an entry requeued after its final settle released its pin (a cancelled
/// drain) regains the pin at the next accepted kill.
#[test]
fn a_requeued_entry_regains_its_pin_at_the_next_accepted_kill() {
    let (mut runtime, first) = runtime_with_killed_creature();
    let queue = KillSettlementQueue::default();
    assert_eq!(
        accept_kill(&mut runtime, &queue, entry_for(first)),
        AppendOutcome::Queued
    );
    let in_flight = taken(queue.take(session(50), 3));
    release_settled_corpse(
        &mut runtime,
        in_flight.entry().expect("entry"),
        SettleVerdict::Final,
    );
    assert!(!runtime.corpse_projection_pinned(first));
    in_flight.requeue();
    let second = kill_creature_at(&mut runtime, SECOND_CREATURE, b"loot-live-1-second");
    let mut next = pending(3, 51, 3, 0);
    next.target = second;
    assert_eq!(
        accept_kill(&mut runtime, &queue, next),
        AppendOutcome::Queued
    );
    assert!(runtime.corpse_projection_pinned(first));
    assert!(runtime.corpse_projection_pinned(second));
}

#[test]
fn prey_loot_death_snapshot_survives_replay_after_bonus_changes() {
    let (runtime, creature) = runtime_with_killed_creature();
    let queue = KillSettlementQueue::default();
    assert_eq!(queue.prey_at_death(&runtime, creature, 40), 40);
    assert_eq!(queue.prey_at_death(&runtime, creature, 0), 40);
    assert_eq!(queue.prey_at_death(&runtime, creature, 25), 40);
    let unboosted = KillSettlementQueue::default();
    assert_eq!(unboosted.prey_at_death(&runtime, creature, 0), 0);
    assert_eq!(unboosted.prey_at_death(&runtime, creature, 40), 0);
    assert_eq!(queue.state().prey_loot.len(), 1);
}

#[test]
fn prey_mutation_waits_for_captured_reward_settlement() {
    let queue = KillSettlementQueue::default();
    let entry = pending(1, 2, 1, 1);
    let character = entry.facts.principal.character;
    assert!(!queue.blocks_prey(character.as_bytes()));
    assert!(matches!(queue.append(entry), AppendOutcome::Queued));
    assert!(queue.blocks_prey(character.as_bytes()));
    let TakeOutcome::Taken(taken) = queue.take(session(2), 1) else {
        panic!("queued reward");
    };
    assert!(queue.blocks_prey(character.as_bytes()));
    taken.finish();
    assert!(!queue.blocks_prey(character.as_bytes()));
}

/// Crystal `ondroploot__base.lua:18-21` rolls with Gut; `ondroploot_prey.lua` and
/// `ondroploot_hazard.lua:36` roll the same list again without it.
#[test]
fn gut_widens_the_base_roll_and_no_later_roll() {
    let mut table = row(2).loot_table.clone();
    for entry in &mut table.entries {
        entry.details.creature_product = true;
    }
    let base = table.entries.len();
    let prey = table.entries.clone();
    table.entries.extend(prey);
    apply_gut_to_base_roll(&mut table, base, 1_200);
    apply_scheduled_loot_rate(&mut table, 200, "oteryn:creature.rat");
    let gut: Vec<_> = table
        .entries
        .iter()
        .map(|entry| {
            (
                entry.details.gut_bonus_hundredths,
                entry.details.gut_extra_rolls,
            )
        })
        .collect();
    assert_eq!(gut, [(1_200, 1), (1_200, 1), (0, 1), (0, 1)]);
}

#[test]
fn talisman_spoils_scales_each_chance_rounds_up_and_caps() {
    let mut table = row(3).loot_table.clone();
    table.entries[0].probability_ppm = Some(1);
    table.entries[1].probability_ppm = Some(500_000);
    table.entries[2].probability_ppm = None;
    apply_talisman_loot_bonus(&mut table, 300);
    assert_eq!(table.entries[0].probability_ppm, Some(2));
    assert_eq!(table.entries[1].probability_ppm, Some(515_000));
    assert_eq!(table.entries[2].probability_ppm, None);

    table.entries[0].probability_ppm = Some(999_999);
    apply_talisman_loot_bonus(&mut table, i64::MAX);
    assert_eq!(table.entries[0].probability_ppm, Some(1_000_000));
}

#[test]
fn worldchg_native_death_uses_carrier_floor_not_overlay_floor() {
    use crate::durability::world_event::changes::counters::{CounterKind, Credit};
    let position = crate::foundation::MovementLocalPosition {
        x: 33530,
        y: 31630,
        floor: 14,
    };
    assert_eq!(
        super::world_change_credits("oteryn:creature.seacrest_serpent", position),
        vec![(CounterKind::FireFeathered, Credit::Kill(0))]
    );
    assert!(
        super::world_change_credits(
            "oteryn:creature.seacrest_serpent",
            crate::foundation::MovementLocalPosition {
                floor: -14,
                ..position
            }
        )
        .is_empty()
    );
}

#[test]
fn pubproj_physical_source_batch_keeps_original_occurrence_on_retry_without_rewards() {
    let (mut runtime, target) = runtime_with_killed_creature();
    let (death, _) = runtime
        .borrow_combat_death()
        .projected_death(target)
        .expect("sealed physical death");
    let queue = KillSettlementQueue::default();
    queue.statistics().capture(
        &runtime,
        target,
        death,
        "oteryn:creature.rat",
        false,
        1790000000000,
    );
    let first = queue
        .statistics()
        .batch(1790000000001, true)
        .expect("first batch");
    assert_eq!(first.events.len(), 1);
    let retry = queue
        .statistics()
        .batch(1790000000002, true)
        .expect("retry before ACK");
    assert_eq!(
        retry.events, first.events,
        "lost batch ACK cannot move the occurrence's UTC day"
    );
    queue.statistics().acknowledge(&first);
    queue.statistics().capture(
        &runtime,
        target,
        death,
        "oteryn:creature.rat",
        false,
        1790086400000,
    );
    assert!(
        queue
            .statistics()
            .batch(1790086400001, true)
            .expect("new cut")
            .events
            .is_empty(),
        "same physical death cannot be counted under a later day"
    );
    assert_eq!(
        queue.counts(),
        (0, 0, 0),
        "no reward row or credited Character is required for capture"
    );
}
#[test]
fn pubproj_physical_source_invalid_key_and_regressed_clock_hold_coverage() {
    let (mut runtime, target) = runtime_with_killed_creature();
    let (death, _) = runtime
        .borrow_combat_death()
        .projected_death(target)
        .expect("sealed physical death");
    for key in ["player", "unknown"] {
        let queue = KillSettlementQueue::default();
        queue
            .statistics()
            .capture(&runtime, target, death, key, false, 1790000000000);
        let batch = queue
            .statistics()
            .batch(1790000000001, true)
            .expect("quarantined source cut");
        assert!(batch.events.is_empty());
        assert!(
            batch.gap_ms.is_some(),
            "invalid source cannot become known zero"
        );
    }
    let queue = KillSettlementQueue::default();
    assert!(queue.statistics().batch(1790000000000, true).is_some());
    assert!(
        queue.statistics().batch(1789999999999, true).is_none(),
        "unsafe clock cannot advance coverage"
    );
    assert!(
        queue
            .statistics()
            .batch(1790000000001, true)
            .expect("reconciled clock cut")
            .gap_ms
            .is_some()
    );
}

#[test]
fn srx3_soulpit_boss_xp_is_rowless_and_never_ordinary_progression() {
    let ordinary = pending(2, 50, 3, 1);
    assert_eq!(ordinary.experience(), Some(ExactI64::new(5)));
    let mut boss = PendingKillSettlement::without_materialization(
        ordinary.facts,
        "oteryn:creature.rat".into(),
        None,
        ordinary.ground,
        ordinary.target,
        ordinary.activity_observed_at,
    );
    boss.soulpit_experience = Some(ExactI64::new(140));
    assert_eq!(
        boss.experience(),
        Some(ExactI64::new(140)),
        "Crystal stack40 grants 28x base XP independently of any corpse qualification"
    );
    assert!(boss.row.is_none());
    assert!(boss.bosstiary_only.is_none());
    assert!(boss.boss_reward.is_none());
    assert!(boss.activity_death.is_none());
    assert!(boss.forge.is_none());
    assert!(boss.echo.is_none());
    assert!(boss.grizzly.is_none());
    boss.soulpit_experience = None;
    assert_eq!(
        boss.experience(),
        None,
        "ordinary rowless deaths do not invent XP"
    );
}

#[test]
fn srx3_source_death_wait_precedes_loot_capacity_reservation_and_take() {
    let queue = KillSettlementQueue::default();
    let mut entry = pending(1, 50, 3, 8);
    entry.source_death_pending = true;
    assert!(matches!(queue.append(entry), AppendOutcome::Queued));
    assert!(
        matches!(
            queue.take_ordered(session(50), 3),
            TakeOutcome::CapacityWait
        ),
        "source death has not completed: no old-profile loot MINT capacity or SQL entry may be taken"
    );
    assert_eq!(queue.counts(), (1, 0, 0));
}

#[test]
fn source_death_full_refusal_survives_capacity_release_without_an_extra_reward_entry() {
    let queue = KillSettlementQueue::default();
    for channel in 2..(2 + KILLRW_RL_01_UNSETTLED_ENTRIES_PER_CHANNEL_MAX as u8) {
        assert_eq!(
            queue.append(pending(channel, 50, 3, 0)),
            AppendOutcome::Queued
        );
    }
    assert_eq!(queue.append(pending(199, 51, 3, 0)), AppendOutcome::Full);
    assert!(queue.state().source_refusals.is_empty());
    let mut refused = pending(200, 51, 3, 0);
    refused.source_death_pending = true;
    assert_eq!(queue.append(refused.clone()), AppendOutcome::Full);
    assert_eq!(queue.counts(), (64, 0, 0));
    assert_eq!(
        queue.state().source_refusals,
        vec![RefusedSourceDrop {
            actor: refused.target,
            death: refused.facts.death,
            reason: SourceDropRefusalReason::QueueFull,
        }]
    );
    queue.discard_gone(session(50), None);
    assert_eq!(queue.counts(), (0, 0, 0));
    assert_eq!(queue.append(refused), AppendOutcome::Duplicate);
    assert_eq!(queue.counts(), (0, 0, 0));
    assert_eq!(queue.state().source_refusals.len(), 1);
}

#[test]
fn source_death_principal_discard_retains_only_the_exact_terminal_refusal() {
    for release in 0..3 {
        let queue = KillSettlementQueue::default();
        let mut entry = pending(2, 50, 3, 0);
        entry.source_death_pending = true;
        let refusal = RefusedSourceDrop {
            actor: entry.target,
            death: entry.facts.death,
            reason: SourceDropRefusalReason::PrincipalGone,
        };
        if release == 0 {
            assert_eq!(queue.append(entry.clone()), AppendOutcome::Queued);
            queue.discard_gone(session(50), None);
        } else {
            let Seal::Sealed(hold) = queue.seal((session(50), 3)) else {
                panic!("sealed");
            };
            assert!(queue.commit_point(hold));
            assert_eq!(
                queue.append(entry.clone()),
                AppendOutcome::Parked(ReleasePhase::Committing)
            );
            if release == 1 {
                hold.settle(&queue, ReleaseEnd::Committed);
            } else {
                hold.forget(&queue);
            }
        }
        assert_eq!(queue.counts(), (0, 0, 0));
        assert_eq!(queue.state().source_refusals, vec![refusal]);
        assert_eq!(queue.append(entry), AppendOutcome::Duplicate);
        assert_eq!(queue.counts(), (0, 0, 0));
    }
}

#[test]
fn source_death_unknown_release_keeps_its_entry_and_cannot_prove_refusal() {
    let queue = KillSettlementQueue::default();
    let Seal::Sealed(hold) = queue.seal((session(50), 3)) else {
        panic!("sealed");
    };
    assert!(queue.commit_point(hold));
    let mut entry = pending(2, 50, 3, 0);
    entry.source_death_pending = true;
    assert_eq!(
        queue.append(entry),
        AppendOutcome::Parked(ReleasePhase::Committing)
    );
    hold.settle(&queue, ReleaseEnd::Unknown);
    assert!(queue.state().source_refusals.is_empty());
    assert_eq!(queue.state().entries(), 1);
    queue.release_orphaned(session(50));
    assert_eq!(queue.counts(), (1, 0, 0));
    assert!(queue.state().source_refusals.is_empty());
    assert!(matches!(
        queue.take_ordered(session(50), 3),
        TakeOutcome::CapacityWait
    ));
}

#[test]
fn srx3_source_profile_change_keeps_boss_loot_private_in_queued_and_parked_deaths() {
    source_profile_change_with_bystanders(0);
}

#[test]
fn reward_boss_kill_enqueues_settlement_after_fifty_one_bystanders() {
    source_profile_change_with_bystanders(51);
}

fn source_profile_change_with_bystanders(bystanders: u8) {
    std::thread::Builder::new()
        .name("srx3-private-source-drop".into())
        .stack_size(64 << 20)
        .spawn(move || {
            use crate::foundation::{
                ChannelContentPin, CharacterLease, CommandId, CommandRef, MovementLocalPosition,
                NodeId, OwnerDamageCommand, RuntimeScopeRefV1,
            };

            const GREEN: &str = "oteryn:creature.goshnar_s_megalomania_green";
            const BLUE: &str = "oteryn:creature.goshnar_s_megalomania_blue";
            const NOW_US: u64 = 200_000;
            let world = WorldId::decode(&id(1)).expect("World");
            let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../content/spells.manifest.json");
            let native = crate::content::native_gameplay::retained_callback_native_fixture_at(
                world, &manifest,
            );
            // Refuse stale canonical data; no fixture changes Item admission or loot.
            let green = native
                .reward_table()
                .row(GREEN)
                .expect("admitted source Green reward");
            let blue = native
                .reward_table()
                .row(BLUE)
                .expect("admitted source Blue reward");
            assert!(!green.loot_table.entries.is_empty());
            assert!(!blue.loot_table.entries.is_empty());

            for parked in [false, true] {
                let pin = ChannelContentPin::from_activation(
                    world,
                    1,
                    native.source_digest(),
                    [2; 32],
                    [3; 32],
                    [4; 32],
                    (33710, 31634, 14),
                );
                let mut runtime = ChannelRuntimeV1::from_committed_scope_assignment(
                    RuntimeScopeRefV1::instance(world, id(if parked { 72 } else { 71 }))
                        .expect("Instance"),
                    NodeId::decode(&id(3)).expect("Node"),
                    1,
                    1,
                    1,
                    "runtime-scope-assignment:1",
                    usize::from(bystanders) + 8,
                    pin,
                )
                .expect("current owner");
                runtime
                    .install_companion_policies(native.policies().clone())
                    .expect("unchanged native policies under their actual source digest");
                let session = session(50);
                let reservation = runtime
                    .reserve_fresh_session(session)
                    .expect("Player reservation");
                let player = runtime
                    .commit_fresh_session(reservation)
                    .expect("actual Player");
                runtime
                    .initialize_first_entry_position(player)
                    .expect("Player position");
                let character = CharacterId::decode(&id(51)).expect("Character");
                runtime
                    .bind_attacker_lease(
                        player,
                        session,
                        CharacterLease::new(character, 1).expect("current lease"),
                    )
                    .expect("bound Player lease");
                let policy = runtime
                    .companion_policy(GREEN)
                    .expect("actual Green policy");
                assert_eq!(policy.reward_boss, Some(true));
                let boss = runtime
                    .admit_pinned_monster_lab_creature(
                        MovementLocalPosition {
                            x: 33710,
                            y: 31634,
                            floor: 14,
                        },
                        GREEN,
                        policy.maximum_health,
                    )
                    .expect("source boss incarnation");
                runtime
                    .install_creature_policy(boss, GREEN)
                    .expect("source callbacks");
                let queue = KillSettlementQueue::default();
                for tag in 100..100 + bystanders {
                    let spectator_session =
                        GameSessionId::decode(&id(tag)).expect("spectator session");
                    let reservation = runtime
                        .reserve_fresh_session(spectator_session)
                        .expect("spectator reservation");
                    let spectator = runtime
                        .commit_fresh_session(reservation)
                        .expect("spectator");
                    runtime
                        .initialize_first_entry_position(spectator)
                        .expect("spectator position");
                    runtime
                        .bind_attacker_lease(
                            spectator,
                            spectator_session,
                            CharacterLease::new(
                                CharacterId::decode(&id(tag)).expect("spectator character"),
                                1,
                            )
                            .expect("spectator lease"),
                        )
                        .expect("bound spectator");
                    queue.boss_targets(
                        &runtime,
                        boss,
                        std::iter::once((spectator, spectator_session)),
                    );
                }
                if parked {
                    assert!(matches!(queue.seal((session, 1)), Seal::Sealed(_)));
                }
                let hit = runtime
                    .borrow_exact_actor_commit_at_us(NOW_US)
                    .commit_damage_for_bound_attacker(
                        boss,
                        player,
                        CommandRef::new(session, CommandId::new(1).expect("command")),
                        0,
                        OwnerDamageCommand {
                            target: GREEN.as_bytes(),
                            occurrence: b"private-source-drop:lethal",
                            binding: b"private-source-drop:lethal\0current",
                            damage: policy.maximum_health,
                        },
                    )
                    .expect("canonical credited lethal");
                assert!(hit.applied && hit.health_before > 0 && hit.health_after == 0);
                record_creature_kill(
                    &mut runtime,
                    KillSink {
                        prey: None,
                        activity: &[],
                        queue: &queue,
                        rewards: native.reward_table(),
                        charms: None,
                    },
                    boss,
                    CapturedRewardPrincipal {
                        character,
                        lease_generation: 1,
                        session,
                        actor: player,
                    },
                    NOW_US / 1000,
                    Some(oteryn_simulation_determinism::SemanticTimeMicros::from_micros(NOW_US)),
                );
                let captured = || {
                    let state = queue.state();
                    if parked {
                        assert!(state.queued.is_empty());
                        assert_eq!(state.releasing.len(), 1);
                        assert_eq!(state.releasing[0].parked.len(), 1);
                        state.releasing[0].parked[0].0.clone()
                    } else {
                        assert_eq!(state.queued.len(), 1);
                        state.queued.front().expect("queued actual death").clone()
                    }
                };
                let original = captured();
                assert!(original.source_death_pending);
                assert!(
                    original
                        .row
                        .as_ref()
                        .expect("physical row")
                        .loot_table
                        .entries
                        .is_empty()
                );
                let frozen = original
                    .boss_reward
                    .as_ref()
                    .expect("actual private boss reward");
                assert_eq!(frozen.reward, green);
                assert_eq!(frozen.participants.len(), 1);
                assert_eq!(frozen.participants[0].character, character);
                assert!(frozen.participants[0].contribution.damage_dealt > 0);

                // The real source phase accepts this HP-zero actor before BEGIN.
                let before = runtime
                    .companion_snapshot_including_dead(boss)
                    .expect("dead Green");
                let change = runtime
                    .prepare_soul_war_megalomania_profile_change(&before, BLUE)
                    .expect("source HP-zero form change");
                let after = runtime
                    .commit_creature_profile_transformation(change)
                    .expect("Blue");
                assert_eq!(after.health, 0);
                assert_eq!(after.state.policy.reward_boss, Some(true));
                let notice = runtime
                    .next_source_creature_death()
                    .expect("source FIFO")
                    .expect("actual lethal notice");
                let begin = runtime
                    .begin_source_creature_death(&notice)
                    .expect("actual BEGIN");
                assert_eq!(begin.definition_key(), BLUE);
                assert!(begin.has_reward_damage_credit());
                for _ in 0..2 {
                    queue
                        .freeze_source_drop_profile(&runtime, &begin, &native)
                        .expect("first freeze and same-BEGIN replay");
                    let current = captured();
                    assert_eq!(current.creature, BLUE);
                    assert!(current.source_death_pending);
                    let physical = current.row.as_ref().expect("physical source corpse");
                    assert_eq!(physical.corpse_item, blue.corpse_item);
                    assert_eq!(physical.loot_table_ref, blue.loot_table_ref);
                    assert_eq!(physical.xp_amount, blue.xp_amount);
                    assert!(
                        physical.loot_table.entries.is_empty(),
                        "private source loot must not re-enter either physical queue route"
                    );
                    let private = current
                        .boss_reward
                        .as_ref()
                        .expect("retained private reward");
                    assert_eq!(private.reward, blue);
                    assert_eq!(private.participants, frozen.participants);
                    assert_eq!(private.died_at_unix_ms, frozen.died_at_unix_ms);
                    assert!(
                        !blue.loot_table.entries.is_empty(),
                        "shared native row is immutable"
                    );
                    let replay = queue
                        .freeze_boss_death(&runtime, boss, &[], Arc::clone(&green), |_| true)
                        .expect("existing contribution cache");
                    assert_eq!(
                        &replay, private,
                        "cache retains the complete Blue private reward"
                    );
                    let plan = plan_creature_loot(
                        loot_plan_seed(current.facts.death),
                        physical
                            .loot_table_ref
                            .as_ref()
                            .expect("actual table identity"),
                        &physical.loot_table,
                    )
                    .expect("actual physical planner");
                    assert!(plan.entries.is_empty());
                    assert_eq!(
                        queue.counts().2,
                        0,
                        "source pending cannot reserve loot MINTs"
                    );
                }
            }
        })
        .expect("source regression thread")
        .join()
        .expect("source regression result");
}

#[test]
fn core_prefix_prunes_departed_head_and_conditionally_takes_its_successor() {
    let queue = KillSettlementQueue::default();
    let first = pending(2, 50, 3, 0);
    let second = pending(3, 51, 3, 0);
    let first_death = first.facts.death;
    let second_death = second.facts.death;
    assert_eq!(queue.append(first), AppendOutcome::Queued);
    assert_eq!(queue.append(second), AppendOutcome::Queued);
    queue.discard_gone(session(50), None);
    assert_eq!(
        queue
            .core_head()
            .map(|head| head.map(|(_, death, _)| death)),
        Ok(Some(second_death))
    );
    assert!(matches!(
        queue.take_inner(session(51), 3, true, Some(first_death)),
        TakeOutcome::CapacityWait
    ));
    let second = taken(queue.take_inner(session(51), 3, true, Some(second_death)));
    assert_eq!(
        second.entry().map(|entry| entry.facts.death),
        Some(second_death)
    );
    second.finish();
    assert_eq!(queue.core_head(), Ok(None));
}

#[test]
fn ordinary_kill_retry_retains_event_rates_with_prepared_experience() {
    use oteryn_gameplay_foundation::scheduled_events::{Schedule, current_rates, test_clock};
    let schedule = || {
        Schedule::parse(r#"{"events":[{"name":"double","startdate":"01/01/2030","enddate":"01/02/2030","ingame":{"exprate":200,"lootrate":150}}]}"#).expect("event schedule")
    };
    let before_event = test_clock::set(schedule(), 1_893_455_999);
    let queue = KillSettlementQueue::default();
    let entry = pending(30, 51, 3, 1);
    assert!(matches!(queue.append(entry), AppendOutcome::Queued));
    let first = taken(queue.take(session(51), 3));
    let rates = first.event_rates;
    let entry = first.entry().expect("taken entry");
    assert_eq!(entry.source_drop_rates, Some(rates));
    entry
        .prepared_experience
        .set(PreparedKillExperience {
            creature: entry.creature.clone(),
            character: *entry.facts.principal.character.as_bytes(),
            base: 5,
            event_rate: rates.experience,
            amount: ExactI64::new(5),
        })
        .expect("first preparation");
    first.requeue();
    drop(before_event);
    let _during_event = test_clock::set(schedule(), 1_893_456_000);
    assert_ne!(current_rates(), rates);
    let retry = taken(queue.take(session(51), 3));
    assert_eq!(retry.event_rates, rates);
    assert_eq!(
        retry
            .entry()
            .expect("retry entry")
            .prepared_experience
            .get()
            .expect("captured XP")
            .event_rate,
        retry.event_rates.experience
    );
    retry.finish();
    assert!(matches!(queue.take(session(51), 3), TakeOutcome::Empty));
}

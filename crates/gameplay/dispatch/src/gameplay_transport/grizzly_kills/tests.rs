#![allow(clippy::expect_used, reason = "closed identity fixtures must be valid")]

use super::*;
use crate::foundation::{
    ChannelId, CombatDeathFixture, PartyMemberSnapshot, PartyPresence, ScopeOwnershipGeneration,
    WorldId,
};

fn id(seed: u8) -> [u8; 16] {
    [
        seed, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, seed,
    ]
}

fn actor(seed: u8) -> ExactActorRef {
    CombatDeathFixture::new(
        WorldId::decode(&id(90)).expect("world"),
        ChannelId::decode(&id(seed)).expect("channel"),
        ScopeOwnershipGeneration::new(1).expect("scope"),
    )
    .expect("fixture")
    .actor()
}

fn snapshot(seed: u8, active: &[u8], revision: u64) -> TaskSnapshot {
    TaskSnapshot {
        actor: actor(seed),
        session: GameSessionId::decode(&id(seed)).expect("session"),
        character: id(seed),
        lease_generation: 2,
        observed_revision: revision,
        objective_keys: Vec::new(),
        active_tasks: active.to_vec(),
        organisms: 0,
        native_counters: vec![],
        active_goals: Vec::new(),
        source_objectives: vec![],
    }
}

fn party(principal: u8, members: &[u8], shared: bool) -> PartySnapshot {
    let grouped = !members.is_empty();
    PartySnapshot {
        world: id(90),
        character: id(principal),
        party_id: grouped.then(|| id(80)),
        revision: grouped.then_some(1),
        leader: members.first().map(|member| id(*member)),
        shared_xp_enabled: shared,
        members: members
            .iter()
            .enumerate()
            .map(|(index, member)| PartyMemberSnapshot {
                character: id(*member),
                invitation_order: u64::try_from(index + 1).expect("order"),
                presence_revision: 1,
                presence: PartyPresence::Channel,
                channel: Some(id(90)),
            })
            .collect(),
        observed_database_micros: 1_000_000,
    }
}

fn credited(death: &FrozenGrizzlyDeath) -> Vec<[u8; 16]> {
    death
        .recipients
        .iter()
        .map(|recipient| recipient.character)
        .collect()
}

/// The kill of a hunter without a task is captured too. It is still an ordinary kill.
#[test]
fn a_captured_death_that_no_quest_asks_for_has_no_credit() {
    let hunters = [snapshot(1, &[], 1)];
    let source = Some(party(1, &[], false));
    let death = freeze(source, id(1), true, "oteryn:creature.rat", &hunters);
    assert!(death.source.is_some());
    assert!(!death.has_credit());
}

#[test]
fn wrath_hunts_credit_each_active_shared_party_member_at_published_spawns() {
    for (hunt, species, x, y, floor) in [
        ("noble", "lizard_noble", 33065, 31245, 2),
        ("magistratus", "lizard_magistratus", 33080, 31177, 4),
    ] {
        let objective = format!("oteryn:quest-death/wrath-{hunt}");
        let mut hunters = [
            snapshot(1, &[], 1),
            snapshot(2, &[], 2),
            snapshot(3, &[], 3),
        ];
        for hunter in &mut hunters[..2] {
            hunter.objective_keys.push(objective.clone());
        }
        for shared in [true, false] {
            let death = freeze_at(
                Some(party(1, &[1, 2, 3], !shared)),
                id(1),
                true,
                &format!("oteryn:creature.{species}"),
                Some(crate::foundation::MovementLocalPosition { x, y, floor }),
                // A Wrath hunt credits live hunters at the lethal instant.
                Some(1_700_000_000_000_000),
                None,
                &hunters,
                None,
            );
            let expected = if shared {
                vec![id(1), id(2)]
            } else {
                vec![id(1)]
            };
            assert_eq!(credited(&death), [id(1), id(2)]);
            assert!(death.has_credit());
            death
                .source_party
                .set(if shared {
                    vec![id(1), id(2), id(3)]
                } else {
                    vec![]
                })
                .expect("first party observation");
            let admitted: Vec<_> = credited(&death)
                .into_iter()
                .filter(|who| death.admits_objective(&id(1), who))
                .collect();
            assert_eq!(admitted, expected);
            for recipient in &death.recipients {
                assert_eq!(recipient.objective_actions, [objective.as_str()]);
            }
        }
    }
}

#[test]
fn spike_native_deaths_credit_each_eligible_shared_party_member() -> Result<(), String> {
    use oteryn_gameplay_quests::quest::{kill_objectives, loader};
    let loaded = loader::load_embedded_quest_state("content-1").map_err(|e| format!("{e:?}"))?;
    for rule in &kill_objectives::SPIKE_HUNTS {
        let tracks =
            std::collections::BTreeMap::from([(rule.phase_track.to_owned(), rule.phase_before)]);
        let mut party_members = [
            snapshot(1, &[], 10),
            snapshot(2, &[], 11),
            snapshot(3, &[], 12),
        ];
        for member in &mut party_members[..2] {
            member.native_counters = capture_native(loaded.catalogue(), &tracks);
        }
        let (x, y, floor) = rule.minimum;
        let corpse = crate::foundation::MovementLocalPosition { x, y, floor };
        for (shared, at, expected) in [
            (true, corpse, vec![id(1), id(2)]),
            (false, corpse, vec![id(1)]),
            (
                true,
                crate::foundation::MovementLocalPosition { x: x - 1, ..corpse },
                vec![],
            ),
        ] {
            let frozen = freeze_at(
                Some(party(1, &[1, 2, 3], shared)),
                id(1),
                true,
                rule.creature,
                Some(at),
                None,
                None,
                &party_members,
                None,
            );
            let recipients: Vec<_> = frozen
                .native
                .iter()
                .filter(|recipient| recipient.death.transition == rule.transition)
                .map(|recipient| recipient.character)
                .collect();
            assert_eq!(recipients, expected, "{}", rule.transition);
        }
    }
    Ok(())
}

#[test]
fn grizzly_solo_and_inactive_shared_experience_credit_only_most_damage_principal() {
    let snapshots = [snapshot(1, &[1], 10), snapshot(2, &[1], 11)];
    for source in [party(1, &[], false), party(1, &[1, 2], false)] {
        let frozen = freeze(
            Some(source),
            id(1),
            true,
            "oteryn:creature.crocodile",
            &snapshots,
        );
        assert_eq!(credited(&frozen), vec![id(1)]);
        assert_eq!(
            frozen.recipients[0].actions,
            vec![GrizzlyAction::KillCreature {
                task_id: 1,
                creature: "oteryn:creature.crocodile".into(),
                observed_revision: 10,
            }]
        );
    }
}

#[test]
fn grizzly_shared_party_credits_each_matching_active_task_without_damage_or_range_filter() {
    let snapshots = [
        snapshot(1, &[9], 10),
        snapshot(2, &[1], 11),
        snapshot(3, &[9], 12),
    ];
    let frozen = freeze(
        Some(party(1, &[1, 2, 3], true)),
        id(1),
        true,
        "oteryn:creature.kongra",
        &snapshots,
    );
    assert_eq!(credited(&frozen), vec![id(1), id(3)]);
    assert_eq!(
        frozen.recipients[1].actions,
        vec![GrizzlyAction::KillCreature {
            task_id: 9,
            creature: "oteryn:creature.kongra".into(),
            observed_revision: 12,
        }]
    );
}

#[test]
fn grizzly_gone_most_damage_contributor_cannot_redirect_to_lethal_fallback() {
    let snapshots = [snapshot(1, &[1], 10), snapshot(2, &[1], 11)];
    let frozen = freeze(
        Some(party(2, &[1, 2], true)),
        id(2),
        false,
        "crocodile",
        &snapshots,
    );
    assert!(frozen.recipients.is_empty());
    assert!(frozen.source.is_none());
}

#[test]
fn grizzly_untracked_death_has_no_most_damage_player_and_cannot_credit_lethal_fallback() {
    let mut fixture = CombatDeathFixture::new(
        WorldId::decode(&id(90)).expect("world"),
        ChannelId::decode(&id(91)).expect("channel"),
        ScopeOwnershipGeneration::new(1).expect("scope"),
    )
    .expect("fixture");
    fixture
        .strike("unattributed lethal", CombatDeathFixture::HEALTH)
        .expect("death");
    let target = fixture.actor();
    let top = fixture
        .borrow_combat_death()
        .top_damage_contributor(target)
        .expect("top");
    assert!(
        !top.is_gone(),
        "the native untracked case is separate from a gone player"
    );
    assert!(top.present().is_none());
    let frozen = freeze(
        Some(party(1, &[], false)),
        id(1),
        top.present().is_some(),
        "crocodile",
        &[snapshot(1, &[1], 10)],
    );
    assert!(frozen.recipients.is_empty());
    assert!(frozen.source.is_none());
}

#[test]
fn grizzly_unknown_or_malformed_party_observation_never_invents_a_solo_award() {
    let snapshots = [snapshot(1, &[1], 10)];
    let mut malformed = party(1, &[1, 2], true);
    malformed.members[1].character = id(1);
    for source in [None, Some(malformed), Some(party(2, &[], false))] {
        assert!(
            freeze(source, id(1), true, "crocodile", &snapshots)
                .recipients
                .is_empty()
        );
    }
}

#[test]
fn grizzly_party_join_or_task_start_after_death_never_changes_delayed_or_replayed_credit() {
    let mut cache = GrizzlyCaptureCache {
        sessions: vec![
            snapshot(1, &[], 10),
            snapshot(2, &[1], 11),
            snapshot(3, &[1], 12),
        ],
        ..GrizzlyCaptureCache::default()
    };
    let original_party = party(1, &[1, 2], true);
    let original = cache.remember(actor(70), id(71), |capture| {
        freeze(
            Some(original_party.clone()),
            id(1),
            true,
            "crocodile",
            &capture.sessions,
        )
    });
    assert_eq!(credited(&original), vec![id(2)]);
    // The principal starts its task and a third member joins before the death drains.
    cache.sessions[0] = snapshot(1, &[1], 20);
    let mut later_party = party(1, &[1, 2, 3], true);
    later_party.revision = Some(2);
    let replay = cache.remember(actor(70), id(71), |capture| {
        freeze(
            Some(later_party.clone()),
            id(1),
            true,
            "crocodile",
            &capture.sessions,
        )
    });
    assert!(Arc::ptr_eq(&original, &replay));
    assert_eq!(credited(&replay), vec![id(2)]);
    assert_eq!(replay.source, Some(original_party));
    assert_eq!(cache.deaths.len(), 1);
    // A genuinely later death sees both changes, under a different occurrence.
    let next = cache.remember(actor(72), id(73), |capture| {
        freeze(
            Some(later_party),
            id(1),
            true,
            "crocodile",
            &capture.sessions,
        )
    });
    assert_eq!(credited(&next), vec![id(1), id(2), id(3)]);
}

#[test]
fn grizzly_death_preserves_original_run_revision_across_cancel_and_restart() {
    let mut cache = GrizzlyCaptureCache {
        sessions: vec![snapshot(1, &[1], 10)],
        ..GrizzlyCaptureCache::default()
    };
    let original = cache.remember(actor(70), id(71), |capture| {
        freeze(
            Some(party(1, &[], false)),
            id(1),
            true,
            "crocodile",
            &capture.sessions,
        )
    });
    cache.sessions[0] = snapshot(1, &[1], 30);
    let replay = cache.remember(actor(70), id(71), |capture| {
        freeze(
            Some(party(1, &[], false)),
            id(1),
            true,
            "crocodile",
            &capture.sessions,
        )
    });
    assert_eq!(
        replay.recipients[0].actions,
        vec![GrizzlyAction::KillCreature {
            task_id: 1,
            creature: "crocodile".into(),
            observed_revision: 10,
        }]
    );
    assert_eq!(replay, original);
}

#[test]
fn grizzly_boss_kill_does_not_require_joining_or_starting_a_task() {
    let snapshots = [snapshot(1, &[], 10), snapshot(2, &[], 11)];
    let frozen = freeze(
        Some(party(1, &[1, 2], true)),
        id(1),
        true,
        "the snapper",
        &snapshots,
    );
    assert_eq!(credited(&frozen), vec![id(1), id(2)]);
    for (recipient, observed_revision) in frozen.recipients.iter().zip([10, 11]) {
        assert_eq!(
            recipient.actions,
            vec![GrizzlyAction::BossKill {
                boss_id: 1,
                observed_revision
            }]
        );
    }
}

#[test]
fn grizzly_invalid_revision_or_excess_active_tasks_fail_closed() {
    let snapshots = [snapshot(1, &[1], 0), snapshot(2, &[1, 2, 3, 4], 11)];
    assert!(
        freeze(
            Some(party(1, &[1, 2], true)),
            id(1),
            true,
            "crocodile",
            &snapshots
        )
        .recipients
        .is_empty()
    );
}

#[test]
fn qn5_grimvale_area_uses_frozen_victim_position_and_retains_first_capture() -> Result<(), String> {
    let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("qn5-area")
        .map_err(|e| format!("{e:?}"))?;
    let mut observed = snapshot(1, &[], 10);
    observed.native_counters = capture_native(
        lowered.catalogue(),
        &std::collections::BTreeMap::from([("oteryn:quest-progress/qn5/grimvale-entry".into(), 1)]),
    );
    let mut active: Vec<_> = observed
        .native_counters
        .iter()
        .map(|counter| counter.transition.as_str())
        .collect();
    active.sort_unstable();
    // The source death routes start at zero. Keep the exact census and verify
    // that only the werewolf counter receives the credit tested below.
    assert_eq!(
        active,
        [
            "oteryn:quest-transition/native-kills/great-dragon-hunt/dragon",
            "oteryn:quest-transition/native-kills/great-dragon-hunt/dragon_lord",
            "oteryn:quest-transition/native-kills/m01c-ancient-aucar-addon1",
            "oteryn:quest-transition/native-kills/m01c-ancient-aucar-addon2",
            "oteryn:quest-transition/native-kills/m01c-ancient-aucar-ahau",
            "oteryn:quest-transition/native-kills/m01c-decaying-defender-bakragore",
            "oteryn:quest-transition/native-kills/nightmare-teddy",
            "oteryn:quest-transition/native-kills/qn5-grimvale-werewolves",
        ]
    );
    let snapshots = [observed];
    let capture = |position: Option<[i32; 3]>| {
        freeze_at(
            Some(party(1, &[], false)),
            id(1),
            true,
            "oteryn:creature.werewolf",
            position.map(|[x, y, floor]| crate::foundation::MovementLocalPosition {
                x,
                y,
                floor: i16::try_from(floor).expect("fixture floor"),
            }),
            None,
            None,
            &snapshots,
            None,
        )
    };
    for position in [
        None,
        Some([33384, 31539, 10]),
        Some([33493, 31539, 10]),
        Some([33420, 31531, 10]),
        Some([33420, 31620, 10]),
        Some([33420, 31539, 9]),
        Some([33420, 31539, 12]),
    ] {
        assert!(
            capture(position).native.is_empty(),
            "outside/missing lethal coordinates cannot enter s2"
        );
    }
    use crate::durability::quest_state::native_kills::NativeDeathSource;
    for ((x, y, floor), expected) in [
        ((33385, 31532, 10), (33385, 31532, -10)),
        ((33492, 31619, 11), (33492, 31619, -11)),
        ((33420, 31539, 10), (33420, 31539, -10)),
    ] {
        let captured = capture(Some([x, y, floor]));
        let [recipient] = captured.native.as_slice() else {
            return Err("expected one eligible area kill".into());
        };
        assert!(matches!(
            &recipient.death.source,
            NativeDeathSource::PositionedParty {
                position,
                hunt_at: None,
                ..
            } if *position == expected
        ));
    }
    let mut cache = GrizzlyCaptureCache::default();
    let first = cache.remember(actor(1), id(22), |_| capture(Some([33420, 31539, 10])));
    let replay = cache.remember(actor(1), id(22), |_| capture(Some([0, 0, 0])));
    assert_eq!(
        first, replay,
        "later movement cannot rewrite eligibility of a queued death"
    );
    assert_eq!(replay.native.len(), 1);
    Ok(())
}

#[test]
fn organisms_credit_depends_on_the_most_damage_players_count() -> Result<(), String> {
    use oteryn_gameplay_quests::quest::native_kills;
    let loaded = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("organisms")
        .map_err(|error| format!("{error:?}"))?;
    for counter in native_kills::COUNTERS
        .iter()
        .filter(|counter| counter.track == native_kills::ORGANISMS)
    {
        let observe = |id, count| {
            let mut observed = snapshot(id, &[], 10);
            observed.organisms = count;
            observed.native_counters = capture_native(
                loaded.catalogue(),
                &std::collections::BTreeMap::from([
                    (counter.gate.into(), 1),
                    (counter.track.into(), count),
                ]),
            );
            observed
        };
        for member in [20, 50] {
            let frozen = freeze(
                Some(party(1, &[2, 1], true)),
                id(1),
                true,
                counter.creature,
                &[observe(1, 4), observe(2, member)],
            );
            assert_eq!(
                frozen
                    .native
                    .iter()
                    .map(|recipient| recipient.character)
                    .collect::<Vec<_>>(),
                vec![id(1), id(2)]
            );
            assert!(matches!(
                frozen.native[1].death.source,
                crate::durability::quest_state::native_kills::NativeDeathSource::OrganismsPeer {
                    uncredited_killer_value: None,
                    ..
                }
            ));
        }
        let capped = freeze(
            Some(party(1, &[2, 1], true)),
            id(1),
            true,
            counter.creature,
            &[observe(1, 50), observe(2, 20)],
        );
        assert!(capped.native.is_empty());
    }
    Ok(())
}

#[test]
fn jaul_credits_seventeenth_damager_beyond_reward_cap() -> Result<(), &'static str> {
    use super::super::kill_reward::{KillSink, TakeOutcome, record_creature_kill};
    use crate::combat::CapturedRewardPrincipal;
    use crate::content::{
        channel_content_pin::ChannelContentPin, creature_reward::CreatureRewardTable,
    };
    use crate::foundation::{
        CharacterId, CharacterLease, CommandId, CommandRef, MovementLocalPosition, NodeId,
        OwnerDamageCommand,
    };
    use oteryn_gameplay_content::content::creature_policy::{
        CompiledCreaturePolicies, CompiledCreaturePolicy, CreatureFlags,
    };
    use oteryn_gameplay_entities::carrier::{ActorState, LocalPosition};

    const CREATURE: &str = "oteryn:creature.jaul";
    const HEALTH: i64 = 18;
    const TRANSITION: &str = "oteryn:quest-transition/liquid-black/jaul-death";
    let world = WorldId::decode(&id(90)).expect("world");
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        ChannelId::decode(&id(91)).expect("channel"),
        NodeId::decode(&id(92)).expect("node"),
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        32,
        ChannelContentPin::test(world),
    )
    .expect("runtime");
    runtime
        .use_classic_creature_deaths()
        .expect("classic deaths");
    let policies = CompiledCreaturePolicies::from_active_artifact(
        runtime.content_pin().server_artifact_digest(),
        vec![CompiledCreaturePolicy {
            definition_key: CREATURE.into(),
            definition_revision: "fixture:1".into(),
            display_name: "Jaul".into(),
            maximum_health: HEALTH,
            forge_difficulty: None,
            base_speed: 100,
            outfit_look_type: 1,
            object_look_type: None,
            summonable: false,
            convinceable: false,
            mana_cost: None,
            is_familiar: false,
            condition_immunities: vec![],
            defense: Some(0),
            armor: Some(0),
            mitigation: None,
            resistances: vec![],
            damage_immunities: vec![],
            healing_from_damage: vec![],
            preferred_distance: Some(1),
            reward_boss: Some(false),
            blocked_by_nearby_players: false,
            flags: CreatureFlags {
                attackable: true,
                illusionable: false,
                health_hidden: false,
            },
        }],
    )
    .expect("fixture policy");
    runtime
        .install_companion_policies(policies)
        .expect("pinned policies");
    let target = ExactActorRef(
        runtime
            .admit_encounter_fixture_actor(
                ActorState(0),
                CREATURE,
                HEALTH,
                Some(LocalPosition {
                    x: 100,
                    y: 100,
                    floor: 7,
                }),
            )
            .expect("Jaul"),
    );
    runtime
        .install_creature_policy(target, CREATURE)
        .expect("Jaul policy");
    let queue = KillSettlementQueue::default();
    let mut attackers = Vec::new();
    for seed in 1..=17 {
        let mut observed = snapshot(seed, &[], 1);
        let character = CharacterId::decode(&observed.character).expect("character");
        let lease = CharacterLease::new(character, observed.lease_generation).expect("lease");
        let (carrier, continuity) = runtime.encounter_parts_mut();
        observed.actor = carrier
            .admit_bound_test_attacker(continuity, observed.session, lease)
            .expect("bound attacker");
        runtime
            .initialize_pinned_test_position(
                observed.actor,
                MovementLocalPosition {
                    x: 100 + i32::from(seed),
                    y: 100,
                    floor: 7,
                },
            )
            .expect("attacker position");
        let hit = runtime
            .borrow_exact_actor_commit_at(1_000)
            .commit_damage_for_bound_attacker(
                target,
                observed.actor,
                CommandRef::new(observed.session, CommandId::new(1).expect("command")),
                0,
                OwnerDamageCommand {
                    target: CREATURE.as_bytes(),
                    occurrence: observed.session.as_bytes(),
                    binding: b"jaul-credited-damage",
                    damage: if seed == 1 { 2 } else { 1 },
                },
            )
            .expect("damage");
        assert!(hit.applied);
        observed.source_objectives.push(TRANSITION);
        attackers.push(CapturedRewardPrincipal {
            character,
            lease_generation: observed.lease_generation,
            session: observed.session,
            actor: observed.actor,
        });
        queue
            .1
            .lock()
            .expect("capture cache")
            .sessions
            .push(observed);
    }
    let rewards = CreatureRewardTable::default();
    let principal = attackers[0];
    let last = attackers[16];
    record_creature_kill(
        &mut runtime,
        KillSink {
            prey: None,
            activity: &[],
            queue: &queue,
            rewards: &rewards,
            charms: None,
        },
        target,
        last,
        1_000,
        None,
    );
    let TakeOutcome::Taken(taken) = queue.take(principal.session, principal.lease_generation)
    else {
        return Err("queued Jaul death");
    };
    let entry = taken.entry().expect("captured death");
    assert_eq!(entry.damage_shares.len(), 16);
    assert!(
        !entry
            .damage_shares
            .iter()
            .any(|share| share.character == last.character)
    );
    let recipients = &entry.grizzly.as_ref().expect("quest capture").native;
    assert_eq!(recipients.len(), 17);
    for attacker in attackers {
        assert!(recipients.iter().any(|recipient| {
            recipient.death.transition == TRANSITION && recipient.actor == attacker.actor
        }));
    }
    Ok(())
}

#[test]
fn iceberg_raid_counter_captures_only_a_raid_actor_identity() -> Result<(), String> {
    use crate::durability::quest_state::native_kills::NativeDeathSource;
    let state = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("iceberg-raid")
        .map_err(|error| format!("{error:?}"))?;
    let mut observed = snapshot(1, &[], 10);
    observed.native_counters = capture_native(
        state.catalogue(),
        &std::collections::BTreeMap::from([(
            "oteryn:quest-progress/authored/chakoya_iceberg_mini_world_change/raid-admitted".into(),
            1,
        )]),
    );
    let observed = [observed];
    let capture = |raid| {
        freeze_at(
            Some(party(1, &[], false)),
            id(1),
            true,
            "oteryn:creature.chakoya_windcaller",
            None,
            None,
            raid,
            &observed,
            None,
        )
    };
    assert!(capture(None).native.is_empty());
    let firing = id(92);
    let death = capture(Some(oteryn_gameplay_entities::RaidSpawnIdentity {
        firing_id: firing,
        wave: 2,
        entry: 1,
        index: 3,
    }));
    let [recipient] = death.native.as_slice() else {
        return Err("expected one raid death recipient".into());
    };
    assert!(
        matches!(&recipient.death.source, NativeDeathSource::RaidParty { firing: actual, creature, .. }
        if *actual == firing && (creature.wave, creature.entry, creature.index) == (2, 1, 3))
    );
    Ok(())
}

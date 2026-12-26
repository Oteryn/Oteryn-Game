//! Physical Warden deaths -> production kill queue -> Charm and ordinary corpse Item owners.
use crate::bestiary_postgres_harness::{
    self as fixture, CHANNEL, Harness, TestResult, WORLD, debug, id,
};
use crate::foundation::{
    ChannelId, ChannelRuntimeV1, CommandId, CommandRef, ExactActorRef, GameSessionId,
    MovementLocalPosition, WorldId,
};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    connection::{
        AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority, SessionContinuity,
        fresh_capability_selection,
    },
    kill_reward::{DrainOutcome, KillSink},
};
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_gameplay_domain::domain::echo_warden::{EchoDeathEffect, EchoVariant, WARDEN_ADDS};
use oteryn_gameplay_entities::carrier::echo_warden::EchoDeathInput;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::zones_nologout::{
    CAPABILITY_LEADER_MONSTER_KILLED_V1, CAPABILITY_ZONES_NOLOGOUT_V1, ServerMessage,
};
use std::time::Duration;
use tokio::sync::Mutex;

#[path = "client_e2e/w06.rs"]
mod client_e2e;
mod echo_warden_current;
mod echo_warden_expiry;
#[path = "../zones_nologout_raid_tests.rs"]
mod server_message_framing;

const CREATURE: &str = "oteryn:creature.rat";
const RECORD_AT_MS: u64 = 400_000;
const POSITION: MovementLocalPosition = MovementLocalPosition {
    x: 2,
    y: 11,
    floor: 7,
};

#[test]
fn echo_portal_qualification_forces_only_one_raid() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| echo_portal_kill_reward_draws(false).map_err(debug))?
        .join()
        .map_err(|_| "Echo Portal scenario thread panicked")?
        .map_err(Into::into)
}

#[test]
fn echo_warden_minion_bite_applies_twenty_percent_more_damage() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| echo_portal_kill_reward_draws(true).map_err(debug))?
        .join()
        .map_err(|_| "Echo minion combat thread panicked")?
        .map_err(Into::into)
}

fn echo_portal_kill_reward_draws(minion_bite_only: bool) -> TestResult {
    use crate::gameplay_transport::{echo_warden, kill_reward::KillSettlementQueue};
    use oteryn_gameplay_domain::domain::echo_warden::{
        PORTAL_DELAY_MS, SPAWN_CHANCE_DEN, SPAWN_CHANCE_NUM,
    };

    let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
    let (controller, activation) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(
            world,
            Some(include_bytes!(
                "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
            )),
        );
    let active = controller.active().ok_or("active native generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let pin = ChannelContentPin::from_activation(
        world,
        activation.activation_sequence(),
        activation.identity().server_artifact_digest(),
        activation.identity().client_artifact_digest(),
        activation.frame_binding().digest(),
        activation.qualified_room().map_revision_digest(),
        (POSITION.x, POSITION.y, POSITION.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        ChannelId::decode(&id(CHANNEL)).map_err(debug)?,
        crate::foundation::NodeId::decode(&id(72)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        40,
        pin,
    )
    .map_err(debug)?;
    native
        .install_companion_policies(&mut runtime)
        .map_err(debug)?;
    let session = GameSessionId::decode(&id(73)).map_err(debug)?;
    let character = crate::foundation::CharacterId::decode(&id(74)).map_err(debug)?;
    let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
    let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    let lease = crate::foundation::CharacterLease::new(character, 1).map_err(debug)?;
    runtime
        .bind_attacker_lease(actor, session, lease)
        .map_err(debug)?;
    runtime
        .initialize_first_entry_position(actor)
        .map_err(debug)?;
    if minion_bite_only {
        return verify_minion_bite(&mut runtime, (actor, session));
    }
    let principal = crate::combat::CapturedRewardPrincipal {
        character,
        lease_generation: lease.generation(),
        session,
        actor,
    };

    let production = KillSettlementQueue::default();
    let qualification = KillSettlementQueue::default();
    let mut production_misses = 0;
    let mut qualification_misses = 0;
    for round in 1..=8 {
        let target = runtime
            .admit_encounter_actor(CREATURE, 20, POSITION)
            .map_err(debug)?;
        runtime
            .install_creature_policy(target, CREATURE)
            .map_err(debug)?;
        let now_ms = 400_000 * round;
        damage(&mut runtime, target, (actor, session), 20, round, now_ms)?;
        let occurrence = {
            let mut owner = runtime.borrow_combat_death();
            crate::combat::project_fixed_one_creature_death(&mut owner, target).map_err(debug)?;
            owner
                .reward_occurrence(target, *character.as_bytes())
                .map_err(debug)?
                .0
        };
        let draw = echo_warden::draw(
            &runtime,
            occurrence,
            "ECHO_WARDEN_PORTAL",
            1,
            SPAWN_CHANCE_DEN,
        )
        .ok_or("production draw")?;
        let qualifies = round > 4;
        let forced = qualifies && qualification_misses == 0 && draw > SPAWN_CHANCE_NUM;
        if forced {
            qualification.enable_qualification_echo_portal();
        }
        if draw > SPAWN_CHANCE_NUM {
            if qualifies {
                qualification_misses += 1;
            } else {
                production_misses += 1;
            }
        }
        let queue = if qualifies {
            &qualification
        } else {
            &production
        };
        crate::gameplay_transport::kill_reward::record_creature_kill(
            &mut runtime,
            KillSink {
                prey: None,
                activity: &[],
                queue,
                rewards: native.reward_table(),
                charms: None,
            },
            target,
            principal,
            now_ms,
            Some(oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now_ms * 1_000)),
        );
        let visible_at = now_ms + PORTAL_DELAY_MS;
        runtime
            .drive_echo_wardens(visible_at, |_| true)
            .map_err(debug)?;
        let seen = runtime
            .echo_portals(visible_at)
            .any(|portal| portal.occurrence == occurrence);
        assert_eq!(seen, forced || draw <= SPAWN_CHANCE_NUM);
        if forced {
            assert!(
                runtime
                    .activate_echo_portal(actor, session, visible_at, WARDEN_ADDS)
                    .map_err(debug)?
            );
            runtime
                .drive_echo_wardens(visible_at, |_| true)
                .map_err(debug)?;
            assert!(
                runtime
                    .visible_entities()
                    .creatures
                    .iter()
                    .any(|entry| runtime.echo_variant(entry.actor) == Some(EchoVariant::Warden))
            );
        }
    }
    assert!(production_misses > 0 && qualification_misses > 1);
    Ok(())
}

fn verify_minion_bite(
    runtime: &mut ChannelRuntimeV1,
    player: (ExactActorRef, GameSessionId),
) -> TestResult {
    use crate::ability::creature_bite::{
        CreatureBiteDefinition, CreatureBiteLedger, ReentryProtection, commit_ai_bite,
    };
    use crate::ability::{AiAbilityAdapter, RevisionSet};
    use crate::foundation::owner_timer::SemanticTimeMicros;
    use crate::gameplay_transport::actor_spell::ChannelSpellStates;
    use crate::spell::{Vocation, cast::CharacterCastFacts};

    raid(runtime, player, 100_000, 1)?;
    let minion = runtime
        .visible_entities()
        .creatures
        .into_iter()
        .find(|entry| runtime.echo_variant(entry.actor) == Some(EchoVariant::Minion))
        .ok_or("raid minion")?
        .actor;
    assert_eq!(runtime.companion_snapshot(minion).map_err(debug)?.forge, None);
    runtime
        .relocate_arena_player(
            player.0,
            player.1,
            runtime.read_actor_position(player.0).map_err(debug)?,
            MovementLocalPosition {
                x: POSITION.x + 1,
                ..POSITION
            },
        )
        .map_err(debug)?;
    let now = SemanticTimeMicros::from_micros(130_000_000);
    let mut vitals = ChannelSpellStates::default();
    vitals
        .initialize(
            runtime,
            player.0,
            player.1,
            CharacterCastFacts {
                vocation: Vocation::Druid,
                level: 8,
                magic_level: 0,
                max_health: 185,
                max_mana: 90,
                max_soul: 100,
            },
            (0, 0),
            oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now.get()),
        )
        .ok_or("bite target vitals")?;
    let hit = commit_ai_bite(
        &mut CreatureBiteLedger::default(),
        runtime,
        &mut vitals,
        AiAbilityAdapter::bite(minion, 1, player.0, player.1, 0, 0),
        CreatureBiteDefinition::new(2_000_000, 10).ok_or("bite definition")?,
        RevisionSet::new(
            "ruleset:ai-v1",
            "content:1",
            "world:ai-v1",
            "formula:bite-v1",
            "simulation:v1",
        )
        .map_err(debug)?,
        ReentryProtection {
            protected_until: None,
        },
        now,
    )
    .map_err(debug)?;
    assert_eq!(hit.damage.applied, 12);
    assert_eq!(hit.damage.health_after, 173);
    Ok(())
}

#[derive(Clone, Copy)]
enum PostgresScenario {
    AllRewards,
    Qualification,
    DustReplay,
    ClientPortal,
}

#[test]
fn echo_warden_kill_grants_fifty_dust_once() -> TestResult {
    run_postgres("echo_warden_dust", PostgresScenario::DustReplay)
}

#[test]
fn echo_warden_all_damagers_first_species_replay_and_real_scroll_custody_postgres() -> TestResult {
    run_postgres("echo_warden_dispatch", PostgresScenario::AllRewards)
}

#[test]
fn echo_portal_qualification_forces_formation_on_entry_only_once_postgres() -> TestResult {
    run_postgres("echo_warden_qualification", PostgresScenario::Qualification)
}

fn run_postgres(case: &'static str, kind: PostgresScenario) -> TestResult {
    let started = std::time::Instant::now();
    if fixture::configured_admin().is_none() {
        eprintln!("ECHO_WARDEN POSTGRES_CASE_NOT_RUN: no configured PostgreSQL route");
        return Ok(());
    }
    let result = std::thread::Builder::new()
        .name("echo-warden-dispatch".into())
        .stack_size(64 << 20)
        .spawn(move || {
            let runtime = fixture::runtime().map_err(|error| error.to_string())?;
            let result: TestResult = runtime.block_on(async {
                let admin = fixture::configured_admin().ok_or("PostgreSQL route required")?;
                let harness = Harness::create(admin, case, false).await?;
                let result = scenario(&harness, kind).await;
                harness.cleanup().await?;
                result
            });
            result.map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Echo Warden scenario thread panicked")?
        .map_err(Into::into);
    eprintln!(
        "SV16 ECHO_REWARDS POSTGRES_CASE_EXECUTED duration={:?} result={result:?}",
        started.elapsed()
    );
    result
}

async fn scenario(h: &Harness, kind: PostgresScenario) -> TestResult {
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;
    let first =
        crate::world_party_runtime_postgres_cases::committed_fresh_player(h, 60, 63, 70, now)
            .await?;
    let second =
        crate::world_party_runtime_postgres_cases::committed_fresh_player(h, 61, 64, 71, now)
            .await?;
    let bystander =
        crate::world_party_runtime_postgres_cases::committed_fresh_player(h, 62, 65, 72, now)
            .await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
    let channel = ChannelId::decode(&id(CHANNEL)).map_err(debug)?;
    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(
            world,
            Some(include_bytes!(
                "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
            )),
        );
    let active = controller.active().ok_or("active native generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let bundle = echo_warden_current::world(world, channel)?;
    let cells = bundle
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let room = pin
        .qualified_room()
        .bundle_view(
            cells,
            pin.frame_binding().digest(),
            bundle.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: POSITION.x,
                y: POSITION.y,
                floor: POSITION.floor,
            },
        )
        .ok_or("Echo bundle room")?;
    let pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        room.map_revision_digest(),
        (POSITION.x, POSITION.y, POSITION.floor),
    );
    sqlx::query("INSERT INTO game_control_scope_grants(control_role,world_id,channel_id,operation) VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,NULL,$4,$5,$6)")
        .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice()).bind(pin.activation_sequence().to_string())
        .bind(pin.server_artifact_digest().as_slice()).bind(pin.client_artifact_digest().as_slice())
        .bind(pin.frame_binding_digest().as_slice()).execute(&h.pool).await?;
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        channel,
        h.node.fact().node_id(),
        h.node.fact().registration_revision(),
        1,
        1,
        "runtime-scope-assignment:1",
        40,
        pin,
    )
    .map_err(debug)?;
    native
        .install_companion_policies(&mut runtime)
        .map_err(debug)?;
    let mut players = Vec::new();
    for current in [&first, &second, &bystander] {
        let session = current.current_game_session_id();
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        players.push((actor, session));
    }
    let door_content = crate::world_runtime::ReferenceContentGeneration::from_content(room.door())
        .map_err(debug)?;
    let door_fence = crate::world_runtime::ScopeContentGenerationFence::for_test(
        first.current_runtime_scope(),
        first.current_scope_generation(),
        door_content,
    );
    let door = Mutex::new(
        crate::world_runtime::bind_native_entry_door(
            room.door(),
            &door_fence,
            first.current_runtime_scope(),
            first.current_scope_generation(),
        )
        .map_err(debug)?,
    );
    let descriptor = crate::native_admission_source::descriptor::ProducerDescriptor::new(
        "platform-test".into(), ("127.0.0.1".into(), 1), "source.test".into(), "source.test".into(),
        vec![rustls::pki_types::CertificateDer::from(include_bytes!("../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/ca.der").to_vec())],
        vec![rustls::pki_types::CertificateDer::from(include_bytes!("../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client.der").to_vec())],
        rustls::pki_types::PrivateKeyDer::try_from(include_bytes!("../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client-key.der").to_vec())?,
    ).map_err(debug)?;
    let evidence = crate::gameplay_transport::fresh_evidence::FreshEvidenceSource::new(descriptor);
    let achievements =
        crate::achievement_catalogue::AchievementCatalogue::embedded().map_err(debug)?;
    let charms =
        crate::content::charm_source::CanonicalCharmCatalogue::embedded().map_err(debug)?;
    let runtime = Mutex::new(runtime);
    let mut owner = crate::gameplay_transport::composed_test_owner::ComposedTestOwner {
        root: &h.root, character: &authority, holder: &h.node, evidence: &evidence,
        world_id: world, channel_id: channel,
        required_capabilities: crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
            &[], first.current_runtime_scope(), 1, "policy-1",
            crate::gameplay_transport::world_required_capabilities::offered_for_scope(false, None),
        ).map_err(debug)?,
        runtime: &runtime, door: &door, spells: native.spell_book(), achievements: &achievements,
        imported_charms: &charms, room: &room,
    }.build();
    owner.active_generation = Some(active);
    owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&room));
    owner.clock_origin = std::time::Instant::now()
        .checked_sub(Duration::from_secs(400))
        .ok_or("clock")?;
    if matches!(kind, PostgresScenario::Qualification) {
        return qualification_raid_formations(&owner, players[0], native.reward_table()).await;
    }
    let queue = owner.states.attack.lock().await.kills().clone();
    let stars = native
        .reward_table()
        .encounter_facts(CREATURE)
        .and_then(|facts| facts.bestiary_stars)
        .ok_or("native stars")?;
    assert_eq!(stars, 1);
    for item in (53751..=53774).chain([54266, 51588, 51589]) {
        assert!(
            native.reward_table().admitted_source_item(item).is_some(),
            "native Echo reward {item} must be materializable"
        );
    }
    let principal = crate::combat::CapturedRewardPrincipal {
        character: second.current_character_lease().character_id(),
        lease_generation: second.current_character_lease().generation(),
        session: players[1].1,
        actor: players[1].0,
    };
    if matches!(kind, PostgresScenario::DustReplay) {
        let characters = [&first, &second, &bystander]
            .map(|player| player.current_character_lease().character_id());
        let warden = {
            let mut runtime = owner.runtime.lock().await;
            let warden = raid(&mut runtime, players[0], 100_000, 1)?;
            let health = runtime.companion_snapshot(warden).map_err(debug)?.health;
            damage(&mut runtime, warden, players[0], 1, 10, 399_999)?;
            damage(&mut runtime, warden, players[1], health - 1, 10, 400_000)?;
            warden
        };
        for _ in 0..2 {
            {
                let mut runtime = owner.runtime.lock().await;
                record(
                    &mut runtime,
                    &queue,
                    native.reward_table(),
                    warden,
                    principal,
                );
            }
            assert!(!queue.activity_retirement_drained());
            drain(&owner, players[1].1).await?;
            for (character, expected) in characters.into_iter().zip([50, 50, 0]) {
                let mut connection = h.pool.acquire().await?;
                let dust = crate::durability::character_forge_dust::read_forge_dust(
                    &mut connection,
                    crate::domain::CharacterId::from_bytes(*character.as_bytes()).map_err(debug)?,
                )
                .await
                .map_err(debug)?;
                assert_eq!(dust.balance(), expected);
            }
        }
        return Ok(());
    }
    let mut first_occurrence = None;
    let supported = [CAPABILITY_ZONES_NOLOGOUT_V1, CAPABILITY_LEADER_MONSTER_KILLED_V1];
    let selected = fresh_capability_selection(&owner, &supported)
        .await
        .ok_or("leader-kill selection")?;
    assert_eq!(selected.as_slice(), supported);
    assert!(
        fresh_capability_selection(&owner, &supported[1..])
            .await
            .ok_or("selection without server messages")?
            .as_slice()
            .is_empty()
    );
    for &(actor, session) in &players {
        assert!(owner.server_messages_joined(AdmittedSession {
            game_session_id: session,
            world_id: world,
            channel_id: channel,
            runtime_actor: Some(actor),
            first_entry: FirstEntryOutcome::NotApplicable,
            controller: None,
            continuity: SessionContinuity {
                selected_capabilities: selected,
                ..SessionContinuity::FRESH
            },
            item_fence: None,
        }));
    }
    for round in 0_u64..2 {
        let warden = {
            let mut runtime = owner.runtime.lock().await;
            raid(
                &mut runtime,
                players[0],
                100_000 + round * 100_000,
                round * 10 + 1,
            )?
        };
        if round == 0 {
            for (_, session) in &players {
                owner
                    .states
                    .chat
                    .admit(*session, "Echo observer", owner.owner_now());
            }
            echo_warden_publishes_its_own_display_name(&owner, players[0].0, warden).await?;
        }
        let target = {
            let mut runtime = owner.runtime.lock().await;
            let health = runtime.companion_snapshot(warden).map_err(debug)?.health;
            assert_eq!(health, 80);
            // One damage is far below the ordinary Bestiary threshold. Echo still credits it.
            damage(
                &mut runtime,
                warden,
                players[0],
                1,
                round * 10 + 10,
                399_999,
            )?;
            damage(
                &mut runtime,
                warden,
                players[1],
                health - 1,
                round * 10 + 10,
                400_000,
            )?;
            record(
                &mut runtime,
                &queue,
                native.reward_table(),
                warden,
                principal,
            );
            let occurrence = runtime
                .borrow_combat_death()
                .reward_occurrence(warden, *principal.character.as_bytes())
                .map_err(debug)?
                .0;
            first_occurrence.get_or_insert(occurrence);
            warden
        };
        drain(&owner, players[1].1).await?;
        for (index, &(_, session)) in players.iter().enumerate() {
            let messages = &owner.states.server_messages;
            let mut notice = messages.take(session, 1);
            // The killer also sees its own corpse report, after any banner.
            if index == 1 {
                let loot = if round == 0 {
                    messages.take(session, 1)
                } else {
                    notice.take()
                };
                assert!(
                    matches!(&loot, Some(ServerMessage::StatusText(line)) if line.starts_with("Loot of a rat: ")),
                    "corpse report of the killer in round {round}: {loot:?}"
                );
            }
            assert_eq!(
                notice.is_some(),
                round == 0 && index < 2,
                "Echo Warden banner for recipient {index} in round {round}"
            );
            if let Some(notice) = notice {
                assert_eq!(
                    notice,
                    ServerMessage::LeaderMonsterKilled {
                        creature: CREATURE.into(),
                        charm_points: crate::domain::echo_warden::first_species_charm_points(stars),
                    }
                );
            }
        }
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_character_echo_warden_rewards")
                .fetch_one(&h.pool)
                .await?,
            2
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT sum(charm_points)::bigint FROM game_character_echo_warden_rewards"
            )
            .fetch_one(&h.pool)
            .await?,
            4
        );
        assert_eq!(scrolls(h).await?, i64::try_from(round + 1)?);
        assert_eq!(
            catalysts(h).await?,
            i64::try_from(round + 1)?,
            "one real catalyst per Warden death"
        );
        // Replayed lethal capture re-enters the actual queue, Charm owner and loot receipts.
        {
            let mut runtime = owner.runtime.lock().await;
            record(
                &mut runtime,
                &queue,
                native.reward_table(),
                target,
                principal,
            );
        }
        drain(&owner, players[1].1).await?;
        for &(_, session) in &players {
            assert_eq!(
                owner.states.server_messages.take(session, 1),
                None,
                "replay cannot publish another banner"
            );
        }
        assert_eq!(scrolls(h).await?, i64::try_from(round + 1)?);
        assert_eq!(
            catalysts(h).await?,
            i64::try_from(round + 1)?,
            "replay cannot mint another catalyst"
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM game_character_echo_warden_kill_receipts"
            )
            .fetch_one(&h.pool)
            .await?,
            i64::try_from((round + 1) * 2)?
        );
    }
    let bystander_rewards: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_echo_warden_rewards WHERE character_id=encode($1,'hex')::uuid")
        .bind(bystander.current_character_lease().character_id().as_bytes().as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(bystander_rewards, 0);
    let fence = owner
        .current_quest_fence(players[1].1)
        .await
        .map_err(|()| "fence read")?
        .ok_or("current session")?;
    let occurrence = crate::durability::bestiary_progress::BestiaryKillOccurrence::from_bytes(
        first_occurrence.ok_or("first death")?,
    )
    .map_err(debug)?;
    assert!(
        h.root
            .credit_echo_warden_kill(
                &authority,
                &h.node,
                fence,
                occurrence,
                "oteryn:creature.dragon",
                stars
            )
            .await
            .is_err(),
        "one occurrence cannot change species"
    );
    let mut stale = fence;
    stale.connection_generation =
        crate::foundation::ConnectionGeneration::new(999).map_err(debug)?;
    assert!(
        h.root
            .credit_echo_warden_kill(
                &authority,
                &h.node,
                stale,
                crate::durability::bestiary_progress::BestiaryKillOccurrence::from_bytes(id(199))
                    .map_err(debug)?,
                "oteryn:creature.dragon",
                3
            )
            .await
            .is_err()
    );
    let minion = {
        let mut runtime = owner.runtime.lock().await;
        let actor = runtime
            .visible_entities()
            .creatures
            .into_iter()
            .map(|entry| entry.actor)
            .find(|actor| runtime.echo_variant(*actor) == Some(EchoVariant::Minion))
            .ok_or("raid minion")?;
        let health = runtime.companion_snapshot(actor).map_err(debug)?.health;
        damage(&mut runtime, actor, players[1], health, 30, 400_000)?;
        record(
            &mut runtime,
            &queue,
            native.reward_table(),
            actor,
            principal,
        );
        actor
    };
    drain(&owner, players[1].1).await?;
    assert_eq!(scrolls(h).await?, 2);
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM game_character_echo_warden_kill_receipts"
        )
        .fetch_one(&h.pool)
        .await?,
        4
    );
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .drive_echo_wardens(500_000, |_| true)
            .map_err(debug)?;
        assert!(runtime.companion_snapshot_including_dead(minion).is_err());
        assert_eq!(runtime.echo_portals(500_000).count(), 0);
    }
    refuse_cross_species_reward(
        h,
        second.current_character_lease().character_id().as_bytes(),
    )
    .await?;
    echo_warden_expiry::verify(&owner, players[0], h).await?;
    spend_echo_major_points(&owner, native, [players[0].1, players[1].1]).await?;
    echo_warden_current::verify(&owner, players[0], h, matches!(kind, PostgresScenario::ClientPortal)).await?;
    assert!(
        sqlx::query("DELETE FROM game_character_echo_warden_rewards")
            .execute(&h.pool)
            .await
            .is_err()
    );
    eprintln!(
        "ECHO_WARDEN POSTGRES_CASE_COMPLETED: two damagers, bystander exclusion, first-species replay, exact scroll custody, stale fence, minion exclusion, cross-species ledger rejection and spendable major Charm Points"
    );
    Ok(())
}

async fn qualification_raid_formations(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: (ExactActorRef, GameSessionId),
    rewards: &crate::content::creature_reward::CreatureRewardTable,
) -> TestResult {
    use crate::gameplay_transport::echo_warden::{draw, step_in};
    use oteryn_gameplay_domain::domain::echo_warden::{
        CHILD_TTL_MS, EchoOutcome, EchoRaidPlan, PORTAL_DELAY_MS, SPAWN_CHANCE_DEN, SPAWN_CHANCE_NUM,
    };

    let queue = owner.states.attack.lock().await.kills().clone();
    queue.enable_qualification_echo_portal();
    for forced in [true, false] {
        let now_ms = if forced { RECORD_AT_MS } else { 2_000_000 };
        let visible_at = now_ms + PORTAL_DELAY_MS;
        let (occurrence, plan) = {
            let mut runtime = owner.runtime.lock().await;
            let lease = runtime
                .bound_attacker_lease(player.0, player.1)
                .map_err(debug)?;
            let principal = crate::combat::CapturedRewardPrincipal {
                actor: player.0,
                session: player.1,
                character: lease.character_id(),
                lease_generation: lease.generation(),
            };
            let mut selected = None;
            for attempt in 1..=32 {
                let target = runtime
                    .admit_encounter_actor(CREATURE, 20, POSITION)
                    .map_err(debug)?;
                runtime
                    .install_creature_policy(target, CREATURE)
                    .map_err(debug)?;
                damage(&mut runtime, target, player, 20, now_ms + attempt, now_ms)?;
                let (death, occurrence) = {
                    let mut combat = runtime.borrow_combat_death();
                    crate::combat::project_fixed_one_creature_death(&mut combat, target)
                        .map_err(debug)?;
                    (
                        combat.projected_death(target).map_err(debug)?.0,
                        combat
                            .reward_occurrence(target, *principal.character.as_bytes())
                            .map_err(debug)?
                            .0,
                    )
                };
                let portal = draw(&runtime, occurrence, "ECHO_WARDEN_PORTAL", 1, SPAWN_CHANCE_DEN)
                    .ok_or("portal draw")?;
                let outcome = draw(&runtime, occurrence, "ECHO_WARDEN_OUTCOME", 1, 100)
                    .ok_or("outcome draw")?;
                let family = draw(&runtime, occurrence, "ECHO_RAID_FAMILY", 0, 1)
                    .ok_or("family draw")?;
                // Pick a roll that misses the Warden even with the completed Bestiary bonus.
                let ordinary = EchoRaidPlan::select(
                    u8::try_from(outcome)?,
                    true,
                    family == 1,
                    WARDEN_ADDS,
                )?;
                if portal > SPAWN_CHANCE_NUM && ordinary.outcome() != EchoOutcome::Warden {
                    selected = Some((target, death, occurrence, ordinary));
                    break;
                }
                runtime.remove_encounter_actor(target).map_err(debug)?;
            }
            let (target, death, occurrence, ordinary) = selected.ok_or("ordinary non-Warden draw")?;
            let plan = if forced {
                record(&mut runtime, &queue, rewards, target, principal);
                EchoRaidPlan::new(WARDEN_ADDS)?
            } else {
                // Supply a winning portal roll only. The entry callback draws the formation.
                assert_eq!(
                    runtime
                        .record_echo_death(EchoDeathInput {
                            death,
                            occurrence,
                            bestiary_stars: Some(1),
                            has_boss_race: false,
                            draw: 1,
                            now_ms,
                        })
                        .map_err(debug)?,
                    EchoDeathEffect::SchedulePortal,
                );
                ordinary
            };
            runtime
                .drive_echo_wardens(visible_at, |_| true)
                .map_err(debug)?;
            assert!(runtime.echo_portals(visible_at).any(|portal| portal.occurrence == occurrence));
            (occurrence, plan)
        };

        owner.states.test_owner_time.store(
            visible_at * 1_000 + 1,
            std::sync::atomic::Ordering::Relaxed,
        );
        step_in(owner, player.0, player.1, visible_at).await;
        let mut runtime = owner.runtime.lock().await;
        assert!(!runtime.echo_portals(visible_at).any(|portal| portal.occurrence == occurrence));
        let last_spawn = visible_at
            + plan
                .spawn_delay_ms(plan.spawn_count() - 1)
                .ok_or("last raid spawn")?;
        while let Some(due) = runtime.next_echo_due_ms().filter(|due| *due <= last_spawn) {
            runtime.drive_echo_wardens(due, |_| true).map_err(debug)?;
        }
        let children = runtime.visible_entities().creatures;
        for (variant, forced_count) in
            [(EchoVariant::Warden, 1), (EchoVariant::Minion, WARDEN_ADDS)]
        {
            let actual = children
                .iter()
                .filter(|child| runtime.echo_variant(child.actor) == Some(variant))
                .count();
            assert_eq!(
                actual,
                usize::from(forced_count) * usize::from(forced),
                "{variant:?} count with qualification override {forced}",
            );
        }
        assert_eq!(children.len(), usize::from(plan.spawn_count()));
        runtime
            .drive_echo_wardens(last_spawn + CHILD_TTL_MS, |_| true)
            .map_err(debug)?;
        assert!(runtime.visible_entities().creatures.is_empty());
    }
    Ok(())
}

async fn echo_warden_publishes_its_own_display_name(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    observer: ExactActorRef,
    warden: ExactActorRef,
) -> TestResult {
    use crate::gameplay_transport::world_spatial::{
        CAPABILITY_WORLD_SPATIAL_ENTITIES, EntityFields, SessionVisibility,
        decode_world_spatial_entities_snapshot_with_fields, encode_visibility_snapshot,
    };
    use oteryn_protocol_oteryn::entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2;

    let channel = owner
        .named_channel_entities(observer, false)
        .await
        .map_err(debug)?;
    let snapshot = SessionVisibility::default()
        .snapshot(&channel, &mut |_| Ok(()))
        .map_err(debug)?;
    let capabilities = [
        CAPABILITY_WORLD_SPATIAL_ENTITIES,
        CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
    ];
    let (_, payload) = encode_visibility_snapshot(&capabilities, &snapshot).map_err(debug)?;
    let (published, _) = decode_world_spatial_entities_snapshot_with_fields(
        &payload,
        EntityFields::selected(&capabilities),
    )
    .map_err(debug)?;
    let entity = published
        .entities
        .iter()
        .find(|entity| {
            entity.entity.identity == warden.placement_identity()
                && entity.entity.generation == warden.actor_local_generation()
        })
        .ok_or("Warden in spatial snapshot")?;
    let name = entity.display_name.ok_or("Warden display name")?;
    assert_eq!(name.as_str().map_err(debug)?, "Echo Warden");
    Ok(())
}

async fn refuse_cross_species_reward(h: &Harness, character: &[u8; 16]) -> TestResult {
    // A valid later zero-point Rat receipt must not be reusable as Dragon's first reward.
    // Both rows satisfy their individual CHECKs; the deferred relational proof rejects them.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_character_echo_warden_kill_receipts(character_id,occurrence_id,species_key,bestiary_stars,first_species,charm_points) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'oteryn:creature.rat',1,false,0)")
        .bind(character.as_slice()).bind(id(200).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_echo_warden_rewards(character_id,species_key,first_occurrence_id,bestiary_stars,charm_points) VALUES(encode($1,'hex')::uuid,'oteryn:creature.dragon',encode($2,'hex')::uuid,3,10)")
        .bind(character.as_slice()).bind(id(200).as_slice()).execute(&mut *tx).await?;
    let error = tx
        .commit()
        .await
        .err()
        .ok_or("cross-species Echo ledger unexpectedly committed")?;
    let sqlx::Error::Database(error) = error else {
        return Err("expected deferred Echo constraint rejection".into());
    };
    assert_eq!(error.code().as_deref(), Some("23514"));
    assert!(error.message().contains("exact first-species receipt"));
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM game_character_echo_warden_kill_receipts"
        )
        .fetch_one(&h.pool)
        .await?,
        4
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_character_echo_warden_rewards")
            .fetch_one(&h.pool)
            .await?,
        2
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT sum(charm_points)::bigint FROM game_character_echo_warden_rewards"
        )
        .fetch_one(&h.pool)
        .await?,
        4
    );
    Ok(())
}

async fn spend_echo_major_points(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    native: &crate::content::native_gameplay::NativeGameplayState,
    sessions: [GameSessionId; 2],
) -> TestResult {
    use crate::durability::charm_state::{
        BestiaryCharmEntry, BestiaryCharmFacts, CharmCommandOccurrence,
    };
    use crate::gameplay_transport::character_progression_binding::{
        ProgressionBinding, ProgressionDurable, ProgressionRounds, bind_character_progression,
    };
    use crate::gameplay_transport::charm::CharmProgressionPort;
    use crate::gameplay_transport::charm::native::{
        CharmConnectionContent, NativeCharmProgressionPort,
    };
    use oteryn_protocol_oteryn::charm::{
        CharmKind, CharmUnlockDisposition, CharmUnlockStageIntent,
    };
    // Same canonical Bestiary source and production fact reader as charm_progression.
    // No fabricated balance, progression seed or disabled relational guard is involved.
    let rows = crate::content::canonical_bestiary_rows(crate::content::ProjectEvidenceLimits {
        max_documents: 6,
        max_document_bytes: 2_500_000,
        max_total_bytes: 8_000_000,
        max_json_depth: 10,
        max_decoded_fields: 65_000,
        max_string_bytes: 1_000_000,
        max_locator_bytes: 128,
        max_locator_segments: 5,
        max_reference_records: 4096,
        max_import_records: 1,
        max_reimport_states: 1,
    })
    .map_err(debug)?;
    let facts =
        BestiaryCharmFacts::new(rows.iter().map(|(race, charm_points)| BestiaryCharmEntry {
            race: race.clone(),
            charm_points: *charm_points,
        }))
        .map_err(debug)?;
    let races: Vec<_> = rows.into_iter().map(|(race, _)| race).collect();
    let progression = native.progression().ok_or("native progression policy")?;
    for session in sessions {
        // committed_fresh_player establishes the real session/Character, but this
        // physical fixture has not run first-entry progression. Use that exact
        // production initializer with the Character root's own interpretation.
        let initialized = Box::pin(bind_character_progression(
            ProgressionDurable {
                root: owner.root,
                character: owner.character,
                holder: owner.holder,
            },
            |profile, ruleset, content| progression.policy_for(profile, ruleset, content).ok(),
            || owner.current_quest_fence(session),
            ProgressionRounds {
                attempts: 1,
                backoff: Duration::ZERO,
            },
        ))
        .await;
        assert!(
            matches!(initialized, ProgressionBinding::Bound(_)),
            "real fresh-Character progression must initialize before Charm spend: {initialized:?}"
        );
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(|()| "current Charm fence")?
            .ok_or("current Charm session")?;
        let state = owner
            .root
            .read_character_progression(owner.character, fence.character_id)
            .await
            .map_err(debug)?
            .ok_or("Charm progression")?;
        let content = CharmConnectionContent::new(
            state.context.content,
            owner.imported_charms.catalogue().clone(),
            races.clone(),
            owner.imported_charms,
        )
        .map_err(debug)?;
        let port = NativeCharmProgressionPort::bind(
            owner.root,
            owner.character,
            owner.holder,
            &owner.revision_sequencer,
            fence,
            &content,
            facts.clone(),
        )
        .await
        .map_err(debug)?;
        let view = port.charms().await.map_err(debug)?;
        assert_eq!(
            view.charm_points_available, 2,
            "physical Warden reward is spendable major currency"
        );
        assert_eq!(
            view.minor_charm_echoes_available, 0,
            "Warden does not mint Minor Charm Echoes"
        );
    }
    let fence = owner
        .current_quest_fence(sessions[1])
        .await
        .map_err(|()| "current Charm fence")?
        .ok_or("current Charm session")?;
    let species: Vec<_> = native
        .creature_profiles()
        .records
        .iter()
        .map(|record| record.profile.target.key.as_str())
        .filter(|key| {
            key.starts_with("oteryn:creature.")
                && native
                    .reward_table()
                    .encounter_facts(key)
                    .is_some_and(|facts| facts.bestiary_stars == Some(5))
        })
        .take(8)
        .collect();
    assert_eq!(species.len(), 8);
    {
        // Bounded additional server-qualified reward facts exercise the canonical earning
        // writer. The physical fanout above remains the independent source of the first2.
        let _slot = owner.revision_sequencer.acquire(fence.character_id).await;
        for (index, species) in species.into_iter().enumerate() {
            let occurrence =
                crate::durability::bestiary_progress::BestiaryKillOccurrence::from_bytes(id(
                    210 + u8::try_from(index)?
                ))
                .map_err(debug)?;
            let credit = owner
                .root
                .credit_echo_warden_kill(
                    owner.character,
                    owner.holder,
                    fence,
                    occurrence,
                    species,
                    5,
                )
                .await
                .map_err(debug)?;
            assert!(credit.first_species && !credit.replayed);
            assert_eq!(credit.points, 30);
        }
    }
    let state = owner
        .root
        .read_character_progression(owner.character, fence.character_id)
        .await
        .map_err(debug)?
        .ok_or("Charm progression")?;
    let content = CharmConnectionContent::new(
        state.context.content,
        owner.imported_charms.catalogue().clone(),
        races,
        owner.imported_charms,
    )
    .map_err(debug)?;
    let mut port = NativeCharmProgressionPort::bind(
        owner.root,
        owner.character,
        owner.holder,
        &owner.revision_sequencer,
        fence,
        &content,
        facts,
    )
    .await
    .map_err(debug)?;
    let before = port.charms().await.map_err(debug)?;
    assert_eq!(before.charm_points_available, 242);
    let charm = before
        .charms
        .iter()
        .find(|charm| charm.kind == CharmKind::Major && charm.next_stage_cost == 240)
        .ok_or("canonical240-point major charm")?
        .charm;
    let occurrence = CharmCommandOccurrence::from_bytes(id(220)).map_err(debug)?;
    let intent = CharmUnlockStageIntent {
        charm,
        expected_stage: 0,
    };
    assert_eq!(
        port.unlock_next_stage(occurrence, intent).await,
        CharmUnlockDisposition::Unlocked
    );
    let after = port.charms().await.map_err(debug)?;
    assert_eq!(after.charm_points_available, 2);
    assert_eq!(
        after.minor_charm_echoes_available, 50,
        "minor currency comes from the existing major-stage unlock rule"
    );
    assert!(
        after
            .charms
            .iter()
            .any(|entry| entry.charm == charm && entry.unlocked_stage == 1)
    );
    assert_eq!(
        port.unlock_next_stage(occurrence, intent).await,
        CharmUnlockDisposition::Unlocked
    );
    assert_eq!(
        port.charms().await.map_err(debug)?,
        after,
        "unlock replay cannot spend the Echo earnings twice"
    );
    Ok(())
}

fn damage(
    runtime: &mut ChannelRuntimeV1,
    target: ExactActorRef,
    player: (ExactActorRef, GameSessionId),
    amount: i64,
    command: u64,
    at: u64,
) -> TestResult {
    runtime
        .borrow_exact_actor_commit_at(at)
        .commit_damage_for_bound_attacker(
            target,
            player.0,
            CommandRef::new(player.1, CommandId::new(command).map_err(debug)?),
            0,
            crate::foundation::OwnerDamageCommand {
                target: CREATURE.as_bytes(),
                occurrence: b"echo-owner-kill",
                binding: b"echo-owner-kill-v1",
                damage: amount,
            },
        )
        .map_err(debug)?;
    Ok(())
}

fn raid(
    runtime: &mut ChannelRuntimeV1,
    player: (ExactActorRef, GameSessionId),
    now_ms: u64,
    command: u64,
) -> TestResult<ExactActorRef> {
    portal(runtime, player, now_ms, command)?;
    assert!(
        runtime
            .activate_echo_portal(player.0, player.1, now_ms + 30_000, WARDEN_ADDS)
            .map_err(debug)?
    );
    runtime
        .drive_echo_wardens(now_ms + 30_000, |_| true)
        .map_err(debug)?;
    runtime
        .visible_entities()
        .creatures
        .into_iter()
        .map(|entry| entry.actor)
        .find(|actor| runtime.echo_variant(*actor) == Some(EchoVariant::Warden))
        .ok_or_else(|| "physical Warden missing".into())
}

fn portal(
    runtime: &mut ChannelRuntimeV1,
    player: (ExactActorRef, GameSessionId),
    now_ms: u64,
    command: u64,
) -> TestResult<[u8; 16]> {
    let initial = runtime
        .admit_encounter_actor(CREATURE, 20, POSITION)
        .map_err(debug)?;
    runtime
        .install_creature_policy(initial, CREATURE)
        .map_err(debug)?;
    damage(runtime, initial, player, 20, command, now_ms)?;
    let character = runtime
        .bound_attacker_lease(player.0, player.1)
        .map_err(debug)?
        .character_id();
    let (death, occurrence) = {
        let mut owner = runtime.borrow_combat_death();
        crate::combat::project_fixed_one_creature_death(&mut owner, initial).map_err(debug)?;
        (
            owner.projected_death(initial).map_err(debug)?.0,
            owner
                .reward_occurrence(initial, *character.as_bytes())
                .map_err(debug)?
                .0,
        )
    };
    // Deterministic fixture boundary for the 0.05% event; the exact physical death key is real.
    assert_eq!(
        runtime
            .record_echo_death(EchoDeathInput {
                death,
                occurrence,
                bestiary_stars: Some(1),
                has_boss_race: false,
                draw: 1,
                now_ms
            })
            .map_err(debug)?,
        EchoDeathEffect::SchedulePortal
    );
    runtime.remove_encounter_actor(initial).map_err(debug)?;
    runtime
        .drive_echo_wardens(now_ms + 30_000, |_| true)
        .map_err(debug)?;
    Ok(occurrence)
}

fn record(
    runtime: &mut ChannelRuntimeV1,
    queue: &crate::gameplay_transport::kill_reward::KillSettlementQueue,
    rewards: &crate::content::creature_reward::CreatureRewardTable,
    target: ExactActorRef,
    principal: crate::combat::CapturedRewardPrincipal,
) {
    crate::gameplay_transport::kill_reward::record_creature_kill(
        runtime,
        KillSink {
            prey: None,
            activity: &[],
            queue,
            rewards,
            charms: None,
        },
        target,
        principal,
        RECORD_AT_MS,
        Some(oteryn_simulation_determinism::SemanticTimeMicros::from_micros(RECORD_AT_MS * 1_000)),
    );
}

async fn drain(owner: &ComposedFreshAdmission<'_, '_, '_>, session: GameSessionId) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while owner.drain_kill_rewards(session).await != DrainOutcome::Drained {
        if tokio::time::Instant::now() >= deadline {
            return Err("Echo kill settlement did not drain".into());
        }
        tokio::task::yield_now().await;
    }
    Ok(())
}

async fn scrolls(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT count(*) FROM game_item_instances WHERE definition_family='Item' AND definition_production_key BETWEEN 'oteryn:item.tibia.i53751' AND 'oteryn:item.tibia.i53774'")
        .fetch_one(&h.pool).await?)
}

async fn catalysts(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT count(*) FROM game_item_instances WHERE definition_family='Item' AND definition_production_key IN ('oteryn:item.tibia.i54266','oteryn:item.tibia.i51588','oteryn:item.tibia.i51589')")
        .fetch_one(&h.pool).await?)
}

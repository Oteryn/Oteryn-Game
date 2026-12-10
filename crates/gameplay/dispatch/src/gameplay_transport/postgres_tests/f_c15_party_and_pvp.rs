use super::full_world_support::*;
use super::house_transfer_fixtures::RecoverySource;
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::questpc8_magic_sword_fixtures::raise_level;
use crate::durability::character_build::{BuildCommitOutcome, BuildOccurrence};
use crate::gameplay_transport::actor_spell::TrainingSave;
use crate::gameplay_transport::connection::{
    AdmittedSession, ControllerBinding, SessionContinuity,
};
use crate::gameplay_transport::party_command::SessionPartyView;
use crate::world_party_runtime_postgres_cases::{
    FreshPlayerOwners, committed_fresh_player_from_source_owned,
};
use oteryn_protocol_oteryn::chat::{ChatDisposition, ChatIntent, ChatSpeechMode};
use oteryn_protocol_oteryn::party::{
    CAPABILITY_PARTY_V1, COMMAND_TYPE_PARTY_INTENT, COMMAND_TYPE_PARTY_QUERY, PartyDisposition,
    PartyIntent, decode_party_result, encode_party_intent,
};

#[test]
fn optional_pvp_denial_preserves_hunting_deadline_and_progression() -> TestResult {
    run_case(
        "optional_pvp_denial_preserves_hunting_deadline_and_progression",
        false,
    )
}

#[test]
fn shared_kill_rounds_party_share_then_applies_each_members_post_debit_tier() -> TestResult {
    run_case(
        "shared_kill_rounds_party_share_then_applies_each_members_post_debit_tier",
        true,
    )
}

fn run_case(name: &str, shared: bool) -> TestResult {
    if std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL").is_err() {
        return Ok(());
    }
    scenario_thread::run(name, move || scenario(shared))?;
    println!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn scenario(shared: bool) -> TestResult {
    world_scenario!(
        "c15_party_pvp",
        |h,
         _request,
         seal,
         authority,
         world_id,
         native,
         world,
         cells,
         room,
         pin,
         deps,
         actor,
         session,
         owner,
         fence,
         admitted| {
            step_west(&mut owner, actor, session).await?;
            step_west(&mut owner, actor, session).await?;
            let _platform = RecoverySource::start(&h).await?;
            let (peer, target) = admit_peer(&h, &owner, admitted)
                .await
                .map_err(|error| format!("admit C15 peer: {error}"))?;
            let starting_time = owner.owner_now().get();
            if shared {
                enable_sharing(&owner, admitted, peer, target).await?;
                raise_level(&owner, &admitted, 3, 201).await?;
                raise_level(&owner, &peer, 3, 202).await?;
                let peer_actor = peer.runtime_actor.ok_or("peer actor")?;
                let peer_character = peer.item_fence.ok_or("peer item fence")?.character_id;
                for (player, before, seed) in [(admitted, 2343, 203), (peer, 842, 204)] {
                    let current = owner
                        .current_quest_fence(player.game_session_id)
                        .await
                        .map_err(|()| "stamina seed fence unavailable")?
                        .ok_or("stamina seed fence")?;
                    let mut slot = owner.revision_sequencer.acquire(current.character_id).await;
                    let seeded = h
                        .root
                        .commit_hunting_stamina(
                            &authority,
                            &h.node,
                            current,
                            BuildOccurrence::from_bytes(id(seed))?,
                            (2520, before),
                        )
                        .await?;
                    assert!(matches!(seeded, BuildCommitOutcome::Committed(_)));
                    slot.observe_loop_training();
                }
                let (rat, target) = {
                    let mut runtime = owner.runtime.lock().await;
                    runtime
                        .realize_native_qualification_spawn(
                            pin.clone(),
                            "oteryn:creature.rat",
                            RAT_CELL,
                        )
                        .map_err(debug)?;
                    let rat = runtime
                        .visible_entities()
                        .creatures
                        .first()
                        .copied()
                        .ok_or("visible rat")?;
                    runtime
                        .set_test_creature_health(rat.actor, 1000)
                        .map_err(debug)?;
                    let mut states = owner.states.spell_states.lock().await;
                    states.hunting_stamina.clear();
                    states.load_stamina_at(&runtime, actor, session, 2343, starting_time);
                    states.load_stamina_at(
                        &runtime,
                        peer_actor,
                        peer.game_session_id,
                        842,
                        starting_time,
                    );
                    states
                        .get_mut(&runtime, actor, session)
                        .ok_or("leader state")?
                        .apply_owner_premium_transition(true, Some(u64::MAX))
                        .map_err(debug)?;
                    (
                        rat.actor,
                        EntityRef {
                            identity: rat.actor.placement_identity(),
                            generation: rat.generation,
                        },
                    )
                };
                owner.clock_origin = owner
                    .clock_origin
                    .checked_sub(Duration::from_secs(61))
                    .ok_or("hunter clock")?;
                assert_eq!(
                    owner
                        .select_attack_target(peer_actor, peer.game_session_id, 1, Some(target))
                        .await,
                    AttackIntentDisposition::Ok
                );
                let mut peer_damage = 0;
                for _ in 0..32 {
                    owner
                        .refresh_attack_weapon(peer_actor, peer.game_session_id)
                        .await;
                    owner.drain_auto_attacks().await;
                    if owner
                        .runtime
                        .lock()
                        .await
                        .live_creature_health(rat)
                        .ok_or("living rat")?
                        < 1000
                    {
                        peer_damage = 1000
                            - owner
                                .runtime
                                .lock()
                                .await
                                .live_creature_health(rat)
                                .ok_or("living rat after peer swing")?;
                        break;
                    }
                    owner.clock_origin = owner
                        .clock_origin
                        .checked_sub(Duration::from_secs(3))
                        .ok_or("swing clock")?;
                }
                assert!(peer_damage > 0, "peer lands eligible damage");
                assert_eq!(
                    owner
                        .select_attack_target(peer_actor, peer.game_session_id, 2, None)
                        .await,
                    AttackIntentDisposition::Ok
                );
                owner
                    .runtime
                    .lock()
                    .await
                    .set_test_creature_health(rat, i64::try_from((peer_damage + 1).max(20))?)
                    .map_err(debug)?;
                assert_eq!(
                    owner
                        .select_attack_target(actor, session, 1, Some(target))
                        .await,
                    AttackIntentDisposition::Ok
                );
                for _ in 0..20 {
                    owner.refresh_attack_weapon(actor, session).await;
                    owner.drain_auto_attacks().await;
                    if owner
                        .states
                        .attack
                        .lock()
                        .await
                        .kills()
                        .has_session(session)
                    {
                        break;
                    }
                    owner.clock_origin = owner
                        .clock_origin
                        .checked_sub(Duration::from_secs(3))
                        .ok_or("swing clock")?;
                }
                assert_eq!(
                    owner.drain_kill_rewards(session).await,
                    DrainOutcome::Drained
                );
                // TibiaWiki Party, Shared Experience: two vocations add 30% before the
                // equal split. The rat's share is ceil(5 × 1.30 / 2) = 4.
                // TibiaWiki Experience Point rev 1161628 gives level 3 a 1175/1200 bonus.
                // Crystal 201189f8 data/libs/functions/player.lua:434-446: after spending,
                // 2341 Premium gives 150%, while 840 gives 50%. Truncation yields 11 and 3.
                for (character, expected) in [
                    (fence.character_id, (true, 4_i64, 2341_i32, 11_i64)),
                    (peer_character, (true, 4_i64, 840_i32, 3_i64)),
                ] {
                    let actual: (bool, i64, i32, i64) = sqlx::query_as(
                    "SELECT shared,raw_share,stamina_minutes,xp_awarded FROM game_party_kill_xp_members
                     WHERE character_id=encode($1,'hex')::uuid",
                ).bind(character.as_bytes().as_slice()).fetch_one(&h.pool).await?;
                    assert_eq!(
                        actual, expected,
                        "each member gets its own stamina-adjusted share"
                    );
                }
            } else {
                sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')")
                .bind(id(42).as_slice()).execute(&h.pool).await?;
                sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity)
                         VALUES(encode($1,'hex')::uuid,'policy-1',1,8,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'c15-optional-pvp')")
                .bind(id(42).as_slice()).execute(&h.pool).await?;
                {
                    let runtime = owner.runtime.lock().await;
                    let mut states = owner.states.spell_states.lock().await;
                    states.hunting_stamina.clear();
                    states.load_stamina_at(&runtime, actor, session, 2520, starting_time);
                }
                owner.clock_origin = owner
                    .clock_origin
                    .checked_sub(Duration::from_secs(61))
                    .ok_or("hunter clock")?;
                assert_eq!(
                    owner
                        .select_attack_target(actor, session, 1, Some(target))
                        .await,
                    AttackIntentDisposition::Rejected
                );
                owner.drain_auto_attacks().await;
                assert_eq!(
                    owner.drain_kill_rewards(session).await,
                    DrainOutcome::Drained
                );
                let observed = ledger(&h).await?;
                assert_eq!((observed.xp_receipts, observed.experience), (0, 0));
                let states = owner.states.spell_states.lock().await;
                assert_eq!(states.live_stamina(actor, session), Some(2520));
                assert_eq!(
                    states.stamina_after_experience(actor, session, owner.owner_now().get()),
                    Some(2518)
                );
                drop(states);
                assert_eq!(
                    owner.save_hunting_stamina(actor, session).await,
                    TrainingSave::NotApplicable
                );
                assert_eq!(
                    h.root
                        .read_hunting_stamina(&authority, fence.character_id)
                        .await?,
                    2520
                );
            }
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        }
    )
}

async fn admit_peer(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    leader: AdmittedSession,
) -> TestResult<(AdmittedSession, EntityRef)> {
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;
    let (current, _) = committed_fresh_player_from_source_owned(
        &FreshPlayerOwners {
            root: h.root.clone(),
            node: h.node.clone(),
            recovery: &h.recovery,
        },
        60,
        63,
        171,
        now,
        Some("platform-test"),
    )
    .await?;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("peer fence")?;
    let session = fence.game_session_id;
    let (actor, target) = {
        let mut runtime = owner.runtime.lock().await;
        let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(
                actor,
                MovementLocalPosition {
                    x: TRADE_CELL.x + 1,
                    y: RAT_CELL.y,
                    floor: RAT_CELL.floor,
                },
            )
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        assert!(
            owner
                .states
                .spell_states
                .lock()
                .await
                .initialize(
                    &runtime,
                    actor,
                    session,
                    crate::spell::cast::CharacterCastFacts {
                        vocation: crate::spell::Vocation::Knight,
                        // Match the established combat fixture's fist damage. Durable XP starts at level 1.
                        level: 50,
                        ..crate::gameplay_transport::actor_spell::tests::FACTS
                    },
                    (0, 0),
                    owner.owner_now(),
                )
                .is_some()
        );
        let view = runtime
            .visible_entities()
            .players
            .into_iter()
            .find(|entry| entry.actor == actor)
            .ok_or("visible peer")?;
        (
            actor,
            EntityRef {
                identity: actor.placement_identity(),
                generation: view.generation,
            },
        )
    };
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(fence.character_id.as_bytes().as_slice()).execute(&h.pool).await?;
    let mut peer = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        item_fence: Some(fence),
        controller: Some(ControllerBinding {
            transport: current.current_transport().ok_or("peer transport")?,
            account_id: id(63),
        }),
        continuity: SessionContinuity::FRESH,
        ..leader
    };
    owner.admit_progression_session(&mut peer).await;
    assert!(owner.progression_binding(session).is_some());
    owner.admit_loop_training(&mut peer).await;
    assert_eq!(peer.first_entry, FirstEntryOutcome::Positioned);
    Ok((peer, target))
}

async fn enable_sharing(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut leader: AdmittedSession,
    mut peer: AdmittedSession,
    target: EntityRef,
) -> TestResult {
    let selected =
        SelectedCapabilities::select(owner.offered_capabilities(), &[6, CAPABILITY_PARTY_V1])
            .ok_or("Party capability")?;
    leader.continuity.selected_capabilities = selected;
    peer.continuity.selected_capabilities = selected;
    let mut leader_view = SessionPartyView::default();
    let mut peer_view = SessionPartyView::default();
    let invite = encode_party_intent(PartyIntent::Invite(target)).map_err(debug)?;
    let reply = owner
        .party_wire_command(
            leader,
            800,
            COMMAND_TYPE_PARTY_INTENT,
            &invite,
            &mut leader_view,
        )
        .await
        .ok_or("Party invite")?;
    assert_eq!(
        decode_party_result(&reply).map_err(debug)?.disposition,
        PartyDisposition::Ok
    );
    let reply = owner
        .party_wire_command(peer, 800, COMMAND_TYPE_PARTY_QUERY, &[], &mut peer_view)
        .await
        .ok_or("Party invitations")?;
    let request = decode_party_result(&reply).map_err(debug)?;
    let invitation = request.invitations.first().ok_or("Party invitation")?;
    let accept = encode_party_intent(PartyIntent::Accept(invitation.handle)).map_err(debug)?;
    let reply = owner
        .party_wire_command(
            peer,
            801,
            COMMAND_TYPE_PARTY_INTENT,
            &accept,
            &mut peer_view,
        )
        .await
        .ok_or("Party acceptance")?;
    assert_eq!(
        decode_party_result(&reply).map_err(debug)?.disposition,
        PartyDisposition::Ok
    );
    let toggle = ChatIntent::Say {
        mode: ChatSpeechMode::Say,
        text: "/sharedxp on".into(),
    };
    let reply = owner
        .party_shared_xp_chat_command(
            leader.runtime_actor.ok_or("leader actor")?,
            leader.game_session_id,
            802,
            &toggle,
        )
        .await
        .ok_or("enable shared experience")?;
    assert_eq!(reply.disposition, ChatDisposition::Ok);
    Ok(())
}

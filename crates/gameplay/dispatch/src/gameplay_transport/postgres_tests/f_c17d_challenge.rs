//! Native Challenge through composed spell dispatch, Character custody and monster think.
use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_source};
use super::e2e_eqp_wire::publish_loss;
use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::RecoverySource;
use super::parameter_spell_fixtures::{exchange, exchange_from};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::foundation::{
    AuthenticatedTransportRefV1, ChannelContentPin, CharacterId, CharacterLease, ExactActorRef,
    GameSessionId, MovementLocalPosition, WorldId,
};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionIdentifiers, FirstEntryOutcome, FreshAdmissionAuthority, admit_frame,
};
use crate::gameplay_transport::item_fence_of;
use crate::gameplay_transport::spell_character_facts::{CastFactsLoad, load_character_cast_facts};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::actor_spell::{
    COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT, SpellCastDisposition, SpellCastIntent, SpellTarget,
    SpellTargetPosition, decode_spell_cast_result, encode_spell_cast_intent,
};
use oteryn_protocol_oteryn::recovery::{ClientResumeValue, encode_client_resume};
use std::num::NonZeroU32;
use std::sync::atomic::Ordering::Relaxed;

const CAST_US: u64 = 10_000_000;
// https://tibia.fandom.com/wiki/Challenge (revision 2026-05-06) gives 40 mana and 6 s.
// Crystal 201189f8 data/scripts/spells/support/challenge.lua:1-9 selects a 3×3 square.
const MANA_COST: u32 = 40;
const FOCUS_MS: u64 = 6_000;

#[test]
fn native_challenge_retargets_eligible_monsters_and_charges_once_across_reconnect() -> TestResult {
    run_case(
        "native_challenge_retargets_eligible_monsters_and_charges_once_across_reconnect",
        "elite_knight",
    )
}

#[test]
fn druid_challenge_is_unavailable_without_spending_or_retargeting() -> TestResult {
    run_case(
        "druid_challenge_is_unavailable_without_spending_or_retargeting",
        "druid",
    )
}

#[test]
fn unpromoted_knight_challenge_is_unavailable_without_spending_or_retargeting() -> TestResult {
    run_case(
        "unpromoted_knight_challenge_is_unavailable_without_spending_or_retargeting",
        "knight",
    )
}

fn run_case(name: &'static str, vocation: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| {
                let harness =
                    Harness::create_with_admission_seed(admin, "f_c17d_challenge", false, false)
                        .await?;
                let result = scenario(&harness, vocation).await;
                let cleanup = harness.cleanup().await;
                result?;
                cleanup?;
                eprintln!("POSTGRES_CASE_COMPLETED {name}");
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
        .map_err(Into::into)
}

async fn scenario(h: &Harness, vocation: &str) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let source = include_bytes!(
        "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
    );
    let (controller, pin) = production_generation_with_source(world, "content-1", Some(source))?;
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let room = pin.qualified_room();
    let channel_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        room.map_revision_digest(),
        (2, 11, -7),
    );
    let mut deps = Dependencies::with_content_and_capacity(
        channel_pin,
        room.clone(),
        native.spell_book().clone(),
        // Activation reserves half of this small carrier for player admission.
        10,
    )?;
    deps.combat_room = Some(room.clone());
    let (actor, session) = (deps.actor, deps.admitted.game_session_id);
    let other_session = GameSessionId::decode(&id(51)).map_err(debug)?;
    let (other, near, diagonal, far) = {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(CharacterId::decode(&id(41)).map_err(debug)?, 2)
                    .map_err(debug)?,
            )
            .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(other_session)
            .map_err(debug)?;
        let other = runtime.commit_fresh_session(reservation).map_err(debug)?;
        let origin = runtime
            .read_actor_position(actor)
            .map_err(debug)?
            .position();
        let at = |dx| MovementLocalPosition {
            x: origin.x + dx,
            ..origin
        };
        runtime
            .initialize_source_pinned_lab_player_position(other, other_session, at(-2))
            .map_err(debug)?;
        runtime
            .install_companion_policies(native.policies().clone())
            .map_err(debug)?;
        let rat = "oteryn:creature.rat";
        let health = u64::try_from(runtime.companion_policy(rat).map_err(debug)?.maximum_health)?;
        let near = at(-1);
        let diagonal = MovementLocalPosition {
            y: near.y + 1,
            ..near
        };
        let far = at(-3);
        runtime
            .realize_activation_spawns(vec![(
                vec![
                    (near.x, near.y, near.floor),
                    (diagonal.x, diagonal.y, diagonal.floor),
                    (far.x, far.y, far.floor),
                ],
                60_000,
                5_000,
                rat.into(),
                health,
            )])
            .map_err(|error| format!("activate the reference rats: {error:?}"))?;
        let visible = runtime.visible_entities();
        let monster_at = |position| {
            visible
                .creatures
                .iter()
                .find(|entry| entry.position == position)
                .map(|entry| entry.actor)
        };
        (
            other,
            monster_at(near).ok_or("adjacent rat")?,
            monster_at(diagonal).ok_or("diagonal rat")?,
            monster_at(far).ok_or("distant rat")?,
        )
    };
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let recovery = RecoverySource::start(h).await?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.evidence = &recovery.evidence;
    owner.premium_coordinator = Some(&premium);
    owner.movement_cells = room.movement_cells().into();
    owner.admit_premium(id(40), session);
    owner.states.test_owner_time.store(CAST_US + 1, Relaxed);
    deps.initialize_player(&owner, other, other_session).await;
    owner.drain_monster_melee().await;
    assert_eq!(target(&owner, near).await?, (Some(other), 0));

    let spell = (1..=u32::try_from(native.spell_book().source_len())?)
        .filter_map(NonZeroU32::new)
        .find(|i| {
            native
                .spell_book()
                .indexed(*i)
                .is_some_and(|s| s.key == "candidate:spell/challenge")
        })
        .ok_or("native Challenge slot")?;
    let level = native.spell_book().indexed(spell).ok_or("Challenge")?.level;
    let mut admitted = deps.admitted;
    owner.admit_progression_session(&mut admitted).await;
    super::qengine_outfit_stories_fixtures::earn_level(&owner, &admitted, &authority, level)
        .await?;
    let formula = native.training_formula().ok_or("training formula")?;
    let default = DurableBuildState::default();
    let build = convert_vocation(formula, &default, vocation).map_err(debug)?;
    let fence = current_fence(&owner, session).await?;
    h.root
        .commit_character_build(
            &authority,
            &h.node,
            fence,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                before: default,
                after: build.clone(),
                pruned_stance: None,
            },
            formula,
        )
        .await
        .map_err(debug)?;
    let CastFactsLoad::Ready { facts, .. } =
        load_character_cast_facts(&h.root, &authority, fence.character_id).await
    else {
        return Err("durable cast facts".into());
    };
    {
        let runtime = deps.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        states
            .initialize(&runtime, actor, session, facts, (0, 0), owner.owner_now())
            .ok_or("caster spell state")?;
        assert!(states.load_owned_build(&runtime, actor, session, &build));
        states
            .get_mut(&runtime, actor, session)
            .ok_or("caster")?
            .enable_owned_training(&build, formula)
            .map_err(debug)?;
    }
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(pin.identity().server_artifact_digest().as_slice())
        .bind(pin.identity().client_artifact_digest().as_slice())
        .bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;

    let intent = SpellCastIntent {
        spell,
        target: SpellTarget::None,
        aim_at_target: false,
    };
    let before = mana(&owner, actor, session).await?;
    if matches!(vocation, "druid" | "knight") {
        super::maintain_ready(owner.root).await?;
        let refused = owner
            .cast_spell_completion(actor, session, 1, intent)
            .await
            .ok_or("refused Challenge result")?;
        assert_eq!(refused.disposition, SpellCastDisposition::NotAvailable);
        assert_eq!(mana(&owner, actor, session).await?, before);
        assert_eq!(target(&owner, near).await?, (Some(other), 0));
        let runtime = deps.runtime.lock().await;
        assert_eq!(
            runtime
                .creature_combat_facts(near, CAST_US / 1_000)
                .map_err(debug)?
                .monster_ai
                .and_then(|ai| ai.challenged_to),
            None
        );
        return Ok(());
    }
    let health = {
        let runtime = deps.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let state = states.get_mut(&runtime, actor, session).ok_or("caster")?;
        let health = state.vitals().health;
        state.restore_saved_vitals(health, MANA_COST - 1);
        health
    };
    super::maintain_ready(owner.root).await?;
    let insufficient = owner
        .cast_spell_completion(actor, session, 90, intent)
        .await
        .ok_or("insufficient mana result")?;
    assert_eq!(
        insufficient.disposition,
        SpellCastDisposition::NotEnoughMana
    );
    assert_eq!(mana(&owner, actor, session).await?, MANA_COST - 1);
    assert_eq!(
        deps.runtime
            .lock()
            .await
            .creature_combat_facts(near, CAST_US / 1_000)
            .map_err(debug)?
            .monster_ai
            .and_then(|ai| ai.challenged_to),
        None
    );
    {
        let runtime = deps.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        states
            .get_mut(&runtime, actor, session)
            .ok_or("caster")?
            .restore_saved_vitals(health, before);
    }

    // Crystal 201189f8 src/creatures/monsters/monster.cpp:2601-2609 refuses summons.
    let summon = {
        let mut runtime = deps.runtime.lock().await;
        let binding = runtime.binding();
        let mut scope = crate::foundation::scoped_fence_fixture(
            binding.runtime_scope(),
            binding.scope_generation(),
        );
        let ordinal = scope
            .accept_input(binding.scope_generation())
            .map_err(debug)?;
        let rat = "oteryn:creature.rat";
        let spec = crate::foundation::NativeSummonAdmissionSpec::qualified(
            rat,
            rat,
            runtime.companion_policy(rat).map_err(debug)?.maximum_health,
            0,
            1,
            1,
            runtime.content_pin().server_artifact_digest(),
        )
        .map_err(debug)?;
        let caster = runtime
            .read_actor_position(actor)
            .map_err(debug)?
            .position();
        let summon = runtime
            .admit_native_summon(
                &scope,
                scope.stamp(ordinal),
                far,
                &spec,
                MovementLocalPosition {
                    x: caster.x + 1,
                    y: caster.y + 1,
                    ..caster
                },
            )
            .map_err(debug)?;
        runtime
            .install_creature_policy(summon, rat)
            .map_err(debug)?;
        assert_eq!(runtime.native_summon_master(summon), Some(far));
        summon
    };

    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(session)
            .await?
            .0;
    admitted.item_fence = item_fence_of(current);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[6, 7])
            .ok_or("spell wire capabilities")?;
    let command = (
        COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
        encode_spell_cast_intent(&intent),
    );
    let last_applied = admitted.continuity.server_sequence;
    let original_id = admitted.continuity.next_command_id;
    let (results, _) = exchange(
        &owner,
        &mut admitted,
        std::slice::from_ref(&command),
        false,
        false,
    )
    .await?;
    let [(status, result)] = results.as_slice() else {
        return Err("expected one Challenge wire result".into());
    };
    assert_eq!(
        decode_spell_cast_result(result).map_err(debug)?,
        SpellCastDisposition::Cast
    );
    assert_eq!(*status, CommandStatus::Accepted);
    let after = mana(&owner, actor, session).await?;
    assert_eq!(before - after, MANA_COST);

    // This caster-centered spell refuses all explicit targets, including a distant
    // tile and the tile beyond the Thalom wall immediately north of the caster.
    for (command_id, target) in [
        (3, SpellTarget::AttackTarget),
        (
            4,
            SpellTarget::Position(SpellTargetPosition {
                x: -20,
                y: 11,
                floor: 7,
            }),
        ),
        (
            5,
            SpellTarget::Position(SpellTargetPosition {
                x: 2,
                y: 9,
                floor: 7,
            }),
        ),
    ] {
        super::maintain_ready(owner.root).await?;
        let refused = owner
            .cast_spell_completion(
                actor,
                session,
                command_id,
                SpellCastIntent { target, ..intent },
            )
            .await
            .ok_or("explicit target result")?;
        assert_eq!(
            refused.disposition,
            SpellCastDisposition::Rejected,
            "{target:?}"
        );
        assert_eq!(mana(&owner, actor, session).await?, after);
    }

    let start = CAST_US / 1_000;
    let deadline = start + FOCUS_MS;
    {
        let runtime = deps.runtime.lock().await;
        let focus = |monster, now| -> TestResult<_> {
            Ok(runtime
                .creature_combat_facts(monster, now)
                .map_err(debug)?
                .monster_ai
                .and_then(|ai| ai.challenged_to))
        };
        assert_eq!(focus(near, deadline - 1)?, Some((actor, deadline)));
        assert_eq!(focus(near, deadline)?, None);
        assert_eq!(focus(diagonal, deadline - 1)?, Some((actor, deadline)));
        assert_eq!(focus(diagonal, deadline)?, None);
        assert_eq!(focus(far, start)?, None);
        assert_eq!(focus(summon, start)?, None, "adjacent summon is immune");
    }

    owner
        .states
        .test_owner_time
        .store(CAST_US + 1_000_001, Relaxed);
    owner.drain_monster_melee().await;
    assert_eq!(target(&owner, near).await?, (Some(actor), 1));
    assert_eq!(target(&owner, far).await?, (Some(other), 0));

    super::maintain_ready(owner.root).await?;
    let refused = owner
        .cast_spell_completion(actor, session, 2, intent)
        .await
        .ok_or("cooldown result")?;
    assert_eq!(refused.disposition, SpellCastDisposition::CoolingDown);
    assert_eq!(mana(&owner, actor, session).await?, after);
    // Deliver the original command again after cooldown but before its focus ends.
    // The receipt must take priority over evaluating it as a fresh cast.
    owner
        .states
        .test_owner_time
        .store(CAST_US + 3_000_001, Relaxed);
    super::maintain_ready(owner.root).await?;
    let replay = owner
        .cast_spell_completion(actor, session, 1, intent)
        .await
        .ok_or("duplicate cast result")?;
    assert_eq!(replay.disposition, SpellCastDisposition::Cast);
    assert_eq!(mana(&owner, actor, session).await?, after);
    assert_eq!(
        deps.runtime
            .lock()
            .await
            .creature_combat_facts(near, deadline - 1)
            .map_err(debug)?
            .monster_ai
            .and_then(|ai| ai.challenged_to),
        Some((actor, deadline)),
        "the duplicate preserves the original deadline"
    );
    // The original wire reply was observed by the test recorder. The replacement
    // reports the sequence preceding that reply, as a client that lost it would.
    let mut replacement = resume_without_cast_reply(&owner, admitted, last_applied).await?;
    assert_eq!(replacement.runtime_actor, Some(actor));
    assert_eq!(replacement.continuity.next_command_id, original_id + 1);
    let (replies, _) = exchange_from(
        &owner,
        &mut replacement,
        &[command],
        true,
        false,
        original_id,
    )
    .await?;
    assert_eq!(
        replies,
        vec![(CommandStatus::DuplicateReplay, result.clone())]
    );
    assert_eq!(mana(&owner, actor, session).await?, after);
    assert_eq!(
        deps.runtime
            .lock()
            .await
            .creature_combat_facts(near, deadline - 1)
            .map_err(debug)?
            .monster_ai
            .and_then(|ai| ai.challenged_to),
        Some((actor, deadline)),
        "replacement transport cannot extend the original focus"
    );

    let receipts: Vec<(String, i64, i64, i32)> = sqlx::query_as(
        "SELECT command_id::text, (convert_from(cost,'UTF8')::jsonb->>'mana_before')::bigint,
         (convert_from(cost,'UTF8')::jsonb->>'mana_after')::bigint, operation_count
         FROM game_spell_item_receipts
         WHERE game_session_id=encode($1,'hex')::uuid AND spell_production_key='candidate:spell/challenge'"
    )
    .bind(session.as_bytes().as_slice())
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        receipts,
        vec![("1".into(), i64::from(before), i64::from(after), 0)]
    );

    let replacement_session = GameSessionId::decode(&id(52)).map_err(debug)?;
    let replacement_actor = {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .remove_terminal_session(session, actor)
            .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(replacement_session)
            .map_err(debug)?;
        let replacement = runtime.commit_fresh_session(reservation).map_err(debug)?;
        assert_eq!(replacement.actor_local_id(), actor.actor_local_id());
        assert_ne!(
            replacement.actor_local_generation(),
            actor.actor_local_generation()
        );
        runtime
            .initialize_source_pinned_lab_player_position(
                replacement,
                replacement_session,
                MovementLocalPosition {
                    x: 4,
                    y: 11,
                    floor: -7,
                },
            )
            .map_err(debug)?;
        replacement
    };
    deps.initialize_player(&owner, replacement_actor, replacement_session)
        .await;
    super::maintain_ready(owner.root).await?;
    let stale = owner
        .cast_spell_completion(actor, session, 6, intent)
        .await
        .ok_or("stale caster result")?;
    assert_eq!(stale.disposition, SpellCastDisposition::Rejected);
    assert!(stale.vitals.is_none());
    owner
        .states
        .test_owner_time
        .store(CAST_US + 4_000_001, Relaxed);
    owner.drain_monster_melee().await;
    assert_eq!(target(&owner, near).await?.0, Some(other));

    owner
        .states
        .test_owner_time
        .store(deadline * 1_000 + 1, Relaxed);
    owner.drain_monster_melee().await;
    assert_eq!(target(&owner, near).await?.1, 0);
    Ok(())
}

struct Replacement(AuthenticatedTransportRefV1);

impl ConnectionIdentifiers for Replacement {
    fn game_session_id(&self) -> Option<GameSessionId> {
        None
    }

    fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
        Some(self.0)
    }
}

async fn resume_without_cast_reply(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
    last_applied_server_sequence: u64,
) -> TestResult<AdmittedSession> {
    publish_loss(owner, lost).await?;
    super::maintain_ready(owner.root).await?;
    let nonce = 81;
    let token = RecoverySource::token(nonce)?;
    let request = encode_client_resume(&ClientResumeValue {
        game_session_id: lost.game_session_id,
        reconnect_material: token.as_bytes(),
        last_applied_server_sequence,
        schema_revision: 1,
        client_build_id: "f-c17d-challenge",
        supported_capabilities: lost.continuity.selected_capabilities.as_slice(),
    })
    .map_err(debug)?;
    let transport = Replacement(AuthenticatedTransportRefV1::decode(&[nonce; 16]).map_err(debug)?);
    let (mut server, _client) = tokio::io::duplex(1 << 20);
    let resumed = admit_frame(&mut server, &request, owner, &transport)
        .await
        .map_err(debug)?;
    assert_eq!(
        resumed.continuity.connection_generation,
        lost.continuity.connection_generation + 1
    );
    Ok(resumed)
}

async fn mana(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
) -> TestResult<u32> {
    Ok(owner
        .observe_vitals(actor, session)
        .await
        .ok_or("caster vitals")?
        .1
        .mana)
}

async fn target(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    monster: ExactActorRef,
) -> TestResult<(Option<ExactActorRef>, usize)> {
    let states = owner.states.spell_states.lock().await;
    let ai = states
        .monster_melee
        .creature_ai
        .state(monster)
        .ok_or("monster think")?;
    Ok((ai.target(), ai.override_count()))
}

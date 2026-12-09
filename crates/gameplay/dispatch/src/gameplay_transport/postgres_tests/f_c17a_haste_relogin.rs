//! C17a Haste and Strong Haste through native cast completion and PostgreSQL relogin.
use super::autowalk_fixtures::{read, send};
use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_source};
use super::e2e_mkt_wire::Transport;
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session, resume_same_session};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::srx3_native_source_cast_fixtures::NativeOwnerClock;
use super::*;
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::foundation::{CharacterId, CharacterLease, WorldId};
use crate::foundation::{MessageType, decode_wire_envelope};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::actor_spell::actor_movement::spell_state_speed;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ConnectionEnd, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::spell_character_facts::{CastFactsLoad, load_character_cast_facts};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_domain::domain::condition::{
    ConditionType, ConditionValues, ConflictKey, SpeedRange,
};
use oteryn_gameplay_foundation::foundation::condition::{
    ApplicationFacts, ConditionDefinition, ConditionSourceKind,
};
use oteryn_protocol_oteryn::actor_spell::{
    COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT, decode_spell_cast_result, encode_spell_cast_intent,
};
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellCastIntent, SpellTarget};
use oteryn_protocol_oteryn::logout::{
    CAPABILITY_LOGOUT_V1, COMMAND_TYPE_LOGOUT_INTENT, LogoutResult, decode_logout_result,
};
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_PACED_MOVEMENT_V1, COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection,
    StepDisposition, decode_step_result_profile, encode_step_intent,
};
use oteryn_protocol_oteryn::{CommandStatus, decode_command_result};
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};

const START: u64 = 10_000_000;
const ELAPSED: u64 = 7_250_000;
const NEW_START: u64 = 2_000_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Access {
    Eligible,
    WrongVocation,
    LostReply,
}

// Haste and Strong Haste wiki pages: https://tibia.fandom.com/wiki/Haste,
// https://tibia.fandom.com/wiki/Strong_Haste. Donor formulas and durations:
// Crystal 201189f8, data/scripts/spells/support/{haste,strong_haste}.lua:5-7, 37-40.
#[test]
fn haste_and_strong_haste_replace_paralysis_and_keep_exact_duration_on_relogin() -> TestResult {
    run_cases(
        "haste_and_strong_haste_replace_paralysis_and_keep_exact_duration_on_relogin",
        &[
            ("Haste", 60, 1.3, 30_000_000, Access::Eligible),
            ("Strong Haste", 100, 1.7, 22_000_000, Access::Eligible),
        ],
    )
}

#[test]
fn strong_haste_refuses_knight_without_payment_or_speed_change() -> TestResult {
    run_cases(
        "strong_haste_refuses_knight_without_payment_or_speed_change",
        &[("Strong Haste", 100, 1.7, 22_000_000, Access::WrongVocation)],
    )
}

#[test]
fn haste_lost_result_resumes_without_recharging_and_fences_stale_transport() -> TestResult {
    run_cases(
        "haste_lost_result_resumes_without_recharging_and_fences_stale_transport",
        &[("Haste", 60, 1.3, 30_000_000, Access::LostReply)],
    )
}

fn run_cases(test: &'static str, cases: &'static [(&str, u32, f32, u64, Access)]) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("c17a-haste", move || {
        run(async |admin| {
            for &(name, mana, factor, duration, access) in cases {
                let h = Harness::create_with_admission_seed(
                    admin.clone(),
                    "f_c17a_haste",
                    false,
                    false,
                )
                .await?;
                let result = cast_and_relogin(&h, name, mana, factor, duration, access).await;
                let cleanup = h.cleanup().await;
                result?;
                cleanup?;
            }
            println!("POSTGRES_CASE_COMPLETED {test}");
            Ok(())
        })
    })
}

async fn cast_and_relogin(
    h: &Harness,
    name: &str,
    mana: u32,
    factor: f32,
    duration: u64,
    access: Access,
) -> TestResult {
    let recovery = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    // Fresh native admission initializes Prey against the world's committed reset.
    if access == Access::Eligible {
        super::daily_reward_fixtures::epoch(h, 1).await?;
    }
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
    super::tutorial_vitals_fixture::publish_native_activation(h, &pin).await?;
    let active = controller.active().ok_or("active")?;
    let native = active.native_gameplay().ok_or("native")?;
    let room = pin.qualified_room();
    let cp = ChannelContentPin::from_activation(
        world,
        1,
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        room.map_revision_digest(),
        (2, 11, -7),
    );
    let mut deps =
        Dependencies::with_content(cp.clone(), room.clone(), native.spell_book().clone())?;
    let (actor, session) = (deps.actor, deps.admitted.game_session_id);
    {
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
        runtime
            .install_companion_policies(native.policies().clone())
            .map_err(debug)?;
    }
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
    deps.combat_room = Some(room.clone());
    let mut owner = deps.owner(h, &authority);
    owner.evidence = &recovery.evidence;
    owner.active_generation = Some(active);
    owner.test_step_wait_receipts = Some(true);
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), session);
    let mut admitted = deps.admitted;
    owner.admit_progression_session(&mut admitted).await;
    super::qengine_outfit_stories_fixtures::earn_level(&owner, &admitted, &authority, 50).await?;
    let clock = NativeOwnerClock::new(&owner);
    clock.set(START);
    let formula = native.training_formula().ok_or("training")?;
    let vocation = if access == Access::WrongVocation {
        "knight"
    } else {
        "druid"
    };
    let build =
        convert_vocation(formula, &DurableBuildState::default(), vocation).map_err(debug)?;
    h.root
        .commit_character_build(
            &authority,
            &h.node,
            current_fence(&owner, session).await?,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                before: DurableBuildState::default(),
                after: build.clone(),
                pruned_stance: None,
            },
            formula,
        )
        .await
        .map_err(debug)?;
    let CastFactsLoad::Ready { facts, .. } = load_character_cast_facts(
        &h.root,
        &authority,
        current_fence(&owner, session).await?.character_id,
    )
    .await
    else {
        return Err("durable caster facts".into());
    };
    assert_eq!(facts.level, 50);
    {
        let runtime = deps.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        states
            .initialize(&runtime, actor, session, facts, (0, 0), owner.owner_now())
            .ok_or("caster")?;
        assert!(states.load_owned_build(&runtime, actor, session, &build));
        states
            .get_mut(&runtime, actor, session)
            .ok_or("caster")?
            .enable_owned_training(&build, formula)
            .map_err(debug)?;
    }
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&h.pool).await?;
    let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(session)
        .await?;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[4, 6, 7, CAPABILITY_PACED_MOVEMENT_V1, CAPABILITY_LOGOUT_V1],
    )
    .ok_or("spell and logout capabilities")?;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    let fence = admitted.item_fence.ok_or("item fence")?;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let spell = (1..=u32::try_from(native.spell_book().source_len())?)
        .filter_map(std::num::NonZeroU32::new)
        .find(|index| {
            native
                .spell_book()
                .indexed(*index)
                .is_some_and(|s| s.name == name)
        })
        .ok_or("authored spell")?;
    // Native content qualification fixes learning_required to false for both
    // supported spells. Neither can enter the unlearned refusal branch.
    assert!(
        !native
            .spell_book()
            .indexed(spell)
            .ok_or("authored spell")?
            .learning_required
    );
    let (base, before_mana) = observe(&owner, admitted, START).await?;
    let intent = SpellCastIntent {
        spell,
        target: SpellTarget::None,
        aim_at_target: false,
    };
    let payload = encode_spell_cast_intent(&intent);
    eprintln!("C17A_RECORD {name} cast index={spell} intent={payload:?}");
    let expected_speed = (factor * f32::from(base - 40) + 40.0) as u16;
    if access == Access::LostReply {
        return resume_after_lost_reply(
            &owner,
            admitted,
            &clock,
            &payload,
            base,
            expected_speed,
            before_mana - mana,
        )
        .await;
    }
    if access == Access::WrongVocation {
        use super::parameter_spell_fixtures::exchange;
        let (results, _) = exchange(
            &owner,
            &mut admitted,
            &[(COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT, payload)],
            false,
            false,
        )
        .await?;
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].0, CommandStatus::Accepted);
        assert_eq!(
            decode_spell_cast_result(&results[0].1).map_err(debug)?,
            SpellCastDisposition::NotAvailable
        );
        assert_eq!(observe(&owner, admitted, START).await?, (base, before_mana));
        return Ok(());
    }

    // The composed fixture starts with an already positioned session. Install
    // the same last-position tracking that first entry normally publishes.
    assert!(owner.track_restored(
        session,
        actor,
        &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
        current_fence(&owner, session).await?,
    ));
    apply_paralysis(&owner, admitted, base).await?;
    assert_eq!(observe(&owner, admitted, START).await?, (40, before_mana));
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let casts = async {
        while decode_wire_envelope(&read(&mut client).await?)
            .map_err(debug)?
            .message_type()
            != MessageType::SnapshotCommit
        {}
        // The existing condition is from a later owner instant. Installing haste
        // there would regress the store's clock after the cast stages payment.
        clock.set(START - 1_000);
        assert_cast(
            &mut client,
            1,
            &payload,
            CommandStatus::Rejected,
            SpellCastDisposition::Rejected,
        )
        .await?;
        clock.set(START);
        assert_eq!(observe(&owner, admitted, START).await?, (40, before_mana));
        set_mana(&owner, admitted, mana - 1).await?;
        assert_cast(
            &mut client,
            2,
            &payload,
            CommandStatus::Accepted,
            SpellCastDisposition::NotEnoughMana,
        )
        .await?;
        assert_eq!(observe(&owner, admitted, START).await?, (40, mana - 1));

        set_mana(&owner, admitted, before_mana).await?;
        assert_cast(
            &mut client,
            3,
            &payload,
            CommandStatus::Accepted,
            SpellCastDisposition::Cast,
        )
        .await?;
        let paid = before_mana - mana;
        assert_eq!(
            observe(&owner, admitted, START).await?,
            (expected_speed, paid)
        );
        assert_eq!(
            observe(&owner, admitted, START + duration - 1).await?,
            (expected_speed, paid)
        );
        assert_eq!(
            observe(&owner, admitted, START + duration).await?,
            (base, paid)
        );

        clock.set(START + 1_000_000);
        assert_cast(
            &mut client,
            4,
            &payload,
            CommandStatus::Accepted,
            SpellCastDisposition::CoolingDown,
        )
        .await?;
        assert_eq!(
            observe(&owner, admitted, START + 1_000_000).await?,
            (expected_speed, paid)
        );
        clock.set(START + ELAPSED);
        // A timed-out durability holder can produce a nonterminal Busy.
        // Keep the exact owner clock while retrying with the next wire ordinal.
        for command_id in 5..=7 {
            h.root.await_ready().await.map_err(debug)?;
            send(&mut client, command_id, COMMAND_TYPE_LOGOUT_INTENT, &[]).await?;
            let (status, reply) = command_reply(&mut client, command_id).await?;
            let result = decode_logout_result(&reply).map_err(debug)?;
            if result == LogoutResult::Busy {
                assert_eq!(status, CommandStatus::Rejected);
                continue;
            }
            assert_eq!(
                (status, result),
                (CommandStatus::Accepted, LogoutResult::Accepted)
            );
            return Ok::<u64, Box<dyn std::error::Error>>(command_id);
        }
        Err("logout remained Busy on all three wire attempts".into())
    };
    let (end, result) = tokio::time::timeout(
        Duration::from_secs(45),
        super::fixture::join_two(
            serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS),
            casts,
        ),
    )
    .await?;
    let logout_command_id = result?;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenLoggedOut(_)),
        "{end:?}"
    );
    let saved = h
        .root
        .read_character_conditions(&authority, fence.character_id)
        .await
        .map_err(debug)?
        .ok_or("terminal release snapshot")?;
    assert_eq!(saved.lease_generation, fence.character_lease_generation);
    let rows = saved.conditions["conditions"]
        .as_array()
        .ok_or("saved conditions")?;
    assert_eq!(
        rows.len(),
        1,
        "terminal release saves the eligible native condition"
    );
    let ends_in = rows[0]["ends_at"].as_u64().ok_or("remaining duration")?;
    assert_eq!(ends_in, duration - ELAPSED);
    let saved_mana: Option<i32> = sqlx::query_scalar(
        "SELECT mana FROM game_character_last_positions WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(saved_mana, Some(i32::try_from(before_mana - mana)?));

    // Start a separate runtime with the activation still recorded in PostgreSQL.
    let mut fresh_deps = Dependencies::with_content(cp, room.clone(), native.spell_book().clone())?;
    fresh_deps.combat_room = Some(room.clone());
    fresh_deps
        .runtime
        .lock()
        .await
        .install_companion_policies(native.policies().clone())
        .map_err(debug)?;
    let mut fresh_owner = fresh_deps.owner(h, &authority);
    fresh_owner.evidence = &recovery.evidence;
    fresh_owner.active_generation = Some(active);
    fresh_owner.test_step_wait_receipts = Some(true);
    fresh_owner.premium_coordinator = Some(&premium);
    let fresh_clock = NativeOwnerClock::new(&fresh_owner);
    fresh_clock.set(NEW_START);
    let token = RecoverySource::fresh_token(91)?;
    let frame = oteryn_protocol_oteryn::encode_client_bootstrap(
        &oteryn_protocol_oteryn::ClientBootstrapValue {
            schema_revision: 1,
            character_id: crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                .map_err(debug)?,
            admission_material: token.as_bytes(),
            client_build_id: "c17a-haste",
            supported_capabilities: &[CAPABILITY_PACED_MOVEMENT_V1],
        },
    )
    .map_err(debug)?;
    let (mut server, _client) = tokio::io::duplex(1 << 20);
    let mut fresh = crate::gameplay_transport::connection::admit_frame(
        &mut server,
        &frame,
        &fresh_owner,
        &Transport {
            session: Some(GameSessionId::decode(&id(91)).map_err(debug)?),
            nonce: 91,
        },
    )
    .await
    .map_err(|error| format!("{name} fresh admission: {error:?}"))?;
    // The optional login title refresh may retire a timed-out holder. Wait
    // for the real durability root before probing the retained cast fence.
    h.root.await_ready().await.map_err(debug)?;
    assert_ne!(fresh.game_session_id, session);
    assert!(
        matches!(
            fresh.first_entry,
            FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled
        ),
        "fresh first entry: {:?}",
        fresh.first_entry
    );
    let fresh_fence = fresh.item_fence.ok_or("fresh lease fence")?;
    assert!(fresh_fence.character_lease_generation > saved.lease_generation);
    // The durable owner can now distinguish the retired session from an
    // unavailable holder. The separate wire case drives the generation fence.
    let stale = owner
        .cast_core_spell_completion(actor, &admitted, logout_command_id + 1, intent)
        .await;
    assert_eq!(
        stale.map(|outcome| outcome.disposition),
        Some(SpellCastDisposition::Rejected)
    );
    let after_stale = h
        .root
        .read_character_conditions(&authority, fence.character_id)
        .await
        .map_err(debug)?
        .ok_or("snapshot after stale cast")?;
    assert_eq!(after_stale.lease_generation, saved.lease_generation);
    assert_eq!(after_stale.conditions, saved.conditions);
    {
        let runtime = fresh_owner.runtime.lock().await;
        let states = fresh_owner.states.spell_states.lock().await;
        let state = states
            .get(
                &runtime,
                fresh.runtime_actor.ok_or("fresh actor")?,
                fresh.game_session_id,
            )
            .ok_or("fresh state")?;
        let speed = state
            .owned_conditions()
            .get(ConflictKey::Speed)
            .ok_or("restored haste")?;
        assert_eq!(speed.speed_delta(), i64::from(expected_speed - base));
    }
    assert_eq!(
        observe(&fresh_owner, fresh, NEW_START + ends_in - 1).await?,
        (expected_speed, before_mana - mana)
    );
    assert_eq!(
        observe(&fresh_owner, fresh, NEW_START + ends_in).await?,
        (base, before_mana - mana)
    );
    fresh_clock.set(NEW_START + ends_in);
    paced_move(&fresh_owner, &mut fresh, StepDirection::East, base).await?;
    Ok(())
}

async fn observe(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    now: u64,
) -> TestResult<(u16, u32)> {
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let state = states.get(&runtime, actor, session).ok_or("spell state")?;
    let speed = spell_state_speed(&runtime, state, actor, session, now, Some(0), true)
        .ok_or("movement speed")?;
    Ok((speed, state.vitals().mana))
}

// Crystal 201189f8, data/scripts/runes/paralyze_rune.lua:5-7.
async fn apply_paralysis(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    base_speed: u16,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("caster")?;
    let runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    let state = states
        .get_mut(&runtime, actor, admitted.game_session_id)
        .ok_or("spell state")?;
    let definition = ConditionDefinition::new(
        "fixture.c17a.paralysis",
        1,
        ConditionValues::Speed {
            paralysis: true,
            range: SpeedRange {
                a_min: -1000,
                a_max: -1000,
                b_min: 0,
                b_max: 0,
            },
            duration_ms: 6000,
        },
    )
    .ok_or("paralysis definition")?;
    let before = state.owned_conditions().clone();
    let mut next = before.clone();
    next.apply(
        &definition,
        None,
        ConditionSourceKind::SelfUse,
        &[],
        &ApplicationFacts {
            now: START,
            base_speed,
            mana_shield_capacity: 0,
            target_reentry_protected: false,
            source_reentry_protected: false,
            target_is_player: true,
            decision_root: &GameplayDecisionRoot::from_bytes([17; 32]),
            occurrence: DecisionOccurrenceId::from_bytes([17; 16]),
        },
    )
    .map_err(debug)?;
    assert_eq!(
        next.get(ConflictKey::Speed)
            .ok_or("paralysis")?
            .definition()
            .condition_type(),
        ConditionType::Paralysis
    );
    state
        .apply_batch_conditions(&before, &next)
        .map_err(debug)?;
    Ok(())
}

async fn command_reply(
    client: &mut tokio::io::DuplexStream,
    command: u64,
) -> TestResult<(CommandStatus, Vec<u8>)> {
    loop {
        let bytes = read(client).await?;
        let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let reply = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(reply.command_id, command);
            return Ok((reply.status, reply.payload.to_vec()));
        }
    }
}

async fn set_mana(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    mana: u32,
) -> TestResult {
    let runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    let state = states
        .get_mut(
            &runtime,
            admitted.runtime_actor.ok_or("actor")?,
            admitted.game_session_id,
        )
        .ok_or("spell state")?;
    state.restore_saved_vitals(state.vitals().health, mana);
    Ok(())
}

async fn assert_cast(
    client: &mut tokio::io::DuplexStream,
    command: u64,
    payload: &[u8],
    status: CommandStatus,
    disposition: SpellCastDisposition,
) -> TestResult {
    send(
        client,
        command,
        COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
        payload,
    )
    .await?;
    let (actual_status, reply) = command_reply(client, command).await?;
    assert_eq!(
        decode_spell_cast_result(&reply).map_err(debug)?,
        disposition
    );
    assert_eq!(actual_status, status);
    Ok(())
}

// Stop the actual cast result at the server's transport write. The real
// CommandId receipt and paid condition have already reached their owners.
struct LoseCastReply {
    io: tokio::io::DuplexStream,
    dropped: Option<SpellCastDisposition>,
}

impl tokio::io::AsyncRead for LoseCastReply {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.io).poll_read(cx, buf)
    }
}
impl tokio::io::AsyncWrite for LoseCastReply {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        if let Ok(frame) = decode_wire_envelope(buf)
            && frame.message_type() == MessageType::CommandResult
            && let Ok(result) = decode_command_result(frame.payload())
            && result.command_id == 1
            && let Ok(disposition) = decode_spell_cast_result(result.payload)
        {
            self.dropped = Some(disposition);
            return std::task::Poll::Ready(Err(std::io::ErrorKind::BrokenPipe.into()));
        }
        std::pin::Pin::new(&mut self.io).poll_write(cx, buf)
    }
    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.io).poll_flush(cx)
    }
    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.io).poll_shutdown(cx)
    }
}

async fn resume_after_lost_reply(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    clock: &NativeOwnerClock<'_>,
    payload: &[u8],
    base: u16,
    fast: u16,
    paid: u32,
) -> TestResult {
    use super::parameter_spell_fixtures::exchange_from;
    use crate::gameplay_transport::connection::ControlLossResult;
    let (server, mut client) = tokio::io::duplex(1 << 20);
    let mut server = LoseCastReply {
        io: server,
        dropped: None,
    };
    send(
        &mut client,
        1,
        COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
        payload,
    )
    .await?;
    let end = tokio::time::timeout(
        Duration::from_secs(45),
        serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS),
    )
    .await?;
    assert_eq!(
        server.dropped,
        Some(SpellCastDisposition::Cast),
        "the actual successful cast reply must be lost"
    );
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("lost reply ended as {end:?}").into());
    };
    assert_eq!(
        owner
            .lose_control_for_cause(lost, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    clock.set(START + ELAPSED);
    let token = RecoverySource::token(92)?;
    let mut resumed = resume_same_session(
        owner,
        admitted.game_session_id,
        &token,
        92,
        admitted.continuity.selected_capabilities.as_slice(),
    )
    .await?;
    assert_eq!(resumed.game_session_id, admitted.game_session_id);
    assert_eq!(resumed.runtime_actor, admitted.runtime_actor);
    assert_eq!(
        resumed.continuity.connection_generation,
        admitted.continuity.connection_generation + 1
    );
    assert_eq!(
        observe(owner, resumed, START + ELAPSED).await?,
        (fast, paid)
    );
    let kind = COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT;
    let (replies, _) = exchange_from(
        owner,
        &mut resumed,
        &[(kind, payload.to_vec())],
        false,
        false,
        1,
    )
    .await?;
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].0, CommandStatus::DuplicateReplay);
    assert_eq!(
        decode_spell_cast_result(&replies[0].1).map_err(debug)?,
        SpellCastDisposition::Cast
    );

    // The helper deliberately emits generation 1. Give it a new command id
    // after cooldown so it would install a second haste if allowed through.
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    send(
        &mut client,
        resumed.continuity.next_command_id,
        kind,
        payload,
    )
    .await?;
    let end = tokio::time::timeout(
        Duration::from_secs(45),
        serve_admitted(&mut server, resumed, owner, IDLE_LIVENESS),
    )
    .await?;
    assert!(
        matches!(
            end,
            ConnectionEnd::AdmittedThenClosed(
                _,
                crate::foundation::FoundationProtocolError::StaleConnectionGeneration
            )
        ),
        "{end:?}"
    );
    assert_eq!(
        observe(owner, resumed, START + 29_999_999).await?,
        (fast, paid)
    );
    assert_eq!(
        observe(owner, resumed, START + 30_000_000).await?,
        (base, paid)
    );
    let fast_pace = paced_move(owner, &mut resumed, StepDirection::East, fast).await?;
    let live_status = status_bytes(owner, resumed).await?;
    assert_eq!(live_status, [1, 13, 0, 222, 88, 0, 0, 0, 0, 0, 0]);
    clock.set(START + ELAPSED + 2_000_000);
    let refresh = status_bytes(owner, resumed).await?;
    assert_eq!(refresh, [1, 13, 0, 14, 81, 0, 0, 0, 0, 0, 0]);
    eprintln!("C17A_RECORD conditions active={live_status:?} refresh={refresh:?}");
    clock.set(START + 30_000_000);
    let normal_pace = paced_move(owner, &mut resumed, StepDirection::West, base).await?;
    assert_eq!(status_bytes(owner, resumed).await?, [0]);
    assert!(fast_pace < normal_pace);
    Ok(())
}

async fn paced_move(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    direction: StepDirection,
    speed: u16,
) -> TestResult<Duration> {
    use crate::movement::speed::{QualifiedCellGroundSpeed, player_step_duration};
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let here = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?
        .position();
    let (dx, dy) = direction.delta();
    let expected = player_step_duration(
        &QualifiedCellGroundSpeed {
            cells: owner.movement_cells(),
        },
        crate::content::LogicalCell {
            x: here.x + dx,
            y: here.y + dy,
            z: i32::from(here.floor),
        },
        speed,
    )
    .ok_or("qualified destination pace")?;
    let (replies, _) = super::parameter_spell_fixtures::exchange(
        owner,
        admitted,
        &[(
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            encode_step_intent(direction),
        )],
        false,
        false,
    )
    .await?;
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].0, CommandStatus::Accepted);
    let result = decode_step_result_profile(&replies[0].1, true, false).map_err(debug)?;
    assert_eq!(result.disposition, StepDisposition::Moved);
    assert_eq!(
        Duration::from_millis(u64::from(result.step_wait_ms)),
        expected
    );
    eprintln!(
        "C17A_RECORD direction={direction:?} speed={speed} payload={:?}",
        replies[0].1
    );
    Ok(expected)
}

async fn status_bytes(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<Vec<u8>> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    crate::gameplay_transport::condition_status::snapshot(
        &runtime,
        &states,
        admitted.runtime_actor.ok_or("actor")?,
        admitted.game_session_id,
        owner.owner_now().get(),
    )
    .and_then(|status| status.encode())
    .ok_or_else(|| "condition status payload".into())
}

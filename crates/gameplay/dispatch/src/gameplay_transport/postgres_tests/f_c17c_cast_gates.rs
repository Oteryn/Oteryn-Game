use super::death_ml_loss_composed_fixtures::{current_fence, production_input_with_source};
use super::fixture::{Harness, debug, id, run};
use super::held_spell_lane_fixtures::HeldSpellLane;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::native_gameplay::test_support::cosmetics_fixture::cosmetics_test_packet;
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::foundation::{CharacterId, CharacterLease, WorldId};
use crate::gameplay_transport::actor_spell::NativeCastDispatch;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellCastIntent, SpellTarget};
use oteryn_protocol_oteryn::actor_spell_v2::{ParameterSpellCastIntent, PrivateSpellEffect};
use oteryn_protocol_oteryn::appearance::EntityRef;

use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::AdmittedSession;
use std::num::NonZeroU32;

#[path = "client_e2e/c17c.rs"]
mod c17c;

fn creature_illusion_case(
    name: &'static str,
    with_recovery: bool,
    scenario: impl AsyncFnOnce(
        &Harness,
        &mut ComposedFreshAdmission<'_, '_, '_>,
        AdmittedSession,
        NonZeroU32,
    ) -> TestResult
    + Send
    + 'static,
) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async move |admin| {
                with_caster(admin, with_recovery, scenario).await?;
                println!("POSTGRES_CASE_COMPLETED {name}");
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Creature Illusion thread panicked")?
        .map_err(Into::into)
}

async fn with_caster(
    admin: String,
    with_recovery: bool,
    scenario: impl AsyncFnOnce(
        &Harness,
        &mut ComposedFreshAdmission<'_, '_, '_>,
        AdmittedSession,
        NonZeroU32,
    ) -> TestResult,
) -> TestResult {
    let h = Harness::create_appearance(admin, "c17c_cast_gates").await?;
    h.run_clean(async |h| {
    use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
    let recovery = if with_recovery {
        let recovery = RecoverySource::start(h).await?;
        prepare_owned_session(h).await?;
        Some(recovery)
    } else {
        prepare_current_session(h).await?;
        None
    };
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let mut cosmetics = cosmetics_test_packet();
    cosmetics["authoring"]["document"]["content_revision"] = "content-1".into();
    let source = include_bytes!(
        "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
    );
    let mut supplied = production_input_with_source("content-1", Some(source))?;
    supplied.cosmetics = pinned_json(&cosmetics)?;

    // Both registered Rats ship with an identical outfit. Give the live registration
    // a different permission in this fixture so picking it would produce a visible refusal.
    let mut profiles: serde_json::Value =
        serde_json::from_slice(&supplied.creature_profiles.bytes)?;
    let rat = profiles["records"]
        .as_array_mut()
        .ok_or("creature profiles")?
        .iter_mut()
        .find(|row| row["profile"]["target"]["key"] == "oteryn:creature.rat")
        .ok_or("live Rat profile")?;
    rat["profile"]["data"]["profile"]["details"]["flags"]["illusionable"] = false.into();
    let rat_profile = rat["profile"].clone();
    let attack_profile = rat["attack_definitions"]["profiles"]
        .as_array_mut()
        .ok_or("live Rat attack closure")?
        .iter_mut()
        .find(|profile| profile["target"] == rat_profile["target"])
        .ok_or("live Rat attack profile")?;
    *attack_profile = rat_profile;

    supplied.creature_profiles = pinned_json(&profiles)?;
    let (controller, pin) =
        crate::content::native_gameplay::test_support::try_activate_input(world, &supplied)
            .map_err(debug)?;
    let active = controller.active().ok_or("active")?;
    let native = active.native_gameplay().ok_or("native")?;
    let room = pin.qualified_room().clone();
    let (cp, _, _, _) = pin.into_channel_parts();
    let mut deps = Dependencies::with_content(cp, room.clone(), native.spell_book().clone())?;
    deps.combat_room = Some(room);
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    if let Some(recovery) = &recovery {
        owner.evidence = &recovery.evidence;
    }
    let actor = deps.actor;
    let session = deps.admitted.game_session_id;
    let formula = native.training_formula().ok_or("training")?;
    let druid = convert_vocation(formula, &DurableBuildState::default(), "druid").map_err(debug)?;
    h.root
        .commit_character_build(
            &authority,
            &h.node,
            current_fence(&owner, session).await?,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                before: DurableBuildState::default(),
                after: druid.clone(),
                pruned_stance: None,
            },
            formula,
        )
        .await
        .map_err(debug)?;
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
        let mut states = owner.states.spell_states.lock().await;
        assert!(
            states
                .initialize(
                    &runtime,
                    actor,
                    session,
                    crate::spell::cast::CharacterCastFacts {
                        level: 50,
                        max_mana: 500,
                        ..crate::gameplay_transport::actor_spell::tests::FACTS
                    },
                    (0, 0),
                    owner.owner_now()
                )
                .is_some()
        );
        assert!(states.load_owned_build(&runtime, actor, session, &druid));
        states
            .get_mut(&runtime, actor, session)
            .ok_or("caster")?
            .enable_owned_training(&druid, formula)
            .map_err(debug)?;
    }
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(active.identity().server_artifact_digest().as_slice()).bind(active.identity().client_artifact_digest().as_slice()).bind(deps.room.frame_binding().digest().as_slice()).execute(&h.pool).await?;
    h.root
        .initialize_familiar_group(&authority, &h.node, current_fence(&owner, session).await?)
        .await
        .map_err(debug)?;
    let spell = (1..=u32::try_from(deps.spells.source_len())?)
        .filter_map(std::num::NonZeroU32::new)
        .find(|index| {
            deps.spells
                .indexed(*index)
                .is_some_and(|spell| spell.name == "Creature Illusion")
        })
        .ok_or("Creature Illusion source index")?;
    use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};
    let _rates = test_clock::set(Schedule::default(), 0);
    scenario(h, &mut owner, deps.admitted, spell).await
    }).await
}

fn pinned_json(
    value: &serde_json::Value,
) -> TestResult<crate::content::native_gameplay::PinnedGameplayBytes> {
    use sha2::Digest;
    let bytes = serde_json::to_vec(value)?;
    let sha256 = sha2::Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok(crate::content::native_gameplay::PinnedGameplayBytes { bytes, sha256 })
}

#[test]
fn creature_illusion_empty_parameter_and_cast_gates_preserve_appearance_postgres() -> TestResult {
    creature_illusion_case(
        "creature_illusion_empty_parameter_and_cast_gates_preserve_appearance_postgres",
        false,
        cast_gates,
    )
}

async fn cast_gates(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    spell: NonZeroU32,
) -> TestResult {
    use std::sync::atomic::Ordering::Relaxed;
    owner.states.test_owner_time.store(1, Relaxed);
    let actor = admitted.runtime_actor.ok_or("caster actor")?;
    let session = admitted.game_session_id;
    let initial = appearance(owner, admitted).await?.look;

    let access = owner.refresh_spell_access(actor, session).await;
    let mut intent = ParameterSpellCastIntent {
        intent: SpellCastIntent {
            spell,
            target: SpellTarget::None,
            aim_at_target: false,
        },
        parameter: Some("Purple Butterfly".into()),
    };
    {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let state = states.get_mut(&runtime, actor, session).ok_or("caster")?;
        let health = state.vitals().health;
        // Crystal r28-source-closure/9813d90482fffd30/source-header.json:6: 100 mana.
        state.restore_saved_vitals(health, 99);
    }
    let insufficient = owner
        .cast_parameters(actor, session, 1, &intent, &access)
        .await;
    assert!(
        matches!(insufficient.cast, NativeCastDispatch::Outcome(outcome)
        if outcome.disposition == SpellCastDisposition::NotEnoughMana)
    );
    assert!(insufficient.result.is_none());
    assert_eq!(appearance(owner, admitted).await?.look, initial);

    {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let state = states.get_mut(&runtime, actor, session).ok_or("caster")?;
        let health = state.vitals().health;
        assert_eq!(state.vitals().mana, 99);
        state.restore_saved_vitals(health, 500);
    }
    intent.parameter = None;
    let empty = owner
        .cast_parameters(actor, session, 2, &intent, &access)
        .await;
    let result = empty
        .result
        .ok_or_else(|| format!("empty parameter: {:?}", empty.cast))?;
    assert_eq!(result.disposition, SpellCastDisposition::Rejected);
    let feedback = result.feedback.ok_or("private empty-parameter feedback")?;
    assert_eq!(feedback.text, "A creature with this name does not exist.");
    assert_eq!(feedback.effect, PrivateSpellEffect::Poff);
    assert_eq!(appearance(owner, admitted).await?.look, initial);

    assert_eq!(mana(owner, admitted).await?, 500);

    // Crystal 201189f8, data/scripts/spells/support/creature_illusion.lua:6.
    // The pinned source header records 100 mana and a 2 s spell/support cooldown.
    owner.states.test_owner_time.store(3_000_001, Relaxed);
    intent.parameter = Some("Purple Butterfly".into());
    let lane = HeldSpellLane::take(owner).await?;
    let busy = lane
        .past_deadline(owner.cast_parameters(actor, session, 3, &intent, &access))
        .await?;
    assert!(
        matches!(busy.cast, NativeCastDispatch::Outcome(outcome)
            if outcome.disposition == SpellCastDisposition::Rejected),
        "a busy lane refuses a fresh cast: {:?}",
        busy.cast
    );
    assert!(busy.result.is_none());
    assert_eq!(appearance(owner, admitted).await?.look, initial);
    assert_eq!(mana(owner, admitted).await?, 500);
    lane.release().await?;
    // The client does not send a refused cast again, so the cast waits for a holder that
    // another owner returns within the command window.
    h.root.await_ready().await.map_err(debug)?;
    let held = super::house_transfer_fixtures::hold_holder(
        &h.root,
        std::time::Duration::from_millis(500),
    )?;
    let accepted = owner
        .cast_parameters(actor, session, 3, &intent, &access)
        .await;
    held.await?.map_err(debug)?;
    assert_eq!(
        accepted
            .result
            .ok_or_else(|| format!("valid cast: {:?}", accepted.cast))?
            .disposition,
        SpellCastDisposition::Cast,
    );
    let transformed = appearance(owner, admitted).await?.look;
    assert_ne!(transformed, initial);

    // The committed original is never refused: its command stays owed until it replays.
    let lane = HeldSpellLane::take(owner).await?;
    let owed = lane
        .past_deadline(owner.cast_parameters(actor, session, 3, &intent, &access))
        .await?;
    assert!(
        matches!(owed.cast, NativeCastDispatch::Pending),
        "{:?}",
        owed.cast
    );
    lane.release().await?;
    let replay = owner
        .cast_parameters(actor, session, 3, &intent, &access)
        .await;
    assert_eq!(
        replay.result.ok_or("replayed result")?.disposition,
        SpellCastDisposition::Cast
    );
    assert_eq!(mana(owner, admitted).await?, 400);

    intent.parameter = Some("Ancient Scarab".into());
    let cooling = owner
        .cast_parameters(actor, session, 4, &intent, &access)
        .await;
    assert!(matches!(cooling.cast, NativeCastDispatch::Outcome(outcome)
        if outcome.disposition == SpellCastDisposition::CoolingDown));
    assert!(cooling.result.is_none());
    assert_eq!(appearance(owner, admitted).await?.look, transformed);

    assert_eq!(mana(owner, admitted).await?, 400);
    Ok(())
}

#[test]
fn creature_illusion_refuses_a_caster_muted_during_its_reads_postgres() -> TestResult {
    creature_illusion_case(
        "creature_illusion_refuses_a_caster_muted_during_its_reads_postgres",
        false,
        muted_during_reads,
    )
}

/// The cast passes every gate, then reads its rows without the Channel guards. A mute that
/// begins in that window must still stop it.
async fn muted_during_reads(
    _h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    spell: NonZeroU32,
) -> TestResult {
    use crate::gameplay_transport::rune_use_bridge::test_faults::{Read, pause_after};
    owner
        .states
        .test_owner_time
        .store(1, std::sync::atomic::Ordering::Relaxed);
    let actor = admitted.runtime_actor.ok_or("caster actor")?;
    let session = admitted.game_session_id;
    let access = owner.refresh_spell_access(actor, session).await;
    {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let state = states.get_mut(&runtime, actor, session).ok_or("caster")?;
        let health = state.vitals().health;
        state.restore_saved_vitals(health, 500);
    }
    let initial = appearance(owner, admitted).await?.look;
    let intent = ParameterSpellCastIntent {
        intent: SpellCastIntent {
            spell,
            target: SpellTarget::None,
            aim_at_target: false,
        },
        parameter: Some("Purple Butterfly".into()),
    };
    let owner = &*owner;
    let pause = pause_after(Read::Caster);
    let mute = async {
        tokio::time::timeout(std::time::Duration::from_secs(30), pause.reached.notified())
            .await
            .map_err(|_| "the cast never finished its caster reads")?;
        let muted = {
            let mut runtime = owner.runtime.lock().await;
            super::parameter_spell_fixtures::find_fiend::install_runtime_mute(
                &mut runtime,
                actor,
                session,
                owner.owner_now(),
            )
        };
        pause.resume.notify_one();
        muted
    };
    let (cast, muted) = tokio::join!(
        owner.cast_parameters(actor, session, 1, &intent, &access),
        mute
    );
    muted?;
    assert!(
        matches!(cast.cast, NativeCastDispatch::Outcome(outcome)
            if outcome.disposition == SpellCastDisposition::Rejected),
        "a muted caster is refused: {:?}",
        cast.cast
    );
    assert!(cast.result.is_none());
    assert_eq!(appearance(owner, admitted).await?.look, initial);
    assert_eq!(mana(owner, admitted).await?, 500);
    Ok(())
}

#[test]
fn creature_illusion_spoken_cast_changes_outfit_and_checkpoints_one_payment_postgres() -> TestResult
{
    creature_illusion_case(
        "creature_illusion_spoken_cast_changes_outfit_and_checkpoints_one_payment_postgres",
        false,
        async |h, owner, admitted, spell| wire_cast(h, owner, admitted, spell, true).await,
    )
}

#[test]
fn creature_illusion_action_bar_replay_keeps_one_payment_and_original_expiry_postgres() -> TestResult
{
    creature_illusion_case(
        "creature_illusion_action_bar_replay_keeps_one_payment_and_original_expiry_postgres",
        false,
        async |h, owner, admitted, spell| wire_cast(h, owner, admitted, spell, false).await,
    )
}

async fn wire_cast(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    spell: NonZeroU32,
    spoken: bool,
) -> TestResult {
    use crate::durability::fresh_admission::FreshAdmissionStore;
    use crate::gameplay_transport::actor_spell::TrainingSave;
    use crate::gameplay_transport::capabilities::SelectedCapabilities;
    use crate::gameplay_transport::connection::FirstEntryOutcome;
    use oteryn_protocol_oteryn::appearance::Look;
    use oteryn_protocol_oteryn::{CommandStatus, actor_spell_v2 as wire, chat};

    let actor = admitted.runtime_actor.ok_or("caster actor")?;
    let session = admitted.game_session_id;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(session)
        .await?
        .0;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 7, 25, 608])
            .ok_or("spell, appearance and chat capabilities")?;

    let (kind, payload) = if spoken {
        (
            chat::COMMAND_TYPE_CHAT_INTENT,
            chat::encode_chat_intent(&chat::ChatIntent::Say {
                mode: chat::ChatSpeechMode::Say,
                text: "utevo res ina \"Purple Butterfly\"".into(),
            })
            .map_err(debug)?,
        )
    } else {
        (
            wire::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_PARAMETERS_V2,
            wire::encode_parameter_spell_cast_intent(&ParameterSpellCastIntent {
                intent: SpellCastIntent {
                    spell,
                    target: SpellTarget::None,
                    aim_at_target: false,
                },
                parameter: Some("Purple Butterfly".into()),
            })
            .map_err(debug)?,
        )
    };
    let before = mana(owner, admitted).await?;
    let initial_look = appearance(owner, admitted).await?.look;
    let command_id = admitted.continuity.next_command_id;
    let (results, feedback) = super::parameter_spell_fixtures::exchange(
        owner,
        &mut admitted,
        &[(kind, payload.clone()), (kind, payload)],
        true,
        false,
    )
    .await?;
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].0, CommandStatus::Accepted);
    assert_eq!(results[1].0, CommandStatus::DuplicateReplay);
    assert_eq!(results[0].1, results[1].1);
    assert!(feedback.is_empty());

    if spoken {
        assert_eq!(
            chat::decode_chat_intent_result(&results[0].1)
                .map_err(debug)?
                .disposition,
            chat::ChatDisposition::Ok
        );
    } else {
        let private = wire::decode_parameter_spell_cast_result(&results[0].1).map_err(debug)?;
        assert_eq!(private.disposition, SpellCastDisposition::Cast);
        assert!(private.feedback.is_none());
        assert!(private.editor.is_none());
    }
    let (receipt_count, paid_count): (i64, i64) = sqlx::query_as(
        "SELECT count(*), count(cost_transaction_id) FROM game_spell_parameter_results \
         WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric",
    )
    .bind(session.as_bytes().as_slice())
    .bind(command_id.to_string())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!((receipt_count, paid_count), (1, 1));

    // Crystal 201189f8, data/scripts/spells/support/creature_illusion.lua:6.
    let content = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native content")?;
    let donor = content
        .policies()
        .by_registration_name("Purple Butterfly")
        .ok_or("Purple Butterfly")?;
    let member = content
        .spell_appearances()
        .and_then(|appearances| {
            appearances.for_creature(&donor.definition_key, &donor.definition_revision)
        })
        .ok_or("donor outfit")?;
    let expected = Look::Outfit {
        look_type: member.look_type(),
        colours: member.selection().colours,
        addons: member.selection().addons,
    };
    assert_ne!(expected, initial_look);
    assert_eq!(appearance(owner, admitted).await?.look, expected);
    assert_eq!(mana(owner, admitted).await?, before - 100);
    {
        use crate::domain::condition::ConflictKey;
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let conditions = states
            .get(&runtime, actor, session)
            .ok_or("caster")?
            .owned_conditions();
        let started = conditions
            .active_at(ConflictKey::Outfit, owner.owner_now().get())
            .ok_or("outfit condition")?
            .started_at();
        assert!(
            conditions
                .displayed_temporary_appearance_at(started + 179_999_999)
                .is_some()
        );
        assert!(
            conditions
                .displayed_temporary_appearance_at(started + 180_000_000)
                .is_none()
        );
    }
    assert_eq!(
        owner.save_spell_training(actor, session, true).await,
        TrainingSave::Saved
    );
    let durable = h
        .root
        .read_character_build_state(
            owner.character,
            crate::domain::CharacterId::from_bytes(id(41)).map_err(debug)?,
        )
        .await
        .map_err(debug)?;
    let expected = convert_vocation(
        content.training_formula().ok_or("training formula")?,
        &DurableBuildState::default(),
        "druid",
    )
    .map_err(debug)?;
    let (level, spent) = expected.magic();
    assert_eq!(durable.magic(), (level, spent + 100));
    Ok(())
}

#[test]
fn creature_illusion_lost_commit_reply_replays_across_connection_generation_postgres() -> TestResult
{
    creature_illusion_case(
        "creature_illusion_lost_commit_reply_replays_across_connection_generation_postgres",
        true,
        lost_commit_reply,
    )
}

async fn lost_commit_reply(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    spell: NonZeroU32,
) -> TestResult {
    use crate::durability::fresh_admission::FreshAdmissionStore;
    use crate::gameplay_transport::capabilities::SelectedCapabilities;
    use crate::gameplay_transport::connection::{
        ConnectionEnd, ControlLossResult, FirstEntryOutcome, IDLE_LIVENESS, serve_admitted,
    };
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use oteryn_protocol_oteryn::{
        ClientCommandValue, CommandStatus, MessageType, actor_spell_v2 as wire,
        decode_wire_envelope, encode_client_command,
    };
    use std::time::Duration;

    let actor = admitted.runtime_actor.ok_or("caster actor")?;
    let session = admitted.game_session_id;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(session)
        .await?
        .0;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 25, 608])
            .ok_or("resume spell capabilities")?;
    let command_id = admitted.continuity.next_command_id;
    let command_type = wire::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_PARAMETERS_V2;
    let payload = |name: &str| {
        wire::encode_parameter_spell_cast_intent(&ParameterSpellCastIntent {
            intent: SpellCastIntent {
                spell,
                target: SpellTarget::None,
                aim_at_target: false,
            },
            parameter: Some(name.into()),
        })
        .map_err(debug)
    };
    let original = payload("Purple Butterfly")?;
    let before = mana(owner, admitted).await?;
    let initial = appearance(owner, admitted).await?.look;

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let drive = async {
        loop {
            let frame = read_frame(&mut client).await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        let frame = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id,
                command_type,
                payload: &original,
            },
        )
        .map_err(debug)?;
        write_frame(&mut client, &frame).await?;
        while let Ok(frame) = read_frame(&mut client).await {
            assert_ne!(
                decode_wire_envelope(&frame).map_err(debug)?.message_type(),
                MessageType::CommandResult
            );
        }
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let serve = async {
        let end = crate::gameplay_transport::tcp_tls::FAIL_FRAME_WRITE
            .scope(
                |frame| {
                    decode_wire_envelope(frame)
                        .is_ok_and(|envelope| envelope.message_type() == MessageType::CommandResult)
                },
                Box::pin(serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS)),
            )
            .await;
        drop(server);
        end
    };
    let (end, driven) = tokio::time::timeout(Duration::from_secs(20), async {
        tokio::join!(serve, drive)
    })
    .await?;
    driven?;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("cast connection ended with {end:?}").into());
    };
    assert_eq!(lost.continuity.next_command_id, command_id + 1);
    let committed: Vec<u8> = sqlx::query_scalar(
        "SELECT result FROM game_spell_parameter_results \
         WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric \
           AND cast_succeeded AND cost_transaction_id IS NOT NULL",
    )
    .bind(session.as_bytes().as_slice())
    .bind(command_id.to_string())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        wire::decode_parameter_spell_cast_result(&committed)
            .map_err(debug)?
            .disposition,
        SpellCastDisposition::Cast
    );
    let transformed = appearance(owner, admitted).await?.look;
    assert_ne!(transformed, initial);
    let started = outfit_start(owner, actor, session).await?;

    super::maintain_ready(owner.root).await?;
    assert_eq!(
        owner.lose_control(lost, Duration::ZERO, None).await,
        ControlLossResult::Recorded
    );
    use super::house_transfer_fixtures::{RecoverySource, resume_same_session};
    let token = RecoverySource::token(81)?;
    let mut resumed = resume_same_session(
        owner,
        session,
        &token,
        81,
        lost.continuity.selected_capabilities.as_slice(),
    )
    .await?;
    assert_eq!(
        resumed.continuity.connection_generation,
        admitted.continuity.connection_generation + 1
    );
    let (replies, _) = super::parameter_spell_fixtures::exchange_from(
        owner,
        &mut resumed,
        &[(command_type, original.clone())],
        false,
        false,
        command_id,
    )
    .await?;
    assert_eq!(replies, [(CommandStatus::DuplicateReplay, committed)]);
    assert_eq!(outfit_start(owner, actor, session).await?, started);
    assert_eq!(mana(owner, admitted).await?, before - 100);
    assert_eq!(appearance(owner, admitted).await?.look, transformed);

    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(3))
        .ok_or("advance cooldown")?;
    let (results, _) = super::parameter_spell_fixtures::exchange(
        owner,
        &mut resumed,
        &[(command_type, payload("Rat")?)],
        false,
        false,
    )
    .await?;
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].0, CommandStatus::Accepted);
    assert_eq!(
        wire::decode_parameter_spell_cast_result(&results[0].1)
            .map_err(debug)?
            .disposition,
        SpellCastDisposition::Cast
    );
    assert!(outfit_start(owner, actor, session).await? >= started + 3_000_000);
    let newer_look = appearance(owner, admitted).await?.look;
    assert_ne!(newer_look, transformed);
    let newer_start = outfit_start(owner, actor, session).await?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let obsolete = async {
        loop {
            let frame = read_frame(&mut client).await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        let stale = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id: resumed.continuity.next_command_id,
                command_type,
                payload: &original,
            },
        )
        .map_err(debug)?;
        write_frame(&mut client, &stale).await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, sent) = tokio::time::timeout(Duration::from_secs(8), async {
        tokio::join!(
            Box::pin(serve_admitted(&mut server, resumed, owner, IDLE_LIVENESS)),
            obsolete
        )
    })
    .await?;
    sent?;
    assert!(matches!(
        end,
        ConnectionEnd::AdmittedThenClosed(
            _,
            oteryn_protocol_oteryn::FoundationProtocolError::StaleConnectionGeneration
        )
    ));
    assert_eq!(appearance(owner, admitted).await?.look, newer_look);
    assert_eq!(outfit_start(owner, actor, session).await?, newer_start);
    assert_eq!(mana(owner, admitted).await?, before - 200);
    Ok(())
}

async fn outfit_start(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
) -> TestResult<u64> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let conditions = states
        .get(&runtime, actor, session)
        .ok_or("caster")?
        .owned_conditions();
    Ok(conditions
        .active_at(
            crate::domain::condition::ConflictKey::Outfit,
            owner.owner_now().get(),
        )
        .ok_or("outfit condition")?
        .started_at())
}

#[test]
fn creature_illusion_keeps_longer_chameleon_then_uses_first_registered_rat_postgres() -> TestResult
{
    creature_illusion_case(
        "creature_illusion_keeps_longer_chameleon_then_uses_first_registered_rat_postgres",
        false,
        replacement_order,
    )
}

async fn replacement_order(
    _h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    spell: NonZeroU32,
) -> TestResult {
    use crate::domain::condition::ConditionValues;
    use crate::foundation::condition::{ApplicationFacts, ConditionDefinition};
    use oteryn_protocol_oteryn::appearance::Look;
    use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};

    let actor = admitted.runtime_actor.ok_or("caster actor")?;
    let session = admitted.game_session_id;
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native content")?;
    let appearances = native.spell_appearances().ok_or("appearance catalog")?;
    let item = appearances
        .for_item("oteryn:item.tibia.i2096", "definition-r1")
        .ok_or("Chameleon item")?;
    let item_ref = native
        .item_index()
        .ok_or("item index")?
        .definition_ref("Item", &item.key, &item.revision)
        .ok_or("item reference")?
        .get();
    // Stage the loaded riding state independently of the temporary appearance.
    owner
        .runtime
        .lock()
        .await
        .set_riding(actor, session, 139, 10)
        .map_err(debug)?;
    let initial = appearance(owner, admitted).await?;

    // Crystal 201189f8, data/scripts/runes/chameleon.lua:4,19 (200 s).
    // Seed the production condition to exercise the shared outfit duration rule.
    use std::sync::atomic::Ordering::Relaxed;
    let clock = |seconds: u64| seconds * 1_000_000 + 1;
    owner.states.test_owner_time.store(clock(1), Relaxed);
    let chameleon = ConditionDefinition::new(
        "spell.chameleon",
        0,
        ConditionValues::ItemOutfit {
            duration_ms: 200_000,
        },
    )
    .and_then(|d| d.with_item_appearance(&item.key, &item.revision, native.source_digest()))
    .ok_or("Chameleon condition")?;
    {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let state = states.get_mut(&runtime, actor, session).ok_or("caster")?;
        *state = state
            .stage_owned_test_conditions(
                &[chameleon],
                &ApplicationFacts {
                    now: owner.owner_now().get(),
                    base_speed: 220,
                    mana_shield_capacity: 0,
                    target_reentry_protected: false,
                    source_reentry_protected: false,
                    target_is_player: true,
                    decision_root: &GameplayDecisionRoot::from_bytes([4; 32]),
                    occurrence: DecisionOccurrenceId::from_bytes([5; 16]),
                },
            )
            .ok_or("stage Chameleon condition")?;
    }
    assert_eq!(
        appearance(owner, admitted).await?.look,
        Look::Item {
            definition_ref: item_ref
        }
    );

    // Crystal 201189f8, data/scripts/spells/support/creature_illusion.lua:6.
    // The shipped catalog co-registers Canary and live Rat. Match the first registration.
    let mut rats = native.policies().matching_registration_name("Rat");
    let canary = rats.next().ok_or("Canary Rat")?;
    assert_eq!(canary.definition_key, "canary:creature/rat");
    let live = rats.next().ok_or("live Rat")?;
    assert_eq!(live.definition_key, "oteryn:creature.rat");
    assert!(canary.flags.illusionable);
    assert!(!live.flags.illusionable);
    let rat = appearances
        .for_creature("canary:creature/rat", &canary.definition_revision)
        .ok_or("Canary Rat outfit")?;
    let started = outfit_start(owner, actor, session).await?;
    owner.states.test_owner_time.store(clock(4), Relaxed);
    let access = owner.refresh_spell_access(actor, session).await;
    let cast = owner
        .cast_parameters(
            actor,
            session,
            1,
            &ParameterSpellCastIntent {
                intent: SpellCastIntent {
                    spell,
                    target: SpellTarget::None,
                    aim_at_target: false,
                },
                parameter: Some("rAt".into()),
            },
            &access,
        )
        .await;
    let cast = cast
        .result
        .ok_or_else(|| format!("Rat cast: {:?}", cast.cast))?;
    assert_eq!(cast.disposition, SpellCastDisposition::Cast);
    let chameleon_look = Look::Item {
        definition_ref: item_ref,
    };
    assert_eq!(appearance(owner, admitted).await?.look, chameleon_look);
    assert_eq!(outfit_start(owner, actor, session).await?, started);
    owner.states.test_owner_time.store(clock(200), Relaxed);
    assert_eq!(appearance(owner, admitted).await?.look, chameleon_look);
    owner.states.test_owner_time.store(clock(202), Relaxed);
    assert_eq!(appearance(owner, admitted).await?.look, initial.look);

    let rat_cast = owner
        .cast_parameters(
            actor,
            session,
            2,
            &ParameterSpellCastIntent {
                intent: SpellCastIntent {
                    spell,
                    target: SpellTarget::None,
                    aim_at_target: false,
                },
                parameter: Some("rAt".into()),
            },
            &access,
        )
        .await;
    let rat_cast = rat_cast
        .result
        .ok_or_else(|| format!("Rat cast after Chameleon expiry: {:?}", rat_cast.cast))?;
    assert_eq!(rat_cast.disposition, SpellCastDisposition::Cast);
    let transformed = appearance(owner, admitted).await?;
    assert_eq!(
        transformed.look,
        Look::Outfit {
            look_type: rat.look_type(),
            colours: rat.selection().colours,
            addons: rat.selection().addons,
        }
    );
    assert_eq!(transformed.selection_revision, initial.selection_revision);
    owner.states.test_owner_time.store(clock(383), Relaxed);
    let restored = appearance(owner, admitted).await?;
    assert_eq!(restored.look, initial.look);
    assert_eq!(restored.selection_revision, initial.selection_revision);
    let (_, _, mount, speed) = owner
        .runtime
        .lock()
        .await
        .actor_motion(actor)
        .ok_or("restored actor motion")?;
    assert_eq!((mount, speed), (139, 10));
    let access = owner.refresh_spell_access(actor, session).await;
    let denied = owner
        .cast_parameters(
            actor,
            session,
            3,
            &ParameterSpellCastIntent {
                intent: SpellCastIntent {
                    spell,
                    target: SpellTarget::None,
                    aim_at_target: false,
                },
                parameter: Some("Ancient Scarab".into()),
            },
            &access,
        )
        .await;
    let denied = denied
        .result
        .ok_or_else(|| format!("Ancient Scarab cast: {:?}", denied.cast))?;
    assert_eq!(denied.disposition, SpellCastDisposition::Rejected);
    let feedback = denied
        .feedback
        .as_ref()
        .ok_or("private denied-name feedback")?;
    assert_eq!(feedback.effect, PrivateSpellEffect::Poff);
    assert_eq!(feedback.text, "Sorry, not possible.");
    assert_eq!(appearance(owner, admitted).await?.look, restored.look);
    if std::env::var_os("OTERYN_C17C_CAPTURE").is_some() {
        use oteryn_protocol_oteryn::actor_spell_v2::encode_parameter_spell_cast_result;
        eprintln!("C17C BASE {:02x?}", initial.encode().map_err(debug)?);
        eprintln!("C17C RAT {:02x?}", transformed.encode().map_err(debug)?);
        eprintln!("C17C EXPIRY {:02x?}", restored.encode().map_err(debug)?);
        eprintln!(
            "C17C SUCCESS {:02x?}",
            encode_parameter_spell_cast_result(&cast).map_err(debug)?
        );
        eprintln!(
            "C17C DENIED {:02x?}",
            encode_parameter_spell_cast_result(&denied).map_err(debug)?
        );
    }
    Ok(())
}

async fn appearance(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<oteryn_protocol_oteryn::appearance::Binding> {
    let actor = admitted.runtime_actor.ok_or("caster actor")?;
    let entity = EntityRef {
        identity: actor.placement_identity(),
        generation: actor.actor_local_generation(),
    };
    let mut observation = owner
        .appearance_observation(actor, admitted.game_session_id, vec![entity])
        .await
        .ok_or("appearance observation")?;
    assert_eq!(observation.bindings.len(), 1);
    Ok(observation.bindings.remove(0))
}

async fn mana(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<u32> {
    let actor = admitted.runtime_actor.ok_or("caster actor")?;
    let (_, vitals) = owner
        .observe_vitals(actor, admitted.game_session_id)
        .await
        .ok_or("caster vitals")?;
    Ok(vitals.mana)
}

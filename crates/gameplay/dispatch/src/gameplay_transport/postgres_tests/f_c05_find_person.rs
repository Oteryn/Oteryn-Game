use super::appearance_change_postgres_fixtures::observer_visibility_tests as observer;

#[path = "client_e2e/c05.rs"]
mod c05;

use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_source};

use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::parameter_spell_fixtures::{exchange, exchange_from};

use super::{Dependencies, TestResult, prepare_current_session};

use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};

use crate::durability::character_progression::{
    ExperienceAwardRequest, ExperienceRewardOccurrence,
};

use crate::foundation::{ChannelContentPin, CharacterLease, GameSessionId};

use crate::gameplay_transport::capabilities::SelectedCapabilities;

use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
    IDLE_LIVENESS, ResumeAttempt, serve_admitted,
};

use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of};

use oteryn_protocol_oteryn::{CommandStatus, actor_spell, actor_spell_v2 as wire, chat};

use super::srx3_native_source_cast_fixtures::NativeOwnerClock;
use actor_spell::SpellCastDisposition as Disposition;
use std::num::NonZeroU32;

#[derive(Clone, Copy)]
enum Case {
    Client,
    Happy,
    InvalidNames,
    ResourceRefusals,
    Capability,
    Distance,
    Reconnect,
}

#[test]
fn native_say_and_named_exiva_each_pay_twenty_and_save_magic_training() -> TestResult {
    run_case(
        Case::Happy,
        "native_say_and_named_exiva_each_pay_twenty_and_save_magic_training",
    )
}

#[test]
fn named_exiva_refuses_missing_malformed_and_overlong_names_without_payment() -> TestResult {
    run_case(
        Case::InvalidNames,
        "named_exiva_refuses_missing_malformed_and_overlong_names_without_payment",
    )
}

#[test]
fn named_exiva_refuses_cooldown_and_insufficient_mana_without_location_feedback() -> TestResult {
    run_case(
        Case::ResourceRefusals,
        "named_exiva_refuses_cooldown_and_insufficient_mana_without_location_feedback",
    )
}

#[test]
fn parameter_cast_requires_selection_and_a_supported_spell() -> TestResult {
    run_case(
        Case::Capability,
        "parameter_cast_requires_selection_and_a_supported_spell",
    )
}

#[test]
fn exiva_reports_distance_and_floor_boundaries_and_withholds_protected_locations() -> TestResult {
    run_case(
        Case::Distance,
        "exiva_reports_distance_and_floor_boundaries_and_withholds_protected_locations",
    )
}

#[test]
fn exiva_lost_reply_resumes_once_and_fences_the_old_generation() -> TestResult {
    run_case(
        Case::Reconnect,
        "exiva_lost_reply_resumes_once_and_fences_the_old_generation",
    )
}

pub(super) fn client_case(name: &'static str) -> TestResult {
    run_case(Case::Client, name)
}

fn run_case(case: Case, name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async move |admin| exercise(admin, case).await).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Find Person test thread panicked")??;
    println!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn exercise(admin: String, case: Case) -> TestResult {
    use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};
    let _schedule = test_clock::set(Schedule::default(), 0);
    let h = Harness::create_with_admission_seed(admin, "c05_find_person", false, false).await?;
    super::kill_reward_e2e_fixtures::scenario_thread::with_fixture(h, async |h| {
        run_fixture(h, case).await
    })
    .await
}

async fn run_fixture(h: &Harness, case: Case) -> TestResult {
    let recovery = if matches!(case, Case::Reconnect) {
        let source = RecoverySource::start(h).await?;
        prepare_owned_session(h).await?;
        Some(source)
    } else {
        prepare_current_session(h).await?;
        None
    };
    h.seed_pvp_target().await?;
    observer::admit(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = production_generation_with_source(
        world,
        "content-1",
        Some(include_bytes!(
            "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
        )),
    )
    .map_err(debug)?;
    let active = controller.active().ok_or("active")?;
    let native = active.native_gameplay().ok_or("native")?;
    let room = pin.qualified_room().clone();
    let cp = ChannelContentPin::from_activation(
        world,
        1,
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (2, 11, -7),
    );
    let mut deps =
        Dependencies::with_content_and_capacity(cp, room.clone(), native.spell_book().clone(), 2)?;
    deps.combat_room = Some(room);
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    if let Some(source) = &recovery {
        owner.evidence = &source.evidence;
    }
    let mut admitted = deps.admitted;
    let actor = deps.actor;
    let session = admitted.game_session_id;
    owner.admit_progression_session(&mut admitted).await;
    let progression = owner.progression_binding(session).ok_or("progression")?;
    let level = 20;
    let experience = progression
        .policy
        .thresholds
        .iter()
        .find(|threshold| threshold.level == level)
        .ok_or("caster level threshold")?
        .minimum_experience;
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
    h.root
        .commit_character_experience(
            &authority,
            &h.node,
            current_fence(&owner, session).await?,
            ExperienceAwardRequest {
                occurrence: ExperienceRewardOccurrence::from_bytes(id(91)).map_err(debug)?,
                amount: experience,
                context: progression.context.clone(),
                policy_revision: progression.policy_revision.clone(),
                reward_revision: progression.reward_revision.clone(),
                policy: progression.policy.clone(),
            },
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
                CharacterLease::new(
                    crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                    2,
                )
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
                        level,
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
    let target_session = GameSessionId::decode(&id(110)).map_err(debug)?;
    let target_actor = observer::initialize(&deps, &owner).await?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1),(encode($2,'hex')::uuid,1)").bind(id(41).as_slice()).bind(id(101).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
    for current_session in [session, target_session] {
        h.root
            .initialize_familiar_group(
                &authority,
                &h.node,
                current_fence(&owner, current_session).await?,
            )
            .await
            .map_err(debug)?;
    }
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(session)
            .await?
            .0;
    admitted.item_fence = item_fence_of(current);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 7, 608])
            .ok_or("Exiva capabilities")?;
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(target_session)
            .await?
            .0;
    let account: Vec<u8> = sqlx::query_scalar(
        "SELECT uuid_send(account_id) FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    ).bind(id(101).as_slice()).fetch_one(&h.pool).await?;
    let mut target = AdmittedSession {
        game_session_id: target_session,
        runtime_actor: Some(target_actor),
        item_fence: item_fence_of(current),
        controller: Some(crate::gameplay_transport::connection::ControllerBinding {
            account_id: account.try_into().map_err(|_| "target account UUID")?,
            transport: current.current_transport().ok_or("target transport")?,
        }),
        ..admitted
    };
    target.continuity = crate::gameplay_transport::connection::SessionContinuity::FRESH;
    target.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[6, 7, 147])
            .ok_or("Exiva settings capability")?;
    let (results, _) = exchange(
        &owner,
        &mut target,
        &[(
            oteryn_protocol_oteryn::exiva::COMMAND_TYPE_EXIVA_SETTINGS,
            vec![0, 1],
        )],
        false,
        false,
    )
    .await?;
    assert_eq!(results, vec![(CommandStatus::Accepted, vec![1])]);

    let find_person = spell_index(&deps.spells, "Find Person")?;
    let clock = NativeOwnerClock::new(&owner);
    let start = owner.owner_now().get();
    clock.set(start);
    let result = match case {
        Case::Client => {
            let before = caster_mana(&owner, &admitted).await?;
            c05::exercise(&owner, admitted, find_person, before).await?;
            assert_eq!(
                mana_receipts(h, admitted.game_session_id).await?,
                [(i64::from(before), i64::from(before - 20))]
            );
            Ok(())
        }
        Case::Happy => {
            happy(
                h,
                &owner,
                &mut admitted,
                find_person,
                target_session,
                &clock,
                start,
            )
            .await
        }
        Case::InvalidNames => {
            invalid_names(h, &owner, &mut admitted, find_person, &clock, start).await
        }
        Case::ResourceRefusals => {
            resource_refusals(h, &owner, &mut admitted, find_person, &clock, start).await
        }
        Case::Capability => {
            capabilities(
                h,
                &owner,
                &mut admitted,
                find_person,
                spell_index(&deps.spells, "Light Healing")?,
            )
            .await
        }
        Case::Distance => {
            distance(
                &owner,
                &mut admitted,
                find_person,
                &mut target,
                &clock,
                start,
            )
            .await
        }
        Case::Reconnect => reconnect(h, &owner, admitted, find_person).await,
    };
    drop(clock);
    drop(owner);
    drop(authority);
    drop(seal);
    result
}

async fn happy(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    spell: NonZeroU32,
    target_session: GameSessionId,
    clock: &NativeOwnerClock<'_>,
    start: u64,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("caster")?;
    let session = admitted.game_session_id;
    let mana = async || -> TestResult<u32> {
        Ok(owner
            .observe_vitals(actor, session)
            .await
            .ok_or("caster vitals")?
            .1
            .mana)
    };
    let before = mana().await?;
    let spoken = chat::encode_chat_intent(&chat::ChatIntent::Say {
        mode: chat::ChatSpeechMode::Say,
        text: "exiva \"Fixture Watcher\"".into(),
    })
    .map_err(debug)?;
    let (results, feedback) = exchange(
        owner,
        admitted,
        &[(chat::COMMAND_TYPE_CHAT_INTENT, spoken)],
        false,
        true,
    )
    .await?;
    assert_eq!(results[0].0, CommandStatus::Accepted);
    assert_eq!(
        chat::decode_chat_intent_result(&results[0].1)
            .map_err(debug)?
            .disposition,
        chat::ChatDisposition::Ok
    );
    let expected = "Fixture Watcher is standing next to you.";
    assert!(
        matches!(feedback.as_slice(), [chat::ChatLine::Private { speaker_name, text }] if speaker_name == "Game" && text == expected),
        "{feedback:?}"
    );
    assert_eq!(mana().await?, before - 20);

    clock.set(start + 5_000_000);
    let reply = cast(
        owner,
        admitted,
        spell,
        Some("Fixture Watcher"),
        CommandStatus::Accepted,
    )
    .await?;
    assert_eq!(reply.disposition, actor_spell::SpellCastDisposition::Cast);
    let feedback = reply.feedback.ok_or("named Exiva private feedback")?;
    assert_eq!(feedback.text, expected);
    assert_eq!(feedback.effect, wire::PrivateSpellEffect::MagicBlue);
    assert!(owner.states.chat.drain(target_session).is_empty());
    assert_eq!(mana().await?, before - 40);
    let paid = mana_receipts(h, session).await?;
    let initial = i64::from(before);
    assert_eq!(
        paid,
        [(initial, initial - 20), (initial - 20, initial - 40)]
    );

    assert_eq!(
        owner.save_spell_training(actor, session, true).await,
        crate::gameplay_transport::actor_spell::TrainingSave::Saved
    );
    let reloaded = h
        .root
        .read_character_build_state(
            owner.character,
            crate::domain::CharacterId::from_bytes(id(41)).map_err(debug)?,
        )
        .await
        .map_err(debug)?;
    assert_eq!(reloaded.magic(), (0, 40));
    Ok(())
}

async fn mana_receipts(h: &Harness, session: GameSessionId) -> TestResult<Vec<(i64, i64)>> {
    Ok(sqlx::query_as(
        "SELECT (payload->>'mana_before')::bigint, (payload->>'mana_after')::bigint
         FROM game_spell_item_receipts
         CROSS JOIN LATERAL (SELECT convert_from(cost, 'UTF8')::jsonb AS payload) AS costs
         WHERE game_session_id = encode($1, 'hex')::uuid ORDER BY command_id",
    )
    .bind(session.as_bytes().as_slice())
    .fetch_all(&h.pool)
    .await?)
}

fn spell_index(book: &crate::spell::SpellBook, name: &str) -> TestResult<NonZeroU32> {
    (1..=u32::try_from(book.source_len())?)
        .filter_map(NonZeroU32::new)
        .find(|index| book.indexed(*index).is_some_and(|spell| spell.name == name))
        .ok_or_else(|| format!("missing spell {name}").into())
}

const CAST_PARAMETERS: u32 = wire::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_PARAMETERS_V2;

fn named(spell: NonZeroU32, parameter: Option<&str>) -> TestResult<Vec<u8>> {
    wire::encode_parameter_spell_cast_intent(&wire::ParameterSpellCastIntent {
        intent: actor_spell::SpellCastIntent {
            spell,
            target: actor_spell::SpellTarget::None,
            aim_at_target: false,
        },
        parameter: parameter.map(str::to_owned),
    })
    .map_err(debug)
}

async fn caster_mana(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult<u32> {
    let actor = admitted.runtime_actor.ok_or("caster")?;
    Ok(owner
        .observe_vitals(actor, admitted.game_session_id)
        .await
        .ok_or("caster vitals")?
        .1
        .mana)
}

async fn set_mana(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    mana: u32,
) -> TestResult {
    let runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    let state = states
        .get_mut(
            &runtime,
            admitted.runtime_actor.ok_or("caster")?,
            admitted.game_session_id,
        )
        .ok_or("caster spell state")?;
    state.restore_saved_vitals(state.vitals().health, mana);
    Ok(())
}

async fn cast_bytes(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    payload: Vec<u8>,
    status: CommandStatus,
) -> TestResult<Vec<u8>> {
    let (results, feedback) =
        exchange(owner, admitted, &[(CAST_PARAMETERS, payload)], false, false).await?;
    assert!(
        feedback.is_empty(),
        "indexed cast emitted chat: {feedback:?}"
    );
    let [(actual, reply)] = results.as_slice() else {
        return Err(format!("expected one result: {results:?}").into());
    };
    assert_eq!(*actual, status, "{reply:?}");
    Ok(reply.clone())
}

async fn cast(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    spell: NonZeroU32,
    parameter: Option<&str>,
    status: CommandStatus,
) -> TestResult<wire::ParameterSpellCastResult> {
    let bytes = cast_bytes(owner, admitted, named(spell, parameter)?, status).await?;
    wire::decode_parameter_spell_cast_result(&bytes).map_err(debug)
}

async fn invalid_names(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    spell: NonZeroU32,
    clock: &NativeOwnerClock<'_>,
    start: u64,
) -> TestResult {
    let before = caster_mana(owner, admitted).await?;
    // These names fit the wire but fail the character-name lookup grammar.
    for (offset, value) in [
        None,
        Some("Fixture W4tcher"),
        Some("Abcdefghij Klmnopqrst Uvwxyzabcd"),
    ]
    .into_iter()
    .enumerate()
    {
        clock.set(start + 5_000_000 * u64::try_from(offset)?);
        let reply = cast(owner, admitted, spell, value, CommandStatus::Rejected).await?;
        assert_eq!(reply.disposition, Disposition::Rejected, "{value:?}");
        let feedback = reply.feedback.ok_or("private name refusal")?;
        assert_eq!(feedback.text, "A player with this name is not online.");
        assert_eq!(feedback.effect, wire::PrivateSpellEffect::Poff);
        assert_eq!(caster_mana(owner, admitted).await?, before);
    }
    // Invalid UTF-8 and a value 129 bytes long both fail at the wire boundary,
    // before the route can install even the failed-name cooldown.
    let mut malformed = named(spell, None)?;
    malformed.extend_from_slice(&[26, 1, 255]);
    let mut overlong = named(spell, None)?;
    overlong.extend_from_slice(&[26, 129, 1]);
    overlong.extend_from_slice(&[b'A'; 129]);
    for payload in [malformed, overlong] {
        assert!(
            cast_bytes(owner, admitted, payload, CommandStatus::Rejected)
                .await?
                .is_empty()
        );
    }
    assert_eq!(caster_mana(owner, admitted).await?, before);
    let unchanged = (i64::from(before), i64::from(before));
    assert_eq!(
        mana_receipts(h, admitted.game_session_id).await?,
        [unchanged; 3]
    );
    Ok(())
}

async fn resource_refusals(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    spell: NonZeroU32,
    clock: &NativeOwnerClock<'_>,
    start: u64,
) -> TestResult {
    let before = caster_mana(owner, admitted).await?;
    let name = Some("Fixture Watcher");
    assert_eq!(
        cast(owner, admitted, spell, name, CommandStatus::Accepted)
            .await?
            .disposition,
        Disposition::Cast
    );
    // Crystal 201189f8 data/scripts/spells/support/find_person.lua:84-87.
    clock.set(start + 1_999_999);
    let reply = cast(owner, admitted, spell, name, CommandStatus::Accepted).await?;
    assert_eq!(reply.disposition, Disposition::CoolingDown);
    assert!(reply.feedback.is_none());
    assert_eq!(caster_mana(owner, admitted).await?, before - 20);

    clock.set(start + 2_000_000);
    set_mana(owner, admitted, 19).await?;
    let reply = cast(owner, admitted, spell, name, CommandStatus::Accepted).await?;
    assert_eq!(reply.disposition, Disposition::NotEnoughMana);
    assert!(reply.feedback.is_none());
    assert_eq!(caster_mana(owner, admitted).await?, 19);
    assert_eq!(
        mana_receipts(h, admitted.game_session_id).await?,
        [(i64::from(before), i64::from(before - 20))]
    );
    Ok(())
}

async fn capabilities(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    exiva: NonZeroU32,
    exura: NonZeroU32,
) -> TestResult {
    let before = caster_mana(owner, admitted).await?;
    let selected = admitted.continuity.selected_capabilities;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 7])
            .ok_or("legacy capability selection")?;
    let name = Some("Fixture Watcher");
    assert!(
        cast_bytes(
            owner,
            admitted,
            named(exiva, name)?,
            CommandStatus::Rejected
        )
        .await?
        .is_empty()
    );
    admitted.continuity.selected_capabilities = selected;
    let reply = cast(owner, admitted, exura, name, CommandStatus::Accepted).await?;
    assert_eq!(reply.disposition, Disposition::NotAvailable);
    assert!(reply.feedback.is_none());
    assert_eq!(caster_mana(owner, admitted).await?, before);
    assert!(mana_receipts(h, admitted.game_session_id).await?.is_empty());
    Ok(())
}

async fn distance(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    spell: NonZeroU32,
    target: &mut AdmittedSession,
    clock: &NativeOwnerClock<'_>,
    start: u64,
) -> TestResult {
    let caster = admitted.runtime_actor.ok_or("caster")?;
    let watcher = target.runtime_actor.ok_or("watcher")?;
    let origin = owner
        .runtime
        .lock()
        .await
        .read_actor_position(caster)
        .map_err(debug)?
        .position();
    let original_mana = caster_mana(owner, admitted).await?;
    // Crystal 201189f8 data/scripts/spells/support/find_person.lua:10-34,46-74
    // gives compass, floor, wording and the first two boundaries. Current Tibia
    // switches from far to very far at 251 (Crystal uses 275).
    // https://tibia.fandom.com/wiki/Find_Person
    for (offset, (dx, dy, dz, phrase)) in [
        (4, 0, 0, "is standing next to you"),
        // The native fixture uses negative floors, so ground -7 has -6 above.
        (4, 0, 1, "is above you"),
        (4, 0, -1, "is below you"),
        (5, -5, 1, "is on a higher level to the north-east"),
        (5, -5, -1, "is on a lower level to the north-east"),
        (100, 0, 0, "is to the east"),
        (101, 0, 1, "is far to the east"),
        (250, 0, -1, "is far to the east"),
        (251, 0, -1, "is very far to the east"),
    ]
    .into_iter()
    .enumerate()
    {
        clock.set(start + 5_000_000 * u64::try_from(offset)?);
        {
            let mut runtime = owner.runtime.lock().await;
            let from = runtime.read_actor_position(watcher).map_err(debug)?;
            let position = crate::foundation::MovementLocalPosition {
                x: origin.x + dx,
                y: origin.y + dy,
                floor: origin.floor + dz,
            };
            runtime
                .relocate_arena_player(watcher, target.game_session_id, from, position)
                .map_err(debug)?;
        }
        set_mana(owner, admitted, original_mana).await?;
        let reply = cast(
            owner,
            admitted,
            spell,
            Some("Fixture Watcher"),
            CommandStatus::Accepted,
        )
        .await?;
        assert_eq!(reply.disposition, Disposition::Cast);
        let feedback = reply.feedback.ok_or("private location")?;
        assert_eq!(feedback.text, format!("Fixture Watcher {phrase}."));
        assert_eq!(feedback.effect, wire::PrivateSpellEffect::MagicBlue);
    }
    clock.set(start + 45_000_000);
    let (results, _) = exchange(
        owner,
        target,
        &[(
            oteryn_protocol_oteryn::exiva::COMMAND_TYPE_EXIVA_SETTINGS,
            vec![0, 0],
        )],
        false,
        false,
    )
    .await?;
    assert_eq!(results, [(CommandStatus::Accepted, vec![1])]);
    let before = caster_mana(owner, admitted).await?;
    let reply = cast(
        owner,
        admitted,
        spell,
        Some("Fixture Watcher"),
        CommandStatus::Rejected,
    )
    .await?;
    assert_eq!(reply.disposition, Disposition::Rejected);
    let feedback = reply.feedback.ok_or("protected target refusal")?;
    assert_eq!(
        feedback.text,
        "The character you are trying to find with Exiva is currently protected from your spell."
    );
    assert_eq!(feedback.effect, wire::PrivateSpellEffect::None);
    assert_eq!(caster_mana(owner, admitted).await?, before);
    Ok(())
}

async fn reconnect(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    spell: NonZeroU32,
) -> TestResult {
    use crate::foundation::AuthenticatedTransportRefV1;

    let session = admitted.game_session_id;
    let generation = admitted.continuity.connection_generation;
    let first = admitted.continuity.next_command_id;
    let before = caster_mana(owner, &admitted).await?;
    let request = named(spell, Some("Fixture Watcher"))?;
    // Half-close the client so the server processes its buffered intent, then
    // discard the unread downstream stream with the first reply still in it.
    let end = disconnect_after_buffered_cast(owner, admitted, generation, first, &request).await?;
    let ConnectionEnd::AdmittedThenDisconnected(ended) = end else {
        return Err(format!("lost reply connection: {end:?}").into());
    };
    assert_eq!(ended.continuity.next_command_id, first + 1);
    let paid = [(i64::from(before), i64::from(before - 20))];
    assert_eq!(mana_receipts(h, session).await?, paid);
    assert_eq!(
        owner
            .lose_control(ended, std::time::Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );

    let token = RecoverySource::token(71)?;
    let mut resumed = owner
        .resume(ResumeAttempt {
            game_session_id: session,
            recovery_material: token.as_bytes(),
            transport: AuthenticatedTransportRefV1::decode(&[71; 16]).map_err(debug)?,
            last_applied_server_sequence: admitted.continuity.server_sequence,
            supported_capabilities: admitted.continuity.selected_capabilities.as_slice(),
        })
        .await
        .map_err(debug)?;
    assert_eq!(resumed.continuity.connection_generation, generation + 1);
    assert_eq!(resumed.continuity.next_command_id, first + 1);

    let (results, feedback) = exchange_from(
        owner,
        &mut resumed,
        &[
            (CAST_PARAMETERS, request.clone()),
            // An offline name would produce a different reply if looked up.
            (CAST_PARAMETERS, named(spell, Some("Missing Watcher"))?),
        ],
        true,
        false,
        first,
    )
    .await?;
    let [(original_status, original), (changed_status, changed)] = results.as_slice() else {
        return Err(format!("expected two replay replies: {results:?}").into());
    };
    assert_eq!(*original_status, CommandStatus::DuplicateReplay);
    assert_eq!(*changed_status, CommandStatus::DuplicateReplay);
    assert_eq!(original, changed);
    let reply = wire::decode_parameter_spell_cast_result(original).map_err(debug)?;
    assert_eq!(reply.disposition, Disposition::Cast);
    assert_eq!(
        reply.feedback.ok_or("original private result")?.text,
        "Fixture Watcher is standing next to you."
    );
    assert!(feedback.is_empty());

    let stale =
        disconnect_after_buffered_cast(owner, resumed, generation, first + 1, &request).await?;
    assert!(
        matches!(
            stale,
            ConnectionEnd::AdmittedThenClosed(
                _,
                oteryn_protocol_oteryn::FoundationProtocolError::StaleConnectionGeneration
            )
        ),
        "{stale:?}"
    );
    assert_eq!(mana_receipts(h, session).await?, paid);
    assert_eq!(caster_mana(owner, &resumed).await?, before - 20);
    // Control-loss reconciliation flushes training before the replacement resumes.
    let build = h
        .root
        .read_character_build_state(
            owner.character,
            crate::domain::CharacterId::from_bytes(id(41)).map_err(debug)?,
        )
        .await
        .map_err(debug)?;
    assert_eq!(build.magic(), (0, 20));
    Ok(())
}

async fn disconnect_after_buffered_cast(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    generation: u64,
    command_id: u64,
    payload: &[u8],
) -> TestResult<ConnectionEnd> {
    use tokio::io::AsyncWriteExt;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let frame = oteryn_protocol_oteryn::encode_client_command(
        generation,
        &oteryn_protocol_oteryn::ClientCommandValue {
            command_id,
            command_type: CAST_PARAMETERS,
            payload,
        },
    )
    .map_err(debug)?;
    client.write_u32(u32::try_from(frame.len())?).await?;
    client.write_all(&frame).await?;
    client.shutdown().await?;
    let end = tokio::time::timeout(
        std::time::Duration::from_secs(45),
        serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS),
    )
    .await?;
    drop(client);
    Ok(end)
}

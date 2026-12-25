use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_source};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;

use super::fixture::{Harness, debug, id};

use super::{Dependencies, TestResult, prepare_current_session};

use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};

use crate::durability::character_progression::{
    ExperienceAwardRequest, ExperienceRewardOccurrence,
};

use crate::foundation::{ChannelContentPin, CharacterLease, MovementLocalPosition};

use crate::gameplay_transport::SeamRooms;

use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellCastIntent, SpellTarget};

use oteryn_protocol_oteryn::actor_spell_v2::{ParameterSpellCastIntent, PrivateSpellEffect};

use std::num::NonZeroU32;

use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::FirstEntryOutcome;
use oteryn_protocol_oteryn::{CommandStatus, actor_spell_v2, chat};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Spoken,
    LostReply,
    Superseded,
    NoSpot,
    Parameter,
    Mana,
    Cooldown,
    Level,
    Occupied,
    SolidLandings,
    MissingLanding,
}

#[test]
fn spoken_magic_rope_moves_and_persists_one_paid_cast() -> TestResult {
    run(
        Case::Spoken,
        stringify!(spoken_magic_rope_moves_and_persists_one_paid_cast),
    )
}

#[test]
fn magic_rope_lost_reply_reconnect_replays_without_second_payment() -> TestResult {
    run(
        Case::LostReply,
        "magic_rope_lost_reply_reconnect_replays_without_second_payment",
    )
}

#[test]
fn magic_rope_superseded_during_cast_cannot_relocate_or_pay() -> TestResult {
    run(
        Case::Superseded,
        "magic_rope_superseded_during_cast_cannot_relocate_or_pay",
    )
}

#[test]
fn magic_rope_prefers_north_after_a_projectile_blocked_south_then_uses_south_as_fallback()
-> TestResult {
    const NAME: &str =
        "magic_rope_prefers_north_after_a_projectile_blocked_south_then_uses_south_as_fallback";
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            super::fixture::run(async |admin| {
                // Crystal 201189f8 data/scripts/spells/support/magic_rope.lua:13
                // uses data/libs/functions/position.lua:22-50 for candidate order.
                super::vertical_move_fixtures::scenario(admin.clone(), 3, false).await?;
                super::vertical_move_fixtures::scenario(admin, 4, false).await?;
                eprintln!("POSTGRES_CASE_COMPLETED {NAME}");
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Magic Rope parity test thread panicked")?
        .map_err(Into::into)
}

#[test]
fn magic_rope_without_rope_spot_rejects_without_payment() -> TestResult {
    run(
        Case::NoSpot,
        stringify!(magic_rope_without_rope_spot_rejects_without_payment),
    )
}

#[test]
fn magic_rope_with_extra_parameter_rejects_without_payment() -> TestResult {
    run(
        Case::Parameter,
        stringify!(magic_rope_with_extra_parameter_rejects_without_payment),
    )
}

#[test]
fn magic_rope_with_insufficient_mana_rejects_without_payment() -> TestResult {
    run(
        Case::Mana,
        stringify!(magic_rope_with_insufficient_mana_rejects_without_payment),
    )
}

#[test]
fn magic_rope_during_cooldown_rejects_without_second_payment() -> TestResult {
    run(
        Case::Cooldown,
        stringify!(magic_rope_during_cooldown_rejects_without_second_payment),
    )
}

#[test]
fn magic_rope_below_level_nine_rejects_without_payment() -> TestResult {
    run(
        Case::Level,
        stringify!(magic_rope_below_level_nine_rejects_without_payment),
    )
}

#[test]
fn magic_rope_onto_occupied_landing_poffs_and_pays() -> TestResult {
    run(
        Case::Occupied,
        stringify!(magic_rope_onto_occupied_landing_poffs_and_pays),
    )
}

#[test]
fn magic_rope_with_all_landings_solid_poffs_and_pays_for_south_fallback() -> TestResult {
    run(
        Case::SolidLandings,
        "magic_rope_with_all_landings_solid_poffs_and_pays_for_south_fallback",
    )
}

#[test]
fn magic_rope_without_a_south_fallback_reports_not_enough_room_without_payment() -> TestResult {
    run(
        Case::MissingLanding,
        "magic_rope_without_a_south_fallback_reports_not_enough_room_without_payment",
    )
}

fn run(case: Case, name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            super::fixture::run(async move |admin| {
                scenario(admin, case).await?;
                eprintln!("POSTGRES_CASE_COMPLETED {name}");
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Magic Rope test thread panicked")?
        .map_err(Into::into)
}

async fn scenario(admin: String, case: Case) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, "f_m11b_rope", false, false).await?;
    prepare_current_session(&h).await?;
    let recovery = if case == Case::LostReply {
        Some(super::house_transfer_fixtures::RecoverySource::start(&h).await?)
    } else {
        None
    };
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
    )?;
    let active = controller.active().ok_or("active")?;
    let native = active.native_gameplay().ok_or("native")?;
    let channel = crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?;
    let bundle = match case {
        Case::SolidLandings | Case::MissingLanding => {
            refusal_bundle(world, channel, case == Case::SolidLandings)?
        }
        _ => crate::map::spell_tiles::tests::vertical_movement::world(world, channel),
    };
    let start = MovementLocalPosition {
        x: 10,
        y: 10,
        floor: if case == Case::NoSpot { 6 } else { 8 },
    };
    let landing = MovementLocalPosition {
        x: 10,
        y: 11,
        floor: 7,
    };
    let room = pin
        .qualified_room()
        .bundle_view(
            bundle
                .movement_cells(pin.qualified_room().movement_cells())
                .map_err(debug)?,
            bundle.frame_binding_digest(world),
            bundle.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: start.x,
                y: start.y,
                floor: start.floor,
            },
        )
        .ok_or("bundle room")?;
    let channel_pin = ChannelContentPin::from_activation(
        world,
        1,
        room.compiled().server_digest(),
        room.compiled().client_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let deps = Dependencies::with_content_and_capacity(
        channel_pin,
        room.clone(),
        native.spell_book().clone(),
        4,
    )?;
    let (actor, session) = (deps.actor, deps.admitted.game_session_id);
    let mut owner = deps.owner(&h, &authority);
    if let Some(recovery) = &recovery {
        owner.evidence = &recovery.evidence;
    }
    owner.active_generation = Some(active);
    owner.movement_cells = (room.movement_cells()).into();
    // No qualified room: the same accessor path a bundle World uses.
    owner.rooms = SeamRooms::new(None, Some(&room));
    let mut admitted = deps.admitted;
    owner.admit_progression_session(&mut admitted).await;
    owner
        .states
        .chat
        .admit(session, "Movement", owner.owner_now());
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
    }
    let formula = native.training_formula().ok_or("training")?;
    let build = convert_vocation(formula, &DurableBuildState::default(), "druid").map_err(debug)?;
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
    let progression = owner.progression_binding(session).ok_or("progression")?;
    // Crystal 201189f8 data/scripts/spells/support/magic_rope.lua:25-36.
    let level = if case == Case::Level { 8 } else { 9 };
    let experience = progression
        .policy
        .thresholds
        .iter()
        .find(|threshold| threshold.level == level)
        .ok_or("fixture level")?
        .minimum_experience;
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
        let runtime = deps.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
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
                owner.owner_now(),
            )
            .ok_or("caster")?;
        assert!(states.load_owned_build(&runtime, actor, session, &build));
        let caster = states.get_mut(&runtime, actor, session).ok_or("caster")?;
        caster
            .enable_owned_training(&build, formula)
            .map_err(debug)?;
        if case == Case::Mana {
            caster.restore_saved_vitals(100, 19);
        }
    }
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice())
        .bind(room.frame_binding().digest().as_slice()).execute(&h.pool).await?;

    let spell = (1..=u32::try_from(deps.spells.source_len())?)
        .filter_map(NonZeroU32::new)
        .find(|index| {
            deps.spells
                .source_indexed(*index)
                .is_some_and(|(spell, enabled)| enabled && spell.name == "Magic Rope")
        })
        .ok_or("Magic Rope spell")?;
    let intent = ParameterSpellCastIntent {
        intent: SpellCastIntent {
            spell,
            target: SpellTarget::None,
            aim_at_target: false,
        },
        parameter: (case == Case::Parameter).then(|| "up".into()),
    };
    let before = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("before vitals")?
        .1;
    let command = admitted.continuity.next_command_id;
    let paid = matches!(
        case,
        Case::Spoken | Case::LostReply | Case::Occupied | Case::Cooldown | Case::SolidLandings
    );
    let expected_effect = match case {
        Case::Spoken | Case::LostReply | Case::Cooldown => Some(("", PrivateSpellEffect::Teleport)),
        Case::Occupied | Case::SolidLandings => Some(("", PrivateSpellEffect::Poff)),
        Case::NoSpot => Some(("Sorry, not possible.", PrivateSpellEffect::Poff)),
        Case::MissingLanding => Some(("There is not enough room.", PrivateSpellEffect::Poff)),
        _ => None,
    };
    let expected = match case {
        Case::Spoken | Case::LostReply | Case::Cooldown | Case::Occupied | Case::SolidLandings => {
            SpellCastDisposition::Cast
        }
        Case::NoSpot | Case::Parameter | Case::MissingLanding => SpellCastDisposition::Rejected,
        Case::Mana => SpellCastDisposition::NotEnoughMana,
        Case::Superseded => SpellCastDisposition::NotAvailable,
        Case::Level => SpellCastDisposition::LevelTooLow,
    };
    let clock = super::srx3_native_source_cast_fixtures::NativeOwnerClock::new(&owner);
    if case == Case::Cooldown {
        clock.set(owner.owner_now().get());
    }
    if case == Case::Occupied {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .install_companion_policies(native.policies().clone())
            .map_err(debug)?;
        let kind = "oteryn:creature.demon";
        let health = u64::try_from(
            runtime
                .companion_policy(kind)
                .map_err(debug)?
                .maximum_health,
        )?;
        runtime
            .realize_activation_spawns(vec![(
                vec![(landing.x, landing.y, landing.floor)],
                60_000,
                5_000,
                kind.into(),
                health,
            )])
            .map_err(debug)?;
        assert!(
            runtime
                .position_occupied_by_other(actor, landing)
                .map_err(debug)?
        );
    }
    if matches!(case, Case::Spoken | Case::LostReply) {
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(session)
                .await?
                .0;
        admitted.runtime_actor = Some(actor);
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 7])
                .ok_or("chat and spell capabilities")?;
        let payload = chat::encode_chat_intent(&chat::ChatIntent::Say {
            mode: chat::ChatSpeechMode::Say,
            text: "exani tera".into(),
        })
        .map_err(debug)?;
        let observed = spoken_exchange(
            &h.pool,
            &owner,
            admitted,
            &payload,
            (case == Case::Spoken).then_some(landing),
        )
        .await?;
        if case == Case::LostReply {
            use crate::gameplay_transport::connection::ControlLossResult;
            use std::time::Duration;
            assert_eq!(
                owner.lose_control(observed, Duration::ZERO, None).await,
                ControlLossResult::Recorded
            );
            super::maintain_ready(owner.root).await?;
            let token = super::house_transfer_fixtures::RecoverySource::token(2)?;
            let mut resumed = super::house_transfer_fixtures::resume_same_session(
                &owner,
                session,
                &token,
                2,
                admitted.continuity.selected_capabilities.as_slice(),
            )
            .await?;
            assert_eq!(
                resumed.continuity.connection_generation,
                observed.continuity.connection_generation + 1
            );
            let requests = [(chat::COMMAND_TYPE_CHAT_INTENT, payload)];
            let (replies, _) = super::parameter_spell_fixtures::exchange_from(
                &owner,
                &mut resumed,
                &requests,
                true,
                false,
                command,
            )
            .await?;
            let [(status, payload)] = replies.as_slice() else {
                return Err("expected one replay reply".into());
            };
            assert_eq!(*status, CommandStatus::DuplicateReplay);
            assert_eq!(
                chat::decode_chat_intent_result(payload)
                    .map_err(debug)?
                    .disposition,
                chat::ChatDisposition::Ok
            );
        }
    } else if case == Case::Superseded {
        admitted.runtime_actor = Some(actor);
        supersede_during_cast(&h, &owner, admitted, &intent).await?;
    } else {
        let (outcome, result) = owner
            .complete_parameter_spell(actor, session, command, intent.clone())
            .await
            .ok_or("Magic Rope cast outcome")?;
        assert_eq!(outcome.disposition, expected);
        assert_eq!(
            result
                .and_then(|result| result.feedback)
                .map(|feedback| (feedback.text, feedback.effect)),
            expected_effect.map(|(text, effect)| (text.to_owned(), effect))
        );
        if case == Case::Cooldown {
            let paid_vitals = owner
                .observe_vitals(actor, session)
                .await
                .ok_or("paid vitals")?;
            let (second, result) = owner
                .complete_parameter_spell(actor, session, command + 1, intent)
                .await
                .ok_or("cooldown outcome")?;
            assert_eq!(second.disposition, SpellCastDisposition::CoolingDown);
            assert!(result.is_none());
            assert_eq!(
                owner.observe_vitals(actor, session).await,
                Some(paid_vitals)
            );
        }
    }
    assert_eq!(
        deps.runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        if matches!(case, Case::Spoken | Case::LostReply | Case::Cooldown) {
            landing
        } else {
            start
        }
    );
    let after = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("after vitals")?
        .1;
    // https://tibia.fandom.com/wiki/Magic_Rope lists a 20 mana cost.
    assert_eq!(after.mana, before.mana - if paid { 20 } else { 0 });

    let payment_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_spell_item_receipts WHERE game_session_id = encode($1,'hex')::uuid",
    ).bind(session.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(payment_count, i64::from(paid));
    let receipts: Vec<(Vec<u8>, Option<Vec<u8>>)> = sqlx::query_as(
        "SELECT p.result, r.cost FROM game_spell_parameter_results p
         LEFT JOIN game_spell_item_receipts r ON r.transaction_id = p.cost_transaction_id
         WHERE p.game_session_id = encode($1,'hex')::uuid
         ORDER BY p.command_id",
    )
    .bind(session.as_bytes().as_slice())
    .fetch_all(&h.pool)
    .await?;
    if let Some((text, effect)) = expected_effect {
        let [(result, cost)] = receipts.as_slice() else {
            return Err(format!("expected one durable cast result, got {}", receipts.len()).into());
        };
        // The client replay target consumes these bytes verbatim.
        if paid {
            assert_eq!(
                result.as_slice(),
                &[8, 2, 18, 2, 8, 1, 26, 4, 10, 0, 16, effect as u8]
            );
        }
        let result = actor_spell_v2::decode_parameter_spell_cast_result(result).map_err(debug)?;
        assert_eq!(result.disposition, expected);
        assert_eq!(
            result.feedback,
            Some(actor_spell_v2::PrivateSpellFeedback {
                text: text.into(),
                effect
            })
        );
        if paid {
            let cost: serde_json::Value =
                serde_json::from_slice(cost.as_deref().ok_or("paid receipt")?)?;
            assert_eq!(cost["mana_before"].as_u64(), Some(u64::from(before.mana)));
            assert_eq!(cost["mana_after"].as_u64(), Some(u64::from(after.mana)));
        } else {
            assert!(cost.is_none());
        }
    } else {
        assert!(receipts.is_empty());
    }
    if case == Case::LostReply {
        use crate::gameplay_transport::actor_spell::TrainingSave;
        assert!(matches!(
            owner.save_spell_training(actor, session, true).await,
            TrainingSave::Saved | TrainingSave::NotApplicable
        ));
        let training: Vec<(i32, i64)> = sqlx::query_as(
            "SELECT magic_level_after, mana_spent_after - mana_spent_before
             FROM game_character_build_receipts
             WHERE character_id = encode($1,'hex')::uuid AND cause = 'training'
             ORDER BY committed_character_revision",
        )
        .bind(id(41).as_slice())
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(
            training,
            [(0, 20)],
            "the replay earns no second mana training credit"
        );
    }
    drop(clock);
    drop(owner);
    drop(recovery);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

async fn spoken_exchange(
    pool: &sqlx::PgPool,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    payload: &[u8],
    landing: Option<MovementLocalPosition>,
) -> TestResult<crate::gameplay_transport::connection::AdmittedSession> {
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use oteryn_protocol_oteryn::{
        ClientCommandValue, MessageType, decode_command_result, decode_state_delta,
        decode_wire_envelope, encode_client_command, world_spatial_entities,
    };
    use tokio::io::AsyncWriteExt;

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serve = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
    let drive = async {
        loop {
            if decode_wire_envelope(&read_frame(&mut client).await?)
                .map_err(debug)?
                .message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        let command_id = admitted.continuity.next_command_id;
        let frame = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id,
                command_type: chat::COMMAND_TYPE_CHAT_INTENT,
                payload,
            },
        )
        .map_err(debug)?;
        write_frame(&mut client, &frame).await?;
        if let Some(landing) = landing {
            let mut accepted = false;
            let mut moved = false;
            while !(accepted && moved) {
                let frame = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                match envelope.message_type() {
                    MessageType::CommandResult => {
                        let result = decode_command_result(envelope.payload()).map_err(debug)?;
                        assert_eq!(result.command_id, command_id);
                        assert_eq!(result.status, CommandStatus::Accepted);
                        assert_eq!(
                            chat::decode_chat_intent_result(result.payload)
                                .map_err(debug)?
                                .disposition,
                            chat::ChatDisposition::Ok
                        );
                        accepted = true;
                    }
                    MessageType::StateDelta => {
                        let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                        if delta.domain_id == 1 {
                            let spatial = world_spatial_entities::decode_world_spatial_entities_delta_with_item_handles(
                                delta.payload,
                            ).map_err(debug)?;
                            let at = spatial.actor_position;
                            moved |=
                                (at.x, at.y, at.floor) == (landing.x, landing.y, landing.floor);
                        }
                    }
                    _ => {}
                }
            }
        } else {
            // Wait for COMMIT without reading the reply from the original connection.
            loop {
                let paid: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM game_spell_item_receipts
                     WHERE game_session_id = encode($1,'hex')::uuid AND command_id = $2::text::numeric)",
                ).bind(admitted.game_session_id.as_bytes().as_slice()).bind(command_id.to_string())
                 .fetch_one(pool).await?;
                if paid {
                    break;
                }
                tokio::task::yield_now().await;
            }
        }
        // The replacement client never read the original command acknowledgement.
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, wire) = tokio::time::timeout(
        std::time::Duration::from_secs(45),
        super::fixture::join_two(serve, drive),
    )
    .await?;
    wire?;
    match end {
        ConnectionEnd::AdmittedThenDisconnected(retained) => Ok(retained),
        other => Err(format!("Magic Rope connection ended: {other:?}").into()),
    }
}

async fn supersede_during_cast(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    intent: &ParameterSpellCastIntent,
) -> TestResult {
    use crate::gameplay_transport::actor_spell::native_combat_cast::NativeCastDispatch;
    use std::time::Duration;

    let actor = admitted.runtime_actor.ok_or("admitted caster")?;
    let session = admitted.game_session_id;
    let access = owner.refresh_spell_access(actor, session).await;
    let mut gate = h.pool.begin().await?;
    // The cast reads its connection generation first, then reads the Character's
    // creation receipt before it can acquire the relocation transaction fence.
    sqlx::query("LOCK TABLE game_character_creation_receipts IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *gate)
        .await?;
    let blocker: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *gate)
        .await?;
    let superseded = std::sync::atomic::AtomicBool::new(false);
    let cast = async {
        loop {
            let ended = owner
                .cast_parameters(
                    actor,
                    session,
                    admitted.continuity.next_command_id,
                    intent,
                    &*access,
                )
                .await;
            // Each read returns the shared durability holder on its own task, so the next read
            // of a direct call can find it busy. The command router repeats such a cast.
            if superseded.load(std::sync::atomic::Ordering::Relaxed)
                || !matches!(ended.cast, NativeCastDispatch::Pending)
            {
                return Ok::<_, Box<dyn std::error::Error>>(ended);
            }
            owner.root.await_ready().await.map_err(debug)?;
        }
    };
    tokio::pin!(cast);
    let waiting = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let blocked: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM pg_stat_activity
                  WHERE datname = current_database() AND $1 = ANY(pg_blocking_pids(pid))
                    AND query LIKE '%JOIN game_character_creation_receipts%')",
            )
            .bind(blocker)
            .fetch_one(&h.pool)
            .await?;
            if blocked {
                return Ok::<_, sqlx::Error>(());
            }
            tokio::task::yield_now().await;
        }
    });
    tokio::select! {
        early = &mut cast => return Err(format!("cast ended before the generation change: {:?}", early?.cast).into()),
        blocked = waiting => blocked??,
    }
    superseded.store(true, std::sync::atomic::Ordering::Relaxed);
    // Model the durable generation advancement of a reconnect before the
    // incumbent can acquire its write fence. Keep the incumbent's lease intact.
    let changed = sqlx::query(
        "UPDATE game_durability_reconnect_sessions SET current_generation = current_generation + 1
         WHERE game_session_id = encode($1,'hex')::uuid AND current_generation = $2::text::numeric",
    )
    .bind(session.as_bytes().as_slice())
    .bind(admitted.continuity.connection_generation.to_string())
    .execute(&mut *gate)
    .await?;
    assert_eq!(changed.rows_affected(), 1);
    gate.commit().await?;
    let refused = tokio::time::timeout(Duration::from_secs(10), cast).await??;
    assert!(matches!(refused.cast, NativeCastDispatch::Pending));
    assert!(refused.result.is_none());
    Ok(())
}

// Crystal 201189f8 data/scripts/spells/support/magic_rope.lua:5,13-21
// emits poff first, rejects an absent fallback and pays when teleportTo fails.
fn refusal_bundle(
    world: crate::foundation::WorldId,
    channel: crate::foundation::ChannelId,
    solid: bool,
) -> TestResult<crate::map::boot::BundleWorld> {
    use crate::map::boot::{BootPins, boot};
    use crate::map::facts::ItemDefinition;
    use crate::map::overlay::TilePos;
    use oteryn_world_bundle::sector::{Attrs, Item, Tile};
    use oteryn_world_bundle::writer::{
        self as bundle, BuildClass, Extent, Family, Identity, Manifest, PaletteEntry, Sector,
        Terrain, TerrainKind,
    };

    const ROPE_SPOT: &str = "oteryn:item.tibia.i386";
    const WATER: &str = "oteryn:item.tibia.i598";
    let manifest = Manifest {
        format: bundle::FORMAT.into(),
        min_reader_version: bundle::VERSION,
        projection_class: "server".into(),
        compiler_version: "engineering".into(),
        build_class: BuildClass::Production,
        identity: Identity {
            project_format_version: "OTERYN_WORLD_PROJECT/v2".into(),
            world_schema_version: "world-schema-1".into(),
            content_revision: "rev-1".into(),
            ..Identity::default()
        },
        world: Extent {
            min_x: 0,
            min_y: 0,
            max_x: 32,
            max_y: 32,
            floors: vec![-8, -7],
        },
        palette: [(0, ROPE_SPOT, true, 120), (1, WATER, false, 0)]
            .map(|(id, key, walkable, speed)| PaletteEntry {
                key: key.into(),
                family: Family::Item,
                id,
                terrain: Some(Terrain {
                    kind: TerrainKind::Ground,
                    walkable: Some(walkable),
                    ground_speed: Some(speed),
                    blocks_projectile: None,
                }),
            })
            .into(),
        draft_areas: Vec::new(),
        skipped_provisional_keys: Vec::new(),
        dropped_teleports: Vec::new(),
        spawns: Default::default(),
        npcs: Default::default(),
        subareas: Default::default(),
    };
    let tile = |x, y, palette| Tile {
        x,
        y,
        flags: 0,
        house: 0,
        zones: Vec::new(),
        items: vec![Item {
            palette,
            depth: 0,
            attrs: Attrs::default(),
        }],
    };
    let upstairs = if solid {
        (9..=11)
            .flat_map(|y| (9..=11).map(move |x| (x, y)))
            .filter(|&position| position != (10, 10))
            .map(|(x, y)| tile(x, y, 1))
            .collect()
    } else {
        // Keep the upstairs sector present, with all eight landing cells absent.
        vec![tile(14, 14, 1)]
    };
    let sectors = [
        Sector {
            floor: -8,
            sx: 0,
            sy: 0,
            tiles: vec![tile(10, 10, 0)],
        },
        Sector {
            floor: -7,
            sx: 0,
            sy: 0,
            tiles: upstairs,
        },
    ];
    let bytes = bundle::write(&manifest, &sectors, &Default::default())?;
    let digest = bundle::read(&bytes)?.digest;
    let map_revision = format!(
        "sha256:{}",
        digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
    let pins = BootPins {
        bundle: crate::map::BundlePins {
            digest,
            project_format_version: "OTERYN_WORLD_PROJECT/v2".into(),
            world_schema_version: "world-schema-1".into(),
            content_revision: "rev-1".into(),
            production: false,
        },
        map_revision,
        start: TilePos {
            x: 10,
            y: 10,
            floor: -8,
        },
    };
    boot(&bytes, &pins, world, channel, |key| {
        let solid = key == WATER;
        Some(ItemDefinition {
            reference: NonZeroU32::new(if solid { 2 } else { 1 })?,
            solid: Some(solid),
            blocks_projectile: false,
            pickupable: false,
            door: false,
        })
    })
    .map_err(debug)
}

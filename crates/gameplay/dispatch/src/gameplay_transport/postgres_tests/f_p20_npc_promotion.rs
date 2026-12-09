use super::fixture::{Harness, debug, id};

use super::{Dependencies, TestResult, reset};

use crate::content::native_gameplay::test_support::activated_with_loot_tables;

use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};

use crate::foundation::ChannelContentPin;

use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
    UseCommand, serve_admitted,
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use tokio::io::AsyncWriteExt;

use crate::gameplay_transport::npc_talk::NpcTalkBook;

use crate::gameplay_transport::spell_premium_coordinator::purchase_fixture;

use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};

use super::srx3_native_source_cast_fixtures::NativeOwnerClock;
use std::sync::Arc;

#[derive(Clone, Copy)]
enum Case {
    LowLevel,
    ExpiredQuote,
    WrongVocation,
    ConfirmedPurchase,
    RecoveredPurchase,
}

#[test]
fn character_below_level_twenty_cannot_buy_promotion() -> TestResult {
    run("p20_promotion_low_level", Case::LowLevel)
}

#[test]
fn thirty_second_old_promotion_quote_cannot_charge_the_character() -> TestResult {
    run("p20_promotion_expired_quote", Case::ExpiredQuote)
}

#[test]
fn enpa_rudra_refuses_to_promote_a_knight() -> TestResult {
    run("p20_promotion_wrong_vocation", Case::WrongVocation)
}

#[test]
fn level_twenty_promotion_has_confirmed_wire_reply_and_reference_fee() -> TestResult {
    run("p20_promotion_confirmed", Case::ConfirmedPurchase)
}

#[test]
fn promotion_receipt_recovers_after_lost_reply_and_premium_expiry_for_exactly_one_fee() -> TestResult
{
    run("p20_promotion_lost_reply", Case::RecoveredPurchase)
}

fn run(name: &'static str, case: Case) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, name, true, false).await?;
        let result = purchase(&h, case).await;
        let cleanup = h.cleanup().await;
        result.and(cleanup)?;
        println!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn purchase(h: &Harness, case: Case) -> TestResult {
    // https://tibia.fandom.com/wiki/Vocation_Promotion documents level 20,
    // 20,000 gp and the vocation-specific promotion giver Enpa Rudra.
    let (npc_stem, level, expected) = match case {
        Case::LowLevel => (
            "king_tibianus",
            19,
            "You are not eligible for this service yet.",
        ),
        Case::ExpiredQuote => ("king_tibianus", 20, "The offer has expired."),
        Case::WrongVocation => (
            "enpa_rudra",
            20,
            "You are not eligible for this service yet.",
        ),
        Case::ConfirmedPurchase | Case::RecoveredPurchase => {
            ("king_tibianus", 20, "You are now promoted.")
        }
    };
    reset();
    // Compile content before opening the admission holder; cold Native setup can exceed
    // the holder's idle lifetime on a contended CI worker.
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = activated_with_loot_tables(world, None);
    let recovery = super::house_transfer_fixtures::RecoverySource::start(h).await?;
    super::house_transfer_fixtures::prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let active = controller.active().ok_or("active content")?;
    let policy = active
        .native_gameplay()
        .and_then(|native| native.progression())
        .ok_or("production progression")?
        .policy_for("profile-1", "ruleset-1", "content-1")
        .map_err(debug)?;
    let progression = crate::gameplay_transport::SessionProgressionBinding::from_content(policy);
    let initial_experience = progression.policy.thresholds[usize::try_from(level - 1)?]
        .minimum_experience
        .get();

    let channel_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        pin.qualified_room().map_revision_digest(),
        (2, 0, 7),
    );
    let dependencies = Dependencies::with_content(
        channel_pin,
        crate::content::qualify_native_entry_room(world).map_err(debug)?,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let (coordinator, expire) = purchase_fixture::expiring_travel(id(40), &h.root).await?;
    let mut owner = dependencies.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.evidence = &recovery.evidence;
    owner.premium_coordinator = Some(&coordinator);
    owner.admit_premium(id(40), dependencies.admitted.game_session_id);
    assert!(owner.premium_gate(id(40)).await.premium_current());
    let catalogue = NpcDataCatalogue::load(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
        std::ffi::OsStr::new("world"),
        npc_catalogue_preproduction_limits(),
    )
    .map_err(debug)?;
    let model = catalogue.service_model_for_project().map_err(debug)?;
    owner
        .states
        .chat
        .install_npc_talk(Arc::new(NpcTalkBook::from_model(&model)));
    let session = dependencies.admitted.game_session_id;
    owner
        .states
        .chat
        .admit(session, "Fixture Hero", owner.owner_now());
    owner.states.chat.set_npc_service(session);
    dependencies
        .runtime
        .lock()
        .await
        .initialize_first_entry_position(dependencies.actor)
        .map_err(debug)?;
    let npc_key = format!("oteryn:npc.{npc_stem}");
    let [npc] =
        super::classic_quests_fixtures::install(&owner, &dependencies.admitted, [&npc_key]).await?;
    dependencies.initialize(&owner).await;
    super::item_look_fixtures::seed_main_backpack(h, &[("oteryn:item.tibia.i3043", 5)]).await?;
    // This scenario adds the purchase's level and purse to the existing admission fixture.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_character_progression_state SET level=$8,total_experience=$2,simulation_revision=$3,evidence_revision=$4,declaration_revision=$5,policy_revision=$6,reward_revision=$7 WHERE character_id=encode($1,'hex')::uuid")
            .bind(id(41).as_slice()).bind(initial_experience).bind(&progression.context.simulation).bind(&progression.context.evidence).bind(&progression.context.declaration).bind(&progression.policy_revision).bind(&progression.reward_revision).bind(level).execute(&mut *tx).await?;
    if let Case::WrongVocation = case {
        sqlx::query(
                "INSERT INTO game_character_build_state
                    (character_id,vocation,magic_level,mana_spent,fist_level,fist_tries,
                     club_level,club_tries,sword_level,sword_tries,axe_level,axe_tries,
                     distance_level,distance_tries,shielding_level,shielding_tries,
                     fishing_level,fishing_tries,committed_character_revision,last_build_occurrence_id)
                 VALUES (encode($1,'hex')::uuid,'knight',0,0,10,0,10,0,10,0,10,0,10,0,10,0,10,0,2,
                         encode($2,'hex')::uuid)
                 ON CONFLICT (character_id) DO UPDATE SET vocation='knight'",
            )
            .bind(id(41).as_slice())
            .bind(id(76).as_slice())
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|_| "current session fence")?
        .ok_or("active fence")?
        .item_fence();

    let position = async || {
        dependencies
            .runtime
            .lock()
            .await
            .read_actor_position(dependencies.actor)
            .map(|p| p.position())
            .map_err(debug)
    };
    let placement_before = position().await?;
    let before = purse(h).await?;
    assert_eq!(before, (0, 0, 0, 5));
    let mut admitted = dependencies.admitted;
    admitted.item_fence = Some(fence);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[
            oteryn_protocol_oteryn::npc_service::CAPABILITY_NPC_SERVICE_V1,
            oteryn_protocol_oteryn::cyclopedia_character::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
        ],
    )
    .ok_or("NPC service capability")?;
    let disconnected = assert_promotion_dialogue(h, &owner, admitted, npc, case, expected).await?;
    if matches!(case, Case::ConfirmedPurchase | Case::RecoveredPurchase) {
        assert_eq!(purse(h).await?, (1, 1, 1, 3));
        let fee: i64 =
            sqlx::query_scalar("SELECT fee_gold_units FROM game_character_npc_purchase_receipts")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(fee, 20_000);
        // https://tibia.fandom.com/wiki/Vocation_Promotion gives the 30% death
        // experience reduction. The canonical level 20 to 21 span is 17,200.
        assert_eq!(death_forecast(&owner, admitted).await?, (20, true, 12_040));
        expire();
        assert!(!owner.premium_gate(id(40)).await.premium_current());
        assert_eq!(death_forecast(&owner, admitted).await?, (20, false, 17_200));
        // Retry without acknowledging the purchase reply, using the original command identity.
        let replay = owner
            .resume_npc_bank(
                dependencies.actor,
                UseCommand {
                    game_session_id: session,
                    command_id: 3,
                    item_fence: Some(fence),
                },
            )
            .await
            .ok_or("recoverable promotion receipt")?;
        assert_eq!(replay.disposition, NpcIntentDisposition::Ok);
        assert_eq!(
            replay.conversation.ok_or("recovered confirmation")?.lines,
            [expected]
        );
        assert_eq!(purse(h).await?, (1, 1, 1, 3));
        if matches!(case, Case::RecoveredPurchase) {
            assert_old_generation_is_refused(&owner, disconnected, npc).await?;
            assert_eq!(purse(h).await?, (1, 1, 1, 3));
        }
    } else {
        assert_eq!(purse(h).await?, before);
        assert_eq!(position().await?, placement_before);
    }
    Ok(())
}

async fn purse(h: &Harness) -> TestResult<(i64, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_character_promotions),
                (SELECT count(*) FROM game_character_npc_purchase_receipts),
                (SELECT count(*) FROM game_item_fee_burns),
                (SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid)"
    ).bind(id(71).as_slice()).fetch_one(&h.pool).await?)
}

async fn assert_promotion_dialogue(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    npc: EntityRef,
    case: Case,
    expected: &str,
) -> TestResult<AdmittedSession> {
    use oteryn_protocol_oteryn::npc_service::{
        COMMAND_TYPE_NPC_TALK_INTENT, STATE_DOMAIN_NPC_CONVERSATION, decode_npc_conversation,
        decode_npc_intent_result, encode_npc_talk_intent,
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, CommandStatus, MessageType, decode_command_result, decode_state_delta,
        decode_wire_envelope, encode_client_command,
    };
    use oteryn_session::{read_frame, write_frame};

    let clock = NativeOwnerClock::new(owner);
    let base = owner.owner_now().get();
    let (mut server, mut peer) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        match end {
            ConnectionEnd::AdmittedThenDisconnected(session) => Ok(session),
            otherwise => Err(format!("promotion connection ended as {otherwise:?}")),
        }
    };
    let driving = async {
        loop {
            let frame = read_frame(&mut peer).await?;
            if decode_wire_envelope(&frame)?.message_type() == MessageType::SnapshotCommit {
                break;
            }
        }
        let confirm_at = if matches!(case, Case::ExpiredQuote) {
            32_000_000
        } else {
            3_000_000
        };
        for (command_id, now, text, line) in [
            (1, 1_000_000, "hi", None),
            (
                2,
                2_000_000,
                "promotion",
                Some("Do you want to be promoted for 20000 gold coins?"),
            ),
            (3, confirm_at, "yes", Some(expected)),
        ] {
            clock.set(base + now);
            let intent = encode_npc_talk_intent(&NpcTalkIntent {
                npc_actor: npc,
                text: text.into(),
            })
            .map_err(debug)?;
            let frame = encode_client_command(
                admitted.continuity.connection_generation,
                &ClientCommandValue {
                    command_id,
                    command_type: COMMAND_TYPE_NPC_TALK_INTENT,
                    payload: &intent,
                },
            )
            .map_err(debug)?;
            write_frame(&mut peer, &frame).await?;
            if command_id == 3 && matches!(case, Case::RecoveredPurchase) {
                // Keep the transport live until PostgreSQL records the purchase, then
                // close it without reading the confirmation or acknowledging its sequence.
                while purse(h).await? == (0, 0, 0, 5) {
                    tokio::task::yield_now().await;
                }
                assert_eq!(purse(h).await?, (1, 1, 1, 3));
                break;
            }
            let mut acknowledged = false;
            let mut conversation = None;
            while !acknowledged || conversation.is_none() {
                let frame = read_frame(&mut peer).await?;
                let envelope = decode_wire_envelope(&frame)?;
                match envelope.message_type() {
                    MessageType::CommandResult => {
                        let result = decode_command_result(envelope.payload()).map_err(debug)?;
                        assert_eq!(result.command_id, command_id);
                        assert_eq!(result.status, CommandStatus::Accepted);
                        assert_eq!(
                            decode_npc_intent_result(result.payload).map_err(debug)?,
                            NpcIntentDisposition::Ok
                        );
                        acknowledged = true;
                    }
                    MessageType::StateDelta => {
                        let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                        if delta.domain_id == STATE_DOMAIN_NPC_CONVERSATION {
                            conversation =
                                Some(decode_npc_conversation(delta.payload).map_err(debug)?);
                        }
                    }
                    _ => {}
                }
            }
            if let Some(line) = line {
                assert_eq!(conversation.ok_or("NPC conversation reply")?.lines, [line]);
            }
        }
        peer.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (disconnected, result) = tokio::time::timeout(
        std::time::Duration::from_secs(15),
        super::fixture::join_two(serving, driving),
    )
    .await?;
    result?;
    Ok(disconnected?)
}

async fn death_forecast(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<(u32, bool, u64)> {
    use oteryn_protocol_oteryn::cyclopedia_character::{
        COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB, protection,
    };
    let reply = owner
        .cyclopedia_character_wire(
            admitted,
            4,
            COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            &[protection::SELECTOR],
        )
        .await
        .map_err(|()| "death forecast route refused")?;
    let forecast = protection::Forecast::decode(&reply).ok_or("death forecast reply")?;
    Ok((
        forecast.level,
        forecast.promotion_benefit,
        forecast.pve.experience_lost,
    ))
}

async fn assert_old_generation_is_refused(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    old: AdmittedSession,
    npc: EntityRef,
) -> TestResult {
    use super::house_transfer_fixtures::{RecoverySource, resume_same_session};
    use crate::gameplay_transport::connection::ControlLossResult;
    use oteryn_protocol_oteryn::npc_service::{
        COMMAND_TYPE_NPC_TALK_INTENT, encode_npc_talk_intent,
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, FoundationProtocolError, MessageType, decode_protocol_error,
        decode_wire_envelope, encode_client_command,
    };
    use oteryn_session::{read_frame, write_frame};
    use std::time::Duration;

    super::maintain_ready(owner.root).await?;
    assert_eq!(
        owner
            .lose_control_for_cause(old, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    super::maintain_ready(owner.root).await?;
    let resumed = resume_same_session(
        owner,
        old.game_session_id,
        &RecoverySource::token(96)?,
        96,
        old.continuity.selected_capabilities.as_slice(),
    )
    .await?;
    assert_eq!(resumed.game_session_id, old.game_session_id);
    assert_eq!(
        resumed.continuity.connection_generation,
        old.continuity.connection_generation + 1
    );
    let intent = encode_npc_talk_intent(&NpcTalkIntent {
        npc_actor: npc,
        text: "yes".into(),
    })
    .map_err(debug)?;
    let stale = encode_client_command(
        old.continuity.connection_generation,
        &ClientCommandValue {
            command_id: resumed.continuity.next_command_id,
            command_type: COMMAND_TYPE_NPC_TALK_INTENT,
            payload: &intent,
        },
    )?;
    let (mut server, mut peer) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, resumed, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let driving = async {
        loop {
            let frame = read_frame(&mut peer).await?;
            if decode_wire_envelope(&frame)?.message_type() == MessageType::SnapshotCommit {
                break;
            }
        }
        write_frame(&mut peer, &stale).await?;
        let frame = read_frame(&mut peer).await?;
        let reply = decode_wire_envelope(&frame)?;
        assert_eq!(reply.message_type(), MessageType::ProtocolError);
        assert_eq!(
            decode_protocol_error(reply.payload())?.error_code,
            FoundationProtocolError::StaleConnectionGeneration.code()
        );
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (_, result) = tokio::time::timeout(
        Duration::from_secs(15),
        super::fixture::join_two(serving, driving),
    )
    .await?;
    result
}

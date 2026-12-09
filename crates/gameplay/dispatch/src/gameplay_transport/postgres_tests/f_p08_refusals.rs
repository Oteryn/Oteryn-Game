use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::weapon_proficiency::ProductionProficiencyCatalogue;
use crate::map::boot::tests::{floor_items, floor_pins, teleport_bundle};
use oteryn_gameplay_domain::domain::weapon_proficiency::PROFICIENCY_FIRST_MODIFICATION_LEVEL;
use oteryn_protocol_oteryn::{self as protocol, CommandStatus};
use protocol::weapon_proficiency::{
    COMMAND_TYPE_PROFICIENCY_SELECT_PERK, ModificationOperation, ModificationReply,
    ModificationRequest, ModificationResult, SelectPerkReply, SelectPerkRequest, SelectPerkResult,
};
use std::sync::Arc;
use tokio::io::{AsyncWriteExt, DuplexStream};

const NAME: &str = "f_p08_refusals_leave_proficiency_and_catalysts_unchanged";
const SWORD: &str = "oteryn:item.tibia.i3264";
const ORB: &str = "oteryn:item.tibia.i53695";

#[test]
fn f_p08_refusals_leave_proficiency_and_catalysts_unchanged() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name(NAME.into())
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|err| err.to_string()))?
        .join()
        .map_err(|_| "P08 refusal scenario panicked")?
        .map_err(Into::into)
}

#[allow(clippy::too_many_lines, reason = "keep the admission fixture and wire sequence in one scope")]
fn scenario() -> TestResult {
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, NAME, false, false)
                .await?;
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
        let generation = controller.active().ok_or("active")?;
        let sword = generation
            .native_gameplay()
            .ok_or("native")?
            .item_index()
            .ok_or("index")?
            .definition_ref("Item", SWORD, "definition-r1")
            .ok_or("item ref")?;
        let room = pin.qualified_room().clone();
        // The production room has no protection zone; the teleport fixture's tile at
        // (5, 1, 8) has the PZ flag (as in `daily_resting`).
        let (bytes, pins) = teleport_bundle();
        let channel = crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?;
        let map = crate::map::boot::boot(&bytes, &floor_pins(pins), world, channel, floor_items)
            .map_err(debug)?;
        let cells = map.movement_cells(room.movement_cells()).map_err(debug)?;
        // Pair the qualified room and runtime with this teleport bundle's frame
        // and map identity, rather than the production room's map pin.
        let frame_digest = map.frame_binding_digest(world);
        let room = room
            .bundle_view(
                cells.clone(),
                frame_digest,
                map.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: 5,
                    y: 1,
                    floor: 8,
                },
            )
            .ok_or("proficiency bundle room")?;
        // Zone facts must be qualified against the same bundle as the runtime.
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            frame_digest,
            room.map_revision_digest(),
            (5, 1, 8),
        );
        let deps = Dependencies::with_content(
            channel_pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        deps.runtime
            .lock()
            .await
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: 5,
                    y: 1,
                    floor: 8,
                },
            )
            .map_err(debug)?;
        let catalogue = ProductionProficiencyCatalogue::embedded().ok_or("catalogue")?;
        let track_shape = catalogue
            .resolve_weapon(SWORD)
            .ok_or("sword definition")?
            .shape
            .track_shape();
        let mut owner = deps.owner(&harness, &authority);
        owner.movement_cells = (&cells).into();
        owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&deps.room));
        owner.active_generation = Some(generation);
        owner.proficiency_catalogue = Some(Arc::clone(&catalogue));
        deps.initialize(&owner).await;
        let actor = deps.actor;
        let session = deps.admitted.game_session_id;
        let mut admitted = deps.admitted;
        owner.admit_progression_session(&mut admitted).await;

        // Training progress that reaches the first modification level, checkpointed through
        // the production saver.
        let progress = (1..=u32::MAX / 2)
            .map(|step| step * 50)
            .find(|progress| track_shape.level(*progress) >= PROFICIENCY_FIRST_MODIFICATION_LEVEL)
            .ok_or("first modification level")?;
        {
            let mut states = owner.states.proficiencies.lock().map_err(|_| "states")?;
            let state = states.entry(session).or_default();
            let mut track = catalogue.empty_track(SWORD).ok_or("sword track")?;
            track.progress = progress;
            state.install_track(SWORD, track);
            state.pending_progress.insert(SWORD.to_owned(), progress);
            state.dirty_since = Some(0);
        }
        assert_eq!(
            owner.save_weapon_proficiency(actor, session, true).await,
            crate::gameplay_transport::actor_spell::TrainingSave::Saved
        );
        let in_zone = {
            let mut runtime = deps.runtime.lock().await;
            crate::gameplay_transport::actor_spell::qualified_protection_zone(
                &mut runtime,
                owner.movement_cells(),
                actor,
            ) == Some(true)
        };
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(generation.identity().server_artifact_digest().as_slice()).bind(generation.identity().client_artifact_digest().as_slice()).bind(frame_digest.as_slice()).execute(&harness.pool).await?;
        assert!(in_zone);
        super::item_look_fixtures::seed_character_backpack(&harness, 41, 170, &[(ORB, 2)]).await?;
        seed_dust(&harness, 100).await?;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(|_| "fence")?
            .ok_or("fence")?
            .item_fence();

        deps.runtime.lock().await.bind_attacker_lease(
            actor, session,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
                fence.character_lease_generation,
            ).map_err(debug)?,
        ).map_err(debug)?;
        let admitted = super::weapon_proficiency_state_fixtures::admission(admitted, fence)?;
        let generation = admitted.continuity.connection_generation;
        let revision = || async {
            sqlx::query_scalar::<_, String>(
                "SELECT committed_character_revision::text FROM game_character_proficiency WHERE item_key=$1",
            ).bind(SWORD).fetch_one(&harness.pool).await?.parse::<u64>().map_err(Into::into)
        };
        let snapshot = || {
            sqlx::query_as::<_, (String, i64, i64, i64, i64)>(
                "SELECT p.committed_character_revision::text, p.progress, d.balance, i.quantity,
                        (SELECT count(*) FROM game_character_proficiency_modification_lines)
                 FROM game_character_proficiency p
                 JOIN game_character_forge_dust d USING (character_id)
                 CROSS JOIN game_item_instances i
                 WHERE p.item_key=$1 AND i.definition_production_key=$2",
            ).bind(SWORD).bind(ORB).fetch_one(&harness.pool)
        };
        assert!(super::proficiency_select_perk_fixtures::connection(&owner, admitted, async |client| {
            let (status, bytes) = send(client, generation, 1, COMMAND_TYPE_PROFICIENCY_SELECT_PERK,
                &SelectPerkRequest { definition: sword, level: 0, perk: Some(0) }.encode()).await?;
            assert_eq!(status, CommandStatus::Accepted);
            assert_eq!(SelectPerkReply::decode(&bytes).ok_or("select reply")?.result, SelectPerkResult::Accepted);
            let before = snapshot().await?;
            assert_eq!((before.2, before.3, before.4), (100, 2, 0));
            let expected_revision = revision().await?;
            let modify = ModificationOperation::Modify { level: 0 };
            let choose = ModificationOperation::ReshapeChoose { choice: Some(2) };
            let encode = |operation| ModificationRequest {
                definition: sword, slot: 1, operation, expected_revision,
            }.encode();
            let malformed = encode(ModificationOperation::RankUp);
            assert_eq!(
                send(client, generation, 2, modify.command_type(), &malformed).await?,
                (CommandStatus::Rejected, Vec::new()),
            );
            assert_eq!(snapshot().await?, before);
            for (command, operation, refusal) in [
                (3, modify, ModificationResult::InsufficientDust),
                (4, choose, ModificationResult::NoOffer),
                (5, modify, ModificationResult::RateLimited),
            ] {
                if command == 5 {
                    let mut states = owner.states.proficiencies.lock().map_err(debug)?;
                    let cap = &mut states.get_mut(&session).ok_or("live track")?.modification_cap;
                    *cap = Default::default();
                    // Reserve both places at a timestamp that cannot expire during the SQL round trip.
                    assert!(cap.charge(u64::MAX));
                    assert!(cap.charge(u64::MAX));
                } else {
                    owner.states.proficiencies.lock().map_err(debug)?
                        .get_mut(&session).ok_or("live track")?.modification_cap = Default::default();
                }
                let (status, bytes) = send(client, generation, command, operation.command_type(), &encode(operation)).await?;
                assert_eq!(status, CommandStatus::Accepted);
                let reply = ModificationReply::decode(&bytes).ok_or("refusal reply")?;
                assert_eq!((reply.result, reply.slot), (refusal, None));
                assert_eq!(snapshot().await?, before);
            }
            Ok(())
        }).await?);
        eprintln!("POSTGRES_CASE_COMPLETED {NAME}");
        Ok(())
    })
}

async fn send(
    client: &mut DuplexStream,
    generation: u64,
    id: u64,
    command_type: u32,
    payload: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let frame = protocol::encode_client_command(
        generation,
        &protocol::ClientCommandValue {
            command_id: id,
            command_type,
            payload,
        },
    )
    .map_err(debug)?;
    client.write_u32(u32::try_from(frame.len())?).await?;
    client.write_all(&frame).await?;
    loop {
        let frame = crate::gameplay_transport::tcp_tls::read_frame(client).await?;
        let envelope = protocol::decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == protocol::MessageType::CommandResult {
            let result = protocol::decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(result.command_id, id);
            return Ok((result.status, result.payload.to_vec()));
        }
    }
}

/// Credit the Character `amount` dust (one creature_kill GAIN, the chain's first entry).
/// MODIFY costs 250, above the base limit of 100; a fixture-only chain starts at limit 1000
/// (replica role skips the first-entry trigger, as `prey` seeds its fixtures).
async fn seed_dust(h: &Harness, amount: i64) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for sql in [
        "INSERT INTO game_character_forge_dust (character_id, balance, dust_limit) \
         SELECT character_id, 0, 100 FROM game_character_roots",
        "INSERT INTO game_character_forge_dust_entries (entry_id, character_id, kind, cause, \
            cause_occurrence_id, transaction_id, amount, lost_amount, balance_before, \
            balance_after, dust_limit_before, dust_limit_after) \
         SELECT '01020304-0506-7008-8000-0000000000e1', character_id, 'GAIN', 'creature_kill', \
            '01020304-0506-7008-8000-0000000000e2', '01020304-0506-7008-8000-0000000000e3', \
            $1, 0, 0, $1, 1000, 1000 FROM game_character_roots",
        "UPDATE game_character_forge_dust SET balance = $1, dust_limit = 1000, \
            last_entry_id = '01020304-0506-7008-8000-0000000000e1'",
    ] {
        sqlx::query(sql).bind(amount).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

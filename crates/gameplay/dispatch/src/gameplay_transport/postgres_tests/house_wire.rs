//! Real command bytes -> production connection/composed owner -> runtime-role PostgreSQL -> result.
#[path = "house_wire/bid.rs"]
mod bid;
#[path = "house_wire/opening.rs"]
mod opening;
#[path = "house_wire/runtime_gate.rs"]
mod runtime_gate;

use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::foundation::{MessageType, decode_wire_envelope};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
    serve_admitted,
};
use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of};
use oteryn_protocol_oteryn::house as wire;
use oteryn_protocol_oteryn::refusal_detail::{
    CAPABILITY_COMMAND_REFUSAL_DETAIL_V1, CAPABILITY_REFUSAL_DETAIL_V1, RefusalDetail,
    split_command_refusal_detail,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, encode_client_command,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
const HOUSE: &str = "oteryn:content.house.admiral_s_avenue_1";
fn scalar(out: &mut Vec<u8>, tag: u8, mut value: u64) {
    out.push(tag << 3);
    while value >= 128 {
        out.push(value as u8 | 128);
        value >>= 7;
    }
    out.push(value as u8);
}
fn bytes(out: &mut Vec<u8>, tag: u8, value: &[u8]) {
    out.push(tag << 3 | 2);
    let mut n = value.len();
    while n >= 128 {
        out.push(n as u8 | 128);
        n >>= 7;
    }
    out.push(n as u8);
    out.extend_from_slice(value);
}
fn intent(action: u8, payload: &[u8]) -> Vec<u8> {
    let mut b = Vec::new();
    bytes(&mut b, action, payload);
    let mut target = Vec::new();
    bytes(&mut target, 1, &id(42));
    bytes(&mut target, 2, HOUSE.as_bytes());
    bytes(&mut b, 8, &target);
    b
}
fn acl(subowners: bool, revision: u64, members: &[[u8; 16]]) -> Vec<u8> {
    let mut b = Vec::new();
    scalar(&mut b, 1, if subowners { 2 } else { 1 });
    scalar(&mut b, 2, revision);
    for member in members {
        bytes(&mut b, 3, member);
    }
    intent(4, &b)
}
fn query() -> Vec<u8> {
    query_for("oteryn:content.area.city.liberty_bay")
}
fn query_for(town: &str) -> Vec<u8> {
    let mut b = Vec::new();
    bytes(&mut b, 1, &id(42));
    bytes(&mut b, 2, town.as_bytes());
    b
}
/// Sends the session's next fresh CommandId and keeps the ended continuity.
async fn send(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    kind: u32,
    body: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let command = admitted.continuity.next_command_id;
    resend(owner, admitted, command, kind, body).await
}
/// SESSION-INGRESS-1: each connection resumes this GameSession's command stream, so the
/// ended high-water mark and server sequence carry into the next connection.
async fn resend(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    command: u64,
    kind: u32,
    body: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let before = *admitted;
    let frame = encode_client_command(
        before.continuity.connection_generation,
        &ClientCommandValue {
            command_id: command,
            command_type: kind,
            payload: body,
        },
    )
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    client
        .write_all(&(frame.len() as u32).to_be_bytes())
        .await?;
    client.write_all(&frame).await?;
    client.shutdown().await?;
    let end = serve_admitted(&mut server, before, owner, IDLE_LIVENESS).await;
    drop(server);
    let mut output = Vec::new();
    client.read_to_end(&mut output).await?;
    if let ConnectionEnd::AdmittedThenDisconnected(current)
    | ConnectionEnd::AdmittedThenClosed(current, _) = &end
    {
        *admitted = *current;
    }
    let mut c = 0;
    while c < output.len() {
        let n = u32::from_be_bytes(output[c..c + 4].try_into()?) as usize;
        let envelope = decode_wire_envelope(&output[c + 4..c + 4 + n]).map_err(debug)?;
        c += 4 + n;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(result.command_id, command);
            assert_eq!(
                admitted.continuity.next_command_id,
                before.continuity.next_command_id
                    + u64::from(command == before.continuity.next_command_id)
            );
            assert!(admitted.continuity.server_sequence > before.continuity.server_sequence);
            return Ok((result.status, result.payload.to_vec()));
        }
    }
    Err(format!("House result {command}/{kind} missing: {end:?}").into())
}
/// Reserves fresh IDs with reads up to `command` on a new session directory.
async fn reach(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    command: u64,
) -> TestResult {
    while admitted.continuity.next_command_id < command {
        assert_eq!(
            send(owner, admitted, 57, &query()).await?.0,
            CommandStatus::Accepted
        );
    }
    assert_eq!(admitted.continuity.next_command_id, command);
    Ok(())
}
/// Even a rejected command advances ingress: keep its continuity, restore the selection.
fn resume(admitted: &mut AdmittedSession, ended: AdmittedSession) {
    let selected = admitted.continuity.selected_capabilities;
    admitted.continuity = ended.continuity;
    admitted.continuity.selected_capabilities = selected;
}
#[test]
fn house_wire_postgres_real_dispatch_acl_notice_replay_reload_and_fences() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario().map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "house wire PG thread panicked")??;
    Ok(())
}
#[test]
fn house_acl_recovers_lost_ack_postgres() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario_with_fault(true))
}

fn scenario() -> TestResult {
    scenario_with_fault(false)
}

fn scenario_with_fault(lose_ack: bool) -> TestResult {
    run(async |admin| {
        reset();
        let h =
            Harness::create_with_admission_seed(admin, "house_wire_dispatch", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let world = super::house_wire_bundle::house_bundle(
            deps.admitted.world_id,
            deps.admitted.channel_id,
        )?;
        let cells = world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let mut owner = deps.owner(&h, &authority);
        owner.movement_cells = (&cells).into();
        deps.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let digest = owner
            .runtime
            .lock()
            .await
            .content_pin()
            .server_artifact_digest();
        sqlx::query("WITH property AS (INSERT INTO game_house_properties(world_id,house_key,kind,state,rent_gold,content_digest,owner_character_id,owner_account_id,acquisition_receipt_ref,paid_until) SELECT encode($1,'hex')::uuid,$2,'private_house',3,100,$4,character_id,account_id,game_character_uuid_v7(),statement_timestamp()+interval '30 days' FROM game_character_roots WHERE character_id=encode($3,'hex')::uuid RETURNING *), slot AS (INSERT INTO game_account_housing_slots(account_id,world_id,house_key) SELECT owner_account_id,world_id,house_key FROM property) INSERT INTO game_house_ownership(world_id,house_key,owner_character_id,ownership_revision,acquisition_receipt_ref) SELECT world_id,house_key,owner_character_id,ownership_generation,acquisition_receipt_ref FROM property")
            .bind(id(42).as_slice()).bind(HOUSE).bind(id(41).as_slice()).bind(digest.as_slice()).execute(&h.pool).await?;
        const GUILDHALL: &str = "oteryn:content.house.bamboo_fortress";
        let mut classification = h.pool.begin().await?;
        sqlx::query("INSERT INTO game_house_properties(world_id,house_key,kind,state,rent_gold,content_digest) VALUES(encode($1,'hex')::uuid,$2,'guildhall',1,100,$3)")
            .bind(id(42).as_slice()).bind(GUILDHALL).bind(digest.as_slice()).execute(&mut *classification).await?;
        sqlx::query("INSERT INTO game_house_ownership(world_id,house_key,owner_character_id,ownership_revision,acquisition_receipt_ref) VALUES(encode($1,'hex')::uuid,$2,NULL,1,encode($3,'hex')::uuid)")
            .bind(id(42).as_slice()).bind(GUILDHALL).bind(id(88).as_slice()).execute(&mut *classification).await?;
        classification.commit().await?;
        let (current, _) =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(deps.admitted.game_session_id)
                .await?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = item_fence_of(current);
        owner
            .runtime
            .lock()
            .await
            .bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                crate::foundation::CharacterLease::new(
                    crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                    2,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;

        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[6, 49])
                .ok_or("House selected")?;
        assert!(admitted.continuity.selected_capabilities.contains(49));
        let body = acl(false, 1, &[id(41)]);
        let ok = wire::encode_house_result(wire::HouseDisposition::Ok, 2);
        // deps.owner builds a fresh SessionCommands directory each time; later synthetic
        // connections start there from this continuity to reach the durable House receipts.
        let initial = admitted;
        assert_eq!(initial.continuity.next_command_id, 1);
        let owned: bool = sqlx::query_scalar(
            "SELECT p.state=3 AND p.content_digest=$3 AND
                    game_house_effective_owner(p.world_id,p.house_key)=encode($4,'hex')::uuid
             FROM game_house_properties p WHERE p.world_id=encode($1,'hex')::uuid AND p.house_key=$2",
        )
        .bind(id(42).as_slice())
        .bind(HOUSE)
        .bind(digest.as_slice())
        .bind(id(41).as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert!(
            owned,
            "the fixture must reproduce S7's settled, served owner"
        );
        super::journal_inventory::runtime_role(&h.root).await?;
        let owned: bool = sqlx::query_scalar(
            "SELECT p.state=3 AND p.content_digest=$3 AND
                    game_house_effective_owner(p.world_id,p.house_key)=encode($4,'hex')::uuid
             FROM game_house_properties p WHERE p.world_id=encode($1,'hex')::uuid AND p.house_key=$2",
        )
        .bind(id(42).as_slice())
        .bind(HOUSE)
        .bind(digest.as_slice())
        .bind(id(41).as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert!(
            owned,
            "the fixture must reproduce S7's settled, served owner"
        );
        super::journal_inventory::runtime_role(&h.root).await?;
        if lose_ack {
            let payload = super::guild_wire_fixtures::lost_ack(
                &owner,
                admitted,
                56,
                &body,
                &h.pool,
                "game_house_management_receipts",
            )
            .await?;
            assert_eq!(payload, ok);
            let rows: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_house_management_receipts")
                    .fetch_one(&h.pool)
                    .await?;
            assert_eq!(rows, 1);
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        assert_eq!(
            send(&owner, &mut admitted, 56, &body).await?,
            (CommandStatus::Accepted, ok.clone())
        );
        // A reconnect before acknowledgement replays the retained result.
        assert_eq!(
            resend(&owner, &mut admitted, 1, 56, &body).await?,
            (CommandStatus::DuplicateReplay, ok.clone())
        );
        // FND-02 §13.4: replacement bytes under a reserved ID are not a new House intent.
        assert_eq!(
            resend(&owner, &mut admitted, 1, 56, &acl(false, 1, &[])).await?,
            (CommandStatus::DuplicateReplay, ok.clone())
        );
        let row:(String,i64)=sqlx::query_as("SELECT acl_revision::text,(SELECT count(*) FROM game_house_acl_entries WHERE house_key=$1 AND list_key='guest') FROM game_house_properties WHERE house_key=$1").bind(HOUSE).fetch_one(&h.pool).await?;
        assert_eq!(row, ("2".into(), 1));
        assert_eq!(
            send(&owner, &mut admitted, 56, &body).await?.1,
            wire::encode_house_result(wire::HouseDisposition::Conflict, 0)
        );
        let house_scope =
            crate::durability::house_scope_handoff::HouseId::new(deps.admitted.world_id, HOUSE)
                .ok_or("House")?
                .runtime_scope()?;
        let access_changes = owner.states.house_access.count(house_scope);
        assert_eq!(
            send(&owner, &mut admitted, 56, &acl(false, 2, &[]))
                .await?
                .1,
            wire::encode_house_result(wire::HouseDisposition::Ok, 3)
        );
        assert_eq!(
            owner.states.house_access.count(house_scope),
            access_changes + 1,
            "a committed guest list marks the House for its residents"
        );
        assert_eq!(
            send(&owner, &mut admitted, 56, &acl(true, 3, &[id(41)]))
                .await?
                .1,
            wire::encode_house_result(wire::HouseDisposition::Ok, 4)
        );
        // Unknown Character and cross-World inputs refuse before any durable effect.
        assert_eq!(
            send(&owner, &mut admitted, 56, &acl(false, 4, &[id(99)]))
                .await?
                .1,
            wire::encode_house_result(wire::HouseDisposition::Rejected, 0)
        );
        let mut foreign = body.clone();
        let at = foreign
            .windows(16)
            .position(|w| w == id(42))
            .ok_or("World field")?;
        foreign[at + 15] ^= 1;
        assert_eq!(
            send(&owner, &mut admitted, 56, &foreign).await?.1,
            wire::encode_house_result(wire::HouseDisposition::Rejected, 0)
        );
        // Two days from the durable clock, plus replay and a range refusal.
        let now: i64 =
            sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint")
                .fetch_one(&h.pool)
                .await?;
        let due = u64::try_from(now)? + 2 * 86_400_000;
        let mut date = Vec::new();
        scalar(&mut date, 1, due);
        let notice = intent(2, &date);
        let notice_command = admitted.continuity.next_command_id;
        assert_eq!(notice_command, 7);
        assert_eq!(
            send(&owner, &mut admitted, 56, &notice).await?,
            (
                CommandStatus::Accepted,
                wire::encode_house_result(wire::HouseDisposition::Ok, 1)
            )
        );
        assert_eq!(
            resend(&owner, &mut admitted, notice_command, 56, &notice).await?,
            (
                CommandStatus::DuplicateReplay,
                wire::encode_house_result(wire::HouseDisposition::Ok, 1)
            )
        );
        let persisted: Option<i64> = sqlx::query_scalar(
            "SELECT due_at_unix_ms FROM game_house_move_out_notices WHERE house_key=$1",
        )
        .bind(HOUSE)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(persisted, Some(i64::try_from(due)?));
        // Here ingress has no retained result, so changed input under command 1 reaches the
        // native House receipt conflict check.
        let fresh = deps.owner(&h, &authority);
        let mut conflict = initial;
        assert_eq!(
            send(&fresh, &mut conflict, 56, &acl(false, 1, &[]))
                .await?
                .1,
            wire::encode_house_result(wire::HouseDisposition::Conflict, 0)
        );
        drop(fresh);
        // A new composed runtime owner reads the durable notice (no cached management state).
        let mut restarted = deps.owner(&h, &authority);
        restarted.movement_cells = (&cells).into();
        let mut admitted = initial;
        reach(&restarted, &mut admitted, 8).await?;
        let page = send(&restarted, &mut admitted, 57, &query()).await?.1;
        assert!(page.windows(HOUSE.len()).any(|w| w == HOUSE.as_bytes()));
        let cancel_command = admitted.continuity.next_command_id;
        assert_eq!(cancel_command, 9);
        assert_eq!(
            send(&restarted, &mut admitted, 56, &intent(3, &[]))
                .await?
                .1,
            wire::encode_house_result(wire::HouseDisposition::Ok, 2)
        );
        let persisted: Option<i64> = sqlx::query_scalar(
            "SELECT due_at_unix_ms FROM game_house_move_out_notices WHERE house_key=$1",
        )
        .bind(HOUSE)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(persisted, None);
        let mut old = admitted;
        old.continuity.selected_capabilities = SelectedCapabilities::NONE;
        assert_eq!(
            send(&restarted, &mut old, 56, &body).await?,
            (CommandStatus::Rejected, vec![])
        );
        resume(&mut admitted, old);
        let mut stale = admitted;
        let generation = crate::foundation::ConnectionGeneration::new(2).map_err(debug)?;
        stale.item_fence =
            stale.item_fence.map(
                |f| crate::durability::item_transfer::CurrentCharacterItemFence {
                    connection_generation: generation,
                    ..f
                },
            );
        // Direct authority call: an ID the wire stream never reaches in this scenario.
        let stale_result = owner
            .house_intent(
                deps.actor,
                crate::gameplay_transport::connection::UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: 1_000,
                    item_fence: stale.item_fence,
                },
                wire::decode_house_intent(&acl(false, 4, &[])).map_err(debug)?,
                &[],
            )
            .await;
        assert_eq!(
            stale_result,
            Some(wire::encode_house_result(
                wire::HouseDisposition::Rejected,
                0
            ))
        );
        let mut position = Vec::new();
        scalar(&mut position, 1, 6);
        scalar(&mut position, 2, 0);
        scalar(&mut position, 3, 14);
        let mut door = Vec::new();
        bytes(&mut door, 1, &position);
        scalar(&mut door, 2, 4);
        let owner_name: String = sqlx::query_scalar(
            "SELECT name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(id(41).as_slice())
        .fetch_one(&h.pool)
        .await?;
        let mut named = intent(5, &door);
        bytes(&mut named, 9, owner_name.to_ascii_lowercase().as_bytes());
        let access_changes = restarted.states.house_access.count(house_scope);
        assert_eq!(
            send(&restarted, &mut admitted, 56, &named).await?.1,
            wire::encode_house_result(wire::HouseDisposition::Ok, 5)
        );
        assert_eq!(
            restarted.states.house_access.count(house_scope),
            access_changes,
            "a door list moves nobody out"
        );
        let members:i64=sqlx::query_scalar("SELECT count(*) FROM game_house_acl_entries WHERE house_key=$1 AND list_key='door:6:0:-7'").bind(HOUSE).fetch_one(&h.pool).await?;
        assert_eq!(members, 1);
        for (selector, members) in [
            (wire::HouseAclSelector::Guest, vec![]),
            (wire::HouseAclSelector::Subowner, vec![id(41)]),
            (
                wire::HouseAclSelector::Door {
                    x: 6,
                    y: 0,
                    floor: 7,
                },
                vec![id(41)],
            ),
        ] {
            let read = wire::HouseAclRead {
                house: HOUSE.into(),
                selector,
            };
            let payload = wire::encode_house_acl_read_query(
                id(42),
                "oteryn:content.area.city.liberty_bay",
                &read,
            )
            .map_err(debug)?;
            let mut payload = payload;
            let member_names = if matches!(selector, wire::HouseAclSelector::Door { .. }) {
                scalar(&mut payload, 4, 1);
                vec![owner_name.clone()]
            } else {
                Vec::new()
            };
            let (status, response) = send(&restarted, &mut admitted, 57, &payload).await?;
            assert_eq!(status, CommandStatus::Accepted);
            assert_eq!(
                wire::decode_house_acl_snapshot(&response).map_err(debug)?,
                wire::HouseAclSnapshot {
                    member_names,
                    revision: 5,
                    members,
                    guild_selectors: None,
                }
            );
            let wrong_world = wire::encode_house_acl_read_query(
                id(99),
                "oteryn:content.area.city.liberty_bay",
                &read,
            )
            .map_err(debug)?;
            assert_eq!(
                send(&restarted, &mut admitted, 57, &wrong_world).await?.1,
                wire::encode_house_result(wire::HouseDisposition::Rejected, 0)
            );
        }
        let mut old = admitted;
        old.continuity.selected_capabilities = SelectedCapabilities::NONE;
        assert_eq!(
            send(&restarted, &mut old, 57, &query()).await?,
            (CommandStatus::Rejected, vec![])
        );
        resume(&mut admitted, old);
        let mut invalid_date = Vec::new();
        scalar(&mut invalid_date, 1, 0);
        assert_eq!(
            send(&restarted, &mut admitted, 56, &intent(2, &invalid_date))
                .await?
                .1,
            wire::encode_house_result(wire::HouseDisposition::Rejected, 0)
        );
        let mut wrong_position = Vec::new();
        scalar(&mut wrong_position, 1, 7);
        scalar(&mut wrong_position, 2, 0);
        scalar(&mut wrong_position, 3, 13);
        let mut wrong_door = Vec::new();
        bytes(&mut wrong_door, 1, &wrong_position);
        scalar(&mut wrong_door, 2, 0);
        assert_eq!(
            send(&restarted, &mut admitted, 56, &intent(5, &wrong_door))
                .await?
                .1,
            wire::encode_house_result(wire::HouseDisposition::Rejected, 0)
        );
        let revision: String = sqlx::query_scalar(
            "SELECT acl_revision::text FROM game_house_properties WHERE house_key=$1",
        )
        .bind(HOUSE)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(revision, "5");
        assert_eq!(
            send(&restarted, &mut admitted, 56, &intent(3, &[]))
                .await?
                .1,
            wire::encode_house_result(wire::HouseDisposition::Rejected, 0)
        );
        let legacy = admitted.continuity.selected_capabilities;
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[
                6,
                49,
                CAPABILITY_REFUSAL_DETAIL_V1,
                CAPABILITY_COMMAND_REFUSAL_DETAIL_V1,
            ],
        )
        .ok_or("House refusal selection")?;
        assert!(
            admitted
                .continuity
                .selected_capabilities
                .contains(CAPABILITY_COMMAND_REFUSAL_DETAIL_V1)
        );
        for (body, expected) in [
            (intent(3, &[]), RefusalDetail::NoCancellableNotice),
            (Vec::new(), RefusalDetail::InvalidRequest),
            (acl(false, 5, &[id(99)]), RefusalDetail::InvalidRequest),
        ] {
            let next = admitted.continuity.next_command_id;
            let (status, detailed) = send(&restarted, &mut admitted, 56, &body).await?;
            assert_eq!(status, CommandStatus::Accepted);
            let (legacy_body, reason) = split_command_refusal_detail(&detailed).map_err(debug)?;
            assert_eq!(
                legacy_body,
                wire::encode_house_result(wire::HouseDisposition::Rejected, 0)
            );
            assert_eq!(reason, Some(expected));
            assert_eq!(
                resend(&restarted, &mut admitted, next, 56, &body).await?,
                (CommandStatus::DuplicateReplay, detailed)
            );
        }
        assert_eq!(
            send(&restarted, &mut admitted, 56, &acl(false, 4, &[])).await?,
            (
                CommandStatus::Accepted,
                wire::encode_house_result(wire::HouseDisposition::Conflict, 0)
            ),
        );
        let detailed = admitted.continuity.selected_capabilities;
        admitted.continuity.selected_capabilities = legacy;
        // A later global revision never changes an already committed command's result:
        // a new directory replays the durable receipts for commands 1 and 9.
        let replayed = deps.owner(&h, &authority);
        let mut replay = initial;
        replay.continuity.selected_capabilities = detailed;
        assert_eq!(
            send(&replayed, &mut replay, 56, &body).await?,
            (CommandStatus::Accepted, ok)
        );
        replay.continuity.selected_capabilities = legacy;
        reach(&replayed, &mut replay, cancel_command).await?;
        assert_eq!(
            send(&replayed, &mut replay, 56, &intent(3, &[])).await?.1,
            wire::encode_house_result(wire::HouseDisposition::Ok, 2)
        );
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_house_management_receipts")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(count, 6);
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[6, 40, 49, 99])
                .ok_or("Guildhall classification capability")?;
        let guildhall_page = send(
            &restarted,
            &mut admitted,
            57,
            &query_for("oteryn:content.area.city.port_hope"),
        )
        .await?
        .1;
        assert!(
            guildhall_page
                .windows(GUILDHALL.len())
                .any(|w| w == GUILDHALL.as_bytes())
        );
        // Field 11 carries the qualified Guildhall class (enum value 3).
        assert!(guildhall_page.windows(2).any(|field| field == [88, 3]));
        let generation = initial.continuity.connection_generation.to_string();
        let bound_receipts: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_house_management_receipts WHERE connection_generation=$1::text::numeric",
        )
        .bind(generation)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(bound_receipts, count);
        verify_guild_acl(&h, &restarted, &mut admitted).await?;
        drop(replayed);
        drop(restarted);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

// Both principals pass through command ingress and the canonical House grant reader.
async fn verify_guild_acl(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_guilds(guild_id,world_id,name,state,formation_deadline,revision,created_at) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'House Guild',2,9999999999999,1,1)")
        .bind(id(90).as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_guild_ranks(guild_id,level,name) VALUES(encode($1,'hex')::uuid,1,'Leader'),(encode($1,'hex')::uuid,2,'Member')")
        .bind(id(90).as_slice()).execute(&mut *tx).await?;
    let actor = id(91);
    sqlx::query("INSERT INTO game_character_roots(character_id,account_id,world_id,name,lifecycle,character_revision,profile_revision,ruleset_revision,content_revision,starter_template_revision) SELECT encode($1,'hex')::uuid,account_id,world_id,'House Member',lifecycle,character_revision,profile_revision,ruleset_revision,content_revision,starter_template_revision FROM game_character_roots WHERE character_id=encode($2,'hex')::uuid")
        .bind(actor.as_slice()).bind(id(41).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_guild_members(character_id,guild_id,rank_level,joined_at) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,2,1)")
        .bind(actor.as_slice()).bind(id(90).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    verify_guild_rank_write_fence(h).await?;

    let name: String = sqlx::query_scalar(
        "SELECT name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(actor.as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(name, "House Member");

    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[6, 49, 515])
            .ok_or("House guild ACL capability")?;
    for (revision, rule, expected_role) in [
        (5, "@House Guild", Some("GUEST")),
        (6, "Leader@House Guild", None),
        (7, "Member@House Guild", Some("GUEST")),
    ] {
        let mut replacement = Vec::new();
        scalar(&mut replacement, 1, 1);
        scalar(&mut replacement, 2, revision);
        bytes(&mut replacement, 3, rule.as_bytes());
        assert_eq!(
            send(owner, admitted, 6252, &intent(4, &replacement)).await?,
            (
                CommandStatus::Accepted,
                wire::encode_house_result(wire::HouseDisposition::Ok, revision + 1)
            )
        );
        assert_eq!(guild_house_role(h, actor).await?.as_deref(), expected_role);
    }

    let mut position = Vec::new();
    scalar(&mut position, 1, 6);
    scalar(&mut position, 2, 0);
    scalar(&mut position, 3, 14);
    let mut door = Vec::new();
    bytes(&mut door, 1, &position);
    scalar(&mut door, 2, 8);
    let mut selectors = Vec::new();
    bytes(&mut selectors, 1, b"Member@House Guild");
    bytes(&mut door, 4, &selectors);
    assert_eq!(
        send(owner, admitted, 56, &intent(5, &door)).await?,
        (
            CommandStatus::Accepted,
            wire::encode_house_result(wire::HouseDisposition::Ok, 9)
        )
    );
    assert_eq!(guild_house_lists(h, actor).await?, ["door:6:0:-7", "guest"]);

    let query = wire::encode_house_acl_read_query(
        id(42),
        "oteryn:content.area.city.liberty_bay",
        &wire::HouseAclRead {
            house: HOUSE.into(),
            selector: wire::HouseAclSelector::Guest,
        },
    )
    .map_err(debug)?;
    assert_eq!(
        send(owner, admitted, 57, &query).await?,
        (CommandStatus::Accepted, vec![8, 1, 16, 9, 42, 0])
    );
    let snapshot_cap = wire::CAPABILITY_HOUSE_GUILD_ACL_SNAPSHOT_V1;
    let offers = owner.offered_capabilities();
    let without_guild_acl =
        SelectedCapabilities::select(offers, &[6, 49, snapshot_cap]).ok_or("House selection")?;
    assert!(!without_guild_acl.contains(snapshot_cap));
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(offers, &[6, 49, 515, snapshot_cap])
            .ok_or("House guild selectors capability")?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(snapshot_cap)
    );
    let mut expected = wire::encode_house_result(wire::HouseDisposition::Ok, 9);
    let mut nested = Vec::new();
    bytes(&mut nested, 1, b"Member@House Guild");
    let mut snapshot = Vec::new();
    bytes(&mut snapshot, 2, &nested);
    bytes(&mut expected, 5, &snapshot);
    let read_command = admitted.continuity.next_command_id;
    assert_eq!(
        send(owner, admitted, 57, &query).await?,
        (CommandStatus::Accepted, expected.clone())
    );
    // A retained House query reply carries the ACL read under the permission of
    // that moment. A duplicate of the same ordinal must not hand it out again
    // without a fresh permission check, e.g. after the reader lost its role.
    let (status, replayed) = resend(owner, admitted, read_command, 57, &query).await?;
    assert_eq!(status, CommandStatus::DuplicateReplay);
    assert_ne!(replayed, expected);
    assert!(
        !replayed
            .windows(b"Member@House Guild".len())
            .any(|window| window == b"Member@House Guild"),
        "a duplicate House query must not replay the retained ACL"
    );
    verify_guild_acl_write_fence(h, admitted).await?;

    let mut tx = h.pool.begin().await?;
    // Administrative fixture edits reproduce a rename and a replacement at
    // the same rank level without involving a second guild transport session.
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_guild_ranks SET name='Veteran' WHERE guild_id=encode($1,'hex')::uuid AND level=2")
        .bind(id(90).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    assert_eq!(guild_house_role(h, actor).await?.as_deref(), Some("GUEST"));
    assert_eq!(guild_house_lists(h, actor).await?, ["door:6:0:-7", "guest"]);

    let guest = guild_snapshot(owner, admitted, wire::HouseAclSelector::Guest).await?;
    let rules = guest
        .guild_selectors
        .as_deref()
        .ok_or("missing guest selectors")?;
    assert_eq!(rules, ["Veteran@House Guild"]);
    let rules = rules.iter().map(String::as_str).collect::<Vec<_>>();
    let body = wire::encode_house_guild_acl(id(42), HOUSE, false, guest.revision, &rules)
        .map_err(debug)?;
    assert_eq!(
        send(owner, admitted, 6252, &body).await?,
        (
            CommandStatus::Accepted,
            wire::encode_house_result(wire::HouseDisposition::Ok, guest.revision + 1)
        )
    );

    let door_selector = wire::HouseAclSelector::Door {
        x: 6,
        y: 0,
        floor: 7,
    };
    let snapshot = guild_snapshot(owner, admitted, door_selector).await?;
    let rules = snapshot.guild_selectors.ok_or("missing door selectors")?;
    assert_eq!(rules, ["Veteran@House Guild"]);
    let mut door = Vec::new();
    bytes(&mut door, 1, &position);
    scalar(&mut door, 2, snapshot.revision);
    for member in &snapshot.members {
        bytes(&mut door, 3, member);
    }
    let mut selectors = Vec::new();
    for rule in rules {
        bytes(&mut selectors, 1, rule.as_bytes());
    }
    bytes(&mut door, 4, &selectors);
    assert_eq!(
        send(owner, admitted, 56, &intent(5, &door)).await?,
        (
            CommandStatus::Accepted,
            wire::encode_house_result(wire::HouseDisposition::Ok, snapshot.revision + 1)
        )
    );
    assert_eq!(guild_house_lists(h, actor).await?, ["door:6:0:-7", "guest"]);

    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM game_guild_ranks WHERE guild_id=encode($1,'hex')::uuid AND level=2")
        .bind(id(90).as_slice())
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_guild_ranks(guild_id,level,name) VALUES(encode($1,'hex')::uuid,2,'Veteran')")
        .bind(id(90).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    assert_eq!(guild_house_role(h, actor).await?, None);
    assert!(guild_house_lists(h, actor).await?.is_empty());
    for selector in [wire::HouseAclSelector::Guest, door_selector] {
        assert_eq!(
            guild_snapshot(owner, admitted, selector)
                .await?
                .guild_selectors,
            Some(vec![])
        );
    }

    let subowner = guild_snapshot(owner, admitted, wire::HouseAclSelector::Subowner).await?;
    let body =
        wire::encode_house_guild_acl(id(42), HOUSE, true, subowner.revision, &["@House Guild"])
            .map_err(debug)?;
    assert_eq!(
        send(owner, admitted, 6252, &body).await?,
        (
            CommandStatus::Accepted,
            wire::encode_house_result(wire::HouseDisposition::Ok, subowner.revision + 1)
        )
    );
    let snapshot = guild_snapshot(owner, admitted, wire::HouseAclSelector::Subowner).await?;
    assert_eq!(snapshot.members, vec![id(41)]);
    assert_eq!(
        snapshot.guild_selectors,
        Some(vec!["@House Guild".to_owned()])
    );
    assert_eq!(
        guild_house_role(h, actor).await?.as_deref(),
        Some("SUBOWNER")
    );
    for (offset, lines, role) in [
        (0, ["!House M?mber", "House *"], None),
        (1, ["house *", "!House Member"], Some("SUBOWNER")),
    ] {
        let mut replacement = Vec::new();
        scalar(&mut replacement, 1, 2);
        scalar(&mut replacement, 2, snapshot.revision + offset);
        for line in lines {
            bytes(&mut replacement, 3, line.as_bytes());
        }
        scalar(&mut replacement, 4, 1);
        assert_eq!(
            send(owner, admitted, 6252, &intent(4, &replacement)).await?,
            (
                CommandStatus::Accepted,
                wire::encode_house_result(
                    wire::HouseDisposition::Ok,
                    snapshot.revision + offset + 1
                )
            )
        );
        assert_eq!(guild_house_role(h, actor).await?.as_deref(), role);
        let query = wire::encode_house_acl_rules_query(
            id(42),
            "oteryn:content.area.city.liberty_bay",
            &wire::HouseAclRead {
                house: HOUSE.into(),
                selector: wire::HouseAclSelector::Subowner,
            },
        )
        .map_err(debug)?;
        let (status, payload) = send(owner, admitted, 57, &query).await?;
        assert_eq!(status, CommandStatus::Accepted);
        let (read, rules) = wire::decode_house_acl_rules_snapshot(&payload).map_err(debug)?;
        assert_eq!(read.revision, snapshot.revision + offset + 1);
        assert!(rules.ordered);
        assert_eq!(rules.lines, lines);
    }
    let legacy = guild_snapshot(owner, admitted, wire::HouseAclSelector::Subowner).await?;
    assert_eq!(legacy.guild_selectors, Some(vec![]));
    let query = wire::encode_house_acl_rules_query(
        id(42),
        "oteryn:content.area.city.liberty_bay",
        &wire::HouseAclRead {
            house: HOUSE.into(),
            selector: wire::HouseAclSelector::Subowner,
        },
    )
    .map_err(debug)?;
    let before = send(owner, admitted, 57, &query).await?;
    let legacy_save =
        wire::encode_house_guild_acl(id(42), HOUSE, true, legacy.revision, &["@House Guild"])
            .map_err(debug)?;
    assert_eq!(
        send(owner, admitted, 6252, &legacy_save).await?,
        (
            CommandStatus::Accepted,
            wire::encode_house_result(wire::HouseDisposition::Conflict, 0)
        )
    );
    assert_eq!(send(owner, admitted, 57, &query).await?, before);
    assert_eq!(
        guild_house_role(h, actor).await?.as_deref(),
        Some("SUBOWNER")
    );
    verify_ordered_acl(h, owner, admitted, actor).await?;
    eprintln!("HOUSE_GUILD_ACL_SNAPSHOT_POSTGRES_EXECUTED");
    Ok(())
}

#[test]
fn legacy_acl_save_after_ordered_acl_move_out_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::item_look_fixtures::large_stack(|| {
        run(async |admin| {
            reset();
            let h = Harness::create_with_admission_seed(admin, "house_acl_move_out", true, false)
                .await?;
            h.run_clean(legacy_acl_after_move_out).await
        })
    })
}

async fn legacy_acl_after_move_out(h: &Harness) -> TestResult {
    use crate::durability::{fresh_admission::FreshAdmissionStore, guild_chat_fixture as history};

    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    // The House guild ACL capability is offered only on a bundle map.
    let world =
        super::house_wire_bundle::house_bundle(deps.admitted.world_id, deps.admitted.channel_id)?;
    let cells = world
        .movement_cells(deps.room.movement_cells())
        .map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.movement_cells = (&cells).into();
    super::initialize_positioned_actor_with_lease(&owner, &deps).await?;
    let mut seller = deps.admitted;
    seller.first_entry = FirstEntryOutcome::Positioned;
    seller.item_fence = item_fence_of(
        FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(seller.game_session_id)
            .await?
            .0,
    );
    seller.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[6, 49, 515])
            .ok_or("House guild ACL capability")?;
    let digest = owner
        .runtime
        .lock()
        .await
        .content_pin()
        .server_artifact_digest();
    sqlx::query(
        "WITH property AS (
            INSERT INTO game_house_properties(world_id,house_key,kind,state,rent_gold,content_digest,
                owner_character_id,owner_account_id,acquisition_receipt_ref,paid_until)
            SELECT world_id,$1,'private_house',3,100,$2,character_id,account_id,
                game_character_uuid_v7(),statement_timestamp()+interval '30 days'
            FROM game_character_roots WHERE character_id=encode($3,'hex')::uuid RETURNING *
         ), slot AS (
            INSERT INTO game_account_housing_slots(account_id,world_id,house_key)
            SELECT owner_account_id,world_id,house_key FROM property
         )
         INSERT INTO game_house_ownership(world_id,house_key,owner_character_id,ownership_revision,acquisition_receipt_ref)
         SELECT world_id,house_key,owner_character_id,ownership_generation,acquisition_receipt_ref FROM property",
    )
    .bind(HOUSE)
    .bind(digest.as_slice())
    .bind(id(41).as_slice())
    .execute(&h.pool)
    .await?;
    let mut ordered = Vec::new();
    scalar(&mut ordered, 1, 1);
    scalar(&mut ordered, 2, 1);
    bytes(&mut ordered, 3, b"House *");
    scalar(&mut ordered, 4, 1);
    assert_eq!(
        send(&owner, &mut seller, 6252, &intent(4, &ordered)).await?,
        (
            CommandStatus::Accepted,
            wire::encode_house_result(wire::HouseDisposition::Ok, 2)
        )
    );

    // Seed an empty, drained disposition and its release audit in the release transaction.
    let mut tx = h.pool.begin().await?;
    let operation: String = sqlx::query_scalar(
        "WITH clock AS (SELECT floor(extract(epoch FROM statement_timestamp())*1000)::bigint AS ms)
         INSERT INTO game_house_dispositions(world_id,house_key,owner_character_id,ownership_revision,
            state,noticed_at,due_at,frozen_at,drained_at,census_count,census_digest)
         SELECT world_id,house_key,owner_character_id,ownership_generation,
            3,ms-86400000,ms,ms,ms,0,sha256(''::bytea)
         FROM game_house_properties CROSS JOIN clock WHERE house_key=$1
         RETURNING operation_id::text",
    )
    .bind(HOUSE)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_house_disposition_audit_outbox(event_id,operation_id,envelope,occurred_at,expires_at,envelope_sha256)
         SELECT game_character_uuid_v7(),operation_id,decode('01','hex'),drained_at,
            drained_at+2592000000,sha256(decode('01','hex'))
         FROM game_house_dispositions WHERE operation_id=$1::text::uuid",
    )
    .bind(&operation)
    .execute(&mut *tx)
    .await?;
    let released: bool = sqlx::query_scalar("SELECT game_house_move_out_release($1::text::uuid)")
        .bind(&operation)
        .fetch_one(&mut *tx)
        .await?;
    assert!(released);
    tx.commit().await?;

    let buyer_id = history::sid(90, 1);
    history::historical_character(
        &h.pool,
        90,
        crate::domain::CharacterId::from_bytes(buyer_id).map_err(debug)?,
        history::sid(90, 2),
        id(42),
        "House Buyer",
    )
    .await?;
    let buyer_fence =
        history::historical_session(&h.pool, 90, super::fixture::fence(1)?.item_fence()).await?;
    // The historical session starts reconnectable. Seed the buyer's active holder
    // before exercising the normal ACL authority checks.
    let mut session_seed = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *session_seed)
        .await?;
    sqlx::query(
        "UPDATE game_durability_reconnect_sessions SET session_state=2
         WHERE game_session_id=encode($1,'hex')::uuid",
    )
    .bind(buyer_fence.game_session_id.as_bytes().as_slice())
    .execute(&mut *session_seed)
    .await?;
    session_seed.commit().await?;
    // Install the buyer's acquisition on the vacant property and keep its anchor and slot in sync.
    sqlx::query(
        "WITH property AS (
            UPDATE game_house_properties p SET state=3,owner_character_id=b.character_id,
                owner_account_id=b.account_id,ownership_generation=p.ownership_generation+1,
                revision=p.revision+1,acquisition_receipt_ref=game_character_uuid_v7(),
                paid_until=statement_timestamp()+interval '30 days'
            FROM game_character_roots b WHERE p.house_key=$1 AND p.state=1
                AND b.character_id=encode($2,'hex')::uuid RETURNING p.*
         ), slot AS (
            INSERT INTO game_account_housing_slots(account_id,world_id,house_key)
            SELECT owner_account_id,world_id,house_key FROM property
         )
         UPDATE game_house_ownership a SET owner_character_id=p.owner_character_id,
            ownership_revision=p.ownership_generation,acquisition_receipt_ref=p.acquisition_receipt_ref
         FROM property p WHERE (a.world_id,a.house_key)=(p.world_id,p.house_key)",
    )
    .bind(HOUSE)
    .bind(buyer_id.as_slice())
    .execute(&h.pool)
    .await?;
    let stale: (String, String, bool) = sqlx::query_as(
        "SELECT a.ownership_generation::text,p.ownership_generation::text,a.ordered_rules
         FROM game_house_acl_guild_ranks a JOIN game_house_properties p USING(world_id,house_key)
         WHERE a.house_key=$1 AND a.list_key='guest'",
    )
    .bind(HOUSE)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(stale, ("1".into(), "3".into(), true));

    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime
            .reserve_fresh_session(buyer_fence.game_session_id)
            .map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        actor
    };
    super::bind_admitted_lease(&deps.runtime, actor, buyer_fence).await?;
    deps.initialize_player(&owner, actor, buyer_fence.game_session_id)
        .await;
    let mut buyer = AdmittedSession {
        game_session_id: buyer_fence.game_session_id,
        runtime_actor: Some(actor),
        item_fence: Some(buyer_fence),
        controller: None,
        ..seller
    };
    buyer.continuity.next_command_id = 1;
    // Only the read carries the guild selectors capability; the legacy save below does not.
    let without_snapshot = buyer.continuity.selected_capabilities;
    buyer.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[6, 49, 515, wire::CAPABILITY_HOUSE_GUILD_ACL_SNAPSHOT_V1],
    )
    .ok_or("House guild selectors capability")?;
    let snapshot = guild_snapshot(&owner, &mut buyer, wire::HouseAclSelector::Guest).await?;
    assert_eq!(snapshot.revision, 3);
    assert_eq!(snapshot.guild_selectors, Some(vec![]));
    buyer.continuity.selected_capabilities = without_snapshot;
    let legacy = wire::encode_house_guild_acl(id(42), HOUSE, false, snapshot.revision, &[])
        .map_err(debug)?;
    assert_eq!(
        send(&owner, &mut buyer, 6252, &legacy).await?,
        (
            CommandStatus::Accepted,
            wire::encode_house_result(wire::HouseDisposition::Ok, 4)
        )
    );
    Ok(())
}

/// Ordered Global access rules: the first matching line decides, `!` denies, `#` lines are
/// comments, `?`/`*` are the only wildcards and the list keeps its 100-line, 1999-character
/// and single-line bounds.
async fn verify_ordered_acl(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    actor: [u8; 16],
) -> TestResult {
    let (mut revision, _, _) =
        read_acl_rules(owner, admitted, wire::HouseAclSelector::Subowner).await?;
    // Clear the subowner list so the guest list alone decides the role below.
    assert_eq!(
        send(
            owner,
            admitted,
            6252,
            &textual_acl(2, revision, &["# none"])
        )
        .await?,
        (
            CommandStatus::Accepted,
            wire::encode_house_result(wire::HouseDisposition::Ok, revision + 1)
        )
    );
    revision += 1;
    assert_eq!(guild_house_role(h, actor).await?, None);
    let comment = format!("#{}", "a".repeat(1998));
    let overlong = format!("{comment}a");
    let too_many = vec!["#"; 101];
    let max_lines = vec!["#"; 100];
    let cases: &[(&[&str], Option<&str>, bool)] = &[
        (&["# ignored", "!House Member", "House M*"], None, true),
        (&["ho?se m*b?r", "!House Member"], Some("GUEST"), true),
        (&["House Member?"], None, true),
        (&["House Member*"], Some("GUEST"), true),
        (&["House", "%", "House Membe_"], None, true),
        (&["House Member"], Some("GUEST"), true),
        (&["*", "!House Member"], Some("GUEST"), true),
        (&["!House Member", "*@House Guild"], None, true),
        (&["*@House Guild", "!House Member"], Some("GUEST"), true),
        (&["Veteran@House Guild"], Some("GUEST"), true),
        (&max_lines, None, true),
        (&too_many, None, false),
        (&[&overlong], None, false),
        (&[&comment, "#"], None, false),
        (&["# embedded\nLF"], None, false),
        (&["# embedded\rCR"], None, false),
        (&["# embedded\0NUL"], None, false),
        (&[&comment], None, true),
        (&[""], None, true),
    ];
    for &(lines, role, accepted) in cases {
        let (status, reply) = send(owner, admitted, 6252, &textual_acl(1, revision, lines)).await?;
        if accepted {
            assert_eq!(
                (status, reply),
                (
                    CommandStatus::Accepted,
                    wire::encode_house_result(wire::HouseDisposition::Ok, revision + 1)
                ),
                "House list {lines:?}"
            );
            revision += 1;
            assert_eq!(
                read_acl_rules(owner, admitted, wire::HouseAclSelector::Guest).await?,
                (
                    revision,
                    lines.iter().map(|line| (*line).to_owned()).collect(),
                    true
                )
            );
        } else {
            assert_ne!(
                reply,
                wire::encode_house_result(wire::HouseDisposition::Ok, revision + 1),
                "House list {lines:?}"
            );
        }
        assert_eq!(
            guild_house_role(h, actor).await?.as_deref(),
            role,
            "House list {lines:?}"
        );
    }
    assert_eq!(
        send(
            owner,
            admitted,
            6252,
            &textual_acl(2, revision, &["House M*"])
        )
        .await?
        .1,
        wire::encode_house_result(wire::HouseDisposition::Ok, revision + 1)
    );
    assert_eq!(
        guild_house_role(h, actor).await?.as_deref(),
        Some("SUBOWNER")
    );
    assert_eq!(
        read_acl_rules(owner, admitted, wire::HouseAclSelector::Subowner).await?,
        (revision + 1, vec!["House M*".to_owned()], true)
    );
    Ok(())
}

fn textual_acl(kind: u64, revision: u64, lines: &[&str]) -> Vec<u8> {
    let mut replacement = Vec::new();
    scalar(&mut replacement, 1, kind);
    scalar(&mut replacement, 2, revision);
    for line in lines {
        bytes(&mut replacement, 3, line.as_bytes());
    }
    scalar(&mut replacement, 4, 1);
    intent(4, &replacement)
}

async fn read_acl_rules(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    selector: wire::HouseAclSelector,
) -> TestResult<(u64, Vec<String>, bool)> {
    let query = wire::encode_house_acl_rules_query(
        id(42),
        "oteryn:content.area.city.liberty_bay",
        &wire::HouseAclRead {
            house: HOUSE.into(),
            selector,
        },
    )
    .map_err(debug)?;
    let (status, reply) = send(owner, admitted, 57, &query).await?;
    assert_eq!(status, CommandStatus::Accepted);
    let (snapshot, rules) = wire::decode_house_acl_rules_snapshot(&reply).map_err(debug)?;
    Ok((snapshot.revision, rules.lines, rules.ordered))
}

async fn guild_snapshot(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    selector: wire::HouseAclSelector,
) -> TestResult<wire::HouseAclSnapshot> {
    let body = wire::encode_house_acl_read_query(
        id(42),
        "oteryn:content.area.city.liberty_bay",
        &wire::HouseAclRead {
            house: HOUSE.into(),
            selector,
        },
    )
    .map_err(debug)?;
    let (status, payload) = send(owner, admitted, 57, &body).await?;
    assert_eq!(status, CommandStatus::Accepted);
    wire::decode_house_acl_snapshot(&payload).map_err(debug)
}

async fn guild_house_role(h: &Harness, actor: [u8; 16]) -> TestResult<Option<String>> {
    Ok(sqlx::query_scalar(
        "SELECT game_house_access_grant(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid)",
    )
    .bind(id(42).as_slice())
    .bind(HOUSE)
    .bind(actor.as_slice())
    .fetch_one(&h.pool)
    .await?)
}

async fn guild_house_lists(h: &Harness, actor: [u8; 16]) -> TestResult<Vec<String>> {
    Ok(sqlx::query_scalar("SELECT list_key FROM game_house_acl_member_lists(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid) ORDER BY list_key")
        .bind(id(42).as_slice()).bind(HOUSE).bind(actor.as_slice()).fetch_all(&h.pool).await?)
}

#[test]
fn legacy_guild_rank_writes_still_reach_the_operation_fence_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |_| {
        let h =
            Harness::create_with_admission_seed(admin, "legacy_guild_rank", true, false).await?;
        for statement in [
            "INSERT INTO game_guild_ranks(guild_id,level,name) VALUES(encode($1,'hex')::uuid,$2,$3)",
            "INSERT INTO game_guild_ranks(guild_id,level,name) VALUES(encode($1,'hex')::uuid,$2,$3)
             ON CONFLICT(guild_id,level) DO UPDATE SET name=EXCLUDED.name",
        ] {
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
                .execute(&mut *tx)
                .await?;
            let error = sqlx::query(statement)
                .bind(id(90).as_slice())
                .bind(1_i16)
                .bind("Leader")
                .execute(&mut *tx)
                .await
                .err()
                .ok_or("legacy rank write bypassed the Guild operation fence")?;
            assert_eq!(
                error
                    .as_database_error()
                    .and_then(|error| error.code())
                    .as_deref(),
                Some("23514")
            );
            tx.rollback().await?;
        }
        verify_guild_rank_write_fence(&h).await?;
        h.cleanup().await
    })
}

async fn verify_guild_rank_write_fence(h: &Harness) -> TestResult {
    for (statement, expected) in [
        (
            "INSERT INTO game_guild_ranks(guild_id,level,name,house_acl_identity)
             OVERRIDING SYSTEM VALUE VALUES(encode($1,'hex')::uuid,3,'Forged',1)",
            "42501",
        ),
        (
            "SELECT game_guild_write_rank(encode($1,'hex')::uuid,3::smallint,'Forged',false)",
            "23514",
        ),
    ] {
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
            .execute(&mut *tx)
            .await?;
        let error = sqlx::query(statement)
            .bind(id(90).as_slice())
            .execute(&mut *tx)
            .await
            .err()
            .ok_or("unbound rank write succeeded")?;
        assert_eq!(
            error
                .as_database_error()
                .and_then(|error| error.code())
                .as_deref(),
            Some(expected)
        );
        tx.rollback().await?;
    }
    Ok(())
}

async fn verify_guild_acl_write_fence(h: &Harness, admitted: &AdmittedSession) -> TestResult {
    let writable: bool = sqlx::query_scalar(
        "SELECT has_table_privilege('oteryn_game_runtime','game_house_acl_guild_ranks','INSERT,UPDATE,DELETE')",
    ).fetch_one(&h.pool).await?;
    assert!(!writable);
    let fence = admitted.item_fence.ok_or("house ACL item fence")?;
    let actor = id(41);
    let current = fence.connection_generation.get();
    for (generation, revision, expected) in [
        (
            current + 1,
            10_i64,
            "House guild ACL needs its original current session",
        ),
        (current, 9, "House ACL lacks current owner receipt"),
    ] {
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
            .execute(&mut *tx)
            .await?;
        let session = admitted.game_session_id.as_bytes().as_slice();
        let stamped: String = sqlx::query_scalar("INSERT INTO game_house_management_receipts(game_session_id,command_id,character_id,world_id,house_key,request_binding,result_revision,action_kind,list_key) VALUES(encode($1,'hex')::uuid,10000,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4,decode(repeat('01',32),'hex'),$5,1,'guest') RETURNING connection_generation::text")
            .bind(session).bind(actor.as_slice()).bind(id(42).as_slice()).bind(HOUSE).bind(revision)
            .fetch_one(&mut *tx).await?;
        assert_eq!(stamped, current.to_string());
        let error = sqlx::query("SELECT game_house_management_guild_acl_advance(encode($1,'hex')::uuid,10000,$2::text::numeric,'[]'::jsonb)")
            .bind(session).bind(generation.to_string()).execute(&mut *tx).await
            .expect_err("unfenced House guild ACL");
        let error = error
            .as_database_error()
            .ok_or("expected House ACL database refusal")?;
        assert_eq!(error.code().as_deref(), Some("23514"));
        assert_eq!(error.message(), expected);
        tx.rollback().await?;
    }
    Ok(())
}

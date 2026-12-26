//! A Store receipt followed by a holder-contended Watch USE and terminal logout.
use std::cell::Cell;
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::autowalk_fixtures::{read, send};
use super::death_ml_loss_composed_fixtures::production_generation_with_pin;
use super::fixture::{Harness, debug, id, join_two};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::store_fixtures::{FakePlatform, Ledger, purchase_request, uuid};
use super::watch_use_fixtures::{accepted_reply, use_watch_then_logout};
use super::{Dependencies, TestResult, prepare_current_session, track};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{GameSessionState, MessageType, WorldId};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::composed_admission::HolderCheckoutProbe;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FirstEntryOutcome, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::item_ref_admission::USE_INVENTORY_CHECKOUT_PROBE;
use crate::native_admission_source::store::StoreClient;
use oteryn_protocol_oteryn::item_view::{
    STATE_DOMAIN_CHARACTER_INVENTORY, decode_character_inventory,
};
use oteryn_protocol_oteryn::logout::CAPABILITY_LOGOUT_V1;
use oteryn_protocol_oteryn::store as wire;
use oteryn_protocol_oteryn::{decode_snapshot_chunk, decode_wire_envelope};
use tokio::io::DuplexStream;

const WATCH: &str = "oteryn:item.tibia.i2906";
const SWORD: &str = "store:exercise-sword";
const SWORD_ITEM: &str = "oteryn:item.tibia.i28552";

#[test]
fn store_purchase_then_watch_use_and_one_logout_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async |admin| {
        super::reset();
        let harness =
            Harness::create_with_admission_seed(admin, "store_watch_use", true, false).await?;
        let result = exercise(&harness).await;
        harness.cleanup().await?;
        result?;
        eprintln!("POSTGRES_CASE_EXECUTED store_purchase_then_watch_use_and_one_logout_postgres");
        Ok(())
    })
}

async fn exercise(harness: &Harness) -> TestResult {
    prepare_current_session(harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    // The logout training write needs the Character root's content revision.
    let (controller, pin) = production_generation_with_pin(world, "content-1")?;
    super::tutorial_vitals_fixture::publish_native_activation(harness, &pin).await?;
    let active = controller.active().ok_or("Store content activation")?;
    let room = pin.qualified_room().clone();
    let deps = Dependencies::with_content(
        pin.into_channel_pin(),
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let mut owner = deps.owner(harness, &authority);
    owner.active_generation = Some(active);
    deps.initialize(&owner).await;
    owner
        .runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let mut admitted = deps.admitted;
    let store = FreshAdmissionStore::from_root(harness.root.clone());
    let current = store.current_session_at(admitted.game_session_id).await?.0;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            current.current_character_lease(),
        )
        .map_err(debug)?;
    track(&owner, &deps)?;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence =
        Some(crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?);
    let account: Vec<u8> =
        sqlx::query_scalar("SELECT uuid_send(account_id) FROM game_character_roots")
            .fetch_one(&harness.pool)
            .await?;
    admitted
        .controller
        .as_mut()
        .ok_or("controller binding")?
        .account_id = account.try_into().map_err(|_| "account UUID bytes")?;
    let ledger = Arc::new(Mutex::new(Ledger {
        balance: 60,
        world: uuid(admitted.world_id.as_bytes()),
        ..Ledger::default()
    }));
    owner.store = Some(Arc::new(tokio::sync::Mutex::new(StoreClient::new(
        Box::new(FakePlatform(Arc::clone(&ledger))),
        "oteryn-game/store-consumer".into(),
    ))));
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        crate::gameplay_transport::store::with_store_offer(
            crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
            true,
        ),
        &[4, 6, 15, CAPABILITY_LOGOUT_V1, wire::CAPABILITY_STORE_V1],
    )
    .ok_or("Store, USE and logout capabilities")?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::world_object::CAPABILITY_ITEM_USE_V1)
    );
    super::item_look_fixtures::seed_main_backpack(harness, &[(WATCH, 1)]).await?;
    sqlx::query(
        "INSERT INTO game_character_equipment_state(character_id,revision)
                 VALUES(encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING",
    )
    .bind(id(41).as_slice())
    .execute(&harness.pool)
    .await?;
    let watch = active
        .native_gameplay()
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", WATCH, "definition-r1"))
        .ok_or("admitted Watch definition")?;

    let probe = Arc::new(HolderCheckoutProbe::default());
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let drive = drive(harness, admitted, &mut client, watch, &probe);
    let serving_owner = &owner;
    let serving = USE_INVENTORY_CHECKOUT_PROBE
        .scope(Cell::new(Some(Arc::clone(&probe))), async move {
            serve_admitted(&mut server, admitted, serving_owner, IDLE_LIVENESS).await
        });
    let (end, result) =
        tokio::time::timeout(Duration::from_secs(30), join_two(serving, drive)).await?;
    result?;
    assert!(matches!(end, ConnectionEnd::AdmittedThenLoggedOut(_)));
    assert_eq!(
        store
            .current_session(admitted.game_session_id)
            .await?
            .session_state(),
        GameSessionState::Terminal
    );
    let swords: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_item_instances WHERE definition_production_key=$1",
    )
    .bind(SWORD_ITEM)
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(swords, 1);
    assert_eq!(ledger.lock().map_err(|_| "Store ledger lock")?.debits, [25]);
    Ok(())
}

async fn drive(
    harness: &Harness,
    admitted: AdmittedSession,
    client: &mut DuplexStream,
    watch: NonZeroU32,
    probe: &HolderCheckoutProbe,
) -> TestResult {
    let mut handle = None;
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::SnapshotChunk {
            for domain in decode_snapshot_chunk(envelope.payload())?.1 {
                if domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                    let inventory = decode_character_inventory(domain.payload).map_err(debug)?;
                    handle = inventory
                        .entries
                        .iter()
                        .find(|entry| entry.item_definition_ref == watch)
                        .map(|entry| entry.handle);
                }
            }
        }
        if envelope.message_type() == MessageType::SnapshotCommit {
            break;
        }
    }
    let handle = handle.ok_or("carried Watch handle")?;
    let command = admitted.continuity.next_command_id;
    let (kind, request) = purchase_request(62, SWORD, 25)?;
    send(client, command, kind, &request).await?;
    let payload = accepted_reply(client, command).await?;
    assert_eq!(
        wire::decode_purchase_result(&payload).map_err(debug)?.code,
        wire::StorePurchaseCode::Accepted
    );

    use_watch_then_logout(harness, client, command + 1, handle, probe).await
}

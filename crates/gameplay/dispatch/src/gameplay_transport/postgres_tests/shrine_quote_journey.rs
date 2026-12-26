//! G32's shrine leg: move a production starter item to the backpack, quote it,
//! and read the same durable item and quote on a freshly admitted connection.
use super::fixture::{Harness, debug, id};
use super::full_world_support::relogin_request;
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::tutorial_vitals_fixture::publish_native_activation;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::{NativeEntryStart, ReferenceImbuementFamily, ReferenceItemField};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildCommitOutcome, BuildOccurrence, DurableBuildState,
    convert_vocation,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::item_transfer::{CharacterBackpack, ItemTransferError};
use crate::foundation::fresh_admission_durability::FreshAdmissionCommitRequestV1;
use crate::foundation::{ChannelContentPin, ChannelId, ExactActorRef, WorldId};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority,
    IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use crate::gameplay_transport::{AdmissionRetryBudget, ComposedFreshAdmission};
use crate::map::boot::{BootPins, boot, tests::bundle_with_item_ids};
use crate::map::facts::ItemDefinition;
use crate::map::overlay::TilePos;
use oteryn_dev_client::client_runtime::imbue::{ImbueCommand, send};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_items::imbuement::{IMBUEMENT_CLEAR_GOLD, IMBUEMENT_TIER_RULES};
use oteryn_protocol_oteryn::imbuement::{
    CAPABILITY_IMBUE_V1, CAPABILITY_IMBUEMENT_SUCCESS_CHANCE_V1, ImbuementAction, ImbuementOffer,
    ImbuementRequest, ImbuementResult, ImbuementWindow,
};
use oteryn_protocol_oteryn::item_view::{
    CAPABILITY_ITEM_EQUIP_DROP_V1, CAPABILITY_ITEM_VIEW_MOVE_V1, EquipmentSlot,
    ItemMoveDestination, ItemMoveOutcome,
};
use oteryn_protocol_oteryn::logout::{CAPABILITY_LOGOUT_V1, LogoutResult};
use oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES;
use oteryn_protocol_oteryn::{
    CommandStatus, MessageType, ServerAcceptedValue, decode_wire_envelope, encode_server_accepted,
};
use oteryn_session::{Admission, Session, item_movement::MoveRequest};
use std::num::NonZeroU32;
use std::time::Duration;
use tokio::io::DuplexStream;

const BOOTS: &str = "oteryn:item.tibia.i3552";
const SHRINE: &str = "oteryn:item.tibia.i25060";
// The placement fixture puts the shrine at (7, 0, -7).
const ENTRY: TilePos = TilePos {
    x: 6,
    y: 0,
    floor: -7,
};
const CAPABILITIES: &[u32] = &[
    CAPABILITY_ITEM_VIEW_MOVE_V1,
    CAPABILITY_WORLD_SPATIAL_ENTITIES,
    CAPABILITY_ITEM_EQUIP_DROP_V1,
    CAPABILITY_LOGOUT_V1,
    CAPABILITY_IMBUE_V1,
    CAPABILITY_IMBUEMENT_SUCCESS_CHANCE_V1,
];

/// The stored backpack while a live connection keeps its own passes going: a busy holder is
/// asked again for 5 s, every other error ends the case.
async fn stored_backpack(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    character: crate::domain::CharacterId,
) -> TestResult<Option<CharacterBackpack>> {
    let until = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        // The client shares its task with the served connection, whose passes may forbid this
        // task to wait for the holder. The connection needs the turn to finish such a pass.
        match h.root.await_ready().await {
            Err(error) if error.is_holder_unavailable() && tokio::time::Instant::now() < until => {
                tokio::time::sleep(Duration::from_millis(5)).await;
                continue;
            }
            ready => ready.map_err(debug)?,
        }
        match h.root.read_character_backpack(authority, character).await {
            Err(ItemTransferError::Unavailable(error))
                if error.is_holder_unavailable() && tokio::time::Instant::now() < until => {}
            read => return read.map_err(debug),
        }
    }
}

#[test]
fn g32_shrine_quotes_carried_starter_boots_after_relogin_postgres() -> TestResult {
    run_async(async |admin| {
        let h = Harness::create_newhaven(admin, "g32_shrine_quote").await?;
        let result = journey(&h).await;
        let cleanup = h.cleanup().await;
        result?;
        cleanup?;
        eprintln!("POSTGRES_CASE_COMPLETED g32_shrine_quotes_carried_starter_boots_after_relogin");
        Ok(())
    })
}

async fn journey(h: &Harness) -> TestResult {
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = WorldId::decode(&id(42)).map_err(debug)?;
    let channel_id = ChannelId::decode(&id(43)).map_err(debug)?;
    let (generation, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    publish_native_activation(h, &activation).await?;
    let active = generation.active().ok_or("active content")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let index = native.item_index().ok_or("item index")?;
    let definition = |key: &str| index.definition_ref("Item", key, "definition-r1");
    let boots = definition(BOOTS).ok_or("starter boots definition")?;
    let policy = native
        .item_policy(BOOTS, "definition-r1")
        .ok_or("starter boots policy")?;
    let ReferenceItemField::Known(imbuement) = &policy.record().semantics.imbuement else {
        return Err("starter boots imbuement policy".into());
    };
    let ReferenceItemField::Known(slots) = imbuement.slot_count else {
        return Err("starter boots imbuement slots".into());
    };
    let shrine = definition(SHRINE).ok_or("shrine definition")?;
    let marker = "oteryn:item.tibia.i2854";
    let (bytes, mut pins) = bundle_with_item_ids(
        (
            marker,
            definition(marker).ok_or("fixture palette item")?.get() - 1,
        ),
        (SHRINE, shrine.get() - 1),
    );
    let mut bundle = oteryn_world_bundle::bundle::read(&bytes).map_err(debug)?;
    let entry = bundle
        .sectors
        .iter_mut()
        .flat_map(|sector| &mut sector.tiles)
        .find(|tile| (tile.x, tile.y) == (ENTRY.x, ENTRY.y))
        .ok_or("shrine approach tile")?;
    entry.items.truncate(1);
    let bytes =
        oteryn_world_bundle::writer::write(&bundle.manifest, &bundle.sectors, &bundle.spawns)
            .map_err(debug)?;
    pins.digest = oteryn_world_bundle::bundle::read(&bytes)
        .map_err(debug)?
        .digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    let world = boot(
        &bytes,
        &BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start: ENTRY,
        },
        world_id,
        channel_id,
        |key| {
            Some(ItemDefinition {
                reference: definition(key)?,
                solid: Some(key == SHRINE),
                blocks_projectile: key == SHRINE,
                pickupable: false,
                door: false,
            })
        },
    )
    .map_err(debug)?;
    let room = activation.qualified_room();
    let cells = world.movement_cells(room.movement_cells()).map_err(debug)?;
    let start = NativeEntryStart {
        x: i32::from(ENTRY.x),
        y: i32::from(ENTRY.y),
        floor: i16::from(-ENTRY.floor),
    };
    let room = room
        .bundle_view(
            cells.clone(),
            world.frame_binding_digest(world_id),
            world.map_revision_digest(),
            start,
        )
        .ok_or("bundle room")?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        activation.activation_sequence(),
        active.identity().server_artifact_digest(),
        active.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let deps = Dependencies::with_content(pin, room, native.spell_book().clone())?;
    native
        .install_companion_policies(&mut *deps.runtime.lock().await)
        .map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();

    let request = prepare_current_session(h).await?;
    let mut first = deps.admitted;
    owner.admit_progression_session(&mut first).await;
    // Set up the account's chosen vocation through the durable build owner. First entry
    // grants the unmodified Newhaven kit and creates the boot instance.
    let fence =
        super::death_ml_loss_composed_fixtures::current_fence(&owner, first.game_session_id)
            .await?;
    let formula = native.training_formula().ok_or("vocation formula")?;
    let before = DurableBuildState::default();
    let outcome = h
        .root
        .commit_character_build(
            &authority,
            &h.node,
            fence,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                after: convert_vocation(formula, &before, "knight").map_err(debug)?,
                before,
                pruned_stance: None,
            },
            formula,
        )
        .await
        .map_err(debug)?;
    assert!(
        matches!(outcome, BuildCommitOutcome::Committed(_)),
        "{outcome:?}"
    );

    first = enter(&owner, first, &request, deps.actor).await?;
    let first_session = first.game_session_id;
    let character = fence.character_id;
    let (window, carried) = play(&owner, first, async |client| {
        let equipped = client
            .inventory()
            .ok_or("initial inventory")?
            .equipment
            .iter()
            .find(|entry| {
                entry.slot == EquipmentSlot::Feet && entry.item.item_definition_ref == boots
            })
            .ok_or("equipped Newhaven starter boots")?;
        let moved = client
            .move_item_counted(MoveRequest {
                source: equipped.item.handle,
                destination: ItemMoveDestination::MainBackpack,
                count: None,
            })
            .await?;
        assert_eq!(moved.outcome, ItemMoveOutcome::Moved);
        let carried = stored_backpack(h, &authority, character)
            .await?
            .ok_or("durable backpack after moving boots")?;
        assert_eq!(
            carried
                .entries
                .iter()
                .filter(|entry| entry.item.definition.production_key == BOOTS)
                .map(|entry| entry.item.quantity)
                .collect::<Vec<_>>(),
            [1]
        );
        Ok((quote(client, boots, slots).await?, carried))
    })
    .await?;

    h.root.await_ready().await.map_err(debug)?;
    let (next_session, request) = relogin_request(h).await?;
    assert_ne!(next_session, first_session);
    let actor = {
        let mut runtime = deps.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(next_session).map_err(debug)?;
        runtime.commit_fresh_session(reservation).map_err(debug)?
    };
    let fresh = enter(
        &owner,
        AdmittedSession {
            game_session_id: next_session,
            ..deps.admitted
        },
        &request,
        actor,
    )
    .await?;
    play(&owner, fresh, async |client| {
        assert_eq!(quote(client, boots, slots).await?, window);
        assert_eq!(
            stored_backpack(h, &authority, character).await?.as_ref(),
            Some(&carried),
            "the same durable boot instance and backpack contents survive the quotes and relog",
        );
        Ok(())
    })
    .await
}

async fn enter(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    request: &FreshAdmissionCommitRequestV1,
    actor: ExactActorRef,
) -> TestResult<AdmittedSession> {
    let session = admitted.game_session_id;
    let store = FreshAdmissionStore::from_root(owner.root.clone());
    let transport = store
        .current_session(session)
        .await?
        .current_transport()
        .ok_or("transport")?;
    let budget = AdmissionRetryBudget::for_root(&session, owner.root);
    let (outcome, fence, position) =
        Box::pin(owner.enter_committed_actor(&budget, request, session, transport, actor)).await;
    assert_eq!(outcome, FirstEntryOutcome::Positioned);
    let fence = fence.ok_or("item fence")?;
    let gameplay = super::death_ml_loss_composed_fixtures::current_fence(owner, session).await?;
    assert!(owner.track_restored(session, actor, &position.ok_or("entry position")?, gameplay));
    admitted.first_entry = outcome;
    admitted.item_fence = Some(fence);
    admitted.runtime_actor = Some(actor);
    admitted.controller = Some(ControllerBinding {
        transport,
        account_id: id(40),
    });
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), CAPABILITIES)
            .ok_or("shrine capability selection")?;
    owner.admit_loop_training(&mut admitted).await;
    assert_eq!(admitted.first_entry, FirstEntryOutcome::Positioned);
    Ok(admitted)
}

async fn play<T>(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    drive: impl AsyncFnOnce(&mut Session<DuplexStream>) -> TestResult<T>,
) -> TestResult<T> {
    let (mut server, client) = tokio::io::duplex(256 * 1024);
    // The harness already committed the account's fresh admission. From its acceptance,
    // the production connection owns the join snapshot, commands, and logout.
    let serving = async {
        let bootstrap = read_frame(&mut server).await?;
        assert_eq!(
            decode_wire_envelope(&bootstrap)
                .map_err(debug)?
                .message_type(),
            MessageType::ClientBootstrap
        );
        let accepted = encode_server_accepted(&ServerAcceptedValue {
            game_session_id: admitted.game_session_id,
            world_id: admitted.world_id,
            channel_id: admitted.channel_id,
            connection_generation: admitted.continuity.connection_generation,
            current_server_sequence: admitted.continuity.server_sequence,
            next_command_id: admitted.continuity.next_command_id,
            schema_revision: 1,
            selected_capabilities: admitted.continuity.selected_capabilities.as_slice(),
        })
        .map_err(debug)?;
        write_frame(&mut server, &accepted).await?;
        Ok::<_, Box<dyn std::error::Error>>(
            serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await,
        )
    };
    let driving = async {
        let mut client = Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: oteryn_protocol_oteryn::CharacterId::decode(&id(41))
                    .map_err(debug)?,
                admission_material: b"committed fixture admission",
                client_build_id: "g32-shrine-quote",
                supported_capabilities: CAPABILITIES,
                deadline: Duration::from_secs(15),
            },
        )
        .await?;
        assert_eq!(
            client.join_snapshot().game_session_id,
            admitted.game_session_id
        );
        let at = client.world_spatial().actor_position;
        assert_eq!(
            (at.x, at.y, at.floor),
            (
                i32::from(ENTRY.x),
                i32::from(ENTRY.y),
                i16::from(-ENTRY.floor)
            )
        );
        let result = drive(&mut client).await?;
        assert_eq!(client.logout().await?.result, Some(LogoutResult::Accepted));
        Ok::<_, Box<dyn std::error::Error>>(result)
    };
    let (result, end) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::try_join!(driving, serving)
    })
    .await??;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenLoggedOut(_)),
        "{end:?}"
    );
    Ok(result)
}

async fn quote(
    client: &mut Session<DuplexStream>,
    definition: NonZeroU32,
    slots: u8,
) -> TestResult<ImbuementWindow> {
    let handle = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let inventory = client.inventory().ok_or("inventory projection")?;
            if let Some(boots) = inventory
                .entries
                .iter()
                .find(|entry| entry.item_definition_ref == definition)
            {
                assert_eq!(boots.count.get(), 1);
                assert!(
                    inventory
                        .equipment
                        .iter()
                        .all(|entry| entry.item.item_definition_ref != definition)
                );
                break Ok::<_, Box<dyn std::error::Error>>(boots.handle);
            }
            client.wait_for_events(Duration::from_secs(5)).await?;
        }
    })
    .await??;
    let response = send(
        client,
        &ImbueCommand(ImbuementRequest {
            item: handle,
            action: ImbuementAction::Query,
        }),
    )
    .await?;
    assert_eq!(response.status, CommandStatus::Accepted);
    let reply = response.reply.ok_or("imbuement reply")?;
    assert_eq!(reply.result, ImbuementResult::Ok);
    let window = reply.window.ok_or("imbuement quote window")?;
    let expected = [
        ReferenceImbuementFamily::IncreaseSpeed,
        ReferenceImbuementFamily::ParalysisRemoval,
    ]
    .into_iter()
    .flat_map(|family| IMBUEMENT_TIER_RULES.map(|rules| (family, rules)))
    .map(|(family, rules)| {
        Ok(ImbuementOffer {
            family: family.wire(),
            tier: rules.tier as u8,
            gold: u32::try_from(rules.apply_gold)?,
            requires_premium: rules.requires_premium,
        })
    })
    .collect::<TestResult<Vec<_>>>()?;
    assert!(window.slot_count > 0);
    assert_eq!(window.slot_count, slots);
    assert!(window.applied.is_empty());
    assert_eq!(window.offers, expected);
    assert_eq!(u64::from(window.clear_gold), IMBUEMENT_CLEAR_GOLD);
    assert_eq!(
        response.success,
        IMBUEMENT_TIER_RULES
            .map(|rules| rules.success_percent)
            .repeat(2)
    );
    Ok(window)
}

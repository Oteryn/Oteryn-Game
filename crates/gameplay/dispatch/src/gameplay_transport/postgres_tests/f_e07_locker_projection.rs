//! Record frames from the admitted locker session and replay them through the client panels.
use super::full_world_support::*;
use super::house_transfer_fixtures::{self, RecoverySource};
use super::item_forge_fixtures::support::send_command;
use super::kill_reward_e2e_fixtures::scenario_thread;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, LivenessPolicy, SessionContinuity,
    serve_admitted,
};
use crate::gameplay_transport::tcp_tls::read_frame;
use oteryn_client_ui::{container_tree::ContainerPanel, depot as depot_ui, stash as stash_ui};
use oteryn_gameplay_items::mail::STAMPED_LETTER_KEY;
use oteryn_protocol_oteryn::{
    self as wire, CommandStatus, MessageType, container_tree as tree, stash::*,
};
use tokio::io::{AsyncWriteExt, DuplexStream};

const CASE: &str =
    "two_town_locker_capture_replays_local_depot_shared_inbox_and_weight_bounded_stash";
const LOSS: &str = "partial_stash_withdrawal_survives_lost_ack_and_reentry_at_another_town_once";
const GEM: &str = "oteryn:item.tibia.i3028";

#[test]
fn two_town_locker_capture_replays_local_depot_shared_inbox_and_weight_bounded_stash() -> TestResult
{
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run(CASE, || scenario(false))
}

#[test]
fn partial_stash_withdrawal_survives_lost_ack_and_reentry_at_another_town_once() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run(LOSS, || scenario(true))
}

fn scenario(ack_loss: bool) -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "f_e07_locker_projection", true, false)
            .await?;
        reset();
        let recovery = if ack_loss {
            let source = RecoverySource::start(&h).await?;
            house_transfer_fixtures::prepare_owned_session(&h).await?;
            Some(source)
        } else {
            prepare_current_session(&h).await?;
            None
        };
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let channel = crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?;
        let (controller, activated) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world_id,
                "content-1",
            )?;
        let generation = controller.active().ok_or("active generation")?;
        let native = generation.native_gameplay().ok_or("native gameplay")?;
        let index = native.item_index().ok_or("item index")?;
        let wire_id = |key: &str| -> TestResult<u32> {
            Ok(index
                .definition_ref("Item", key, "definition-r1")
                .ok_or("item ref")?
                .get()
                - 1)
        };
        let (bytes, mut pins) = bundle_fixture::bundle_with_item_ids(
            (BACKPACK, wire_id(BACKPACK)?),
            (GEM, wire_id(GEM)?),
        );
        let mut bundle = oteryn_world_bundle::bundle::read(&bytes).map_err(debug)?;
        let sector = bundle.sectors.first_mut().ok_or("locker sector")?;
        let local = sector
            .tiles
            .iter_mut()
            .find(|tile| tile.x == 6)
            .ok_or("town A locker")?;
        local.items.get_mut(1).ok_or("locker item")?.attrs.depot = Some(0);
        let mut remote = local.clone();
        remote.x = 10;
        remote.items.get_mut(1).ok_or("locker item")?.attrs.depot = Some(20);
        let mut path = sector
            .tiles
            .iter()
            .find(|tile| tile.x == 7)
            .ok_or("entry tile")?
            .clone();
        path.items.truncate(1);
        for x in [8, 9] {
            path.x = x;
            sector.tiles.push(path.clone());
        }
        sector.tiles.push(remote);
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
                start: crate::map::overlay::TilePos {
                    x: 7,
                    y: 0,
                    floor: -7,
                },
            },
            world_id,
            channel,
            |key| {
                Some(ItemDefinition {
                    reference: index.definition_ref("Item", key, "definition-r1")?,
                    solid: Some(key == BACKPACK),
                    blocks_projectile: false,
                    pickupable: key == GEM,
                    door: false,
                })
            },
        )
        .map_err(debug)?;
        let cells = world
            .movement_cells(activated.qualified_room().movement_cells())
            .map_err(debug)?;
        let frame = world.frame_binding_digest(world_id);
        let room = activated
            .qualified_room()
            .bundle_view(
                cells.clone(),
                frame,
                world.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: 7,
                    y: 0,
                    floor: 7,
                },
            )
            .ok_or("locker room")?;
        let pin = ChannelContentPin::from_activation(
            world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            frame,
            world.map_revision_digest(),
            (7, 0, 7),
        );
        let mut deps = Dependencies::with_content(pin, room.clone(), native.spell_book().clone())?;
        deps.combat_room = Some(room);
        let actor = deps.actor;
        let session = deps.admitted.game_session_id;
        let current = FreshAdmissionStore::from_root(h.root.clone())
            .current_session(session)
            .await?;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("locker item fence")?;
        {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .initialize_first_entry_position(actor)
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(actor, session, current.current_character_lease())
                .map_err(debug)?;
        }
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
                .bind(id(41).as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                .bind(id(42).as_slice()).bind(id(43).as_slice())
                .bind(generation.identity().server_artifact_digest().as_slice())
                .bind(generation.identity().client_artifact_digest().as_slice())
                .bind(activated.frame_binding().digest().as_slice()).execute(&h.pool).await?;
        let mut owner = deps.owner(&h, &authority);
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        deps.initialize(&owner).await;
        track(&owner, &deps)?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        super::item_look_fixtures::seed_main_backpack(
            &h,
            &[(GEM, 100), (GEM, 11), (STAMPED_LETTER_KEY, 1), (GEM, 17)],
        )
        .await?;
        seed_locker_items(&h.pool).await?;
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[4, 6, 12, 14, 18, 37, 62, 115, 153, 499, 511, 591, 694, 735],
        )
        .ok_or("locker capabilities")?;

        let inventory = owner
            .observe_character_inventory(actor, session)
            .await
            .ok_or("carried inventory")?;
        let mut item_view = SessionItemView::resume(ItemViewContinuity::default());
        let [inventory, _] = item_view.snapshot(inventory, None).map_err(debug)?;
        let inventory =
            wire::item_view::decode_character_inventory(&inventory.payload).map_err(debug)?;
        let gem_handle = item_view
            .table()
            .handle(&ItemKey::Instance(id(71)))
            .ok_or("carried gem handle")?;
        let gem = inventory
            .entries
            .into_iter()
            .find(|entry| entry.handle == gem_handle)
            .ok_or("projected carried gem")?;

        super::journal_inventory::runtime_role(&h.root).await?;
        if ack_loss {
            recover_across_towns(&h, &mut owner, admitted, gem_handle).await?;
            eprintln!("POSTGRES_CASE_COMPLETED {LOSS}");
            drop(owner);
            drop(authority);
            drop(seal);
            drop(recovery);
            return h.cleanup().await;
        }
        let capture = capture(&owner, admitted, gem_handle, &h.pool).await?;
        assert_eq!(position(&owner, actor).await?.x, 9);
        let mut depot_panel = depot_ui::DepotPanel {
            selected: true,
            open: true,
            ..Default::default()
        };
        depot_ui::request(&mut depot_panel, depot_ui::Intent::BrowseLocal).ok_or("browse depot")?;
        depot_ui::apply_result(
            &mut depot_panel,
            Some(decode_depot_reply(&capture.first_depot).map_err(debug)?),
        );
        let depot = depot_panel.reply.as_ref().ok_or("shown depot box")?;
        let [entry] = depot.entries.as_slice() else {
            return Err("one depot entry".into());
        };
        assert_eq!(
            (depot.town, depot.total, entry.ordinal, entry.count),
            (Some(0), 1, 1, 11)
        );
        assert_eq!(entry.definition, gem.item_definition_ref.get());
        assert_eq!(depot_panel.feedback, "Depot box loaded");
        depot_ui::request(&mut depot_panel, depot_ui::Intent::BrowseLocal)
            .ok_or("browse second depot")?;
        depot_ui::apply_result(
            &mut depot_panel,
            Some(decode_depot_reply(&capture.second_depot).map_err(debug)?),
        );
        let depot = depot_panel.reply.as_ref().ok_or("shown second depot box")?;
        let [entry] = depot.entries.as_slice() else {
            return Err("one entry at the second depot".into());
        };
        assert_eq!(
            (depot.town, depot.total, entry.ordinal, entry.count),
            (Some(20), 1, 1, 17)
        );

        assert_eq!(entry.definition, gem.item_definition_ref.get());
        assert_eq!(depot_panel.feedback, "Depot box loaded");

        let mut inbox = ContainerPanel::default();
        inbox.apply(Some(
            tree::decode_container_views_with_appearances(&capture.first_inbox, false, false, true)
                .map_err(debug)?,
        ));
        let [entry] = inbox.current().ok_or("shown inbox")?.entries.as_slice() else {
            return Err("one inbox entry".into());
        };
        let stamped_letter = index
            .definition_ref("Item", STAMPED_LETTER_KEY, "definition-r1")
            .ok_or("stamped letter definition")?;
        assert_eq!(
            (
                entry.item_definition_ref,
                entry.appearance_id,
                entry.count.get()
            ),
            (stamped_letter, 3506, 1),
        );
        let inbox_item = (entry.item_definition_ref, entry.appearance_id, entry.count);
        inbox.apply(Some(
            tree::decode_container_views_with_appearances(
                &capture.second_inbox,
                false,
                false,
                true,
            )
            .map_err(debug)?,
        ));
        let [entry] = inbox
            .current()
            .ok_or("second locker inbox")?
            .entries
            .as_slice()
        else {
            return Err("one item at both locker inboxes".into());
        };
        assert_eq!(
            (entry.item_definition_ref, entry.appearance_id, entry.count),
            inbox_item
        );

        let mut stash_panel = stash_ui::StashPanel {
            selected: true,
            actions_selected: true,
            carried: vec![gem],
            ..Default::default()
        };
        stash_ui::request(&mut stash_panel, stash_ui::Intent::Refresh).ok_or("browse stash")?;
        apply_stash(&mut stash_panel, &capture.open)?;
        assert!(stash_panel.rows.is_empty());
        let stow = stash_ui::request(
            &mut stash_panel,
            stash_ui::Intent::StowQuantity {
                handle: gem_handle,
                amount: 100,
            },
        )
        .ok_or("stow gems")?;
        assert_eq!(
            stow.intent.action,
            StashAction::StowQuantity {
                handle: gem_handle,
                amount: 100
            }
        );
        apply_stash(&mut stash_panel, &capture.stow)?;
        let [row] = stash_panel.rows.as_slice() else {
            return Err("one stowed definition".into());
        };
        assert_eq!(
            (row.definition_key.as_str(), row.quantity, row.stack_maximum),
            (GEM, 100, Some(100))
        );
        assert_eq!(stash_panel.feedback.as_deref(), Some("Stowed 100 objects."));
        stash_ui::request(&mut stash_panel, stash_ui::Intent::Refresh)
            .ok_or("browse shared stash")?;
        apply_stash(&mut stash_panel, &capture.shared)?;
        assert_eq!(stash_panel.rows[0].quantity, 100);
        stash_ui::request(
            &mut stash_panel,
            stash_ui::Intent::Withdraw { row: 0, amount: 38 },
        )
        .ok_or("request one more unit than capacity")?;
        apply_stash(&mut stash_panel, &capture.overweight)?;
        assert_eq!(
            stash_panel.feedback.as_deref(),
            Some("This object is too heavy for you to carry.")
        );
        assert_eq!(stash_panel.rows[0].quantity, 100);
        let command = stash_ui::request(
            &mut stash_panel,
            stash_ui::Intent::Withdraw { row: 0, amount: 37 },
        )
        .ok_or("withdraw gems")?;
        assert_eq!(
            command.intent.action,
            StashAction::Withdraw {
                row: capture.row,
                amount: 37
            }
        );
        apply_stash(&mut stash_panel, &capture.withdraw)?;
        assert_eq!(stash_panel.rows[0].quantity, 63);
        let rows = stash_panel.rows.clone();
        stash_ui::request(
            &mut stash_panel,
            stash_ui::Intent::Withdraw { row: 0, amount: 64 },
        )
        .ok_or("request one more unit than balance")?;
        apply_stash(&mut stash_panel, &capture.refusal)?;
        assert_eq!(stash_panel.rows, rows);
        assert_eq!(
            stash_panel.feedback.as_deref(),
            Some("You do not have enough items in your stash.")
        );
        assert!(!stash_panel.pending);

        let carried = ledger(&h).await?;
        assert_eq!(
            carried
                .backpack
                .iter()
                .filter(|(key, _, _)| key == GEM)
                .map(|(_, quantity, _)| *quantity)
                .collect::<Vec<_>>(),
            [37],
        );
        let balance: i64 = sqlx::query_scalar(
            "SELECT quantity FROM game_character_stash_balances WHERE definition_key=$1",
        )
        .bind(GEM)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(balance, 63);
        let depots: Vec<(i32, i64)> = sqlx::query_as(
                "SELECT town_id,quantity FROM game_item_character_depot_locations JOIN game_item_instances USING(item_instance_id) ORDER BY town_id",
            ).fetch_all(&h.pool).await?;
        assert_eq!(depots, [(0, 11), (20, 17)]);
        let inbox: i64 = sqlx::query_scalar("SELECT quantity FROM game_item_character_inbox_locations JOIN game_item_instances USING(item_instance_id)")
                .fetch_one(&h.pool).await?;
        assert_eq!(inbox, 1);
        eprintln!("POSTGRES_CASE_COMPLETED {CASE}");
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn seed_locker_items(pool: &sqlx::PgPool) -> TestResult {
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for (item, town) in [(id(72), 0), (id(74), 20)] {
        let moved = sqlx::query(
            "WITH moved AS (
                DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid
                RETURNING character_id,world_id,item_instance_id
             )
             INSERT INTO game_item_character_depot_locations
                (character_id,world_id,item_instance_id,town_id,box_number,ordinal)
             SELECT character_id,world_id,item_instance_id,$2,1,1 FROM moved",
        ).bind(item.as_slice()).bind(town).execute(&mut *tx).await?;
        assert_eq!(moved.rows_affected(), 1);
    }
    let moved = sqlx::query(
        "WITH moved AS (
            DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid
            RETURNING character_id,world_id,item_instance_id
         )
         INSERT INTO game_item_character_inbox_locations
            (character_id,world_id,item_instance_id,ordinal)
         SELECT character_id,world_id,item_instance_id,1 FROM moved",
    )
    .bind(id(73).as_slice())
    .execute(&mut *tx)
    .await?;
    assert_eq!(moved.rows_affected(), 1);
    sqlx::query(
        "INSERT INTO game_character_depot_box_counters
            (character_id,town_id,box_number,next_ordinal,committed)
         SELECT character_id,town_id,box_number,ordinal+1,1
         FROM game_item_character_depot_locations",
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_character_inbox_counters (character_id,next_ordinal,committed)
         SELECT character_id,ordinal+1,1 FROM game_item_character_inbox_locations",
    )
    .execute(&mut *tx)
    .await?;
    // Tibia Wiki: https://tibia.fandom.com/wiki/Backpack (18.00 oz) and
    // https://tibia.fandom.com/wiki/Small_Diamond (0.10 oz/unit). Leave room for
    // exactly 37 units after stowing the full 100-unit source stack.
    // Crystal 201189f8 data/items/items.xml:5959–5962 and :6806–6808
    // gives the same weights in centi-ounces.
    sqlx::query(
        "INSERT INTO game_adm_g10_capacity(character_id,capacity_centi_ounces,build_occurrence_id)
         VALUES(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid)",
    )
    .bind(id(41).as_slice())
    .bind(1_800_i64 + 37 * 10)
    .bind(id(95).as_slice())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

struct Capture {
    first_depot: Vec<u8>,
    second_depot: Vec<u8>,
    first_inbox: Vec<u8>,
    second_inbox: Vec<u8>,
    shared: Vec<u8>,
    open: Vec<u8>,
    stow: Vec<u8>,
    overweight: Vec<u8>,
    withdraw: Vec<u8>,
    refusal: Vec<u8>,
    row: [u8; 16],
}

async fn capture(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    gem: wire::item_view::ItemHandle,
    pool: &sqlx::PgPool,
) -> TestResult<Capture> {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async move {
        let end = serve_admitted(
            &mut server,
            admitted,
            owner,
            LivenessPolicy {
                interval: Duration::from_secs(60),
                missed_limit: 3,
            },
        )
        .await;
        drop(server);
        end
    };
    let driving = async move {
        wait_for_snapshot(&mut client).await?;
        let payload = encode_depot_intent(DepotIntent {
            town: None,
            page: 0,
            box_number: 1,
            action: DepotAction::Browse,
        })
        .map_err(debug)?;
        // Crystal 201189f8 src/creatures/players/player.cpp:10182–10197 selects
        // the current locker and dispatches depot and Inbox to separate roots.
        let first_depot = accepted(&mut client, 1, COMMAND_TYPE_DEPOT_INTENT, &payload).await?;
        let first_inbox = open_inbox(&mut client, 2).await?;
        let open = stash_command(&mut client, 3, StashAction::Browse).await?;
        // A stack of 100 can be stowed in one command. Sending 101 directly
        // over the wire exercises the server's boundary independently of the encoder.
        let action = StashAction::StowQuantity {
            handle: gem,
            amount: 100,
        };
        let mut excessive = encode_stash_intent(StashIntent { page: 0, action }).map_err(debug)?;
        let amount = excessive.last_mut().ok_or("stow amount field")?;
        assert_eq!(*amount, 100);
        *amount = 101;
        let invalid =
            send_command(&mut client, 1, 4, COMMAND_TYPE_STASH_INTENT, &excessive).await?;
        assert_eq!(invalid, (CommandStatus::Rejected, Vec::new()));
        let stow = stash_command(&mut client, 5, action).await?;
        let stowed = decode_stash_reply(&stow).map_err(debug)?;
        let row = stowed.rows.first().ok_or("stowed row")?.handle;
        for id in [6, 7] {
            let result = accepted(
                &mut client,
                id,
                wire::world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                &wire::world_spatial::encode_step_intent(StepDirection::East),
            )
            .await?;
            assert_eq!(
                wire::world_spatial::decode_step_result(&result).map_err(debug)?,
                StepDisposition::Moved
            );
        }
        let second_depot = accepted(&mut client, 8, COMMAND_TYPE_DEPOT_INTENT, &payload).await?;
        let second_inbox = open_inbox(&mut client, 9).await?;
        let shared = stash_command(&mut client, 10, StashAction::Browse).await?;
        assert_eq!(
            decode_stash_reply(&shared).map_err(debug)?.rows,
            stowed.rows
        );
        let overweight =
            stash_command(&mut client, 11, StashAction::Withdraw { row, amount: 38 }).await?;
        let withdraw =
            stash_command(&mut client, 12, StashAction::Withdraw { row, amount: 37 }).await?;
        let after = decode_stash_reply(&withdraw).map_err(debug)?;
        let row_after = after.rows.first().ok_or("remaining stash row")?.handle;
        let released = sqlx::query(
            "DELETE FROM game_adm_g10_capacity WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(id(41).as_slice())
        .execute(pool)
        .await?;
        assert_eq!(released.rows_affected(), 1);
        let refusal = stash_command(
            &mut client,
            13,
            StashAction::Withdraw {
                row: row_after,
                amount: 64,
            },
        )
        .await?;
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(Capture {
            first_depot,
            second_depot,
            first_inbox,
            second_inbox,
            shared,
            open,
            stow,
            overweight,
            withdraw,
            refusal,
            row,
        })
    };
    let (end, captured) = tokio::time::timeout(
        Duration::from_secs(45),
        super::fixture::join_two(Box::pin(serving), Box::pin(driving)),
    )
    .await?;
    let captured = captured?;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
        "{end:?}"
    );
    Ok(captured)
}

async fn wait_for_snapshot(client: &mut DuplexStream) -> TestResult {
    loop {
        let frame = read_frame(client).await?;
        if wire::decode_wire_envelope(&frame)
            .map_err(debug)?
            .message_type()
            == MessageType::SnapshotCommit
        {
            return Ok(());
        }
    }
}

async fn open_inbox(client: &mut DuplexStream, id: u64) -> TestResult<Vec<u8>> {
    let reply = accepted(client, id, tree::COMMAND_TYPE_INBOX_CONTAINER_OPEN, &[]).await?;
    assert_eq!(
        tree::decode_container_view_result(&reply).map_err(debug)?,
        tree::ContainerViewOutcome::Opened
    );
    loop {
        let frame = read_frame(client).await?;
        let envelope = wire::decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::StateDelta {
            let delta = wire::decode_state_delta(envelope.payload()).map_err(debug)?;
            if delta.domain_id == tree::STATE_DOMAIN_CONTAINER_VIEWS {
                return Ok(delta.payload.to_vec());
            }
        }
    }
}

async fn accepted(
    client: &mut DuplexStream,
    id: u64,
    command: u32,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    let (status, result) = send_command(client, 1, id, command, payload).await?;
    assert_eq!(status, CommandStatus::Accepted, "command {id}");
    Ok(result)
}

async fn stash_command(
    client: &mut DuplexStream,
    id: u64,
    action: StashAction,
) -> TestResult<Vec<u8>> {
    let payload = encode_stash_intent(StashIntent { page: 0, action }).map_err(debug)?;
    accepted(client, id, COMMAND_TYPE_STASH_INTENT, &payload).await
}

fn apply_stash(panel: &mut stash_ui::StashPanel, payload: &[u8]) -> TestResult {
    stash_ui::apply_result(
        panel,
        &stash_ui::StashResponse {
            status: CommandStatus::Accepted,
            reply: decode_stash_reply(payload).map_err(debug)?,
        },
    );
    Ok(())
}

async fn recover_across_towns(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    gem: wire::item_view::ItemHandle,
) -> TestResult {
    use super::item_mutation_receipt::resume_replay_command;
    use super::stash_commit_loss;
    use crate::gameplay_transport::connection::{ControllerBinding, serve::stash_recovery};
    use crate::gameplay_transport::stash::commit_fault::CommitFault;

    let fault = Arc::new(CommitFault::default());
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let live = &*owner;
    let driver_fault = fault.as_ref();
    let serving = fault.scope(async move {
        let end = serve_admitted(
            &mut server,
            admitted,
            live,
            LivenessPolicy {
                interval: Duration::from_secs(60),
                missed_limit: 3,
            },
        )
        .await;
        drop(server);
        end
    });
    let driving = async move {
        wait_for_snapshot(&mut client).await?;
        let browse = stash_command(&mut client, 1, StashAction::Browse).await?;
        assert_eq!(
            decode_stash_reply(&browse).map_err(debug)?.outcome,
            StashOutcome::Opened
        );
        let stow = stash_command(&mut client, 2, StashAction::Stow(gem)).await?;
        let stowed = decode_stash_reply(&stow).map_err(debug)?;
        assert_eq!(
            (stowed.outcome, stowed.stowed_quantity),
            (StashOutcome::Committed, 100)
        );
        let row = stowed.rows.first().ok_or("stowed balance")?.handle;
        stash_commit_loss::withdraw(
            live,
            &h.pool,
            driver_fault,
            &mut client,
            admitted,
            (3, row),
            true,
        )
        .await
    };
    let (end, observed) = tokio::time::timeout(
        Duration::from_secs(45),
        super::fixture::join_two(Box::pin(serving), Box::pin(driving)),
    )
    .await?;
    let (wire, original_transaction) = observed?;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("expected interrupted connection, got {end:?}").into());
    };

    let original = CommandRef::new(lost.game_session_id, CommandId::new(3).map_err(debug)?);
    let commands = &owner.states.command_ingress;
    assert!(commands.pending_reconciliation(original));
    let read = stash_recovery::reconcile(owner, lost, commands).await;
    sqlx::query(
        "ALTER TABLE fixture_stash_receipts_unavailable RENAME TO game_character_stash_operations",
    )
    .execute(&h.pool)
    .await?;
    assert!(read.is_err());
    super::maintain_ready(owner.root).await?;
    assert_eq!(
        owner
            .lose_control_for_cause(lost, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    let (resumed, replay) = resume_replay_command(
        owner,
        lost,
        original,
        COMMAND_TYPE_STASH_INTENT,
        &wire,
        lost.continuity.server_sequence,
    )
    .await?;
    let replay = decode_stash_reply(&replay).map_err(debug)?;
    assert_eq!(
        (replay.outcome, replay.transaction),
        (StashOutcome::Committed, Some(original_transaction))
    );
    assert!(replay.rows.is_empty());
    let minted = assert_withdrawal_effect(h).await?;

    // This connection has recovered its original receipt. Leave it at the other
    // town's locker so the next Character lease enters using the durable position.
    let actor = resumed.runtime_actor.ok_or("resumed actor")?;
    for _ in 0..2 {
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(Duration::from_secs(2))
            .ok_or("owner clock")?;
        let (step, _) = owner
            .paced_step(actor, resumed.game_session_id, StepDirection::East)
            .await;
        assert_eq!(step.disposition, StepDisposition::Moved);
    }
    assert_eq!(position(owner, actor).await?.x, 9);
    assert_eq!(
        owner.logout_session(resumed).await,
        LogoutReply::Result(LogoutResult::Accepted),
    );
    let next_session = relogin(h).await?;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(next_session)
        .await?;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("new stash fence")?;
    let old_fence = admitted.item_fence.ok_or("original stash fence")?;
    assert_ne!(
        fence.character_lease_generation,
        old_fence.character_lease_generation
    );
    let gameplay_fence = owner
        .current_quest_fence(next_session)
        .await
        .map_err(|()| "new gameplay fence")?
        .ok_or("new gameplay fence")?;
    let stored = owner
        .read_admission_position(gameplay_fence)
        .await
        .map_err(|()| "stored town B position")?;
    assert!(matches!(stored, AdmissionPosition::Stored(_)));
    let next_actor = {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(next_session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, next_session, current.current_character_lease())
            .map_err(debug)?;
        owner
            .initialize_admitted_position(&mut runtime, actor, next_session, &stored)
            .await
            .map_err(debug)?;
        actor
    };
    assert!(owner.track_restored(next_session, next_actor, &stored, gameplay_fence));
    assert_eq!(position(owner, next_actor).await?.x, 9);
    let successor = AdmittedSession {
        game_session_id: next_session,
        runtime_actor: Some(next_actor),
        item_fence: Some(fence),
        continuity: SessionContinuity {
            selected_capabilities: admitted.continuity.selected_capabilities,
            ..SessionContinuity::FRESH
        },
        controller: Some(ControllerBinding {
            transport: crate::foundation::AuthenticatedTransportRefV1::decode(&[8; 16])
                .map_err(debug)?,
            account_id: id(40),
        }),
        ..admitted
    };

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let live = &*owner;
    let serving = async move {
        serve_admitted(
            &mut server,
            successor,
            live,
            crate::gameplay_transport::connection::IDLE_LIVENESS,
        )
        .await
    };
    let driving = async move {
        wait_for_snapshot(&mut client).await?;
        let local = encode_depot_intent(DepotIntent {
            town: None,
            box_number: 1,
            page: 0,
            action: DepotAction::Browse,
        })
        .map_err(debug)?;
        let depot = accepted(&mut client, 1, COMMAND_TYPE_DEPOT_INTENT, &local).await?;
        assert_eq!(decode_depot_reply(&depot).map_err(debug)?.town, Some(20));
        let opened = stash_command(&mut client, 2, StashAction::Browse).await?;
        let stale = accepted(&mut client, 3, COMMAND_TYPE_STASH_INTENT, &wire).await?;
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>((
            decode_stash_reply(&opened).map_err(debug)?,
            decode_stash_reply(&stale).map_err(debug)?,
        ))
    };
    let (end, replies) = tokio::time::timeout(
        Duration::from_secs(45),
        super::fixture::join_two(Box::pin(serving), Box::pin(driving)),
    )
    .await?;
    let (opened, stale) = replies?;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
        "{end:?}"
    );
    assert_eq!(opened.rows[0].quantity, 63);
    assert_eq!(stale.outcome, StashOutcome::Stale);
    assert_ne!(
        stale.transaction.ok_or("successor refusal receipt")?,
        original_transaction
    );
    assert_eq!(stale.rows, opened.rows);
    assert_eq!(assert_withdrawal_effect(h).await?, minted);
    Ok(())
}

async fn assert_withdrawal_effect(h: &Harness) -> TestResult<[u8; 16]> {
    let (amount, before, after): (i64, i64, i64) = sqlx::query_as(
        "SELECT e.amount,e.quantity_before,e.quantity_after
         FROM game_character_stash_entries e JOIN game_character_stash_operations o USING(transaction_id)
         WHERE o.action=3 AND o.outcome=2",
    ).fetch_one(&h.pool).await?;
    assert_eq!((amount, before, after), (37, 100, 63));
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_stash_entries")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(count, 2);
    let carried = ledger(h).await?;
    let [(_, quantity, minted)] = carried.backpack.as_slice() else {
        return Err("one minted diamond stack".into());
    };
    assert_eq!(*quantity, 37);
    assert_ne!(*minted, id(71));
    Ok(*minted)
}

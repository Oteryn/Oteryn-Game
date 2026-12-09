use super::fixture::{Harness, debug, id, run};
use super::item_forge_fixtures::pair_wire::{PairSelection, exchange_pair};
use super::item_forge_fixtures::support::{
    balances, cooldown_elapsed, exchange, exchange_raw, exchange_typed, request, seed_items,
    send_command, together,
};
use super::item_forge_fusion_fixtures::fixture::{
    assets, bank, item_state, occurrence_for, receipt, seed_bank,
};
use super::{Dependencies, TestResult, item_look_fixtures, prepare_current_session};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::SelectedCapabilities,
    connection::{
        AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome,
        FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
    },
};
use oteryn_client_ui::item_forge::{ItemForgePanel, panel_text, reply};
use oteryn_gameplay_items::forge::EXALTED_CORE_KEY;
use oteryn_protocol_oteryn::{
    self as protocol, CommandStatus, MessageType,
    item_forge::{
        COMMAND_TYPE_FORGE_DUST_QUERY, COMMAND_TYPE_ITEM_FORGE, Operation, RefusalReason, Request,
    },
    item_view,
    refusal_detail::CAPABILITY_REFUSAL_DETAIL_V1,
};
use serde_json::Value;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

const SWORD: &str = "oteryn:item.tibia.i3264";
const CLASS_FOUR: &str = "oteryn:item.tibia.i34082";
const OTHER_CLASS_FOUR: &str = "oteryn:item.tibia.i34084";

#[test]
fn f_p18_paid_fusion_and_transfer_replies_match_durable_history() -> TestResult {
    scenario(
        "f_p18_paid_fusion_and_transfer_replies_match_durable_history",
        Case::History,
    )
}

#[test]
fn f_p18_refusals_preserve_native_assets() -> TestResult {
    scenario("f_p18_refusals_preserve_native_assets", Case::Refusals)
}

#[test]
fn f_p18_superseded_generation_cannot_reserve_a_fusion() -> TestResult {
    scenario(
        "f_p18_superseded_generation_cannot_reserve_a_fusion",
        Case::Stale,
    )
}

#[test]
fn f_p18_resumed_fusion_replays_committed_fee_without_debiting_again() -> TestResult {
    scenario(
        "f_p18_resumed_fusion_replays_committed_fee_without_debiting_again",
        Case::Resume,
    )
}

#[derive(Clone, Copy)]
enum Case {
    History,
    Refusals,
    Stale,
    Resume,
}

fn scenario(name: &'static str, case: Case) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "item_forge", true, false).await?;
            super::reset();
            let recovery = if matches!(case, Case::Resume) {
                Some(super::house_transfer_fixtures::RecoverySource::start(&h).await?)
            } else {
                None
            };
            prepare_current_session(&h).await?;
            sqlx::query(
                "INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT DO NOTHING",
            )
            .execute(&h.pool)
            .await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
            let (controller, pin) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    world,
                    "content-1",
                )?;
            let generation = controller.active().ok_or("active generation")?;
            let room = pin.qualified_room().clone();
            let frame_digest = pin.frame_binding().digest();
            let channel = crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?;
            let native = generation
                .native_gameplay()
                .ok_or("Forge native gameplay")?;
            let forge_world = boot_forge_world(world, channel, native)?;
            let cells = forge_world
                .movement_cells(room.movement_cells())
                .map_err(debug)?;
            let content_pin =
                crate::content::channel_content_pin::ChannelContentPin::from_activation(
                    world,
                    pin.activation_sequence(),
                    generation.identity().server_artifact_digest(),
                    generation.identity().client_artifact_digest(),
                    frame_digest,
                    forge_world.map_revision_digest(),
                    (7, 0, 7),
                );
            let deps = Dependencies::with_content(
                content_pin,
                room,
                crate::spell::cast::v1_spell_book().map_err(debug)?,
            )?;
            deps.runtime
                .lock()
                .await
                .initialize_pinned_test_position(
                    deps.actor,
                    crate::foundation::MovementLocalPosition {
                        x: 7,
                        y: 0,
                        floor: 7,
                    },
                )
                .map_err(debug)?;
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(generation);
            owner.movement_cells = (&cells).into();
            if let Some(recovery) = &recovery {
                owner.evidence = &recovery.evidence;
            }
            deps.initialize(&owner).await;
            let current =
                crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                    .current_session_at(deps.admitted.game_session_id)
                    .await?
                    .0;
            deps.runtime
                .lock()
                .await
                .bind_attacker_lease(
                    deps.actor,
                    deps.admitted.game_session_id,
                    current.current_character_lease(),
                )
                .map_err(debug)?;
            let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
            sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&h.pool).await?;
            sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                .bind(id(42).as_slice()).bind(id(43).as_slice())
                .bind(generation.identity().server_artifact_digest().as_slice()).bind(generation.identity().client_artifact_digest().as_slice()).bind(frame_digest.as_slice()).execute(&h.pool).await?;
            sqlx::query("SELECT game_world_reset_initialize(encode($1,'hex')::uuid,$2,$3,$4,$5,$6,'TIBIA_SERVER_SAVE_BERLIN_06',1)")
                .bind(id(42).as_slice()).bind(forge_world.base().digest().as_slice())
                .bind("f-p18-forge-bundle")
                .bind(generation.identity().server_artifact_digest().as_slice())
                .bind(generation.identity().client_artifact_digest().as_slice())
                .bind(frame_digest.as_slice()).execute(&h.pool).await?;
            item_look_fixtures::seed_main_backpack(&h, &[]).await?;
            let (dust, cap) = if matches!(case, Case::Refusals) {
                (4600_i64, 4600_i16)
            } else {
                (1000, 1000)
            };
            seed_dust(&h, dust, cap).await?;
            let mut admitted = deps.admitted;
            admitted.first_entry = FirstEntryOutcome::Positioned;
            admitted.item_fence = Some(fence);
            let mut capabilities = vec![4, 6, 12, 14, 152];
            if !matches!(case, Case::History) {
                capabilities.push(CAPABILITY_REFUSAL_DETAIL_V1);
                capabilities.sort_unstable();
            }
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
                &capabilities,
            )
            .ok_or("Forge capabilities")?;
            match case {
                Case::History => paid_operations(&h, &owner, &mut admitted).await?,
                Case::Refusals => refusals(&h, &owner, &mut admitted).await?,
                Case::Stale => stale(&h, &owner, &mut admitted).await?,
                Case::Resume => {
                    let gameplay = owner
                        .current_quest_fence(admitted.game_session_id)
                        .await
                        .map_err(|()| "initial Forge fence")?
                        .ok_or("active Forge session")?;
                    assert!(owner.track_restored(
                        admitted.game_session_id,
                        deps.actor,
                        &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
                        gameplay,
                    ));
                    Box::pin(resume_fusion(&h, &owner, admitted)).await?;
                }
            }
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            eprintln!("POSTGRES_CASE_COMPLETED {name}");
            Ok(())
        })
    })
}

fn boot_forge_world(
    world: crate::foundation::WorldId,
    channel: crate::foundation::ChannelId,
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    use crate::map::{self, boot, facts::ItemDefinition, overlay::TilePos};

    const FORGE: &str = "oteryn:item.tibia.i37122";
    const BOX: &str = "oteryn:item.tibia.i2854";
    let index = native.item_index().ok_or("Forge item index")?;
    let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
    // The existing bundle fixture places the Forge on the client's tile.
    let (bytes, bundle) = boot::tests::bundle_with_item_ids(
        (BOX, reference(BOX).ok_or("backpack definition")?.get() - 1),
        (FORGE, reference(FORGE).ok_or("Forge definition")?.get() - 1),
    );
    let base = map::load(&bytes, &bundle).map_err(debug)?;
    boot::boot(
        &bytes,
        &boot::BootPins {
            map_revision: map::overlay::map_revision(&base),
            bundle,
            start: TilePos {
                x: 7,
                y: 0,
                floor: -7,
            },
        },
        world,
        channel,
        |key| {
            Some(ItemDefinition {
                reference: reference(key)?,
                solid: Some(key == BOX),
                blocks_projectile: false,
                pickupable: false,
                door: false,
            })
        },
    )
    .map_err(debug)
}

// The shared Forge scenario seeds the same native chain, but has no callback.
async fn seed_dust(h: &Harness, dust: i64, cap: i16) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_character_forge_dust(character_id,balance,dust_limit) VALUES(encode($1,'hex')::uuid,0,100)").bind(id(41).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_forge_dust_entries(entry_id,character_id,kind,cause,cause_occurrence_id,transaction_id,amount,lost_amount,balance_before,balance_after,dust_limit_before,dust_limit_after) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'GAIN','creature_kill',encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5,0,0,$5,$6,$6)")
        .bind(id(225).as_slice()).bind(id(41).as_slice()).bind(id(226).as_slice()).bind(id(227).as_slice()).bind(dust).bind(cap).execute(&mut *tx).await?;
    sqlx::query("UPDATE game_character_forge_dust SET balance=$1,dust_limit=$2,last_entry_id=encode($3,'hex')::uuid WHERE character_id=encode($4,'hex')::uuid")
        .bind(dust).bind(cap).bind(id(225).as_slice()).bind(id(41).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn paid_operations(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    seed_bank(h).await?;
    seed_items(h, &[(103, EXALTED_CORE_KEY, 3, 0)]).await?;
    // Crystal 201189f8 src/creatures/players/player.cpp:10545–10768 and
    // config.lua.dist:198–204: 65% boosted success and 50% tier-loss protection.
    // player.cpp:10843–10846 indexes transfer fees by receiver result tier.
    let mut boosted = request(Operation::Fusion, 120);
    boosted.boost = true;
    boosted.occurrence = occurrence_for(h, 120, |roll| roll[0] == 64 && roll[2] < 7400).await?;
    let mut protected = request(Operation::Fusion, 121);
    protected.protect = true;
    protected.occurrence = occurrence_for(h, 121, |roll| roll[0] >= 50 && roll[1] == 50).await?;
    let cases = [
        (
            boosted,
            [(101, SWORD, 1, 0), (102, SWORD, 1, 0)],
            true,
            0,
            (1, None),
            25_000,
        ),
        (
            protected,
            [(104, CLASS_FOUR, 1, 1), (105, CLASS_FOUR, 1, 1)],
            false,
            8,
            (1, Some(1)),
            20_000_000,
        ),
        (
            request(Operation::Transfer, 122),
            [(106, CLASS_FOUR, 1, 0), (107, OTHER_CLASS_FOUR, 1, 2)],
            true,
            0,
            (1, None),
            8_000_000,
        ),
    ];
    let mut observed = Vec::new();
    let mut expected_bank = bank(h).await?;
    for (intent, items, succeeded, bonus, (receiver, donor), fee) in cases {
        cooldown_elapsed(h).await?;
        seed_items(h, &items).await?;
        let (intent, (status, result)) =
            exchange_pair(owner, admitted, intent, PairSelection::default()).await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(result["applied"], true);
        assert_eq!(result["succeeded"], succeeded);
        assert_eq!(result["bonus"], bonus);
        assert_eq!(result["reason"], Value::Null);
        assert_eq!(result["result"]["first_tier"], receiver);
        assert_eq!(result["result"]["second_tier"], serde_json::json!(donor));
        assert_eq!(result["result"]["gold_spent"], fee);
        assert_eq!(result["result"]["cores_spent"], 1);
        let left = 2_i64 - i64::try_from(observed.len())?;
        let dust = 700 + 100 * left;
        assert_eq!(result["result"]["dust"], dust);
        assert_eq!(balances(h).await?, (dust, 1000, 0, left));
        expected_bank -= fee;
        assert_eq!(bank(h).await?, expected_bank);
        item_state(h, id(items[0].0), Some(receiver)).await?;
        item_state(h, id(items[1].0), donor).await?;
        receipt(h, intent, &result, Some((100, 1, fee))).await?;
        let after = assets(h).await?;
        assert_eq!(
            exchange(owner, admitted, intent).await?,
            (status, result.clone())
        );
        assert_eq!(assets(h).await?, after);
        observed.push(result);
    }
    let (status, history) = exchange(owner, admitted, request(Operation::QueryHistory, 0)).await?;
    assert_eq!(status, CommandStatus::Accepted);
    let history = history.as_array().ok_or("Forge history array")?;
    assert_eq!(history.len(), 3);
    for (index, (row, receipt)) in history.iter().zip(observed.iter().rev()).enumerate() {
        assert_eq!(row["ordinal"], 3 - index);
        assert_eq!(&row["receipt"], receipt);
    }
    let mut panel = ItemForgePanel {
        decoded: reply::decode(&serde_json::to_vec(history)?),
        ..Default::default()
    };
    let rendered = panel_text(&panel);
    assert!(
        rendered.contains("History #3\nTier transfer: succeeded; attempt applied"),
        "{rendered}"
    );
    assert!(
        rendered.contains("History #2\nFusion: failed; attempt applied"),
        "{rendered}"
    );
    assert!(
        rendered.contains("History #1\nFusion: succeeded; attempt applied"),
        "{rendered}"
    );
    panel.decoded = reply::decode(&serde_json::to_vec(&observed[2])?);
    let rendered = panel_text(&panel);
    assert!(
        rendered.contains("Dust: 700 / 1000\nSpent: 8000000 gold, 1 cores, 0 slivers"),
        "{rendered}"
    );
    Ok(())
}

async fn refusals(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    let initial = assets(h).await?;
    assert_eq!(
        exchange_raw(owner, admitted, &[0xff]).await?,
        (
            CommandStatus::Rejected,
            RefusalReason::InvalidRequest.encode().to_vec()
        ),
    );
    assert_eq!(
        exchange_typed(owner, admitted, COMMAND_TYPE_FORGE_DUST_QUERY, &[0xff]).await?,
        (
            CommandStatus::Rejected,
            RefusalReason::InvalidRequest.encode().to_vec()
        ),
    );
    assert_eq!(assets(h).await?, initial);
    let before_reservations: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_forge_reservations")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(before_reservations, 0);

    let mut needs_core = request(Operation::Fusion, 130);
    needs_core.boost = true;
    // Crystal 201189f8 player.cpp:10560–10572 checks cores before applying
    // outcome bonuses. Even a waived-core roll needs the nominal core.
    needs_core.occurrence = occurrence_for(h, 130, |roll| {
        roll[0] < 65 && (9000..9500).contains(&roll[2])
    })
    .await?;
    let mut needs_gold = request(Operation::Fusion, 131);
    needs_gold.occurrence = occurrence_for(h, 131, |roll| roll[0] < 50 && roll[2] < 7400).await?;
    for (request, items, expected) in [
        (
            needs_core,
            [(101, SWORD, 1, 0), (102, SWORD, 1, 0)],
            RefusalReason::InsufficientCores,
        ),
        (
            needs_gold,
            [(104, SWORD, 1, 0), (105, SWORD, 1, 0)],
            RefusalReason::InsufficientGold,
        ),
        (
            request(Operation::Transfer, 132),
            [(106, CLASS_FOUR, 1, 0), (107, OTHER_CLASS_FOUR, 1, 1)],
            RefusalReason::WrongTier,
        ),
        (
            request(Operation::ConvergenceFusion, 133),
            [(108, SWORD, 1, 0), (109, SWORD, 1, 0)],
            RefusalReason::ConvergenceRules,
        ),
        (
            request(Operation::Transfer, 137),
            [(110, SWORD, 1, 0), (111, CLASS_FOUR, 1, 2)],
            RefusalReason::WrongClassification,
        ),
        (
            request(Operation::Fusion, 138),
            [(112, "oteryn:item.tibia.i3031", 1, 0), (113, SWORD, 1, 0)],
            RefusalReason::UnsupportedItem,
        ),
    ] {
        cooldown_elapsed(h).await?;
        seed_items(h, &items).await?;
        let before = assets(h).await?;
        let (next, wire, result) = pair_response(owner, *admitted, request, (1, 0)).await?;
        *admitted = next;
        assert_eq!(
            result?,
            (CommandStatus::Rejected, expected.encode().to_vec())
        );
        assert_eq!(
            exchange_raw(owner, admitted, &wire).await?,
            (CommandStatus::Rejected, expected.encode().to_vec()),
        );
        assert_eq!(assets(h).await?, before, "{expected:?}");
    }
    for (operation, tag, expected) in [
        (
            Operation::SliversToCores,
            134,
            RefusalReason::InsufficientSlivers,
        ),
        (Operation::DustLimit, 139, RefusalReason::MaximumDustLimit),
    ] {
        cooldown_elapsed(h).await?;
        let before = assets(h).await?;
        let intent = request(operation, tag).encode().ok_or("resource request")?;
        assert_eq!(
            exchange_raw(owner, admitted, &intent).await?,
            (CommandStatus::Rejected, expected.encode().to_vec()),
        );
        assert_eq!(assets(h).await?, before, "{expected:?}");
    }
    // Fix the capacity at one centi-ounce while free backpack slots remain.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_adm_g10_capacity VALUES(encode($1,'hex')::uuid,1,encode($2,'hex')::uuid)",
    )
    .bind(id(41).as_slice())
    .bind(id(249).as_slice())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    cooldown_elapsed(h).await?;
    let before = assets(h).await?;
    let intent = request(Operation::DustToSlivers, 140)
        .encode()
        .ok_or("weight request")?;
    assert_eq!(
        exchange_raw(owner, admitted, &intent).await?,
        (
            CommandStatus::Rejected,
            RefusalReason::Overweight.encode().to_vec()
        ),
    );
    assert_eq!(assets(h).await?, before);
    sqlx::query("DELETE FROM game_adm_g10_capacity")
        .execute(&h.pool)
        .await?;
    let filler: Vec<_> = (150..158)
        .map(|seed| (seed, "oteryn:item.tibia.i3031", 1, 0))
        .collect();
    seed_items(h, &filler).await?;
    cooldown_elapsed(h).await?;
    let before = assets(h).await?;
    let intent = request(Operation::DustToSlivers, 135)
        .encode()
        .ok_or("capacity request")?;
    assert_eq!(
        exchange_raw(owner, admitted, &intent).await?,
        (
            CommandStatus::Rejected,
            RefusalReason::NoRoom.encode().to_vec()
        ),
    );
    assert_eq!(assets(h).await?, before);

    sqlx::query("UPDATE game_forge_cooldowns SET next_action_at=9223372036854770000")
        .execute(&h.pool)
        .await?;
    let before = assets(h).await?;
    assert_eq!(
        exchange_raw(
            owner,
            admitted,
            &request(Operation::DustToSlivers, 136)
                .encode()
                .ok_or("cooldown request")?
        )
        .await?,
        (
            CommandStatus::Rejected,
            RefusalReason::Busy.encode().to_vec()
        ),
    );
    assert_eq!(assets(h).await?, before);
    Ok(())
}

async fn stale(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    seed_bank(h).await?;
    seed_items(h, &[(101, SWORD, 1, 0), (102, SWORD, 1, 0)]).await?;
    let inventory = owner
        .observe_character_inventory(
            admitted.runtime_actor.ok_or("Forge actor")?,
            admitted.game_session_id,
        )
        .await
        .ok_or("Forge inventory")?;
    let mut view = crate::gameplay_transport::item_view::SessionItemView::resume(
        admitted.continuity.item_view,
    )
    .with_equip_drop();
    let delta = view
        .inventory_committed(inventory)
        .map_err(debug)?
        .ok_or("inventory delta")?;
    let shown = item_view::decode_character_inventory_with_equip_drop(&delta.payload, true)
        .map_err(debug)?;
    let mut intent = request(Operation::Fusion, 140);
    intent.first_item = Some(shown.entries.get(1).ok_or("receiver")?.handle);
    intent.second_item = Some(shown.entries.first().ok_or("donor")?.handle);
    let before = assets(h).await?;
    sqlx::query("UPDATE game_durability_reconnect_sessions SET current_generation=current_generation+1 WHERE game_session_id=encode($1,'hex')::uuid")
        .bind(admitted.game_session_id.as_bytes().as_slice()).execute(&h.pool).await?;
    assert_eq!(
        owner
            .item_forge(
                *admitted,
                admitted.continuity.next_command_id,
                intent,
                Some(&view)
            )
            .await,
        Some(RefusalReason::SessionStale.encode().to_vec()),
    );
    let reservations: i64 = sqlx::query_scalar("SELECT count(*) FROM game_forge_reservations")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(reservations, 0);
    assert_eq!(assets(h).await?, before);
    Ok(())
}

type PairResponse = (
    AdmittedSession,
    Vec<u8>,
    TestResult<(CommandStatus, Vec<u8>)>,
);

// The shared pair fixture expects JSON and a terminal reply. Read the same
// live inventory snapshot here for typed refusals and a deliberately lost reply.
async fn pair_response(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    mut intent: Request,
    indices: (usize, usize),
) -> TestResult<PairResponse> {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let driving = async {
        let inventory = read_inventory(&mut client).await?;
        intent.first_item = Some(
            inventory
                .entries
                .get(indices.0)
                .ok_or("receiver handle")?
                .handle,
        );
        intent.second_item = Some(
            inventory
                .entries
                .get(indices.1)
                .ok_or("donor handle")?
                .handle,
        );
        let wire = intent.encode().ok_or("Forge pair request")?;
        let result = send_command(
            &mut client,
            admitted.continuity.connection_generation,
            admitted.continuity.next_command_id,
            COMMAND_TYPE_ITEM_FORGE,
            &wire,
        )
        .await;
        client.shutdown().await?;
        client.read_to_end(&mut Vec::new()).await?;
        Ok::<_, Box<dyn std::error::Error>>((wire.to_vec(), result))
    };
    let (end, driven) =
        tokio::time::timeout(Duration::from_secs(45), together(serving, driving)).await?;
    let (wire, result) = driven?;
    let ConnectionEnd::AdmittedThenDisconnected(next) = end else {
        return Err(format!("Forge connection ended with {end:?}").into());
    };
    Ok((next, wire, result))
}

async fn read_inventory(client: &mut DuplexStream) -> TestResult<item_view::CharacterInventory> {
    let mut inventory = None;
    loop {
        let frame = item_look_fixtures::read_frame(client).await?;
        let envelope = protocol::decode_wire_envelope(&frame).map_err(debug)?;
        match envelope.message_type() {
            MessageType::SnapshotChunk => {
                let (_, domains) =
                    protocol::decode_snapshot_chunk(envelope.payload()).map_err(debug)?;
                if let Some(domain) = domains
                    .into_iter()
                    .find(|domain| domain.domain_id == item_view::STATE_DOMAIN_CHARACTER_INVENTORY)
                {
                    inventory = Some(
                        item_view::decode_character_inventory_with_equip_drop(domain.payload, true)
                            .map_err(debug)?,
                    );
                }
            }
            MessageType::SnapshotCommit => {
                return inventory.ok_or_else(|| "Forge client inventory snapshot missing".into());
            }
            _ => {}
        }
    }
}

async fn resume_fusion(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    use crate::durability::{DurabilityRoot, character_forge_dust::ForgeCommitPhase};
    use crate::foundation::{CommandId, CommandRef};

    seed_bank(h).await?;
    seed_items(
        h,
        &[
            (101, SWORD, 1, 0),
            (102, SWORD, 1, 0),
            (103, "oteryn:item.tibia.i3035", 7, 0),
        ],
    )
    .await?;
    let mut intent = request(Operation::Fusion, 145);
    intent.occurrence = occurrence_for(h, 145, |roll| roll[0] < 50 && roll[2] < 7400).await?;
    let original_id = CommandId::new(admitted.continuity.next_command_id)?;
    let reference = CommandRef::new(admitted.game_session_id, original_id);
    let (result, ack_lost, read_failed) = DurabilityRoot::with_forge_receipt_faults(
        pair_response(owner, admitted, intent, (2, 1)),
        ForgeCommitPhase::Effects,
        true,
    )
    .await;
    assert!(ack_lost && read_failed);
    let (lost, wire, response) = result?;
    assert!(
        response.is_err(),
        "the first transport received a terminal result"
    );
    assert!(
        owner
            .states
            .command_ingress
            .pending_reconciliation(reference)
    );
    h.root.await_ready().await?;
    let expected: Value = sqlx::query_scalar(
        "SELECT reply FROM game_forge_operations WHERE occurrence_id=encode($1,'hex')::uuid",
    )
    .bind(intent.occurrence.as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(expected["succeeded"], true);
    assert_eq!(expected["result"]["first_tier"], 1);
    assert_eq!(expected["result"]["gold_spent"], 25_000);
    // Crystal 201189f8 src/creatures/players/player.cpp:10545–10768 calls
    // removeMoney for the fusion fee. Oteryn spends carried gold before bank gold.
    let fee: (i64, i64) = sqlx::query_as(
        "SELECT f.burned_gold_units,f.bank_debit_gold_units
         FROM game_item_fee_burns f JOIN game_forge_operations p USING(transaction_id)
         WHERE p.occurrence_id=encode($1,'hex')::uuid",
    )
    .bind(intent.occurrence.as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(fee, (700, 24_300));
    assert_eq!(bank(h).await?, 999_975_700);
    assert_eq!(balances(h).await?, (900, 1000, 0, 0));
    item_state(h, id(101), Some(1)).await?;
    item_state(h, id(102), None).await?;
    let after_commit = assets(h).await?;
    assert_eq!(
        owner
            .lose_control_for_cause(lost, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded,
    );
    let (mut resumed, replay) = super::item_mutation_receipt::resume_replay_command(
        owner,
        lost,
        reference,
        COMMAND_TYPE_ITEM_FORGE,
        &wire,
        admitted.continuity.server_sequence,
    )
    .await?;
    assert_eq!(serde_json::from_slice::<Value>(&replay)?, expected);
    assert!(
        !owner
            .states
            .command_ingress
            .pending_reconciliation(reference)
    );
    assert_eq!(
        exchange_raw(owner, &mut resumed, &wire).await?,
        (CommandStatus::Accepted, replay)
    );
    assert_eq!(assets(h).await?, after_commit);
    let intent = Request::decode(&wire).ok_or("replayed Forge request")?;
    receipt(h, intent, &expected, Some((100, 0, 25_000))).await
}

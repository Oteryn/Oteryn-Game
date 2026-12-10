use super::fixture::{Harness, debug, id, run};
use super::imbuement_fixtures::{exchange, exchange_raw};
use super::item_look_fixtures::{read_frame, seed_main_backpack};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{MessageType, MovementLocalPosition, decode_wire_envelope};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
    serve_admitted,
};
use oteryn_protocol_oteryn::imbuement::{
    CAPABILITY_IMBUE_V1, CAPABILITY_IMBUEMENT_SCROLL_CATALOGUE_V1, COMMAND_TYPE_IMBUEMENT,
    ImbuementAction, ImbuementRequest, ImbuementResult, decode_imbuement_reply,
    encode_imbuement_request,
};
use oteryn_protocol_oteryn::item_view::{
    ItemHandle, STATE_DOMAIN_CHARACTER_INVENTORY, decode_character_inventory_with_equip_drop,
};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, MapUseTarget, UseDisposition, UseIntent, UseTarget, decode_use_result,
    encode_item_use_intent,
};
use oteryn_protocol_oteryn::{CommandStatus, decode_command_result, decode_snapshot_chunk};
use std::num::NonZeroU32;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

const BAG: &str = "oteryn:item.tibia.i2854";
const SHRINE: &str = "oteryn:item.tibia.i25060";
const GOLD: &str = "oteryn:item.tibia.i3031";
const CRYSTAL: &str = "oteryn:item.tibia.i3043";
const CHARM: &str = "oteryn:item.tibia.i11444";
const TOOTH: &str = "oteryn:item.tibia.i10311";
const SWORD: &str = "oteryn:item.tibia.i3264";
const BLANK: &str = "oteryn:item.tibia.i51442";
const INTRICATE_STRIKE: &str = "oteryn:item.tibia.i51742";
const ETCHER: &str = "oteryn:item.tibia.i51443";

#[test]
fn f_p21_inscribed_scroll_recovers_lost_apply_ack_then_etcher_clears_it() -> TestResult {
    run_case(
        "f_p21_inscribed_scroll_recovers_lost_apply_ack_then_etcher_clears_it",
        || {
            with_shrine(
                "f_p21_scroll_journey",
                true,
                true,
                &[
                    (SWORD, 1),
                    (BLANK, 1),
                    (CHARM, 25),
                    (TOOTH, 25),
                    (CRYSTAL, 7),
                    (ETCHER, 1),
                ],
                async |h, owner, admitted, index| {
                    let reference = |key| {
                        index
                            .definition_ref("Item", key, "definition-r1")
                            .ok_or("item ref")
                    };
                    let blank = reference(BLANK)?;
                    let sword = reference(SWORD)?;
                    let scroll = reference(INTRICATE_STRIKE)?;
                    let etcher = reference(ETCHER)?;
                    let (admitted, status, reply) = exchange(
                        owner,
                        blank,
                        admitted,
                        1,
                        Some(ImbuementAction::Query),
                        true,
                    )
                    .await?;
                    assert_eq!(status, CommandStatus::Accepted);
                    let offers = reply
                        .and_then(|reply| reply.window)
                        .ok_or("blank scroll window")?
                        .offers;
                    let offer = offers
                        .iter()
                        .position(|offer| (offer.family, offer.tier) == (1, 2))
                        .ok_or("Intricate Strike")?;
                    // Crystal 201189f8 src/creatures/players/imbuements/imbuements.cpp:409–426
                    // limits inscription to Intricate and Powerful. Current Tibia fees:
                    // https://www.tibia.com/news/?subtopic=newsarchive&id=8396
                    assert_eq!(offers[offer].gold, 60_000);
                    let inscribe = ImbuementAction::Apply {
                        slot: 0,
                        imbuement: u8::try_from(offer)?,
                    };
                    let mut sent = Vec::new();
                    let (admitted, status, bytes) = exchange_raw(
                        owner,
                        blank,
                        admitted,
                        2,
                        COMMAND_TYPE_IMBUEMENT,
                        |handle| {
                            sent = encode_imbuement_request(&ImbuementRequest {
                                item: handle.ok_or("blank scroll handle")?,
                                action: inscribe,
                            })
                            .map_err(debug)?;
                            Ok(sent.clone())
                        },
                    )
                    .await?;
                    assert_eq!(status, CommandStatus::Accepted);
                    assert_eq!(
                        decode_imbuement_reply(&bytes).map_err(debug)?.result,
                        ImbuementResult::Ok
                    );
                    let fee: (i16, i16, i64, String) = sqlx::query_as(
                        "SELECT category,tier,fee_gold_units,output_production_key
                     FROM game_item_imbuement_records WHERE command_id=2",
                    )
                    .fetch_one(&h.pool)
                    .await?;
                    assert_eq!(fee, (0, 2, 60_000, INTRICATE_STRIKE.into()));
                    assert_eq!(quantity(h, BLANK).await?, 0);
                    assert_eq!(quantity(h, INTRICATE_STRIKE).await?, 1);
                    assert_eq!(quantity(h, CHARM).await?, 5);
                    assert_eq!(quantity(h, TOOTH).await?, 0);
                    assert_eq!(quantity(h, CRYSTAL).await?, 1);

                    let (admitted, status, bytes) =
                        exchange_raw(owner, sword, admitted, 2, COMMAND_TYPE_IMBUEMENT, |_| {
                            Ok(sent)
                        })
                        .await?;
                    let reply = oteryn_protocol_oteryn::imbuement::decode_imbuement_reply(&bytes)
                        .map_err(debug)?;
                    assert_eq!(
                        (status, reply.result),
                        (CommandStatus::DuplicateReplay, ImbuementResult::Ok)
                    );
                    assert_eq!(quantity(h, INTRICATE_STRIKE).await?, 1);

                    let admitted = use_on(owner, admitted, 3, scroll, sword, true).await?;
                    let installed: (i16, i16, i16, String, i64) = sqlx::query_as(
                        "SELECT slot,category,tier,imbuement_key,remaining_ms
                     FROM game_item_imbuements JOIN game_item_instances USING(item_instance_id)
                     WHERE definition_production_key=$1",
                    )
                    .bind(SWORD)
                    .fetch_one(&h.pool)
                    .await?;
                    // Crystal 201189f8 src/creatures/players/player.cpp:2777–2867
                    // applies the scroll to the first free slot for 72,000 seconds.
                    assert_eq!(
                        installed,
                        (0, 0, 2, "oteryn:imbuement.strike".into(), 72_000_000)
                    );
                    assert_eq!(quantity(h, INTRICATE_STRIKE).await?, 0);
                    assert_eq!(quantity(h, CRYSTAL).await?, 1);

                    use_on(owner, admitted, 4, etcher, sword, false).await?;
                    // Crystal 201189f8 src/creatures/players/player.cpp:2729–2775.
                    assert_eq!(quantity(h, ETCHER).await?, 0);
                    let (slots, burns, writes, uses): (i64, i64, i64, i64) = sqlx::query_as(
                        "SELECT (SELECT count(*) FROM game_item_imbuements),
                            (SELECT count(*) FROM game_item_fee_burns),
                            (SELECT count(*) FROM game_item_imbuement_records),
                            (SELECT count(*) FROM game_item_imbuement_item_records)",
                    )
                    .fetch_one(&h.pool)
                    .await?;
                    assert_eq!((slots, burns, writes, uses), (0, 1, 1, 2));
                    assert_eq!(quantity(h, CRYSTAL).await?, 1);
                    Ok(())
                },
            )
        },
    )
}

#[test]
fn f_p21_shrine_refusals_keep_inventory_slots_and_burns_unchanged() -> TestResult {
    run_case(
        "f_p21_shrine_refusals_keep_inventory_slots_and_burns_unchanged",
        || {
            for (name, shrine, charms, expected) in [
                (
                    "f_p21_wrong_station",
                    false,
                    20,
                    ImbuementResult::RequirementNotMet,
                ),
                (
                    "f_p21_missing_materials",
                    true,
                    19,
                    ImbuementResult::MaterialsMissing,
                ),
                (
                    "f_p21_missing_gold",
                    true,
                    20,
                    ImbuementResult::InsufficientFunds,
                ),
            ] {
                with_shrine(
                    name,
                    shrine,
                    false,
                    &[(SWORD, 1), (CHARM, charms)],
                    async |h, owner, mut admitted, index| {
                        let sword = index
                            .definition_ref("Item", SWORD, "definition-r1")
                            .ok_or("sword")?;
                        let before = stock(h).await?;
                        let mut expired = None;
                        (admitted, _, _) = exchange_raw(
                            owner,
                            sword,
                            admitted,
                            1,
                            oteryn_protocol_oteryn::imbuement::COMMAND_TYPE_IMBUEMENT,
                            |handle| {
                                expired = handle;
                                query_payload(handle)
                            },
                        )
                        .await?;
                        for (id, label, action, well_formed, expected) in [
                            (2, "malformed", None, false, None),
                            (
                                3,
                                "invalid slot",
                                Some(ImbuementAction::Clear { slot: 2 }),
                                true,
                                Some(ImbuementResult::NotAllowed),
                            ),
                            (
                                4,
                                "station, material, or gold gate",
                                Some(ImbuementAction::Apply {
                                    slot: 0,
                                    imbuement: 0,
                                }),
                                true,
                                Some(expected),
                            ),
                            (
                                5,
                                "premium restriction",
                                Some(ImbuementAction::Apply {
                                    slot: 0,
                                    imbuement: 1,
                                }),
                                true,
                                Some(ImbuementResult::RequirementNotMet),
                            ),
                        ] {
                            let (next, status, reply) =
                                exchange(owner, sword, admitted, id, action, well_formed).await?;
                            admitted = next;
                            assert_eq!(
                                status,
                                if expected.is_some() {
                                    CommandStatus::Accepted
                                } else {
                                    CommandStatus::Rejected
                                },
                                "{label}"
                            );
                            assert_eq!(reply.map(|reply| reply.result), expected, "{label}");
                            assert_eq!(stock(h).await?, before, "{label}");
                        }
                        let (_, status, bytes) = exchange_raw(
                            owner,
                            sword,
                            admitted,
                            6,
                            oteryn_protocol_oteryn::imbuement::COMMAND_TYPE_IMBUEMENT,
                            |current| {
                                assert!(expired.is_some());
                                assert_ne!(current, expired);
                                query_payload(expired)
                            },
                        )
                        .await?;
                        assert_eq!(status, CommandStatus::Accepted);
                        assert_eq!(
                            oteryn_protocol_oteryn::imbuement::decode_imbuement_reply(&bytes)
                                .map_err(debug)?
                                .result,
                            ImbuementResult::NotAllowed
                        );
                        assert_eq!(stock(h).await?, before, "expired handle");
                        Ok(())
                    },
                )?;
            }
            Ok(())
        },
    )
}

fn query_payload(handle: Option<ItemHandle>) -> TestResult<Vec<u8>> {
    encode_imbuement_request(&ImbuementRequest {
        item: handle.ok_or("carried item handle")?,
        action: ImbuementAction::Query,
    })
    .map_err(debug)
}

async fn quantity(h: &Harness, key: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT COALESCE(sum(quantity),0)::bigint FROM game_item_instances WHERE definition_production_key=$1 AND lifecycle=1")
        .bind(key).fetch_one(&h.pool).await?)
}

async fn stock(h: &Harness) -> TestResult<(Vec<(String, i64, i16)>, i64, i64, i64)> {
    Ok((
        sqlx::query_as("SELECT definition_production_key,quantity,lifecycle FROM game_item_instances ORDER BY item_instance_id").fetch_all(&h.pool).await?,
        sqlx::query_scalar("SELECT count(*) FROM game_item_imbuements").fetch_one(&h.pool).await?,
        sqlx::query_scalar("SELECT count(*) FROM game_item_fee_burns").fetch_one(&h.pool).await?,
        sqlx::query_scalar("SELECT count(*) FROM game_item_imbuement_records").fetch_one(&h.pool).await?,
    ))
}

async fn use_on(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command: u64,
    source: NonZeroU32,
    target: NonZeroU32,
    lose_ack: bool,
) -> TestResult<AdmittedSession> {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let driver = async {
        let (mut source_handle, mut target_handle) = (None, None);
        loop {
            let raw = read_frame(&mut client).await?;
            let frame = decode_wire_envelope(&raw)?;
            if frame.message_type() == MessageType::SnapshotChunk {
                let (_, domains) = decode_snapshot_chunk(frame.payload())?;
                for domain in domains
                    .into_iter()
                    .filter(|domain| domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY)
                {
                    let inventory =
                        decode_character_inventory_with_equip_drop(domain.payload, true)
                            .map_err(debug)?;
                    for item in inventory.entries {
                        if item.item_definition_ref == source {
                            source_handle = Some(item.handle);
                        }
                        if item.item_definition_ref == target {
                            target_handle = Some(item.handle);
                        }
                    }
                }
            }
            if frame.message_type() == MessageType::SnapshotCommit {
                break;
            }
        }
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(source_handle.ok_or("source handle")?),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Item(target_handle.ok_or("target handle")?)),
            use_with_position: None,
        })
        .map_err(debug)?;
        let frame = oteryn_protocol_oteryn::encode_client_command(
            admitted.continuity.connection_generation,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id: command,
                command_type: COMMAND_TYPE_USE_INTENT,
                payload: &payload,
            },
        )?;
        crate::gameplay_transport::tcp_tls::write_frame(&mut client, &frame).await?;
        client.shutdown().await?;
        if lose_ack {
            return Ok(payload);
        }
        loop {
            let raw = read_frame(&mut client).await?;
            let frame = decode_wire_envelope(&raw)?;
            if frame.message_type() == MessageType::CommandResult {
                let result = decode_command_result(frame.payload())?;
                if result.command_id == command {
                    assert_eq!(result.status, CommandStatus::Accepted);
                    assert_eq!(
                        decode_use_result(result.payload).map_err(debug)?,
                        UseDisposition::Committed
                    );
                    return Ok::<_, Box<dyn std::error::Error>>(payload);
                }
            }
        }
    };
    let serving = async {
        let serving = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
        let end = if lose_ack {
            crate::gameplay_transport::imbuement::IMBUEMENT_ITEM_LOST_ACK
                .scope((), serving)
                .await
        } else {
            serving.await
        };
        drop(server);
        end
    };
    let (end, result) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::join!(serving, driver)
    })
    .await?;
    let payload = result?;
    let ConnectionEnd::AdmittedThenDisconnected(ended) = end else {
        return Err(format!("USE connection ended with {end:?}").into());
    };
    if !lose_ack {
        return Ok(ended);
    }
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::connection::ControlLossResult;
    super::maintain_ready(owner.root).await?;
    assert_eq!(
        owner
            .lose_control_for_cause(ended, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded,
    );
    let (resumed, reply) = super::item_mutation_receipt::resume_replay_command(
        owner,
        ended,
        CommandRef::new(
            ended.game_session_id,
            CommandId::new(command).map_err(debug)?,
        ),
        COMMAND_TYPE_USE_INTENT,
        &payload,
        admitted.continuity.server_sequence,
    )
    .await?;
    assert_eq!(
        decode_use_result(&reply).map_err(debug)?,
        UseDisposition::Committed
    );
    assert_eq!(resumed.continuity.next_command_id, command + 1);
    Ok(resumed)
}

fn run_case(name: &'static str, scenario: fn() -> TestResult) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name(name.into())
        .stack_size(64 << 20)
        .spawn(move || scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| format!("{name} PostgreSQL thread panicked"))??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn with_shrine(
    name: &'static str,
    shrine: bool,
    premium_active: bool,
    entries: &[(&str, i64)],
    exercise: impl AsyncFnOnce(
        &Harness,
        &ComposedFreshAdmission<'_, '_, '_>,
        AdmittedSession,
        &crate::content::item_ref::ItemDefinitionIndex,
    ) -> TestResult,
) -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, name, true, false).await?;
        let result = async {
            super::reset();
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let mut deps = Dependencies::new()?;
            let (controller, pin) = crate::content::native_gameplay::test_support::activated_with_loot_tables(
                deps.admitted.world_id,
                None,
            );
            let active = controller.active().ok_or("active content")?;
            let native = active.native_gameplay().ok_or("native gameplay")?;
            let index = native.item_index().ok_or("item index")?;
            let beside = if shrine { SHRINE } else { GOLD };
            let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
            let (bytes, pins) = crate::map::boot::tests::bundle_with_item_ids(
                (BAG, reference(BAG).ok_or("bag ref")?.get() - 1),
                (beside, reference(beside).ok_or("adjacent ref")?.get() - 1),
            );
            let base = crate::map::load(&bytes, &pins).map_err(debug)?;
            let map = crate::map::boot::boot(
                &bytes,
                &crate::map::boot::BootPins {
                    map_revision: crate::map::overlay::map_revision(&base),
                    bundle: pins,
                    start: crate::map::overlay::TilePos { x: 6, y: 0, floor: -7 },
                },
                deps.admitted.world_id,
                deps.admitted.channel_id,
                |key| Some(crate::map::facts::ItemDefinition {
                    reference: reference(key)?,
                    solid: Some(key == SHRINE),
                    blocks_projectile: key == SHRINE,
                    pickupable: key != SHRINE,
                    door: false,
                }),
            ).map_err(debug)?;
            let cells = map.movement_cells(deps.room.movement_cells()).map_err(debug)?;
            super::arena_match_fixtures::fixture::runtime_at(
                &mut deps, active, &pin, &map, MovementLocalPosition { x: 6, y: 0, floor: 7 },
            )?;
            let (consumer, clock, activation, _) =
                crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(id(40));
            if premium_active {
                h.root.latch_premium_activation(
                    &activation.activation_id,
                    activation.switch_over_us,
                    activation.switch_over_us + 60_000_000,
                ).await.map_err(debug)?;
            }
            let premium = crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
                consumer, Some(clock), Some(activation), Some(h.root.clone()),
            );
            let recovery = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
            let mut owner = deps.owner(&h, &authority);
            owner.evidence = &recovery.evidence;
            if premium_active {
                owner.premium_coordinator = Some(&premium);
                owner.admit_premium(id(40), deps.admitted.game_session_id);
            }
            owner.active_generation = Some(active);
            owner.movement_cells = (&cells).into();
            deps.initialize(&owner).await;
            let mut admitted = deps.admitted;
            let current = owner.current_quest_fence(admitted.game_session_id).await
                .map_err(|_| "read current fence")?.ok_or("current fence")?;
            let store_current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(admitted.game_session_id).await?.0;
            deps.runtime.lock().await.bind_attacker_lease(
                deps.actor, admitted.game_session_id, store_current.current_character_lease(),
            ).map_err(debug)?;
            admitted.item_fence = Some(current.item_fence());
            admitted.runtime_actor = Some(deps.actor);
            admitted.first_entry = FirstEntryOutcome::Positioned;
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                owner.offered_capabilities(),
                &[4, 6, 11, 12, 14, 15, 18, CAPABILITY_IMBUE_V1, CAPABILITY_IMBUEMENT_SCROLL_CATALOGUE_V1],
            ).ok_or("imbuement capabilities")?;
            sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
                .bind(id(41).as_slice()).execute(&h.pool).await?;
            sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                .bind(id(42).as_slice()).bind(id(43).as_slice())
                .bind(pin.identity().server_artifact_digest().as_slice())
                .bind(pin.identity().client_artifact_digest().as_slice())
                .bind(map.frame_binding_digest(admitted.world_id).as_slice()).execute(&h.pool).await?;
            seed_main_backpack(&h, entries).await?;
            exercise(&h, &owner, admitted, index).await
        }.await;
        h.cleanup().await?;
        result
    })
}

#[test]
fn f_p21_strike_scroll_tiers_apply_before_combat_and_etcher_removes_the_bonus() -> TestResult {
    use crate::gameplay_transport::connection::UseCommand;
    use crate::gameplay_transport::item_move::{EquipmentMove, EquipmentMoveResult};
    use crate::gameplay_transport::item_view::ItemKey;
    use oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence;
    use oteryn_protocol_oteryn::item_view::EquipmentSlot;

    const BASIC: &str = "oteryn:item.tibia.i53769";
    const POWERFUL: &str = "oteryn:item.tibia.i51462";

    run_case(
        "f_p21_strike_scroll_tiers_apply_before_combat_and_etcher_removes_the_bonus",
        || {
            with_shrine(
                "f_p21_strike_tiers",
                true,
                false,
                &[
                    (SWORD, 1),
                    (ETCHER, 3),
                    (BASIC, 1),
                    (INTRICATE_STRIKE, 1),
                    (POWERFUL, 1),
                ],
                async |h, owner, admitted, index| {
                    let reference = |key| {
                        index
                            .definition_ref("Item", key, "definition-r1")
                            .ok_or("item ref")
                    };
                    let sword = reference(SWORD)?;
                    let etcher = reference(ETCHER)?;
                    let actor = admitted.runtime_actor.ok_or("admitted actor")?;
                    let (mut admitted, status, reply) = exchange(
                        owner,
                        sword,
                        admitted,
                        1,
                        Some(ImbuementAction::Query),
                        true,
                    )
                    .await?;
                    assert_eq!(status, CommandStatus::Accepted);
                    let window = reply.and_then(|reply| reply.window).ok_or("sword window")?;
                    // https://www.tibia.com/news/?subtopic=newsarchive&id=8396
                    assert_eq!(
                        window
                            .offers
                            .iter()
                            .filter(|offer| offer.family == 1)
                            .map(|offer| (offer.tier, offer.gold))
                            .collect::<Vec<_>>(),
                        [(1, 7_500), (2, 60_000), (3, 250_000)]
                    );
                    assert_eq!(window.clear_gold, 15_000);

                    let item = ItemKey::Instance(id(71));
                    let session = admitted.game_session_id;
                    let offence = async || {
                        let effects = owner
                            .read_admission_effects(session)
                            .await
                            .map_err(|_| "equipment effects read")?
                            .ok_or("equipment effects")?;
                        Ok::<_, Box<dyn std::error::Error>>(effects.4)
                    };
                    assert_eq!(offence().await?, EquippedOffence::default());
                    // Crystal 201189f8 data/XML/imbuements.xml:26–42 and
                    // src/creatures/players/player.cpp:2777–2867. TibiaWiki Strike entries
                    // describe final critical damage of 15%, 25%, and 50% on a 10% roll.
                    // The equipment owner adds the scroll's contribution to innate 5% / 10%.
                    for (command, key, tier, bonus) in [
                        (2, BASIC, 1_i16, 500_u16),
                        (5, INTRICATE_STRIKE, 2, 1_500),
                        (8, POWERFUL, 3, 4_000),
                    ] {
                        admitted =
                            use_on(owner, admitted, command, reference(key)?, sword, false).await?;
                        let row: (i16, i16, i64) = sqlx::query_as(
                            "SELECT slot,tier,remaining_ms FROM game_item_imbuements",
                        )
                        .fetch_one(&h.pool)
                        .await?;
                        assert_eq!(row, (0, tier, 72_000_000), "{key}");
                        assert_eq!(quantity(h, key).await?, 0);
                        let movement = |command_id| UseCommand {
                            game_session_id: session,
                            command_id,
                            item_fence: admitted.item_fence,
                        };
                        let result = owner
                            .move_equipment(
                                actor,
                                movement(100 + command),
                                EquipmentMove::Equip {
                                    item,
                                    to: EquipmentSlot::RightHand,
                                },
                            )
                            .await;
                        assert!(
                            matches!(result, EquipmentMoveResult::Committed),
                            "{result:?}"
                        );
                        let installed = offence().await?;
                        assert_eq!(
                            (installed.critical_chance, installed.critical_damage),
                            (500, bonus),
                            "{key}"
                        );
                        assert_eq!(
                            installed.critical(1_000, 1_000),
                            1_100 + u32::from(bonus / 10)
                        );
                        assert_eq!(installed.critical(1_000, 1_001), 1_000);
                        let result = owner
                            .move_equipment(
                                actor,
                                movement(200 + command),
                                EquipmentMove::Unequip {
                                    item,
                                    from: EquipmentSlot::RightHand,
                                },
                            )
                            .await;
                        assert!(
                            matches!(result, EquipmentMoveResult::Committed),
                            "{result:?}"
                        );
                        admitted =
                            use_on(owner, admitted, command + 1, etcher, sword, false).await?;
                        let (next, status, reply) = exchange(
                            owner,
                            sword,
                            admitted,
                            command + 2,
                            Some(ImbuementAction::Query),
                            true,
                        )
                        .await?;
                        admitted = next;
                        assert_eq!(status, CommandStatus::Accepted);
                        assert!(
                            reply
                                .and_then(|reply| reply.window)
                                .ok_or("etched sword window")?
                                .applied
                                .is_empty()
                        );
                        assert_eq!(offence().await?, EquippedOffence::default());
                    }
                    assert_eq!(quantity(h, ETCHER).await?, 0);
                    let burns: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_fee_burns")
                        .fetch_one(&h.pool)
                        .await?;
                    assert_eq!(burns, 0);
                    Ok(())
                },
            )
        },
    )
}

#[test]
fn f_p21_resumed_generation_excludes_stale_clear_inscription_and_scroll_writes() -> TestResult {
    use super::house_transfer_fixtures::{RecoverySource, resume_same_session};
    use crate::durability::item_fee_burn::FeeChangeFacts;
    use crate::durability::item_imbuement::{
        ImbuementCommand, ImbuementItemCommand, ImbuementItemWrite, ImbuementMaterialNeed,
        ImbuementWrite, ImbuementWriteError,
    };
    use crate::durability::item_mint::TypedDefinitionRef;
    use crate::gameplay_transport::{
        connection::ControlLossResult, item_ref_admission::generation_item_facts,
    };
    use oteryn_gameplay_items::imbuement::IMBUEMENT_CATALOGUE_REVISION;

    run_case(
        "f_p21_resumed_generation_excludes_stale_clear_inscription_and_scroll_writes",
        || {
            with_shrine(
                "f_p21_generation_fence",
                true,
                true,
                &[
                    (SWORD, 1),
                    (BLANK, 1),
                    (CHARM, 40),
                    (TOOTH, 25),
                    (CRYSTAL, 9),
                ],
                async |h, owner, admitted, index| {
                    let sword = index
                        .definition_ref("Item", SWORD, "definition-r1")
                        .ok_or("sword ref")?;
                    let session = admitted.game_session_id;
                    let (lost, status, reply) = exchange(
                        owner,
                        sword,
                        admitted,
                        1,
                        Some(ImbuementAction::Apply {
                            slot: 0,
                            imbuement: 0,
                        }),
                        true,
                    )
                    .await?;
                    assert_eq!(status, CommandStatus::Accepted);
                    assert_eq!(reply.ok_or("applied reply")?.result, ImbuementResult::Ok);
                    let caps = lost.continuity.selected_capabilities.as_slice();
                    let token = RecoverySource::token(82)?;
                    super::maintain_ready(owner.root).await?;
                    assert_eq!(
                        owner
                            .lose_control_for_cause(lost, Duration::ZERO, None)
                            .await,
                        ControlLossResult::Recorded
                    );
                    super::maintain_ready(owner.root).await?;
                    let resumed = resume_same_session(owner, session, &token, 82, caps).await?;
                    assert_eq!(
                        resumed.continuity.connection_generation,
                        lost.continuity.connection_generation + 1
                    );
                    let fence = async || {
                        owner
                            .current_quest_fence(session)
                            .await
                            .map_err(|_| "read current gameplay fence")?
                            .ok_or("current gameplay fence")
                    };
                    let stale_generation = lost
                        .item_fence
                        .ok_or("lost item fence")?
                        .connection_generation;

                    let native = owner
                        .active_generation
                        .and_then(|g| g.native_gameplay())
                        .ok_or("native content")?;
                    let definition = |key: &str| TypedDefinitionRef {
                        family: "Item".into(),
                        production_key: key.into(),
                        revision_ref: "definition-r1".into(),
                    };
                    let coins = FeeChangeFacts {
                        item_instance_ids: [id(190), id(191)],
                        platinum: definition("oteryn:item.tibia.i3035"),
                        gold: definition(GOLD),
                        crystal: definition(CRYSTAL),
                        backpack: generation_item_facts(native, &definition(BAG)).map_err(debug)?,
                    };
                    let key = "oteryn:imbuement.strike";
                    for (ordinal, item, write) in [
                        (
                            2,
                            id(71),
                            ImbuementWrite::Clear {
                                slot: 0,
                                gold: 15_000,
                            },
                        ),
                        (
                            3,
                            id(72),
                            ImbuementWrite::Inscribe {
                                category: 0,
                                imbuement_key: key.into(),
                                imbuement_revision: IMBUEMENT_CATALOGUE_REVISION.into(),
                                tier: 2,
                                gold: 60_000,
                                materials: vec![
                                    ImbuementMaterialNeed {
                                        production_key: CHARM.into(),
                                        count: 20,
                                    },
                                    ImbuementMaterialNeed {
                                        production_key: TOOTH.into(),
                                        count: 25,
                                    },
                                ],
                                output: definition(INTRICATE_STRIKE),
                            },
                        ),
                    ] {
                        let current = fence().await?;
                        let stale =
                        crate::durability::character_progression::CurrentCharacterGameplayFence {
                            connection_generation: stale_generation,
                            ..current
                        };
                        let command = ImbuementCommand {
                            transaction_id: id(120 + ordinal),
                            event_id: id(130 + ordinal),
                            command_id: u64::from(ordinal),
                            binding: [ordinal; 32],
                            content_digest: native.source_digest(),
                            item,
                            write,
                            coins: FeeChangeFacts {
                                item_instance_ids: [id(140 + ordinal), id(150 + ordinal)],
                                ..coins.clone()
                            },
                            occurred_at_unix_ms:
                                crate::gameplay_transport::npc_trade_command::unix_ms_now(),
                        };
                        let before = stock(h).await?;
                        let refused = owner
                            .root
                            .commit_imbuement_command(
                                owner.character,
                                owner.holder,
                                stale,
                                command.clone(),
                            )
                            .await;
                        assert!(
                            matches!(refused, Err(ImbuementWriteError::AuthorityRejected)),
                            "{refused:?}"
                        );
                        assert_eq!(stock(h).await?, before);
                        assert_eq!(
                            owner
                                .root
                                .commit_imbuement_command(
                                    owner.character,
                                    owner.holder,
                                    current,
                                    command
                                )
                                .await
                                .map_err(debug)?,
                            ImbuementResult::Ok
                        );
                    }

                    let current = fence().await?;
                    let stale =
                        crate::durability::character_progression::CurrentCharacterGameplayFence {
                            connection_generation: stale_generation,
                            ..current
                        };
                    let command = ImbuementItemCommand {
                        transaction_id: id(124),
                        event_id: id(134),
                        command_id: 4,
                        binding: [4; 32],
                        content_digest: native.source_digest(),
                        source: id(72),
                        source_production_key: INTRICATE_STRIKE.into(),
                        target: id(71),
                        write: ImbuementItemWrite::ApplyScroll {
                            slot: 0,
                            category: 0,
                            imbuement_key: key.into(),
                            imbuement_revision: IMBUEMENT_CATALOGUE_REVISION.into(),
                            tier: 2,
                        },
                        occurred_at_unix_ms:
                            crate::gameplay_transport::npc_trade_command::unix_ms_now(),
                    };
                    let before = stock(h).await?;
                    let refused = owner
                        .root
                        .commit_imbuement_item_command(
                            owner.character,
                            owner.holder,
                            stale,
                            command.clone(),
                        )
                        .await;
                    assert!(
                        matches!(refused, Err(ImbuementWriteError::AuthorityRejected)),
                        "{refused:?}"
                    );
                    assert_eq!(stock(h).await?, before);
                    for _ in 0..2 {
                        assert_eq!(
                            owner
                                .root
                                .commit_imbuement_item_command(
                                    owner.character,
                                    owner.holder,
                                    current,
                                    command.clone()
                                )
                                .await
                                .map_err(debug)?,
                            ImbuementResult::Ok
                        );
                    }
                    let ledger: (i64, i64, i64, i64) = sqlx::query_as(
                    "SELECT (SELECT count(*) FROM game_item_imbuements WHERE slot=0 AND tier=2),
                        (SELECT count(*) FROM game_item_imbuement_records),
                        (SELECT count(*) FROM game_item_imbuement_item_records),
                        (SELECT count(*) FROM game_item_fee_burns)",
                )
                .fetch_one(&h.pool)
                .await?;
                    assert_eq!(ledger, (1, 3, 1, 3));
                    assert_eq!(quantity(h, INTRICATE_STRIKE).await?, 0);
                    Ok(())
                },
            )
        },
    )
}

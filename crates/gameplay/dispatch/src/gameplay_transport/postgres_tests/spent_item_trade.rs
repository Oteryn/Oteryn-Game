//! The final charge changes the definition in place. Escrow and sale must
//! preserve the timed history, even when the sale retires the instance.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::{
    NpcDataCatalogue, ProjectV2ServiceOfferDirection, npc_catalogue_preproduction_limits,
};
use crate::domain::timed_item::{LaneStep, LaneWriteKind, TimedItemLane};
use crate::durability::character_authority::SERVER_BUILD_ID;
use crate::durability::item_loop_move::DepotMove;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_timed_state::{
    TimedCheckpointRequest, TimedExpiryRequest, TimedExpiryTarget, TimedWriteOutcome,
};
use crate::durability::npc_trade::{
    NpcTradeCause, NpcTradeCoins, NpcTradeOutcome, NpcTradeRequest, NpcTradeSide,
};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::item_ref_admission::{NativeItemWeights, generation_item_facts};
use crate::gameplay_transport::npc_talk::NpcTalkBook;
use crate::gameplay_transport::npc_trade_command::unix_ms_now;
use crate::gameplay_transport::timed_item_content::facts;
use oteryn_protocol_oteryn::depot::{DepotAction, DepotIntent, encode_depot_intent};
use oteryn_protocol_oteryn::item_view::ItemHandle;
use oteryn_protocol_oteryn::market::MarketRequest;
use sha2::{Digest, Sha256};
use sqlx::types::Uuid;

// Legacy fiery spike sword recipe in 0660. 3893 retired new weapon enchantments.
const CHARGED: &str = "oteryn:item.tibia.i660";
const PLAIN: &str = "oteryn:item.tibia.i3271";
const SOFT: &str = "oteryn:item.tibia.i6529";
const WORN: &str = "oteryn:item.tibia.i6530";

fn definition(key: &str) -> TypedDefinitionRef {
    TypedDefinitionRef {
        family: "Item".into(),
        production_key: key.into(),
        revision_ref: "definition-r1".into(),
    }
}

#[test]
fn spent_weapon_and_worn_boots_enter_market_and_plain_weapon_sells_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::item_look_fixtures::large_stack(|| {
        run(async |admin| {
            Harness::create_with_admission_seed(admin, "spent_trade", true, false)
                .await?
                .run_clean(scenario)
                .await
        })
    })
}

async fn scenario(h: &Harness) -> TestResult {
    super::reset();
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let owner = deps.owner(h, &authority);
    let session = deps.admitted.game_session_id;
    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(
            deps.admitted.world_id,
            None,
        );
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,$1,$2,4)")
        .bind(Uuid::from_bytes(id(42)))
        .bind(Uuid::from_bytes(id(43)))
        .execute(&h.pool)
        .await?;
    sqlx::query("SELECT game_content_record_activation($1,$2,1,NULL,$3,$4,$5)")
        .bind(Uuid::from_bytes(id(42)))
        .bind(Uuid::from_bytes(id(43)))
        .bind(active.identity().server_artifact_digest().as_slice())
        .bind(active.identity().client_artifact_digest().as_slice())
        .bind(pin.frame_binding().digest().as_slice())
        .execute(&h.pool)
        .await?;
    let index = native.item_index().ok_or("item index")?;
    let command = |n| -> TestResult<CommandRef> {
        Ok(CommandRef::new(session, CommandId::new(n).map_err(debug)?))
    };
    super::item_look_fixtures::seed_main_backpack(
        h,
        &[(CHARGED, 1), (CHARGED, 1), (CHARGED, 1), (SOFT, 1)],
    )
    .await?;
    let mut seed = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *seed)
        .await?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES($1,1)")
        .bind(Uuid::from_bytes(id(41)))
        .execute(&mut *seed)
        .await?;
    super::npc_paid_travel_fixtures::seed_bank(&mut seed).await?;
    seed.commit().await?;

    let fence = super::death_ml_loss_composed_fixtures::current_fence(&owner, session).await?;
    let (weapon, _) = facts(native, &definition(CHARGED)).ok_or("weapon charges")?;
    let (boots, worn) = facts(native, &definition(SOFT)).ok_or("boot duration")?;
    let worn = worn.ok_or("worn boots")?;
    assert_eq!(worn.definition, definition(WORN));
    // The historic recipe supplies the plain counterpart. New weapon recipes
    // are retired, so this exercises the durable expiry boundary directly.
    let plain = TimedExpiryTarget {
        definition: definition(PLAIN),
        full: None,
        lit_continuous: false,
    };
    for item in 71..=74 {
        let (source, target, mut lane) = if item == 74 {
            let mut lane = TimedItemLane::live_from_row(0, boots.full, 0);
            lane.advance(boots.full.remaining_ms().ok_or("duration")?);
            (boots.clone(), worn.clone(), lane)
        } else {
            let mut lane = TimedItemLane::live_from_row(0, weapon.full, 0);
            for _ in 1..weapon.full.charges().ok_or("charges")? {
                assert!(lane.spend_charge());
            }
            let values = lane.live_values();
            assert_eq!(values.charges(), Some(1));
            let checkpoint = TimedCheckpointRequest {
                item_instance_id: id(item),
                expected_revision: 0,
                transaction_id: id(item + 30),
                definition: weapon.clone(),
                values,
            };
            assert_eq!(
                h.root
                    .commit_timed_checkpoint(&authority, &h.node, fence, checkpoint)
                    .await?,
                TimedWriteOutcome::Written { revision: 1 }
            );
            // One control retains a charge through deposit and the refused offer.
            if item == 73 {
                continue;
            }
            let mut resumed = TimedItemLane::live_from_row(1, values, 0);
            assert!(resumed.spend_charge());
            (weapon.clone(), plain.clone(), resumed)
        };
        let LaneStep::Write(write) = lane.next_step(1, id(item + 40)) else {
            return Err("missing expiry write".into());
        };
        let LaneWriteKind::Expire { reason } = write.kind else {
            return Err("exhaustion failed to queue expiry".into());
        };
        let expiry = TimedExpiryRequest {
            item_instance_id: id(item),
            expected_revision: write.expected_revision,
            transaction_id: write.transaction_id,
            event_id: id(item + 50),
            reason,
            definition: source,
            target: Some(target),
            occurred_at_unix_ms: unix_ms_now(),
            server_build_id: SERVER_BUILD_ID.into(),
        };
        assert_eq!(
            h.root
                .commit_timed_expiry(&authority, &h.node, fence, expiry)
                .await?,
            TimedWriteOutcome::Written {
                revision: write.expected_revision + 1
            }
        );
    }
    let item_fence = fence.item_fence();
    for (item, key, expected) in [(73, CHARGED, 3), (71, PLAIN, 1), (74, WORN, 1)] {
        let deposit = encode_depot_intent(DepotIntent {
            town: Some(1),
            box_number: 1,
            page: 0,
            action: DepotAction::Deposit(ItemHandle::new(u64::from(item)).ok_or("handle")?),
        })
        .map_err(debug)?;
        let permit = owner
            .optional_spell_lane_permit()
            .await
            .ok_or("depot lane")?;
        let moved = h
            .root
            .commit_depot_move(
                &permit,
                &authority,
                &h.node,
                &item_fence,
                command(u64::from(item))?,
                &NativeItemWeights(native),
                DepotMove {
                    town: 1,
                    box_number: 1,
                    deposit: true,
                    request_digest: Sha256::digest(deposit).into(),
                    premium: crate::domain::premium::PremiumGate::CLOSED,
                },
                id(item),
            )
            .await?;
        drop(permit);
        assert!(moved.is_ok(), "depot {key}: {moved:?}");
        let request = MarketRequest {
            action: 6,
            definition: index
                .definition_ref("Item", key, "definition-r1")
                .ok_or("market definition")?
                .get(),
            offer: [0; 16],
            amount: 1,
            price: 1,
            anonymous: false,
            page: 0,
        };
        let reply = h
            .root
            .commit_market(
                &authority,
                &h.node,
                item_fence,
                command(100 + u64::from(item))?,
                request,
                Some(definition(key)),
                1,
            )
            .await?;
        assert_eq!(reply.code, expected, "market {key}");
        let escrow: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_item_market_escrow_locations
                           WHERE item_instance_id=$1 AND offer_id=$2)",
        )
        .bind(Uuid::from_bytes(id(item)))
        .bind(Uuid::from_bytes(reply.offer))
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(escrow, expected == 1);
    }

    let catalogue = NpcDataCatalogue::load(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
        std::ffi::OsStr::new("world"),
        npc_catalogue_preproduction_limits(),
    )
    .map_err(debug)?;
    let book = NpcTalkBook::from_model(&catalogue.service_model_for_project().map_err(debug)?);
    let npc = "oteryn:npc.sam";
    let (slot, offer) = book
        .get(npc)
        .ok_or("Sam")?
        .offers()
        .iter()
        .enumerate()
        .find(|(_, o)| {
            o.item.key == PLAIN && o.direction == ProjectV2ServiceOfferDirection::BuyFromPlayer
        })
        .ok_or("weapon sale")?;
    let request = NpcTradeRequest {
        shopping_bag: None,
        include_equipped: false,
        fluid_subtype: None,
        full_charges: None,
        cause: NpcTradeCause {
            npc_key: npc.into(),
            catalogue_revision: book.catalogue_revision(),
            offer_index: u32::try_from(slot)?,
            side: NpcTradeSide::Sell,
            occurrence: id(201),
        },
        command: command(200)?,
        quantity: 1,
        unit_price: offer.unit_price,
        offer_count: offer.count.unwrap_or(1),
        item: generation_item_facts(native, &definition(PLAIN)).map_err(debug)?,
        transaction_id: id(202),
        event_id: id(203),
        occurred_at_unix_ms: unix_ms_now(),
        output_item_instance_ids: [id(204), id(205), id(206)],
        coins: NpcTradeCoins {
            gold: definition("oteryn:item.tibia.i3031"),
            platinum: definition("oteryn:item.tibia.i3035"),
            crystal: definition("oteryn:item.tibia.i3043"),
        },
        backpack: generation_item_facts(native, &definition("oteryn:item.tibia.i2854"))
            .map_err(debug)?,
    };
    assert!(matches!(
        h.root
            .commit_npc_trade(&authority, &h.node, item_fence, request)
            .await
            .map_err(debug)?,
        NpcTradeOutcome::Committed(_)
    ));
    for (item, lifecycle, revision, charges) in [
        (71, 1, 2, None),
        (72, 2, 2, None),
        (73, 1, 1, Some(1)),
        (74, 1, 1, None),
    ] {
        let stored: (i16, i64, Option<i32>, bool, i64) = sqlx::query_as(
            "SELECT i.lifecycle,t.state_revision::bigint,t.charges,
             t.remaining_ms IS NULL AND t.deadline_at IS NULL,
             (SELECT count(*) FROM game_item_timed_state_writes w WHERE w.item_instance_id=i.item_instance_id)
             FROM game_item_instances i JOIN game_item_timed_states t USING(item_instance_id) WHERE i.item_instance_id=$1")
             .bind(Uuid::from_bytes(id(item))).fetch_one(&h.pool).await?;
        assert_eq!(stored, (lifecycle, revision, charges, true, revision));
    }
    let findings: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_custody_findings()")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(
        findings, 0,
        "each live item has one owner and the retired sword has no location"
    );
    Ok(())
}

//! A Sail Pass in a bag inside the equipped backpack is debited with the root backpack
//! as its craft parent; the immediate bag stays in the recorded nested source location.
use crate::bestiary_postgres_harness::{self as fixture, TestResult, debug, fence, id};
use crate::durability::character_revision_sequencer::CharacterRevisionSequencer;
use crate::durability::item_fee_burn::{FeeBurnCause, FeeBurnRequest, FeeChangeFacts, test_support};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::{ItemDefinitionFacts, ItemStackClass};
use crate::durability::npc_travel::{NpcTravelGate, PaidTravelRequest, PendingArrival, TravelOccurrence};
use crate::foundation::{CommandId, CommandRef};
use oteryn_gameplay_content::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
use std::path::Path;

struct FreeAccount;

impl NpcTravelGate for FreeAccount {
    async fn travel_permitted(
        &self,
        _tx: &mut crate::durability::item_mint_audit::Type2Transaction<'_>,
        _account: [u8; 16],
    ) -> Result<bool, crate::durability::DurabilityError> {
        Ok(false)
    }
}

#[test]
fn targuna_travel_redeems_a_pass_nested_in_a_backpack_bag_postgres() -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .name("targuna-sail-pass-nested".into())
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime()
                .and_then(|runtime| runtime.block_on(scenario(admin)))
                .map_err(|error| error.to_string())
        })?
        .join()
        .unwrap_or_else(|failure| std::panic::resume_unwind(failure))
        .map_err(Into::into)
}

async fn scenario(admin: String) -> TestResult {
    let harness = fixture::Harness::create(admin, "targuna_sail_pass_nested", true).await?;
    let result = async {
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness.root.open_character_authority(&seal).await.map_err(debug)?;
        let fence = fence(1)?;
        let digest = [3; 32];
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(fixture::WORLD).as_slice()).bind(id(fixture::CHANNEL).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(fixture::WORLD).as_slice()).bind(id(fixture::CHANNEL).as_slice())
            .bind(digest.as_slice()).bind([4_u8; 32].as_slice()).bind([1_u8; 32].as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_type2_audit_activation VALUES(1,now())")
            .execute(&harness.pool).await?;

        let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
        let catalogue = NpcDataCatalogue::load(content, std::ffi::OsStr::new("world"), npc_catalogue_preproduction_limits())?;
        let model = catalogue.service_model_for_project()?;
        let npc = "oteryn:npc.captain_bluebear";
        let (_, entry) = model.npcs().iter().find(|(key, _)| key.key == npc).ok_or("Captain Bluebear")?;
        let route = oteryn_gameplay_content::content::npc_catalogue::travel::resolve(&model, npc, &entry.services)
            .into_iter().find(|route| route.matches_keyword("targuna")).ok_or("Targuna route")?;
        assert!(route.accepts_sail_pass());

        let occurrence = TravelOccurrence::from_bytes(id(90)).map_err(debug)?;
        let destination = &route.route.destination;
        let crossing = PaidTravelRequest {
            command: CommandRef::new(fence.game_session_id, CommandId::new(6484).map_err(debug)?),
            arrival: PendingArrival {
                occurrence,
                world_id: fence.runtime_scope.world_id(),
                destination: crate::durability::character_last_position::LastPositionCell {
                    x: destination.x, y: destination.y, floor: destination.floor,
                },
            },
            postman_catalogue: None,
            sail_pass_content_digest: Some(digest),
            fee: FeeBurnRequest {
                cause: FeeBurnCause::NpcTravel { service: route.service.clone(), occurrence: occurrence.as_bytes() },
                fee_gold_units: 0,
                transaction_id: id(91), event_id: id(92), occurred_at_unix_ms: 1,
                server_build_id: "targuna-nested-travel-fixture".into(),
                change: FeeChangeFacts {
                    item_instance_ids: [id(93), id(94)],
                    gold: item("oteryn:item.tibia.i3031"), platinum: item("oteryn:item.tibia.i3035"),
                    crystal: item("oteryn:item.tibia.i3043"),
                    backpack: ItemDefinitionFacts {
                        definition: item("oteryn:item.tibia.i2854"), weight: None,
                        stack: ItemStackClass::NonStackable, container_capacity: Some(20),
                        container_slot_equip_pattern: true,
                    },
                },
            },
            route,
        };
        seed_nested_pass(&harness).await?;
        assert_eq!(harness.root.quote_npc_travel(&authority, &harness.node, fence, crossing.route.clone(), &FreeAccount).await.map_err(debug)?, Ok(0));
        let revisions = CharacterRevisionSequencer::new();
        let mut slot = revisions.acquire(fence.character_id).await;
        assert_eq!(slot.commit_npc_travel(&harness.root, &authority, &harness.node, fence, crossing.clone(), &FreeAccount).await.map_err(debug)?, Ok(Some(crossing.arrival)));

        let proof: (i64, i64, bool, bool) = sqlx::query_as("SELECT
            (SELECT quantity FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i53167'),
            (SELECT count(*) FROM game_item_craft_records WHERE recipe='oteryn:npc-handoff.targuna-sail-pass'),
            (SELECT parent_item_instance_id=encode($1,'hex')::uuid FROM game_item_craft_records WHERE recipe='oteryn:npc-handoff.targuna-sail-pass'),
            (SELECT event_source_location->>'parent_item_instance_id'=encode($2,'hex')::uuid::text FROM game_item_craft_records WHERE recipe='oteryn:npc-handoff.targuna-sail-pass')")
            .bind(id(70).as_slice()).bind(id(71).as_slice())
            .fetch_one(&harness.pool).await?;
        assert_eq!(proof, (1, 1, true, true));
        Ok(())
    }.await;
    harness.cleanup().await?;
    result
}

fn item(key: &str) -> TypedDefinitionRef {
    TypedDefinitionRef { family: "Item".into(), production_key: key.into(), revision_ref: "definition-r1".into() }
}

/// Backpack 70 in the container slot holds bag 71; the two passes 72 sit inside the bag.
async fn seed_nested_pass(harness: &fixture::Harness) -> TestResult {
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!("{}{}{}",
        test_support::item(70, "oteryn:item.tibia.i2854", "definition-r1", 1),
        test_support::item(71, "oteryn:item.tibia.i2853", "definition-r1", 1),
        test_support::item(72, "oteryn:item.tibia.i53167", "definition-r1", 2),
    ))).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
        .bind(id(fixture::CHARACTER).as_slice()).bind(id(70).as_slice()).bind(id(fixture::WORLD).as_slice()).bind(id(74).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,1,encode($5,'hex')::uuid)")
        .bind(id(fixture::CHARACTER).as_slice()).bind(id(70).as_slice()).bind(id(71).as_slice()).bind(id(fixture::WORLD).as_slice()).bind(id(75).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,encode($4,'hex')::uuid)")
        .bind(id(72).as_slice()).bind(id(fixture::WORLD).as_slice()).bind(id(71).as_slice()).bind(id(76).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

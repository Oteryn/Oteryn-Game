use super::super::fixture::{Harness, debug, id};
use super::TestResult;
use super::support::{self, Case, Client, count, item_ref, runtime, wait_inventory, with_step_peer};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_protocol_oteryn::{item_rotate as wire, world_object::UseTarget};
use runtime::raw_feature::{CommandStatus, FeatureCommand, send};

#[test]
fn client_e2e_i09_rotation_updates_item_and_refuses_keyed_chair() -> TestResult {
    support::scenario(Case::I09)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let chair = "oteryn:item.tibia.i2358";
    super::super::item_forge_fixtures::support::seed_items(
        h,
        &[(90, chair, 1, 0), (91, chair, 1, 0)],
    )
    .await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_keys(item_instance_id,key_number,minted_transaction_id) VALUES(encode($1,'hex')::uuid,123,encode($1,'hex')::uuid)")
        .bind(id(91).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;

    let definition = item_ref(owner, chair)?;
    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native gameplay")?;
    let successor = crate::durability::item_rotate::rotation_successor(
        native,
        &crate::durability::item_mint::TypedDefinitionRef {
            family: "Item".into(),
            production_key: chair.into(),
            revision_ref: "definition-r1".into(),
        },
    )
    .ok_or("authored rotation successor")?;
    let next = item_ref(owner, &successor.production_key)?;
    with_step_peer(owner, admitted, async |mut client| {
        let mut chairs = client.inventory().ok_or("initial inventory")?.entries.iter().rev()
            .filter(|entry| entry.item_definition_ref == definition).map(|entry| entry.handle);
        let rotatable = chairs.next().ok_or("rotatable chair")?;
        let keyed = chairs.next().ok_or("keyed chair")?;
        assert!(chairs.next().is_none());

        rotate(&mut client, rotatable, wire::UseDisposition::Committed).await?;
        wait_inventory(&mut client, |inventory| inventory.entries.iter().any(|entry| entry.item_definition_ref == next)).await?;
        let updated = client.inventory().ok_or("rotated inventory")?.clone();
        assert_eq!(updated.entries.iter().filter(|entry| entry.item_definition_ref == next).count(), 1);
        // Both rotations are fresh actions, separated by the production world-action cooldown.
        tokio::time::sleep(crate::gameplay_transport::map_door::WORLD_ACTION_COOLDOWN).await;
        rotate(&mut client, keyed, wire::UseDisposition::NotPossible).await?;
        assert_eq!(client.inventory(), Some(&updated));

        let rows: Vec<(String, String)> = sqlx::query_as("SELECT definition_production_key,state_revision::text FROM game_item_instances WHERE item_instance_id IN (encode($1,'hex')::uuid,encode($2,'hex')::uuid) ORDER BY item_instance_id")
            .bind(id(90).as_slice()).bind(id(91).as_slice()).fetch_all(&h.pool).await?;
        assert_eq!(rows, [(successor.production_key, "2".into()), (chair.into(), "1".into())]);
        assert_eq!(count(h, "SELECT count(*) FROM game_generic_item_rotate_receipts").await?, 1);
        Ok(())
    }).await
}

async fn rotate(
    client: &mut Client,
    handle: runtime::inventory::ItemHandle,
    disposition: wire::UseDisposition,
) -> TestResult {
    let command = FeatureCommand {
        capability: wire::CAPABILITY_ITEM_ROTATE_V1,
        kind: wire::COMMAND_TYPE_ITEM_ROTATE,
        payload: wire::encode(&UseTarget::Item(handle)).map_err(debug)?,
    };
    let result = send(client, &command).await?;
    assert_eq!(result.status, CommandStatus::Accepted);
    assert_eq!(
        wire::decode_use_result(&result.payload).map_err(debug)?,
        disposition
    );
    Ok(())
}

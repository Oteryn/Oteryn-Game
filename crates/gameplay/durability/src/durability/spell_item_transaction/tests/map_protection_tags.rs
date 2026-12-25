#![allow(clippy::unwrap_used)]
use super::*;
#[test]
fn source_otbm_action_unique_tags_are_not_lost_by_named_codec() {
    assert_eq!(
        source_map_protection_tags(&serde_json::json!({"5":42,"4":3,"15":0})).unwrap(),
        (true, true)
    );
    assert_eq!(
        source_map_protection_tags(&serde_json::json!({"5":0,"4":0})).unwrap(),
        (false, false)
    );
    assert!(source_map_protection_tags(&serde_json::json!({"unique":42})).is_err());
    for value in [
        serde_json::json!(-1),
        serde_json::json!(65536),
        serde_json::json!("42"),
        serde_json::json!(true),
    ] {
        assert!(source_map_protection_tags(&serde_json::json!({"5":value})).is_err());
    }
}

#[test]
fn an_origin_protects_its_descendant_and_an_unproven_split_is_refused() {
    let tags = |origin: serde_json::Value| origin_protection_tags(&origin);
    let plain = serde_json::json!({"maps":[],"keyed":false,"unproven":false});
    assert_eq!(tags(plain).unwrap(), (false, false));
    let map = serde_json::json!({"maps":[{"5":0},{"5":42}],"keyed":false,"unproven":false});
    assert_eq!(tags(map).unwrap(), (true, false));
    let key = serde_json::json!({"maps":[],"keyed":true,"unproven":false});
    assert_eq!(tags(key).unwrap(), (false, true));
    let lost = serde_json::json!({"maps":[],"keyed":false,"unproven":true});
    assert!(tags(lost).is_err());
    assert!(tags(serde_json::json!({"maps":[]})).is_err());
}

/// The instance of a stored fixture row as a tile read names it.
fn observed(item: [u8; 16]) -> crate::durability::spell_items_abi::DurableTileItem {
    crate::durability::spell_items_abi::DurableTileItem {
        item_instance_id: item,
        definition: TypedDefinitionRef {
            family: "Item".into(),
            production_key: "fixture:coin".into(),
            revision_ref: "definition-r1".into(),
        },
        state_revision: 1,
        top_down_ordinal: 1,
        blocks_movement: false,
        blocks_projectile: false,
        immovable_block_solid: false,
        expires_at_unix_ms: None,
        field_origin: None,
        creature_field_origin: None,
        native_map_origin: false,
        environment_field_origin: false,
    }
}

/// An item dropped on the ground is plain unless its origin was protected on the map.
#[test]
fn a_dropped_item_has_the_protection_of_its_origin() -> crate::bestiary_postgres_harness::TestResult
{
    use crate::bestiary_postgres_harness as harness;
    let Some(admin) = harness::configured_admin() else {
        return Ok(());
    };
    let run = move || -> harness::TestResult {
        harness::runtime()?.block_on(async move {
            let h = harness::Harness::create(admin, "item_origin_tags", true).await?;
            let world = harness::id(harness::WORLD);
            // Each fixture item is minted by the transaction with its own id plus 0x20.
            let [shop, placed, split, second, key, auctioned, melted, lost] =
                [160, 161, 162, 163, 164, 165, 166, 167].map(harness::id);
            let mint = |item: [u8; 16]| harness::id(item[15] + 0x20);
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
            for item in [shop, placed, split, second, key, auctioned, melted, lost] {
                sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item','fixture:coin','definition-r1',5,1,encode($3,'hex')::uuid)")
                    .bind(item.as_slice()).bind(world.as_slice()).bind(mint(item).as_slice())
                    .execute(&mut *tx).await?;
            }
            sqlx::query("INSERT INTO game_native_map_item_receipts(transaction_id,event_id,item_instance_id,world_id,channel_id,scope_generation,holder_node_id,holder_registration_revision,content_digest,map_digest,frame_digest,placement_key,definition_family,definition_key,definition_revision,quantity,spatial_position,map_revision,content_revision,placement_context,source_binding,source_attributes,blocks_movement,blocks_projectile,immovable_block_solid,binding,source_intent) SELECT encode($1,'hex')::uuid,encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($3,'hex')::uuid,1,encode($3,'hex')::uuid,1,d,d,d,'fixture','Item','fixture:coin','definition-r1',10,decode(repeat('00',10),'hex'),'sha256:'||encode(d,'hex'),'sha256:'||encode(d,'hex'),d,'\\x01'::bytea,'{\"5\":42}'::jsonb,false,false,false,sha256('\\x01'::bytea),'\\x01'::bytea FROM (SELECT sha256('\\x01'::bytea) AS d) digest")
                .bind(mint(placed).as_slice()).bind(placed.as_slice()).bind(world.as_slice())
                .execute(&mut *tx).await?;
            // The map stack is split, and the part is split again.
            for (source, part) in [(placed, split), (split, second)] {
                sqlx::query("INSERT INTO game_item_loop_move_lines(transaction_id,line_ordinal,item_instance_id,definition_family,definition_production_key,definition_revision_ref,from_kind,to_kind,to_spatial_position,quantity_before,quantity_after,state_revision_before) SELECT encode($1,'hex')::uuid,l.n,l.item::uuid,'Item','fixture:coin','definition-r1',l.source,3,'\\x01'::bytea,l.b,l.a,l.r FROM (VALUES(1::smallint,encode($2,'hex'),3::smallint,10::bigint,5::bigint,1::numeric),(2::smallint,encode($3,'hex'),0::smallint,0::bigint,5::bigint,NULL::numeric)) l(n,item,source,b,a,r)")
                    .bind(mint(part).as_slice()).bind(source.as_slice()).bind(part.as_slice())
                    .execute(&mut *tx).await?;
            }
            sqlx::query("INSERT INTO game_item_loop_move_lines(transaction_id,line_ordinal,item_instance_id,definition_family,definition_production_key,definition_revision_ref,from_kind,to_kind,to_spatial_position,quantity_before,quantity_after) VALUES(encode($1,'hex')::uuid,1,encode($2,'hex')::uuid,'Item','fixture:coin','definition-r1',0,3,'\\x01'::bytea,0,5)")
                .bind(mint(lost).as_slice()).bind(lost.as_slice()).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_item_keys(item_instance_id,key_number,minted_transaction_id) VALUES(encode($1,'hex')::uuid,3001,encode($2,'hex')::uuid)")
                .bind(key.as_slice()).bind(mint(key).as_slice()).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_bazaar_item_transitions(operation_id,transaction_id,escrow_id,item_instance_id,source_item_instance_id,kind,before_item,before_entry,quantity,split,source_character_id,issuer) VALUES(encode($1,'hex')::uuid,encode($1,'hex')::uuid,encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,'ESCROW','{}','{}',5,true,encode($1,'hex')::uuid,'OTERYN_PLATFORM_BAZAAR_AUTHORITY')")
                .bind(mint(auctioned).as_slice()).bind(auctioned.as_slice()).bind(placed.as_slice())
                .execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_item_consume_transform_records(transaction_id,event_id,game_session_id,command_id,character_id,world_id,intent,recipe,source_item_instance_id,parent_item_instance_id,source_ordinal,secondary_item_instance_id,before_secondary,before_item,outputs,occurred_at,envelope_sha256) VALUES(encode($1,'hex')::uuid,encode($1,'hex')::uuid,encode($1,'hex')::uuid,1,encode($1,'hex')::uuid,encode($3,'hex')::uuid,'\\x01'::bytea,'fixture',encode($2,'hex')::uuid,encode($2,'hex')::uuid,1,encode($2,'hex')::uuid,'{}','{}','[]',1,sha256('\\x01'::bytea))")
                .bind(mint(melted).as_slice()).bind(second.as_slice()).bind(world.as_slice())
                .execute(&mut *tx).await?;

            for (name, item, expected) in [
                ("shop", shop, (false, false)),
                ("map", placed, (true, false)),
                ("split", split, (true, false)),
                ("split of a split", second, (true, false)),
                ("key", key, (false, true)),
                ("auctioned part", auctioned, (true, false)),
                ("transform output", melted, (true, false)),
            ] {
                let tags = item_protection_tags_in_transaction(&mut tx, world, &observed(item))
                    .await
                    .map_err(harness::debug)?;
                assert_eq!(tags, Some(expected), "{name}");
            }
            let unproven = item_protection_tags_in_transaction(&mut tx, world, &observed(lost)).await;
            assert!(matches!(unproven, Err(SpellItemError::Rejected(_))));
            let mut changed = observed(shop);
            changed.state_revision = 2;
            let gone = item_protection_tags_in_transaction(&mut tx, world, &changed)
                .await
                .map_err(harness::debug)?;
            assert_eq!(gone, None);
            tx.rollback().await?;
            h.cleanup().await
        })
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || run().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "item origin test thread panicked")?
        .map_err(Into::into)
}

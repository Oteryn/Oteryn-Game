// Custody conservation after retirement, reclaim, and aborted evacuation.
use crate::durability::{house_disposition::HouseDispositionError, sqlstate_codes::SqlstateKind};

#[test]
fn dr710_reclaim_custody_for_retired_bazaar_refused_and_corrupt_cross_world() -> TestResult {
    dr710_house_thread(|| {
        run(async |admin| {
            // Retirement and a refused Bazaar lock both leave the owner as the reclaim
            // recipient. Corrupt cross-World custody tests InboxWorldMismatch (#710 F29).
            for (label, retire, attempt_bazaar_lock, world) in [
                ("retired", true, false, WORLD),
                ("bazaar_lock_refused", false, true, WORLD),
                ("corrupt_cross_world", false, false, WORLD + 1),
            ] {
                let (mut h, recipient) =
                    dr710_house(&admin, label, 1, retire || attempt_bazaar_lock, world).await?;
                if retire {
                    // Deletion requires a Character without housing obligations.
                    // Keep the real placement receipts and model the historical
                    // retired ownership only after the lifecycle writer succeeds.
                    seed::set_historical_house_owner(&h, id(41)).await?;
                    seed::retire_recipient(&h, recipient).await?;
                    seed::set_historical_house_owner(&h, recipient).await?;
                }
                if world != WORLD {
                    // This binding deliberately routes the corrupt provenance to the other
                    // World. The lifecycle cases leave items unbound and route to the owner.
                    seed::bind_fixture_items(&h).await?;
                }
                let original = dr710_house_snapshot(&h).await?;
                assert_eq!(original.len(), 1, "{label}");
                seed::overdue(&h).await?;
                if attempt_bazaar_lock {
                    seed::assert_bazaar_owner_lock_refused(&h, recipient).await?;
                }
                let matching_recipients: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM game_character_roots
                     WHERE lifecycle=$1 AND world_id=encode($2,'hex')::uuid
                       AND character_id=encode($3,'hex')::uuid",
                )
                .bind(if retire { 4_i16 } else { 1_i16 })
                .bind(id(world).as_slice())
                .bind(recipient.as_slice())
                .fetch_one(&h.pool)
                .await?;
                assert_eq!(matching_recipients, 1, "{label}");

                if attempt_bazaar_lock {
                    let pending: i16 = sqlx::query_scalar(
                        "SELECT state FROM game_house_dispositions WHERE house_key=$1",
                    )
                    .bind(HOUSE)
                    .fetch_one(&h.pool)
                    .await?;
                    assert_eq!(pending, 1, "{label}");
                    assert_eq!(dr710_house_snapshot(&h).await?, original, "{label}");
                    assert!(dr710_delivered_ids(&h, recipient).await?.is_empty(), "{label}");
                    for (table, query) in [
                        (
                            "game_house_disposition_census",
                            "SELECT count(*) FROM game_house_disposition_census",
                        ),
                        (
                            "game_house_disposition_tree_members",
                            "SELECT count(*) FROM game_house_disposition_tree_members",
                        ),
                    ] {
                        let rows: i64 = sqlx::query_scalar(query).fetch_one(&h.pool).await?;
                        assert_eq!(rows, 0, "{label}: {table}");
                    }
                }
                h.root = seed::runtime_root(&h, &admin).await?;
                let deps = Dependencies::new()?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(|error| format!("{label}: open_character_authority: {error:?}"))?;
                let owner = deps.owner(&h, &authority);
                deps.initialize(&owner).await;
                owner
                    .drain_source_house_dispositions()
                    .await
                    .map_err(|error| format!("{label}: first drain: {error:?}"))?;
                let delivery = owner.drain_source_house_dispositions().await;
                let state: i16 = sqlx::query_scalar(
                    "SELECT state FROM game_house_dispositions WHERE house_key=$1",
                )
                .bind(HOUSE)
                .fetch_one(&h.pool)
                .await?;
                let inbox = dr710_delivered_ids(&h, recipient).await?;
                if world != WORLD {
                    assert!(
                        matches!(&delivery, Err(HouseDispositionError::Unavailable(error))
                            if error.sqlstate() == Some(SqlstateKind::InboxWorldMismatch)),
                        "{label}: expected InboxWorldMismatch, got {delivery:?}"
                    );
                    assert_eq!(state, 2, "{label}: the operation must remain pending");
                    assert_eq!(dr710_house_snapshot(&h).await?, original, "{label}");
                    assert!(inbox.is_empty(), "{label}");
                    let steps: i64 =
                        sqlx::query_scalar("SELECT count(*) FROM game_house_disposition_steps")
                            .fetch_one(&h.pool)
                            .await?;
                    assert_eq!(steps, 0, "{label}");
                } else {
                    delivery.map_err(|error| format!("{label}: {error:?}"))?;
                    assert_eq!(state, 3, "{label}");
                    assert!(dr710_house_snapshot(&h).await?.is_empty(), "{label}");
                    assert_eq!(inbox, [original[0].0.clone()], "{label}");
                }
                drop(owner);
                drop(authority);
                drop(seal);
                h.cleanup().await?;
            }
            Ok(())
        })
    })
}

#[test]
fn dr710_nested_house_evacuation_conserves_ids_across_abort_and_retry() -> TestResult {
    dr710_house_thread(|| {
        run(async |admin| {
            let (mut h, _) = dr710_house(&admin, "nested", 4, false, WORLD).await?;
            let wrapped = seed::furniture_item(&h).await?;
            // The remaining three seeded identities form one two-level container tree.
            // Reparent the placed items to supply the historical nested custody for evacuation.
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            sqlx::query(
                "UPDATE game_item_instances SET definition_production_key='oteryn:item.tibia.i2854', definition_revision_ref='definition-r1' WHERE item_instance_id IN (SELECT item_instance_id FROM game_item_house_interior_locations WHERE item_instance_id<>encode($1,'hex')::uuid ORDER BY item_instance_id LIMIT 2)",
            ).bind(wrapped.as_slice()).execute(&mut *tx).await?;
            sqlx::query(
                "WITH ordered AS (
                    SELECT item_instance_id,world_id,lag(item_instance_id) OVER(ORDER BY item_instance_id) AS parent,placed_transaction_id
                    FROM game_item_house_interior_locations WHERE item_instance_id<>encode($1,'hex')::uuid
                 )
                 INSERT INTO game_item_nested_entries
                 SELECT item_instance_id,world_id,parent,1,placed_transaction_id FROM ordered WHERE parent IS NOT NULL",
            ).bind(wrapped.as_slice()).execute(&mut *tx).await?;
            sqlx::query(
                "INSERT INTO game_house_nested_reclaim_provenance
                 SELECT p.item_instance_id,p.world_id,p.house_key,p.reclaim_subject_character_id,n.placed_transaction_id
                 FROM game_item_house_reclaim_provenance p JOIN game_item_nested_entries n USING(item_instance_id)",
            ).execute(&mut *tx).await?;
            sqlx::query("DELETE FROM game_item_house_reclaim_provenance WHERE item_instance_id IN (SELECT item_instance_id FROM game_item_nested_entries)")
                .execute(&mut *tx).await?;
            sqlx::query("DELETE FROM game_item_house_interior_locations WHERE item_instance_id IN (SELECT item_instance_id FROM game_item_nested_entries)")
                .execute(&mut *tx).await?;
            tx.commit().await?;

            let original = dr710_house_snapshot(&h).await?;
            assert_eq!(original.len(), 4);
            let ids: Vec<_> = original.iter().map(|(id, _)| id.clone()).collect();
            let world_items = dr710_world_item_ids(&h).await?;
            seed::overdue(&h).await?;
            h.root = seed::runtime_root(&h, &admin).await?;
            let deps = Dependencies::new()?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let owner = deps.owner(&h, &authority);
            deps.initialize(&owner).await;
            owner
                .drain_source_house_dispositions()
                .await
                .map_err(debug)?;

            sqlx::raw_sql("
                CREATE SEQUENCE dr710_second_delivery_attempt;
                CREATE FUNCTION dr710_abort_second_delivery() RETURNS trigger LANGUAGE plpgsql AS $$
                BEGIN
                    IF EXISTS (SELECT 1 FROM game_character_inbox_deliveries
                        WHERE cause_kind='HOUSE_DISPOSITION' AND cause_ref=NEW.cause_ref) THEN
                        PERFORM nextval('dr710_second_delivery_attempt');
                        RAISE EXCEPTION 'DR710 second delivery refused' USING ERRCODE='23514';
                    END IF;
                    RETURN NEW;
                END $$;
                CREATE TRIGGER dr710_abort_second_delivery BEFORE INSERT ON game_character_inbox_deliveries
                    FOR EACH ROW EXECUTE FUNCTION dr710_abort_second_delivery();
            ").execute(&h.pool).await?;
            assert!(owner.drain_source_house_dispositions().await.is_err());
            // Sequence state survives a transaction rollback and only the deliberate refusal advances it.
            assert!(sqlx::query_scalar::<_, bool>(
                "SELECT is_called FROM dr710_second_delivery_attempt",
            ).fetch_one(&h.pool).await?);
            assert_eq!(dr710_house_snapshot(&h).await?, original);
            assert!(dr710_delivered_ids(&h, id(41)).await?.is_empty());
            let retained: (i16, i64) = sqlx::query_as(
                "SELECT state,(SELECT count(*) FROM game_house_disposition_steps) FROM game_house_dispositions WHERE house_key=$1",
            ).bind(HOUSE).fetch_one(&h.pool).await?;
            assert_eq!(retained, (2, 0));
            sqlx::query(
                "DROP TRIGGER dr710_abort_second_delivery ON game_character_inbox_deliveries",
            )
            .execute(&h.pool)
            .await?;

            owner
                .drain_source_house_dispositions()
                .await
                .map_err(debug)?;
            assert!(dr710_house_snapshot(&h).await?.is_empty());
            assert_eq!(dr710_delivered_ids(&h, id(41)).await?, ids);
            assert_eq!(dr710_world_item_ids(&h).await?, world_items);
            seed::assert_wrapped(&h, wrapped).await?;
            let done: (i16, i32, i64) = sqlx::query_as(
                "SELECT state,census_count,(SELECT sum(c.tree_count)::bigint FROM game_house_disposition_census c JOIN game_house_disposition_steps s USING(operation_id,item_instance_id) WHERE c.operation_id=d.operation_id) FROM game_house_dispositions d WHERE house_key=$1",
            ).bind(HOUSE).fetch_one(&h.pool).await?;
            assert_eq!(done, (3, 4, 4));
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}

fn dr710_house_thread(scenario: fn() -> TestResult) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "DR710 house disposition scenario panicked")??;
    Ok(())
}

async fn dr710_house(
    admin: &str,
    label: &str,
    count: i32,
    recipient_owns_house: bool,
    world: u8,
) -> TestResult<(Harness, [u8; 16])> {
    reset();
    let h = Harness::create_with_admission_seed(admin.to_owned(), label, true, false).await?;
    prepare_current_session(&h).await?;
    if world != WORLD {
        seed::assign_recipient_world(&h, world).await?;
    }
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;
    let recipient = seed::reclaim_character(&h, 60, 70, world, now).await?;
    let recipient = *recipient.as_bytes();
    seed::house_and_items_for_recipient(&h, recipient, count, recipient_owns_house, world != WORLD)
        .await?;
    Ok((h, recipient))
}

async fn dr710_house_snapshot(h: &Harness) -> TestResult<Vec<(Vec<u8>, String)>> {
    Ok(sqlx::query_as(
        "WITH RECURSIVE source(item_instance_id,depth,location,provenance) AS (
            SELECT l.item_instance_id,0,to_jsonb(l),to_jsonb(p)
            FROM game_item_house_interior_locations l
            LEFT JOIN game_item_house_reclaim_provenance p USING(item_instance_id)
            WHERE l.world_id=encode($1,'hex')::uuid AND l.house_key=$2
            UNION ALL
            SELECT n.item_instance_id,s.depth+1,to_jsonb(n),to_jsonb(p)
            FROM source s JOIN game_item_nested_entries n ON n.parent_item_instance_id=s.item_instance_id
            LEFT JOIN game_house_nested_reclaim_provenance p ON p.item_instance_id=n.item_instance_id
            WHERE s.depth<8
         )
         SELECT uuid_send(s.item_instance_id),jsonb_build_array(s.location,s.provenance,to_jsonb(i))::text
         FROM source s LEFT JOIN game_item_instances i USING(item_instance_id)
         ORDER BY uuid_send(s.item_instance_id)",
    ).bind(id(WORLD).as_slice()).bind(HOUSE).fetch_all(&h.pool).await?)
}

async fn dr710_world_item_ids(h: &Harness) -> TestResult<Vec<Vec<u8>>> {
    Ok(sqlx::query_scalar(
        "SELECT uuid_send(item_instance_id) FROM game_item_instances WHERE world_id=encode($1,'hex')::uuid ORDER BY item_instance_id",
    ).bind(id(WORLD).as_slice()).fetch_all(&h.pool).await?)
}

async fn dr710_delivered_ids(h: &Harness, recipient: [u8; 16]) -> TestResult<Vec<Vec<u8>>> {
    let rows: Vec<(Vec<u8>, bool)> = sqlx::query_as(
        "WITH RECURSIVE moved(item_instance_id,depth,character_id,world_id) AS (
            SELECT l.item_instance_id,0,l.character_id,l.world_id FROM game_item_character_inbox_locations l
            JOIN game_character_inbox_deliveries d USING(item_instance_id,world_id,character_id,ordinal)
            WHERE d.cause_kind='HOUSE_DISPOSITION'
            UNION ALL
            SELECT n.item_instance_id,m.depth+1,m.character_id,n.world_id FROM moved m
            JOIN game_item_nested_entries n ON n.parent_item_instance_id=m.item_instance_id WHERE m.depth<8
         )
         SELECT uuid_send(m.item_instance_id),coalesce(
            i.lifecycle=1 AND i.quantity=1 AND i.world_id=m.world_id
            AND m.world_id=encode($1,'hex')::uuid AND m.character_id=encode($2,'hex')::uuid,false)
         FROM moved m LEFT JOIN game_item_instances i USING(item_instance_id)
         ORDER BY uuid_send(m.item_instance_id)",
    ).bind(id(WORLD).as_slice()).bind(recipient.as_slice()).fetch_all(&h.pool).await?;
    assert!(
        rows.iter().all(|(_, legal)| *legal),
        "unexpected Inbox custody: {rows:?}"
    );
    Ok(rows.into_iter().map(|(id, _)| id).collect())
}

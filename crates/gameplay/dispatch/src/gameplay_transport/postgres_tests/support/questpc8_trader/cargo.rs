//! Fandom The Travelling Trader Quest/Spoiler, Wednesday. Each rejected wheel
//! stays in custody. Only a new purchase can be handed in after the journeys.
use super::*;
use crate::{
    durability::{
        item_loop_move::{DepotSearchRetrieval, LoopDestination, LoopMoveRequest},
        mail::MailPostOutcome,
    },
    foundation::{CommandId, CommandRef},
    gameplay_transport::{item_ref_admission::NativeItemWeights, item_view::ItemKey},
};

pub(super) const TEMPLE: Position = Position {
    x: 32594,
    y: 32745,
    floor: -7,
};

async fn instance(h: &Harness, item: u32) -> TestResult<[u8; 16]> {
    let bytes: Vec<u8> = sqlx::query_scalar("SELECT uuid_send(item_instance_id) FROM game_item_instances WHERE definition_production_key=$1 AND lifecycle=1")
        .bind(format!("oteryn:item.tibia.i{item}")).fetch_one(&h.pool).await?;
    bytes.try_into().map_err(|_| "item id".into())
}

async fn mail(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    h: &Harness,
) -> TestResult {
    prepare_item(owner, a, 3503, 1, 220).await?;
    prepare_item(owner, a, 3507, 1, 221).await?;
    let parcel = instance(h, 3503).await?;
    let label = instance(h, 3507).await?;
    let wheel = instance(h, 169).await?;
    // External stationery, addressed to the sender as in mail_post_replay.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_text_revisions VALUES (encode($1,'hex')::uuid,1)")
        .bind(label.as_slice())
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_item_texts(item_instance_id,text,written_at,text_revision)
        SELECT encode($1,'hex')::uuid,name,now(),1 FROM game_character_roots
        WHERE character_id=encode($2,'hex')::uuid",
    )
    .bind(label.as_slice())
    .bind(id(41).as_slice())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let fence = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("fence")?
        .item_fence();
    let command = |n| {
        CommandId::new(n)
            .map(|id| CommandRef::new(a.game_session_id, id))
            .map_err(debug)
    };
    let content = NativeItemWeights(
        owner
            .active_generation
            .and_then(|g| g.native_gameplay())
            .ok_or("native")?,
    );
    {
        let permit = owner.optional_spell_lane_permit().await.ok_or("lane")?;
        for (n, item) in [(90001, wheel), (90002, label)] {
            let moved = owner
                .root
                .commit_item_loop_move(
                    &permit,
                    owner.character,
                    owner.holder,
                    &fence,
                    command(n)?,
                    &content,
                    LoopMoveRequest {
                        item,
                        count: None,
                        pickup_cell: None,
                        destination: LoopDestination::Container(parcel),
                    },
                )
                .await
                .map_err(debug)?;
            assert!(moved.is_ok(), "pack {n}: {moved:?}");
        }
    }
    for expected in [MailPostOutcome::Posted, MailPostOutcome::AlreadyPosted] {
        assert_eq!(
            owner
                .root
                .post_admitted_mail(owner.character, owner.holder, fence, 90003, parcel, 1)
                .await
                .map_err(debug)?,
            expected
        );
    }
    assert_eq!(carried(h, 169).await?, 0);
    let permit = owner.optional_spell_lane_permit().await.ok_or("lane")?;
    for _ in 0..2 {
        let retrieved = owner
            .root
            .commit_depot_search_retrieval(
                &permit,
                owner.character,
                owner.holder,
                fence,
                command(90004)?,
                &content,
                169,
                false,
            )
            .await
            .map_err(debug)?;
        assert_eq!(retrieved, Ok(DepotSearchRetrieval::Retrieved(1)));
    }
    assert_eq!(instance(h, 169).await?, wheel);
    Ok(())
}

pub(super) async fn invalidate(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
    track: &str,
) -> TestResult {
    mail(owner, a, h).await?;
    for count in 1..=2 {
        if count == 2 {
            supply_scroll(h).await?;
            let actor = a.runtime_actor.ok_or("actor")?;
            let fence = owner
                .current_quest_fence(a.game_session_id)
                .await
                .map_err(debug)?
                .ok_or("fence")?
                .item_fence();
            let command = UseCommand {
                game_session_id: a.game_session_id,
                command_id: 90005,
                item_fence: Some(fence),
            };
            let scroll = ItemKey::Instance(instance(h, 25718).await?);
            owner.clock_origin -= std::time::Duration::from_secs(2);
            assert_eq!(
                owner
                    .use_backpack_item(actor, command, scroll)
                    .await
                    .disposition,
                UseDisposition::Committed
            );
            assert_eq!(at(owner, a).await?, TEMPLE);
            assert_eq!(carried(h, 25718).await?, 0);
            let cargo: (i32, i32) = sqlx::query_as(
                "SELECT cardinality(m.timed_cargo),cardinality(s.timed_cargo)
                 FROM game_mail_operations m CROSS JOIN game_temple_scroll_uses s
                 WHERE s.timed_cargo @> m.timed_cargo",
            )
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(cargo, (1, 2));
        }
        let npc = visit(owner, a, RASHID_NPC_KEY).await?;
        owner.refresh_quest_session(a.game_session_id, false).await;
        let next = a.continuity.next_command_id;
        super::super::grizzly_npc_fixtures::wire::talk_refused(
            owner,
            a,
            npc,
            &[(next, "hi"), (next + 1, "cheese")],
        )
        .await?;
        super::super::grizzly_npc_fixtures::wire::talk_refused(
            owner,
            a,
            npc,
            &[(next + 1, "cheese")],
        )
        .await?;
        assert_eq!(value(owner, a, track).await?, 6);
        assert_eq!(carried(h, 169).await?, count);
        let miraia = visit(owner, a, "oteryn:npc.miraia").await?;
        let mut next = a.continuity.next_command_id;
        say(owner, a, miraia, &mut next, &["scarab cheese", "yes"]).await?;
    }
    Ok(())
}

// Scrolls come from daily delivery, outside the quest mint catalogue.
// Use the external-item fixture from temple_scroll with the existing backpack.
async fn supply_scroll(h: &Harness) -> TestResult {
    use crate::durability::item_use::temple_scroll::{
        TEMPLE_SCROLL_KEY, TEMPLE_SCROLL_LIFETIME_MS,
    };
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let item = crate::durability::item_fee_burn::test_support::item(
        171,
        TEMPLE_SCROLL_KEY,
        "definition-r1",
        1,
    );
    sqlx::raw_sql(sqlx::AssertSqlSafe(item))
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id)
        SELECT s.character_id,s.item_instance_id,encode($2,'hex')::uuid,s.world_id,
            1+coalesce((SELECT max(e.placement_ordinal) FROM game_item_container_entries e WHERE e.parent_item_instance_id=s.item_instance_id),0),
            encode($3,'hex')::uuid FROM game_item_container_slots s WHERE s.character_id=encode($1,'hex')::uuid")
        .bind(id(41).as_slice()).bind(id(171).as_slice()).bind(id(249).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_spell_item_temporal_schedules(item_instance_id,source_transaction_id,source_ordinal,duration_millis,expires_at_unix_ms,definition_family,definition_production_key,definition_revision,content_digest)
        VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,$3,floor(extract(epoch FROM clock_timestamp())*1000)::bigint+$3,'Item',$4,'definition-r1',sha256(convert_to($4||'|definition-r1','UTF8')))")
        .bind(id(171).as_slice()).bind(id(176).as_slice()).bind(TEMPLE_SCROLL_LIFETIME_MS).bind(TEMPLE_SCROLL_KEY).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

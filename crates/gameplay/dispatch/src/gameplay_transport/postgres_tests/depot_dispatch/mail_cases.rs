//! MAIL E09: a carried letter, and a parcel whose label names the recipient, moved onto a
//! mailbox post into the recipient's Inbox once, through the production item-move owner and
//! the command 124 composition. Depot search (E08) then retrieves them from the Inbox.
use super::*;
#[path = "pie_parcel.rs"]
mod pie_parcel;
use crate::gameplay_transport::item_move::{LoopMove, LoopMoveRefusal, LoopMoveResult, LoopTarget};
use oteryn_protocol_oteryn::item_view::WorldTilePosition;
use oteryn_protocol_oteryn::mail::{MailIntent, MailOutcome, encode_intent};

/// The disclosed fixture text of a letter or label; production reads it as the posting owner
/// does. Writing text is the write-text owner's mechanic, not under test here.
async fn set_text(pool: &sqlx::PgPool, item: [u8; 16], text: &str) -> TestResult {
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_text_revisions VALUES(encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING")
        .bind(item.as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_texts(item_instance_id,text,written_at,text_revision) VALUES(encode($1,'hex')::uuid,$2,now(),1) ON CONFLICT(item_instance_id) DO UPDATE SET text=EXCLUDED.text")
        .bind(item.as_slice()).bind(text).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

/// The letter's definition, its Inbox rows and every MAIL receipt.
async fn state(pool: &sqlx::PgPool, item: [u8; 16]) -> TestResult<(String, i64, i64)> {
    Ok(sqlx::query_as("SELECT i.definition_production_key,(SELECT count(*) FROM game_item_character_inbox_locations WHERE item_instance_id=i.item_instance_id),(SELECT count(*) FROM game_mail_operations) FROM game_item_instances i WHERE i.item_instance_id=encode($1,'hex')::uuid")
        .bind(item.as_slice()).fetch_one(pool).await?)
}

async fn move_charged_keg_through_depot(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    pool: &sqlx::PgPool,
    item: [u8; 16],
    deposit: bool,
) -> TestResult {
    use crate::durability::item_loop_move::DepotMove;
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::item_ref_admission::NativeItemWeights;

    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("current keg depot fence")?
        .item_fence();
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native keg depot content")?;
    let permit = owner.optional_spell_lane_permit().await.ok_or("keg depot permit")?;
    let command = CommandId::new(if deposit { 920 } else { 921 }).map_err(debug)?;
    let result = owner
        .root
        .commit_depot_move(
            &permit,
            owner.character,
            owner.holder,
            &fence,
            CommandRef::new(fence.game_session_id, command),
            &NativeItemWeights(native),
            DepotMove {
                town: 1,
                box_number: 1,
                deposit,
                request_digest: [if deposit { 20 } else { 21 }; 32],
                premium: crate::domain::premium::PremiumGate::CLOSED,
            },
            item,
        )
        .await
        .map_err(debug)?;
    drop(permit);
    assert!(result.is_ok(), "keg depot movement: {result:?}");
    let stored: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_item_character_depot_locations
         WHERE item_instance_id=encode($1,'hex')::uuid AND character_id=encode($2,'hex')::uuid)",
    )
    .bind(item.as_slice())
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_one(pool)
    .await?;
    assert_eq!(stored, deposit, "depot custody of the original keg UUID");
    Ok(())
}

// Tibia Fandom /wiki/Mailbox, Royal Mailboxes (locked), Orc Fortress.
pub(super) const ROYAL_MAILBOX: crate::map::overlay::TilePos = crate::map::overlay::TilePos {
    x: 32970,
    y: 31778,
    floor: -7,
};

pub(super) async fn exercise_royal(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: crate::gameplay_transport::connection::AdmittedSession,
    pool: &sqlx::PgPool,
    letter: [u8; 16],
    mailbox: ItemKey,
) -> TestResult {
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 18, 37, 62, 115, 153])
            .ok_or("mail capability")?;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let fence = admitted.item_fence.ok_or("fence")?;
    let name: String = sqlx::query_scalar(
        "SELECT name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_one(pool)
    .await?;
    set_text(pool, letter, &name).await?;
    let item = ItemKey::Instance(letter);
    let post = encode_intent(&MailIntent::Post {
        item_handle: 1,
        mailbox_handle: 2,
    })
    .map_err(debug)?;
    let send = |command_id| {
        owner.mail_command(
            actor,
            admitted,
            command_id,
            &post,
            Some(item),
            Some(mailbox),
        )
    };
    let move_letter = |command_id| {
        owner.move_loop_item(
            actor,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id,
                item_fence: Some(fence),
            },
            LoopMove {
                item,
                count: None,
                slot: None,
                target: LoopTarget::Ground(WorldTilePosition {
                    x: ROYAL_MAILBOX.x.into(),
                    y: ROYAL_MAILBOX.y.into(),
                    floor: ROYAL_MAILBOX.floor.into(),
                }),
            },
        )
    };

    // Mission progress is insufficient. Only Kevin's final promotion completes the quest.
    const POSTMAN: &str = "oteryn:quest.the_postman_missions_quest";
    let catalogue = super::super::quest_container_chests_fixtures::embedded_catalogue()?;
    let hash = catalogue
        .definition_hash(POSTMAN)
        .ok_or("Postman definition")?;
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_character_quest_states(character_id,quest_key,pinned_content_revision,definition_hash,started_character_revision,committed_character_revision) VALUES(encode($1,'hex')::uuid,$2,$3,$4,2,2)")
        .bind(fence.character_id.as_bytes().as_slice()).bind(POSTMAN)
        .bind(catalogue.content_revision()).bind(hash.as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    assert_eq!(
        send(500).await,
        Some(MailOutcome::Rejected),
        "unfinished Postman cannot post to the royal mailbox"
    );
    assert_eq!(
        move_letter(501).await,
        LoopMoveResult::Refused(LoopMoveRefusal::Rejected)
    );
    assert_eq!(
        state(pool, letter).await?,
        ("oteryn:item.tibia.i3505".into(), 0, 0)
    );
    let carried = owner
        .root
        .read_character_backpack(owner.character, fence.character_id)
        .await
        .map_err(debug)?
        .ok_or("sender backpack")?;
    assert!(
        carried
            .entries
            .iter()
            .any(|entry| entry.item.item_instance_id == letter)
    );

    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_character_quest_states SET completed_character_revision=3,committed_character_revision=3 WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2")
        .bind(fence.character_id.as_bytes().as_slice()).bind(POSTMAN).execute(&mut *tx).await?;
    tx.commit().await?;
    assert_eq!(move_letter(502).await, LoopMoveResult::Committed);
    assert_eq!(send(502).await, Some(MailOutcome::Posted));
    assert_eq!(
        state(pool, letter).await?,
        ("oteryn:item.tibia.i3506".into(), 1, 1)
    );
    let carried = owner
        .root
        .read_character_backpack(owner.character, fence.character_id)
        .await
        .map_err(debug)?
        .ok_or("sender backpack")?;
    assert!(
        carried
            .entries
            .iter()
            .all(|entry| entry.item.item_instance_id != letter)
    );
    let inbox = owner
        .root
        .read_depot_search(owner.character, fence.character_id, 3506)
        .await
        .map_err(debug)?
        .ok_or("stamped letter in Inbox search")?;
    assert_eq!(inbox.inbox, 1);
    use oteryn_protocol_oteryn::depot_search::{Outcome, Request};
    let retrieved = owner
        .depot_search_command(
            actor,
            admitted,
            503,
            Request::Retrieve {
                client_id: 3506,
                all: true,
            },
        )
        .await;
    assert_eq!(
        (retrieved.outcome, retrieved.retrieved),
        (Outcome::Retrieved, 1)
    );
    assert_eq!(
        state(pool, letter).await?,
        ("oteryn:item.tibia.i3506".into(), 0, 1)
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED royal_mailbox_requires_postman_completion_even_when_premium_expires"
    );
    Ok(())
}

pub(super) async fn reject_nested_parcel(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    pool: &sqlx::PgPool,
    parcel: [u8; 16],
    label: [u8; 16],
    bag: [u8; 16],
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let fence = admitted.item_fence.ok_or("fence")?;
    let name: String = sqlx::query_scalar(
        "SELECT name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_one(pool)
    .await?;
    let move_item = |command_id, item, target| {
        owner.move_loop_item(
            actor,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id,
                item_fence: Some(fence),
            },
            LoopMove {
                item: ItemKey::Instance(item),
                count: None,
                target,
                slot: None,
            },
        )
    };
    let in_bag = |parent| LoopTarget::Container(ItemKey::Instance(parent));
    assert_eq!(
        move_item(480, label, in_bag(parcel)).await,
        LoopMoveResult::Committed
    );
    set_text(pool, label, &name).await?;
    assert_eq!(
        move_item(481, parcel, in_bag(bag)).await,
        LoopMoveResult::Committed
    );
    let mailbox = LoopTarget::Ground(WorldTilePosition {
        x: 8,
        y: 0,
        floor: -7,
    });
    assert_eq!(
        move_item(482, parcel, mailbox).await,
        LoopMoveResult::Refused(LoopMoveRefusal::Rejected),
        "the addressed nested parcel must stay in its bag",
    );
    assert_eq!(state(pool, parcel).await?.1, 0);
    let parent: String = sqlx::query_scalar(
        "SELECT parent_item_instance_id::text FROM game_item_nested_entries WHERE item_instance_id=encode($1,'hex')::uuid",
    ).bind(parcel.as_slice()).fetch_one(pool).await?;
    assert_eq!(parent.replace('-', ""), hex(bag));
    assert_eq!(
        move_item(483, parcel, LoopTarget::MainBackpack).await,
        LoopMoveResult::Committed
    );
    assert_eq!(
        move_item(484, label, LoopTarget::MainBackpack).await,
        LoopMoveResult::Committed
    );
    Ok(())
}

pub(super) async fn exercise(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: crate::gameplay_transport::connection::AdmittedSession,
    pool: &sqlx::PgPool,
    letter: [u8; 16],
    parcel: [u8; 16],
    label: [u8; 16],
    mode: Mode,
) -> TestResult {
    let list = mode == Mode::List;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 18, 37, 62, 115, 153])
            .ok_or("mail capability")?;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let fence = admitted.item_fence.ok_or("fence")?;
    // Historical initial inventory: a partially used keg. Actual parcel insertion,
    // mail posting, Inbox retrieval and replay below must preserve its whole row.
    let charge_item = (!list).then_some(crate::bestiary_postgres_harness::id(240));
    if let Some(item) = charge_item {
        let mut tx = pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item','oteryn:item.tibia.i25904','definition-r1',1,1,encode($3,'hex')::uuid)")
            .bind(item.as_slice()).bind(fence.runtime_scope.world_id().as_bytes().as_slice()).bind(crate::bestiary_postgres_harness::id(241).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_container_entries(item_instance_id,world_id,character_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) SELECT encode($1,'hex')::uuid,world_id,character_id,item_instance_id,99,encode($2,'hex')::uuid FROM game_item_container_slots WHERE character_id=encode($3,'hex')::uuid")
            .bind(item.as_slice()).bind(crate::bestiary_postgres_harness::id(242).as_slice()).bind(fence.character_id.as_bytes().as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_timed_definitions VALUES('Item','oteryn:item.tibia.i25904','definition-r1',500,NULL,false) ON CONFLICT DO NOTHING").execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_timed_states(item_instance_id,charges,state_revision) VALUES(encode($1,'hex')::uuid,441,1)").bind(item.as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
    }
    let frozen = if let Some(item) = charge_item {
        Some(sqlx::query_scalar::<_,serde_json::Value>("SELECT to_jsonb(t) FROM game_item_timed_states t WHERE item_instance_id=encode($1,'hex')::uuid").bind(item.as_slice()).fetch_one(pool).await?)
    } else {
        None
    };

    let name: String = sqlx::query_scalar(
        "SELECT name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_one(pool)
    .await?;
    let command = |command_id| UseCommand {
        game_session_id: admitted.game_session_id,
        command_id,
        item_fence: Some(fence),
    };
    let move_to = |item, x| LoopMove {
        item: ItemKey::Instance(item),
        count: None,
        target: LoopTarget::Ground(WorldTilePosition { x, y: 0, floor: -7 }),
        slot: None,
    };
    let to = |x| move_to(letter, x);
    let carried = (String::from("oteryn:item.tibia.i3505"), 0, 0);
    let base = |x, ordinal| -> TestResult<ItemKey> {
        Ok(ItemKey::MapBase {
            bundle_digest: [0; 32],
            placement_key: crate::map::view::placement_key(
                crate::map::overlay::TilePos { x, y: 0, floor: -7 },
                ordinal,
            )
            .ok_or("placement key")?,
            reset_epoch: 0,
        })
    };
    let post = encode_intent(&MailIntent::Post {
        item_handle: 1,
        mailbox_handle: 2,
    })
    .map_err(debug)?;
    let write_started = std::time::Instant::now();
    let write = encode_intent(&MailIntent::WriteText {
        item_handle: 1,
        text: name.clone(),
    })
    .map_err(debug)?;
    for _ in 0..2 {
        assert_eq!(
            owner
                .mail_command(
                    actor,
                    admitted,
                    500,
                    &write,
                    Some(ItemKey::Instance(letter)),
                    None
                )
                .await,
            Some(MailOutcome::TextWritten)
        );
    }
    eprintln!(
        "GAP-SV2 I04 PostgreSQL production text ingress/replay PASS in {:?}",
        write_started.elapsed()
    );
    // Command 124 names a mailbox: the adjacent depot locker is none, the mailbox two tiles
    // away is out of reach. Neither writes.
    for (command_id, mailbox) in [(501, base(6, 1)?), (502, base(10, 1)?)] {
        assert_eq!(
            owner
                .mail_command(
                    actor,
                    admitted,
                    command_id,
                    &post,
                    Some(ItemKey::Instance(letter)),
                    Some(mailbox)
                )
                .await,
            Some(MailOutcome::Rejected)
        );
    }
    assert_eq!(state(pool, letter).await?, carried);
    // A move sixteen tiles or more away is out of reach; an unknown addressee keeps the letter.
    assert_eq!(
        owner.move_loop_item(actor, command(503), to(30)).await,
        LoopMoveResult::TooFar
    );
    set_text(pool, letter, "Nobody Of That Name").await?;
    assert_eq!(
        owner.move_loop_item(actor, command(504), to(8)).await,
        LoopMoveResult::Refused(LoopMoveRefusal::Rejected)
    );
    assert_eq!(state(pool, letter).await?, carried);
    // The addressed letter is stamped into the recipient's Inbox once.
    let addressed_text = format!("{name}\nThais");
    set_text(pool, letter, &addressed_text).await?;
    let (letter_command, current) = if mode == Mode::Mail {
        let keg = charge_item.ok_or("mail recovery fixture keg")?;
        move_charged_keg_through_depot(owner, admitted, pool, keg, true).await?;
        let (command, recovered) = recover_mailbox_post(owner, admitted, pool, to(8)).await?;
        move_charged_keg_through_depot(owner, recovered, pool, keg, false).await?;
        (command, recovered)
    } else {
        assert_eq!(
            owner.move_loop_item(actor, command(505), to(8)).await,
            LoopMoveResult::Committed
        );
        (505, admitted)
    };
    admitted = current;
    let fence = admitted.item_fence.ok_or("current sender fence")?;
    let command = |command_id| UseCommand {
        game_session_id: admitted.game_session_id,
        command_id,
        item_fence: Some(fence),
    };
    let posted = (String::from("oteryn:item.tibia.i3506"), 1, 1);
    assert_eq!(state(pool, letter).await?, posted);
    let backpack = owner
        .root
        .read_character_backpack(owner.character, fence.character_id)
        .await
        .map_err(debug)?
        .ok_or("backpack")?;
    assert!(
        backpack
            .entries
            .iter()
            .all(|e| e.item.item_instance_id != letter)
    );
    // A replayed move and the same command id on command 124 answer the receipt; nothing more.
    assert_eq!(
        owner
            .move_loop_item(actor, command(letter_command), to(8))
            .await,
        LoopMoveResult::Committed
    );
    assert_eq!(
        owner
            .mail_command(
                actor,
                admitted,
                letter_command,
                &post,
                Some(ItemKey::Instance(letter)),
                Some(base(8, 1)?)
            )
            .await,
        Some(MailOutcome::Posted)
    );
    assert_eq!(state(pool, letter).await?, posted);
    // A parcel carries its label inside; the label names the recipient.
    assert_eq!(
        owner
            .move_loop_item(
                actor,
                command(506),
                LoopMove {
                    item: ItemKey::Instance(label),
                    count: None,
                    target: LoopTarget::Container(ItemKey::Instance(parcel)),
                    slot: None,
                },
            )
            .await,
        LoopMoveResult::Committed
    );
    set_text(pool, label, &format!("{name}\nThais")).await?;
    assert_eq!(
        state(pool, parcel).await?,
        (String::from("oteryn:item.tibia.i3503"), 0, 1)
    );
    if let Some(item) = charge_item {
        assert_eq!(
            owner
                .move_loop_item(
                    actor,
                    command(508),
                    LoopMove {
                        item: ItemKey::Instance(item),
                        count: None,
                        target: LoopTarget::Container(ItemKey::Instance(parcel)),
                        slot: None
                    }
                )
                .await,
            LoopMoveResult::Committed
        );
    }
    // The mail owner admits one post per sender each second.
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    if mode == Mode::Mail {
        pie_parcel::refuse(owner, admitted, pool, parcel, move_to(parcel, 8)).await?;
    }
    let (parcel_command, wire_post) = if mode == Mode::MailPostCapacity {
        let (command_id, post) = post_parcel_and_observe_capacity(owner, admitted).await?;
        (command_id, Some(post))
    } else {
        assert_eq!(
            owner
                .move_loop_item(actor, command(507), move_to(parcel, 8))
                .await,
            LoopMoveResult::Committed
        );
        (507, None)
    };
    let stamped = (String::from("oteryn:item.tibia.i3504"), 1, 2);
    assert_eq!(state(pool, parcel).await?, stamped);
    // A command ID stays bound to its wire request: a Post sent over the wire replays as
    // that Post, and a drag under the same ID is a replay conflict.
    if let Some(post) = wire_post {
        assert_eq!(
            owner
                .mail_command(actor, admitted, parcel_command, &post, None, None)
                .await,
            Some(MailOutcome::Posted)
        );
    } else {
        assert_eq!(
            owner
                .move_loop_item(actor, command(parcel_command), move_to(parcel, 8))
                .await,
            LoopMoveResult::Committed
        );
    }
    assert_eq!(state(pool, parcel).await?, stamped);
    let parent: String = sqlx::query_scalar("SELECT parent_item_instance_id::text FROM game_item_nested_entries WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(label.as_slice()).fetch_one(pool).await?;
    assert_eq!(parent.replace('-', ""), hex(parcel));
    let backpack = owner
        .root
        .read_character_backpack(owner.character, fence.character_id)
        .await
        .map_err(debug)?
        .ok_or("backpack")?;
    assert!(
        backpack
            .entries
            .iter()
            .all(|e| e.item.item_instance_id != parcel)
    );
    if list {
        super::depot_list::exercise(owner, admitted).await?;
    }
    if matches!(
        mode,
        Mode::Inbox
            | Mode::InboxParcel
            | Mode::InboxLetter
            | Mode::InboxWithdraw
            | Mode::InboxReceipt
    ) {
        admitted.continuity.selected_capabilities = inbox_capabilities(owner)?;
        match mode {
            Mode::Inbox => {
                exercise_inbox_container(owner, admitted, pool, letter, parcel, &addressed_text)
                    .await?
            }
            Mode::InboxParcel => {
                let observed = crate::gameplay_transport::loop_move::observe_container(
                    owner,
                    actor,
                    Some(fence),
                    ItemKey::InboxEntry(parcel),
                )
                .await;
                let Some(
                    crate::gameplay_transport::container_view::ContainerObservation::Container {
                        entries,
                        ..
                    },
                ) = observed
                else {
                    return Err("the delivered parcel must open in the Inbox".into());
                };
                assert!(
                    entries
                        .iter()
                        .any(|entry| entry.key == ItemKey::InboxEntry(label))
                );
                assert_eq!(state(pool, parcel).await?.1, 1);
            }
            Mode::InboxLetter => {
                assert!(
                    admitted.controller.is_some(),
                    "the inscription route requires a controller"
                );
                let bytes = owner
                    .item_inscription_read(admitted, Some(ItemKey::InboxEntry(letter)), false)
                    .await
                    .ok_or("the delivered letter must be readable in the Inbox")?;
                let inscription = oteryn_protocol_oteryn::item_inscription::Reply::decode(&bytes)
                    .ok_or("letter inscription")?;
                assert_eq!(inscription.text, addressed_text);
                assert!(!inscription.writable);
                assert_eq!(state(pool, letter).await?.1, 1);
            }
            Mode::InboxReceipt => {
                recover_inbox_withdrawal(owner, admitted, letter).await?;
                assert_eq!(
                    state(pool, letter).await?.1,
                    0,
                    "the original write committed"
                );
            }
            Mode::InboxWithdraw => {
                let take = LoopMove {
                    item: ItemKey::InboxEntry(letter),
                    count: None,
                    target: LoopTarget::MainBackpack,
                    slot: None,
                };
                assert_eq!(
                    owner.move_loop_item(actor, command(610), take).await,
                    LoopMoveResult::Committed,
                    "the item loop must withdraw the exact delivered letter",
                );
                assert_eq!(
                    owner.committed_loop_move(actor, command(610)).await,
                    crate::gameplay_transport::ReceiptOutcome::Committed(oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Moved),
                );
                assert_eq!(state(pool, letter).await?.1, 0);
                assert_eq!(state(pool, parcel).await?.1, 1);
            }
            _ => return Err("unexpected inbox scenario".into()),
        }
    } else if mode == Mode::MailCapacity {
        super::mail_capacity::exercise(
            owner,
            admitted,
            pool,
            parcel,
            label,
            charge_item.ok_or("capacity fixture keg")?,
        )
        .await?;
    } else {
        retrieve_from_inbox(
            owner,
            actor,
            admitted,
            pool,
            [letter, parcel, label],
            charge_item,
        )
        .await?;
    }
    if let Some(item) = charge_item {
        assert_eq!(Some(sqlx::query_scalar::<_,serde_json::Value>("SELECT to_jsonb(t) FROM game_item_timed_states t WHERE item_instance_id=encode($1,'hex')::uuid").bind(item.as_slice()).fetch_one(pool).await?),frozen);
        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_item_timed_state_writes WHERE item_instance_id=encode($1,'hex')::uuid").bind(item.as_slice()).fetch_one(pool).await?,0);
        if mode == Mode::Mail {
            let fence = owner
                .current_quest_fence(admitted.game_session_id)
                .await
                .map_err(debug)?
                .ok_or("current keg reload fence")?;
            let row = owner
                .root
                .read_timed_row(owner.character, owner.holder, fence, item)
                .await
                .map_err(debug)?
                .ok_or("timed keg row after parcel retrieval")?;
            assert_eq!(row.revision, 1);
            assert_eq!(row.values.and_then(|values| values.charges()), Some(441));
            eprintln!(
                "F31_PG timed keg preserved across depot, reconnect, mail, retrieval and reload"
            );
        }
        eprintln!(
            "SRX1_PG partially used keg: parcel/Inbox/retrieval/replay preserves 441 charges"
        );
    }
    Ok(())
}

fn inbox_capabilities(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
) -> TestResult<SelectedCapabilities> {
    let selected = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[4, 6, 12, 14, 18, 37, 62, 115, 153, 499, 511, 694],
    )
    .ok_or("inbox capabilities")?;
    assert!(selected.contains(694));
    Ok(selected)
}

async fn recover_mailbox_post(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: crate::gameplay_transport::connection::AdmittedSession,
    pool: &sqlx::PgPool,
    request: LoopMove,
) -> TestResult<(u64, crate::gameplay_transport::connection::AdmittedSession)> {
    use super::super::item_mutation_receipt::resume_replay_move;
    use crate::durability::mail::MailPostReplay;
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::{
        connection::{ConnectionEnd, ControlLossResult, serve_admitted},
        mail::MAILBOX_MOVE_RESPONSE_WITHHELD,
        session_ingress::{ItemMutationReceipt, UseReceipt},
        tcp_tls::{read_frame, write_frame},
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, MessageType, decode_snapshot_chunk, decode_wire_envelope,
        encode_client_command, item_view as items, world_map as map,
    };

    let LoopTarget::Ground(at) = request.target else {
        return Err("mailbox position".into());
    };
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[4, 6, 12, 18, 37, 62, 115, 153],
    )
    .ok_or("mailbox move capabilities")?;
    let index = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .and_then(|native| native.item_index())
        .ok_or("mail item index")?;
    let letter = index
        .definition_ref("Item", "oteryn:item.tibia.i3505", "definition-r1")
        .ok_or("letter definition")?;
    let mailbox = map::MapDefinition::Item(
        index
            .definition_ref("Item", "oteryn:item.tibia.i3501", "definition-r1")
            .ok_or("mailbox definition")?,
    );
    let command_id = admitted.continuity.next_command_id;
    let reference = CommandRef::new(
        admitted.game_session_id,
        CommandId::new(command_id).map_err(debug)?,
    );
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async move {
        MAILBOX_MOVE_RESPONSE_WITHHELD
            .scope(std::cell::Cell::new(false), async {
                let end = serve_admitted(&mut server, admitted, owner, SCENARIO_LIVENESS).await;
                (
                    end,
                    MAILBOX_MOVE_RESPONSE_WITHHELD.with(std::cell::Cell::get),
                )
            })
            .await
    };
    let driving = async {
        let (mut source, mut destination) = (None, None);
        let mut last_applied_server_sequence = 0;
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            last_applied_server_sequence =
                last_applied_server_sequence.max(envelope.server_sequence());
            if envelope.message_type() == MessageType::SnapshotCommit {
                break;
            }
            if envelope.message_type() != MessageType::SnapshotChunk {
                continue;
            }
            for domain in decode_snapshot_chunk(envelope.payload()).map_err(debug)?.1 {
                if domain.domain_id == items::STATE_DOMAIN_CHARACTER_INVENTORY {
                    let inventory =
                        items::decode_character_inventory_with_equip_drop(domain.payload, true)
                            .map_err(debug)?;
                    source = inventory
                        .entries
                        .iter()
                        .find(|entry| entry.item_definition_ref == letter)
                        .map(|entry| entry.handle);
                } else if domain.domain_id == map::STATE_DOMAIN_WORLD_MAP_VIEW {
                    let snapshot = map::decode_world_map_snapshot(domain.payload).map_err(debug)?;
                    destination = snapshot.tiles.into_iter().find_map(|tile| {
                        let position = tile.position;
                        if (position.x, position.y, position.floor) != (at.x, at.y, -at.floor) {
                            return None;
                        }
                        tile.items
                            .iter()
                            // Command 9 addresses the tile. The mailbox is a static map item.
                            .any(|entry| entry.definition == mailbox)
                            .then_some(WorldTilePosition {
                                x: position.x,
                                y: position.y,
                                floor: position.floor,
                            })
                    });
                }
            }
        }
        let wire = items::encode_item_move_intent_with_equip_drop(
            &items::ItemMoveIntent {
                source: source.ok_or("snapshot letter handle")?,
                destination: items::ItemMoveDestination::Ground(
                    destination.ok_or("snapshot mailbox tile")?,
                ),
            },
            true,
        )
        .map_err(debug)?;
        let frame = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id,
                command_type: items::COMMAND_TYPE_ITEM_MOVE_INTENT,
                payload: &wire,
            },
        )
        .map_err(debug)?;
        write_frame(&mut client, &frame).await?;
        loop {
            match read_frame(&mut client).await {
                Ok(frame) => {
                    let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                    last_applied_server_sequence =
                        last_applied_server_sequence.max(envelope.server_sequence());
                    assert_ne!(
                        envelope.message_type(),
                        MessageType::CommandResult,
                        "the interrupted Mail Move must await recovery"
                    );
                }
                Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
                Err(error) => return Err(error.into()),
            }
        }
        Ok::<_, Box<dyn std::error::Error>>((wire, last_applied_server_sequence))
    };
    let ((end, committed), result) =
        tokio::time::timeout(std::time::Duration::from_secs(30), async {
            tokio::join!(serving, driving)
        })
        .await?;
    let (wire, last_applied_server_sequence) = result?;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("Mail Move connection ended with {end:?}").into());
    };
    assert!(
        committed,
        "the original Mail write reached PostgreSQL COMMIT"
    );
    assert_eq!(lost.game_session_id, reference.game_session_id());
    // Reservation advances the next-ID cursor even though the original result is pending.
    assert_eq!(lost.continuity.next_command_id, command_id + 1);
    super::super::maintain_ready(owner.root).await?;

    assert_eq!(
        owner
            .lose_control_for_cause(lost, std::time::Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    let fence = lost.item_fence.ok_or("original sender fence")?;
    let (pending, pending_wire, UseReceipt::ItemMutation(marker)) = owner
        .states
        .command_ingress
        .pending_use_receipt(lost.game_session_id, lost.item_fence)
        .flatten()
        .ok_or("original Mail reservation")?
    else {
        return Err("original Mail mutation marker".into());
    };
    assert_eq!(pending, reference);
    assert_eq!(pending_wire, wire);
    let ItemMutationReceipt::MailboxPost { item, mailbox } = marker.as_ref() else {
        return Err("original Mail posting intent".into());
    };
    assert_eq!(request.item, ItemKey::Instance(*item));
    let read_receipt = async |command| {
        owner
            .root
            .read_admitted_mail_post_receipt(
                owner.character,
                owner.holder,
                fence,
                command,
                *item,
                *mailbox,
            )
            .await
    };
    let absent = CommandRef::new(
        lost.game_session_id,
        CommandId::new(command_id + 1).map_err(debug)?,
    );
    assert_eq!(read_receipt(reference).await?, Some(MailPostReplay::Posted));
    assert_eq!(read_receipt(absent).await?, Some(MailPostReplay::Absent));
    let mut stale = lost;
    let mut stale_fence = fence;
    stale_fence.character_lease_generation += 1;
    stale.item_fence = Some(stale_fence);
    assert!(owner.recover_pending_use_receipt(&stale).await.is_none());
    assert!(
        owner
            .states
            .command_ingress
            .pending_reconciliation(reference)
    );

    sqlx::query("ALTER TABLE game_mail_operations RENAME TO fixture_mail_operations_unavailable")
        .execute(pool)
        .await?;
    let unavailable = owner.recover_pending_use_receipt(&lost).await;
    sqlx::query("ALTER TABLE fixture_mail_operations_unavailable RENAME TO game_mail_operations")
        .execute(pool)
        .await?;
    assert!(unavailable.is_none());
    assert!(
        owner
            .states
            .command_ingress
            .pending_reconciliation(reference)
    );

    let (recovered, reply) =
        resume_replay_move(owner, lost, reference, &wire, last_applied_server_sequence).await?;
    assert_eq!(recovered.continuity.next_command_id, command_id + 1);
    assert_eq!(
        items::decode_item_move_result(&reply).map_err(debug)?,
        items::ItemMoveOutcome::Moved
    );
    eprintln!("MAILBOX_MOVE_RECEIPT_PG committed post recovered through its original reservation");
    Ok((command_id, recovered))
}

async fn recover_inbox_withdrawal(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    letter: [u8; 16],
) -> TestResult {
    use super::super::item_mutation_receipt::{recover, reserve};
    use oteryn_protocol_oteryn::item_view as items;
    let source = std::num::NonZeroU64::MIN;
    let wire = items::encode_item_move_intent(&items::ItemMoveIntent {
        source,
        destination: items::ItemMoveDestination::MainBackpack,
    })
    .map_err(debug)?;
    let (stream, reference) = reserve(owner, &admitted, &wire)?;
    let (result, committed) =
        crate::durability::with_stalled_commit_response(owner.move_loop_item(
            admitted.runtime_actor.ok_or("actor")?,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: reference.command_id().get(),
                item_fence: admitted.item_fence,
            },
            LoopMove {
                item: ItemKey::InboxEntry(letter),
                count: None,
                target: LoopTarget::MainBackpack,
                slot: None,
            },
        ))
        .await;
    assert!(
        committed,
        "the lost acknowledgement follows a successful database COMMIT"
    );
    assert_eq!(result, LoopMoveResult::Unknown);
    drop(stream);

    super::super::item_mutation_receipt::fail_recovery_read(owner, &admitted, reference).await?;
    owner.root.await_ready().await?;
    let (_, payload) = recover(owner, admitted, reference).await?;
    assert_eq!(
        items::decode_item_move_result(&payload).map_err(debug)?,
        items::ItemMoveOutcome::Moved
    );
    Ok(())
}

async fn exercise_inbox_container(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    pool: &sqlx::PgPool,
    letter: [u8; 16],
    parcel: [u8; 16],
    expected_text: &str,
) -> TestResult {
    use crate::gameplay_transport::{
        connection::serve_admitted,
        tcp_tls::{read_frame, write_frame},
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, CommandStatus, MessageType, container_tree as tree,
        decode_command_result, decode_state_delta, decode_wire_envelope, encode_client_command,
        item_inscription as text, item_view as items,
    };
    use tokio::io::AsyncWriteExt;

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        serve_admitted(&mut server, admitted, owner, SCENARIO_LIVENESS).await;
        drop(server);
    };
    let driving = async {
        let command = async |client: &mut tokio::io::DuplexStream, id, kind, payload: &[u8]| {
            let frame = encode_client_command(
                admitted.continuity.connection_generation,
                &ClientCommandValue {
                    command_id: id,
                    command_type: kind,
                    payload,
                },
            )
            .map_err(debug)?;
            write_frame(client, &frame).await?;
            loop {
                let frame = read_frame(client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() == MessageType::CommandResult {
                    let result = decode_command_result(envelope.payload()).map_err(debug)?;
                    assert_eq!(result.command_id, id);
                    return Ok::<_, Box<dyn std::error::Error>>((
                        result.status,
                        result.payload.to_vec(),
                    ));
                }
            }
        };
        let views =
            async |client: &mut tokio::io::DuplexStream| -> TestResult<tree::ContainerViews> {
                loop {
                    let frame = read_frame(client).await?;
                    let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                    if envelope.message_type() == MessageType::StateDelta {
                        let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                        if delta.domain_id == tree::STATE_DOMAIN_CONTAINER_VIEWS {
                            return tree::decode_container_views_with_appearances(
                                delta.payload,
                                false,
                                false,
                                true,
                            )
                            .map_err(debug);
                        }
                    }
                }
            };
        loop {
            let frame = read_frame(&mut client).await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        let id = admitted.continuity.next_command_id;
        let (status, result) = command(&mut client, id, 6467, &[]).await?;
        assert_eq!(status, CommandStatus::Accepted, "open the locker inbox");
        assert_eq!(
            tree::decode_container_view_result(&result).map_err(debug)?,
            tree::ContainerViewOutcome::Opened
        );
        let view = views(&mut client).await?;
        let inbox = view.views.first().ok_or("inbox domain 14 view")?;
        let handle = |appearance_id| {
            inbox
                .entries
                .iter()
                .find(|entry| entry.appearance_id == appearance_id)
                .map(|entry| entry.handle)
                .ok_or("inbox item handle")
        };
        let letter = handle(3506)?;
        let parcel = handle(3504)?;
        let open = tree::encode_container_view_intent(&tree::ContainerViewIntent::Open {
            handle: parcel,
            replace_view: None,
        })
        .map_err(debug)?;
        let (status, result) = command(
            &mut client,
            id + 1,
            tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT,
            &open,
        )
        .await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(
            tree::decode_container_view_result(&result).map_err(debug)?,
            tree::ContainerViewOutcome::Opened
        );
        let view = views(&mut client).await?;
        let parcel_view = view
            .views
            .iter()
            .find(|view| view.container_handle == parcel)
            .ok_or("parcel still in inbox has a container view")?;
        assert_eq!(parcel_view.parent_handle, Some(inbox.container_handle));
        assert!(
            parcel_view
                .entries
                .iter()
                .any(|entry| entry.appearance_id == 3507)
        );
        let read = text::Request {
            item_handle: letter.get(),
        }
        .encode()
        .ok_or("read letter")?;
        let (status, result) = command(
            &mut client,
            id + 2,
            text::COMMAND_TYPE_ITEM_INSCRIPTION_READ,
            &read,
        )
        .await?;
        assert_eq!(status, CommandStatus::Accepted);
        let inscription = text::LegacyReply::decode(&result).ok_or("inbox letter text")?;
        assert_eq!(inscription.text, expected_text);
        assert!(!inscription.writable);
        let take = items::encode_item_move_intent(&items::ItemMoveIntent {
            source: letter,
            destination: items::ItemMoveDestination::MainBackpack,
        })
        .map_err(debug)?;
        let (status, result) = command(
            &mut client,
            id + 3,
            items::COMMAND_TYPE_ITEM_MOVE_INTENT,
            &take,
        )
        .await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(
            items::decode_item_move_result(&result).map_err(debug)?,
            items::ItemMoveOutcome::Moved
        );
        let after_letter = views(&mut client).await?;
        assert_eq!(after_letter.views.len(), 2);
        assert!(
            after_letter
                .views
                .iter()
                .all(|view| view.entries.iter().all(|entry| entry.handle != letter))
        );
        assert_eq!(
            command(
                &mut client,
                id + 3,
                items::COMMAND_TYPE_ITEM_MOVE_INTENT,
                &take
            )
            .await?,
            (CommandStatus::DuplicateReplay, result),
        );

        use oteryn_protocol_oteryn::world_spatial::{
            self as spatial, StepDirection, StepDisposition,
        };
        let step =
            async |client: &mut tokio::io::DuplexStream, sequence, direction| -> TestResult {
                let (status, result) = command(
                    client,
                    sequence,
                    spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                    &spatial::encode_step_intent(direction),
                )
                .await?;
                assert_eq!(status, CommandStatus::Accepted);
                assert_eq!(
                    spatial::decode_step_result(&result).map_err(debug)?,
                    StepDisposition::Moved
                );
                Ok(())
            };
        step(&mut client, id + 4, StepDirection::East).await?;
        assert!(
            views(&mut client).await?.views.is_empty(),
            "walking off locker reach closes both views"
        );
        step(&mut client, id + 5, StepDirection::West).await?;
        let (_, result) = command(
            &mut client,
            id + 6,
            tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT,
            &open,
        )
        .await?;
        assert_eq!(
            tree::decode_container_view_result(&result).map_err(debug)?,
            tree::ContainerViewOutcome::Stale
        );

        let (_, result) = command(&mut client, id + 7, 6467, &[]).await?;
        assert_eq!(
            tree::decode_container_view_result(&result).map_err(debug)?,
            tree::ContainerViewOutcome::Opened
        );
        let reopened = views(&mut client).await?;
        let inbox = reopened.views.first().ok_or("reopened inbox view")?;
        let new_parcel = inbox
            .entries
            .iter()
            .find(|entry| entry.appearance_id == 3504)
            .ok_or("parcel in reopened inbox")?
            .handle;
        assert_ne!(new_parcel, parcel);
        let open = tree::encode_container_view_intent(&tree::ContainerViewIntent::Open {
            handle: new_parcel,
            replace_view: None,
        })
        .map_err(debug)?;
        let (_, result) = command(
            &mut client,
            id + 8,
            tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT,
            &open,
        )
        .await?;
        assert_eq!(
            tree::decode_container_view_result(&result).map_err(debug)?,
            tree::ContainerViewOutcome::Opened
        );
        assert_eq!(views(&mut client).await?.views.len(), 2);
        let take = items::encode_item_move_intent(&items::ItemMoveIntent {
            source: new_parcel,
            destination: items::ItemMoveDestination::MainBackpack,
        })
        .map_err(debug)?;
        let (_, result) = command(
            &mut client,
            id + 9,
            items::COMMAND_TYPE_ITEM_MOVE_INTENT,
            &take,
        )
        .await?;
        assert_eq!(
            items::decode_item_move_result(&result).map_err(debug)?,
            items::ItemMoveOutcome::Moved
        );
        let after_withdrawal = views(&mut client).await?;
        assert_eq!(
            after_withdrawal.views.len(),
            1,
            "withdrawal closes the open parcel"
        );
        assert_eq!(
            after_withdrawal.views[0].container_handle,
            inbox.container_handle
        );
        assert!(
            after_withdrawal.views[0].entries.is_empty(),
            "the Inbox no longer lists the parcel"
        );
        let (_, result) = command(
            &mut client,
            id + 10,
            tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT,
            &open,
        )
        .await?;
        assert_eq!(
            tree::decode_container_view_result(&result).map_err(debug)?,
            tree::ContainerViewOutcome::Stale
        );
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (_, result) = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        tokio::join!(serving, driving)
    })
    .await?;
    result?;
    assert_eq!(state(pool, letter).await?.1, 0);
    assert_eq!(state(pool, parcel).await?.1, 0);
    Ok(())
}

async fn post_parcel_and_observe_capacity(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: crate::gameplay_transport::connection::AdmittedSession,
) -> TestResult<(u64, Vec<u8>)> {
    use crate::gameplay_transport::{
        connection::serve_admitted,
        tcp_tls::{read_frame, write_frame},
    };
    use oteryn_protocol_oteryn::{
        ClientCommandValue, CommandStatus, MessageType, decode_command_result,
        decode_snapshot_chunk, decode_state_delta, decode_wire_envelope, encode_client_command,
        item_view,
        world_map::{self, MapDefinition, MapOrigin},
    };
    use tokio::io::AsyncWriteExt;
    let selected = &[4, 6, 18, 115, 508];
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), selected)
            .ok_or("mail capacity capabilities")?;
    let command_id = admitted.continuity.next_command_id;
    let index = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .and_then(|native| native.item_index())
        .ok_or("mail item index")?;
    let parcel = index
        .definition_ref("Item", "oteryn:item.tibia.i3503", "definition-r1")
        .ok_or("parcel definition")?;
    let mailbox = MapDefinition::Item(
        index
            .definition_ref("Item", "oteryn:item.tibia.i3501", "definition-r1")
            .ok_or("mailbox definition")?,
    );
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        serve_admitted(&mut server, admitted, owner, SCENARIO_LIVENESS).await;
        drop(server);
    };
    let mut posted_wire = Vec::new();
    let driving = async {
        let mut parcel_handle = None;
        let mut mailbox_handle = None;
        let before = loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::SnapshotChunk {
                for domain in decode_snapshot_chunk(envelope.payload()).map_err(debug)?.1 {
                    if domain.domain_id == item_view::STATE_DOMAIN_CHARACTER_INVENTORY {
                        let inventory =
                            item_view::decode_character_inventory(domain.payload).map_err(debug)?;
                        parcel_handle = inventory
                            .entries
                            .iter()
                            .find(|entry| entry.item_definition_ref == parcel)
                            .map(|entry| entry.handle.get());
                    }
                    if domain.domain_id == world_map::STATE_DOMAIN_WORLD_MAP_VIEW {
                        let map =
                            world_map::decode_world_map_snapshot(domain.payload).map_err(debug)?;
                        mailbox_handle = map
                            .tiles
                            .iter()
                            .filter(|tile| tile.position.x == 8)
                            .flat_map(|tile| &tile.items)
                            .find_map(|entry| match entry.origin {
                                MapOrigin::Handle(handle) if entry.definition == mailbox => {
                                    Some(handle.get())
                                }
                                _ => None,
                            });
                    }
                }
            }
            if let Some(capacity) =
                super::super::player_trade_fixtures::capacity_frame(&frame, selected)?
            {
                break capacity;
            }
        };
        let post = encode_intent(&MailIntent::Post {
            item_handle: parcel_handle.ok_or("wire parcel handle")?,
            mailbox_handle: mailbox_handle.ok_or("wire mailbox handle")?,
        })
        .map_err(debug)?;
        posted_wire.extend_from_slice(&post);
        let frame = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id,
                command_type: u32::from(oteryn_protocol_oteryn::mail::COMMAND_TYPE_MAIL),
                payload: &post,
            },
        )
        .map_err(debug)?;
        write_frame(&mut client, &frame).await?;
        let mut posted = false;
        let mut inventory_refreshed = false;
        let mut capacity_refreshed = false;
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            loop {
                let frame = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() == MessageType::CommandResult {
                    let result = decode_command_result(envelope.payload()).map_err(debug)?;
                    assert_eq!(result.command_id, command_id);
                    assert_eq!(result.status, CommandStatus::Accepted);
                    assert_eq!(result.payload, [MailOutcome::Posted as u8]);
                    posted = true;
                }
                if envelope.message_type() == MessageType::StateDelta {
                    let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                    if delta.domain_id == item_view::STATE_DOMAIN_CHARACTER_INVENTORY {
                        assert!(posted, "inventory follows the posted reply");
                        let inventory =
                            item_view::decode_character_inventory(delta.payload).map_err(debug)?;
                        assert!(
                            inventory
                                .entries
                                .iter()
                                .all(|entry| entry.item_definition_ref != parcel)
                        );
                        inventory_refreshed = true;
                    }
                }
                if let Some(after) =
                    super::super::player_trade_fixtures::capacity_frame(&frame, selected)?
                {
                    assert!(posted);
                    assert_eq!(after.capacity, before.capacity);
                    assert!(
                        after.free > before.free,
                        "posting the parcel frees carrying capacity"
                    );
                    capacity_refreshed = true;
                }
                if inventory_refreshed && capacity_refreshed {
                    return Ok::<_, Box<dyn std::error::Error>>(());
                }
            }
        })
        .await??;
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (_, result) = tokio::time::timeout(std::time::Duration::from_secs(12), async {
        tokio::join!(serving, driving)
    })
    .await?;
    result?;
    Ok((command_id, posted_wire))
}

fn hex(item: [u8; 16]) -> String {
    item.iter().map(|b| format!("{b:02x}")).collect()
}

/// E08: depot search retrieves the label nested in the Inbox parcel, then the parcel and the
/// letter, each Inbox root once; a replayed command changes nothing.
async fn retrieve_from_inbox(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    pool: &sqlx::PgPool,
    items: [[u8; 16]; 3],
    charge_item: Option<[u8; 16]>,
) -> TestResult {
    let [letter, parcel, label] = items;
    use oteryn_protocol_oteryn::depot_search::{Outcome, Request};
    let inbox = async || -> TestResult<i64> {
        Ok(
            sqlx::query_scalar("SELECT count(*) FROM game_item_character_inbox_locations")
                .fetch_one(pool)
                .await?,
        )
    };
    let carried = async |item: [u8; 16]| -> TestResult<bool> {
        let backpack = owner
            .root
            .read_character_backpack(
                owner.character,
                admitted.item_fence.ok_or("fence")?.character_id,
            )
            .await
            .map_err(debug)?
            .ok_or("backpack")?;
        Ok(backpack
            .entries
            .iter()
            .any(|e| e.item.item_instance_id == item))
    };
    assert_eq!(inbox().await?, 2);
    let mut retrievals = vec![
        (601, 3507, label, 2),
        (602, 3504, parcel, 1),
        (603, 3506, letter, 0),
    ];
    if let Some(item) = charge_item {
        retrievals.insert(0, (600, 25904, item, 2));
    }
    for (command_id, client_id, item, left) in retrievals {
        let request = Request::Retrieve {
            client_id,
            all: true,
        };
        let reply = owner
            .depot_search_command(actor, admitted, command_id, request)
            .await;
        assert_eq!((reply.outcome, reply.retrieved), (Outcome::Retrieved, 1));
        assert!(carried(item).await?);
        assert_eq!(inbox().await?, left);
        let replay = owner
            .depot_search_command(actor, admitted, command_id, request)
            .await;
        assert_eq!(replay, reply);
        assert_eq!(inbox().await?, left);
    }
    let counter: String = sqlx::query_scalar("SELECT committed::text FROM game_character_inbox_counters WHERE character_id=encode($1,'hex')::uuid")
        .bind(admitted.item_fence.ok_or("fence")?.character_id.as_bytes().as_slice()).fetch_one(pool).await?;
    assert_eq!(counter, "0");
    let kinds: Vec<i16> = sqlx::query_scalar("SELECT l.from_kind FROM game_item_loop_move_lines l JOIN game_item_loop_move_receipts r USING(transaction_id) WHERE r.quick_loot_ordinal>0 AND l.from_kind IN(6,7) ORDER BY r.command_id")
        .fetch_all(pool).await?;
    assert_eq!(
        kinds,
        if charge_item.is_some() {
            vec![7, 7, 6, 6]
        } else {
            vec![7, 6, 6]
        }
    );
    let reply = owner
        .depot_search_command(
            actor,
            admitted,
            604,
            Request::Retrieve {
                client_id: 3504,
                all: true,
            },
        )
        .await;
    assert_eq!(reply.outcome, Outcome::NotFound);
    Ok(())
}

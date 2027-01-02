use crate::bestiary_postgres_harness::{TestResult, configured_admin, runtime};
use crate::durability::item_transfer::{ItemStackClass, ItemTransferOutcome};
use crate::durability::mail::{MAIL_INBOX_ITEM_CEILING, MailPostOutcome, MailPostRefusal};
use crate::item_transfer_postgres_cases as native;

enum Case {
    ReadInbox,
    RetrieveWhileReplaying,
    Full,
    Replay,
    Throttle,
    StarterIsland,
}

#[test]
fn recipient_withdraws_once_while_sender_replays_after_reconnect() -> TestResult {
    run(
        "recipient_withdraws_once_while_sender_replays_after_reconnect",
        Case::RetrieveWhileReplaying,
    )
}

#[test]
fn live_recipient_opens_the_delivered_parcel_with_its_original_label() -> TestResult {
    run(
        "live_recipient_opens_the_delivered_parcel_with_its_original_label",
        Case::ReadInbox,
    )
}

#[test]
fn full_inbox_refuses_addressed_parcel_before_stamping() -> TestResult {
    run(
        "full_inbox_refuses_addressed_parcel_before_stamping",
        Case::Full,
    )
}

#[test]
fn conflicting_parcel_replay_preserves_the_original_receipt() -> TestResult {
    run(
        "conflicting_parcel_replay_preserves_the_original_receipt",
        Case::Replay,
    )
}

#[test]
fn sender_throttle_preserves_parcel_until_the_window_expires() -> TestResult {
    run(
        "sender_throttle_preserves_parcel_until_the_window_expires",
        Case::Throttle,
    )
}

#[test]
fn starter_island_neither_sends_nor_receives_a_parcel() -> TestResult {
    run(
        "starter_island_neither_sends_nor_receives_a_parcel",
        Case::StarterIsland,
    )
}

fn run(name: &'static str, case: Case) -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    let task = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || run_with_database(admin, name, case).map_err(|error| error.to_string()))?;
    task.join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
        .map_err(Into::into)
}

fn run_with_database(admin: String, name: &str, case: Case) -> TestResult {
    let runtime = runtime()?;
    let tag = name.split_once('_').map_or(name, |(tag, _)| tag);
    let harness = runtime.block_on(native::Harness::create(admin, tag))?;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        runtime.block_on(exercise(&harness, case))
    }));
    let cleanup = runtime.block_on(harness.cleanup());
    result.unwrap_or_else(|panic| std::panic::resume_unwind(panic))?;
    cleanup?;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

const PARCEL: &str = "oteryn:item.tibia.i3503";
const STAMPED_PARCEL: &str = "oteryn:item.tibia.i3504";
const LABEL: &str = "oteryn:item.tibia.i3507";
// Crystal 201189f8 src/items/containers/mailbox/mailbox.cpp:109–148:
// read the label's trimmed first line, deliver the parcel, then apply item ID + 1.
const ADDRESS: &str = "  Inbox Reader  \r\nThais\r\nKeep this label";

async fn exercise(h: &native::Harness, case: Case) -> TestResult {
    let seal = h.recovery.seal_current().map_err(native::debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(native::debug)?;
    let backpack = h.mint(&authority, native::BACKPACK, 1).await?;
    h.committed(
        &authority,
        native::to_slot(native::command(11)?, backpack, native::backpack_facts()),
    )
    .await?;
    let mut parcels = Vec::new();
    for (command, label_tag) in [(12, 220), (13, 222)] {
        let parcel = h.mint(&authority, PARCEL, 1).await?;
        assert!(matches!(
            h.transfer_with_weights(
                &authority,
                native::fence()?,
                native::to_backpack(
                    native::command(command)?,
                    parcel,
                    native::facts(PARCEL, ItemStackClass::NonStackable),
                ),
                &MailContent,
            )
            .await
            .map_err(native::debug)?,
            ItemTransferOutcome::Committed(_)
        ));
        let label = seed_label(h, parcel, label_tag, 1, Some(ADDRESS)).await?;
        parcels.push((parcel, label));
    }
    let [(first, first_label), (second, second_label)] = parcels.as_slice() else {
        return Err("expected two parcels".into());
    };
    let fence = native::fence()?;
    // Open the independent holder before installing the synthetic recipient.
    // Authority opening audits Character creation receipts across the database.
    let recipient_root = if matches!(case, Case::RetrieveWhileReplaying) {
        let root = crate::durability::DurabilityRoot::connect_test_runtime(&h.database.url)?;
        assert!(root.maintain_ready_once().await?);
        Some(root)
    } else {
        None
    };
    let recipient_authority = match recipient_root.as_ref() {
        Some(root) => Some(
            root.open_character_authority(&seal)
                .await
                .map_err(native::debug)?,
        ),
        None => None,
    };
    let recipient = seed_recipient(h).await?;
    let post = |command, parcel| {
        h.root
            .post_admitted_mail(&authority, &h.node, fence, command, parcel, 1)
    };
    let refused = |reason| MailPostOutcome::Refused(reason);

    match case {
        Case::ReadInbox => {
            use crate::durability::item_loop_move::{MailInboxRead, MailInboxView};
            let second_label = seed_label(h, *first, 231, 2, Some("Unknown Reader")).await?;
            assert_eq!(post(31, *first).await?, MailPostOutcome::Posted);
            assert_delivery(h, *first, *first_label).await?;
            let Some(MailInboxView::Locker(roots)) = h
                .root
                .read_locker_mail(&authority, &h.node, recipient, MailInboxRead::Locker)
                .await?
            else {
                return Err("recipient Inbox did not open".into());
            };
            assert_eq!(roots.len(), 1);
            assert_eq!(roots[0].item_instance_id, *first);
            assert_eq!(roots[0].definition.production_key, STAMPED_PARCEL);
            let Some(MailInboxView::Parcel(view)) = h
                .root
                .read_locker_mail(
                    &authority,
                    &h.node,
                    recipient,
                    MailInboxRead::Parcel(*first),
                )
                .await?
            else {
                return Err("delivered parcel did not open".into());
            };
            assert_eq!(view.container, roots[0]);
            // Another owner holds the write connection: the locker and the parcel still open.
            let reads = h.root.clone().with_test_read_connections(1);
            let held = h.root.issue_ready_semantic_pass().await?;
            let locker = reads
                .read_locker_mail(&authority, &h.node, recipient, MailInboxRead::Locker)
                .await;
            let parcel = reads
                .read_locker_mail(
                    &authority,
                    &h.node,
                    recipient,
                    MailInboxRead::Parcel(*first),
                )
                .await;
            drop(held);
            drop(reads);
            assert!(matches!(
                locker?,
                Some(MailInboxView::Locker(items)) if items == roots
            ));
            assert!(matches!(
                parcel?,
                Some(MailInboxView::Parcel(opened)) if opened.entries.len() == 2
            ));
            assert_eq!(view.entries.len(), 2);
            for (entry, label) in view.entries.iter().zip([second_label, *first_label]) {
                assert_eq!(entry.item.item_instance_id, label);
                assert_eq!(entry.item.definition.production_key, LABEL);
            }
            assert!(
                h.root
                    .read_locker_mail(&authority, &h.node, fence, MailInboxRead::Parcel(*first))
                    .await?
                    .is_none()
            );
        }
        Case::RetrieveWhileReplaying => {
            use crate::durability::item_loop_move::DepotSearchRetrieval;
            use crate::durability::mail::MailPostReplay;
            use crate::durability::spell_owner_commit::SpellLanePermit;
            use crate::foundation::{CommandId, CommandRef, ConnectionGeneration};

            seed_recipient_backpack(h, backpack).await?;
            // Drop the first response and keep only the durable receipt.
            let _ = post(31, *first).await?;
            assert_delivery(h, *first, *first_label).await?;
            sqlx::query(
                "UPDATE game_durability_reconnect_sessions SET current_generation=2
                WHERE game_session_id=encode($1,'hex')::uuid",
            )
            .bind(fence.game_session_id.as_bytes().as_slice())
            .execute(&h.pool)
            .await?;
            let mut reconnected = fence;
            reconnected.connection_generation =
                ConnectionGeneration::new(2).map_err(native::debug)?;
            let receipt = native::command(31)?;
            assert_eq!(h.root.read_admitted_mail_post_receipt(
                &authority, &h.node, fence, receipt, *first, 1,
            ).await?, None);
            assert_eq!(
                post(31, *first).await?,
                refused(MailPostRefusal::NotMailable)
            );

            let (Some(other), Some(recipient_authority)) = (&recipient_root, &recipient_authority)
            else {
                return Err("recipient withdrawal requires an independent holder".into());
            };
            let withdrawal = CommandRef::new(
                recipient.game_session_id,
                CommandId::new(32).map_err(native::debug)?,
            );
            let permit = SpellLanePermit::of_fresh_scope(recipient.runtime_scope).await?;
            let take = || {
                other.withdraw_mail_root(
                    &permit,
                    recipient_authority,
                    &h.node,
                    recipient,
                    withdrawal,
                    &MailContent,
                    *first,
                )
            };
            let retry = h
                .root
                .post_admitted_mail(&authority, &h.node, reconnected, 31, *first, 1);
            let (retry, taken) = tokio::join!(retry, take());
            assert_eq!(retry?, MailPostOutcome::AlreadyPosted);
            assert_eq!(taken?, Ok(DepotSearchRetrieval::Retrieved(1)));
            assert_eq!(take().await?, Ok(DepotSearchRetrieval::Retrieved(1)));
            assert_eq!(
                h.root
                    .read_admitted_mail_post_receipt(
                        &authority,
                        &h.node,
                        reconnected,
                        receipt,
                        *first,
                        1,
                    )
                    .await?,
                Some(MailPostReplay::Posted)
            );

            let custody: (Vec<u8>, i64, i64, i64, i64) = sqlx::query_as(
                "SELECT uuid_send(c.character_id),
                    (SELECT count(*) FROM game_mail_operations),
                    (SELECT count(*) FROM game_character_inbox_deliveries WHERE item_instance_id=c.item_instance_id),
                    (SELECT count(*) FROM game_item_character_inbox_locations WHERE item_instance_id=c.item_instance_id),
                    (SELECT count(*) FROM game_depot_search_retrieve_receipts)
                 FROM game_item_container_entries c WHERE c.item_instance_id=encode($1,'hex')::uuid")
                .bind(first.as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(custody, (native::id(RECIPIENT).to_vec(), 1, 1, 0, 1));
        }
        Case::Full => {
            sqlx::query("INSERT INTO game_character_inbox_counters(character_id,committed,next_ordinal) VALUES(encode($1,'hex')::uuid,$2::text::numeric,$3::text::numeric)")
                .bind(recipient.character_id.as_bytes().as_slice())
                .bind(MAIL_INBOX_ITEM_CEILING.to_string())
                .bind((MAIL_INBOX_ITEM_CEILING + 1).to_string())
                .execute(&h.pool).await?;
            let before = footprint(h, *first).await?;
            assert_eq!(
                post(31, *first).await?,
                refused(MailPostRefusal::RecipientInboxFull)
            );
            assert_eq!(footprint(h, *first).await?, before);
        }
        Case::StarterIsland => {
            let before = footprint(h, *first).await?;
            // The recipient has not left the island, then the sender has not.
            set_starter_town(h, native::id(RECIPIENT), None).await?;
            assert_eq!(
                post(31, *first).await?,
                refused(MailPostRefusal::RecipientCannotReceiveParcels)
            );
            assert_eq!(footprint(h, *first).await?, before);
            set_starter_town(h, native::id(RECIPIENT), Some(34)).await?;
            set_starter_town(h, *fence.character_id.as_bytes(), Some(33)).await?;
            assert_eq!(
                post(32, *first).await?,
                refused(MailPostRefusal::NotMailable)
            );
            assert_eq!(footprint(h, *first).await?, before);
            // Both have departed.
            set_starter_town(h, *fence.character_id.as_bytes(), Some(34)).await?;
            assert_eq!(post(33, *first).await?, MailPostOutcome::Posted);
            assert_delivery(h, *first, *first_label).await?;
        }
        Case::Replay | Case::Throttle => {
            assert_eq!(post(31, *first).await?, MailPostOutcome::Posted);
            assert_delivery(h, *first, *first_label).await?;
            let before = footprint(h, *second).await?;
            if matches!(case, Case::Replay) {
                let original = footprint(h, *first).await?;
                assert_eq!(
                    post(31, *second).await?,
                    refused(MailPostRefusal::ReplayConflict)
                );
                assert_eq!(footprint(h, *second).await?, before);
                assert_eq!(post(31, *first).await?, MailPostOutcome::AlreadyPosted);
                assert_eq!(footprint(h, *first).await?, original);
            } else {
                // MAIL0-RL-04 in OTERYN_GAME_MAIL0_PARCELS_AND_LETTERS_DECISION:
                // the native policy permits one post per sender per second.
                // Freeze the fixture receipt on the blocking side of the one-second
                // window even if the runner is descheduled between transactions.
                set_receipt_age(h, "-1 hour").await?;
                assert_eq!(
                    post(32, *second).await?,
                    refused(MailPostRefusal::Exhausted)
                );
                assert_eq!(footprint(h, *second).await?, before);
                set_receipt_age(h, "1 second").await?;
                assert_eq!(post(32, *second).await?, MailPostOutcome::Posted);
                assert_delivery(h, *second, *second_label).await?;
                assert_eq!(h.count("game_mail_operations").await?, 2);
            }
        }
    }
    Ok(())
}

async fn seed_label(
    h: &native::Harness,
    parcel: [u8; 16],
    label_tag: u8,
    ordinal: u32,
    text: Option<&str>,
) -> TestResult<[u8; 16]> {
    let label = native::id(label_tag);
    let mut seed = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *seed)
        .await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) SELECT encode($2,'hex')::uuid,world_id,definition_family,$3,definition_revision_ref,1,1,encode($4,'hex')::uuid FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(parcel.as_slice()).bind(label.as_slice()).bind(LABEL).bind(native::id(label_tag + 1).as_slice()).execute(&mut *seed).await?;
    sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) SELECT encode($2,'hex')::uuid,world_id,item_instance_id,$4::text::numeric,encode($3,'hex')::uuid FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(parcel.as_slice()).bind(label.as_slice()).bind(native::id(label_tag + 1).as_slice()).bind(ordinal.to_string()).execute(&mut *seed).await?;
    if let Some(text) = text {
        sqlx::query("INSERT INTO game_item_text_revisions VALUES(encode($1,'hex')::uuid,1)")
            .bind(label.as_slice())
            .execute(&mut *seed)
            .await?;
        sqlx::query("INSERT INTO game_item_texts(item_instance_id,text,written_at,text_revision) VALUES(encode($1,'hex')::uuid,$2,now(),1)")
                .bind(label.as_slice()).bind(text).execute(&mut *seed).await?;
    }
    seed.commit().await?;
    Ok(label)
}

const RECIPIENT: u8 = 225;
const RECIPIENT_ACCOUNT: u8 = 226;
const RECIPIENT_SESSION: u8 = 227;

async fn seed_recipient(
    h: &native::Harness,
) -> TestResult<crate::durability::item_transfer::CurrentCharacterItemFence> {
    let character = native::id(RECIPIENT);
    let account = native::id(RECIPIENT_ACCOUNT);
    let session = native::id(RECIPIENT_SESSION);
    let world = native::id(native::WORLD);
    let channel = native::id(native::CHANNEL);
    let mut seed = h.pool.begin().await?;
    sqlx::query("INSERT INTO game_character_account_guards VALUES (encode($1,'hex')::uuid)")
        .bind(account.as_slice())
        .execute(&mut *seed)
        .await?;
    sqlx::query("INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,character_revision,profile_revision,ruleset_revision,content_revision,starter_template_revision,name)
        VALUES (encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,1,'profile-1','ruleset-1','content-1','starter-1','Inbox Reader')")
        .bind(character.as_slice()).bind(account.as_slice()).bind(world.as_slice()).execute(&mut *seed).await?;
    sqlx::query(
        "INSERT INTO game_character_progression_state VALUES
        (encode($1,'hex')::uuid,1,50,1000,'profile-1','ruleset-1','content-1',
         'simulation-1','evidence-1','declaration-1','policy-1','reward-1')",
    )
    .bind(character.as_slice())
    .execute(&mut *seed)
    .await?;
    sqlx::query("INSERT INTO game_durability_reconnect_sessions(
        game_session_id,account_id,character_id,world_id,runtime_scope_kind,runtime_scope_world_id,
        runtime_scope_channel_id,control_loss_epoch,original_grace_deadline,predecessor_generation,
        character_lease_generation,scope_ownership_generation,current_generation,current_transport_ref,session_state)
        VALUES (encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,1,encode($4,'hex')::uuid,
                encode($5,'hex')::uuid,1,999999,1,1,1,1,$6,1)")
        .bind(session.as_slice()).bind(account.as_slice()).bind(character.as_slice()).bind(world.as_slice()).bind(channel.as_slice())
        .bind([8_u8; 16].as_slice()).execute(&mut *seed).await?;
    sqlx::query("INSERT INTO game_durability_admission_account_guards VALUES
        (encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,'test',1,'recipient-current',1,0,'{}')")
        .bind(account.as_slice()).bind(character.as_slice()).bind(session.as_slice()).execute(&mut *seed).await?;
    sqlx::query("INSERT INTO game_durability_admission_character_guards VALUES
        (encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,true,1,encode($4,'hex')::uuid,1,'test',1,'recipient-current',1,0,'{}')")
        .bind(character.as_slice()).bind(account.as_slice()).bind(world.as_slice()).bind(session.as_slice())
        .execute(&mut *seed).await?;
    seed.commit().await?;
    let mut fence = native::fence()?;
    fence.character_id = oteryn_gameplay_domain::domain::CharacterId::from_bytes(character)?;
    fence.game_session_id =
        crate::foundation::GameSessionId::decode(&session).map_err(native::debug)?;
    Ok(fence)
}

/// A Character born on the starter island, with this stored home town.
async fn set_starter_town(
    h: &native::Harness,
    character: [u8; 16],
    town: Option<i32>,
) -> TestResult {
    let mut fixture = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *fixture)
        .await?;
    sqlx::query("UPDATE game_character_roots SET starter_template_revision='newhaven-starter-r1' WHERE character_id=encode($1,'hex')::uuid")
        .bind(character.as_slice())
        .execute(&mut *fixture)
        .await?;
    // The fence accepts another starter revision only when the World registered it.
    sqlx::query("INSERT INTO game_world_registered_starter_revisions(world_id,starter_template_revision,interpretation_revision) VALUES(encode($1,'hex')::uuid,'newhaven-starter-r1',1) ON CONFLICT DO NOTHING")
        .bind(native::id(native::WORLD).as_slice())
        .execute(&mut *fixture)
        .await?;
    if let Some(town) = town {
        sqlx::query("INSERT INTO game_character_home_towns(character_id,town_id) VALUES(encode($1,'hex')::uuid,$2) ON CONFLICT (character_id) DO UPDATE SET town_id=EXCLUDED.town_id")
            .bind(character.as_slice())
            .bind(town)
            .execute(&mut *fixture)
            .await?;
    }
    fixture.commit().await?;
    Ok(())
}

async fn set_receipt_age(h: &native::Harness, age: &str) -> TestResult {
    let mut fixture = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *fixture)
        .await?;
    sqlx::query("UPDATE game_mail_operations SET occurred_at=clock_timestamp()-$1::interval")
        .bind(age)
        .execute(&mut *fixture)
        .await?;
    fixture.commit().await?;
    Ok(())
}

async fn footprint(h: &native::Harness, parcel: [u8; 16]) -> TestResult<serde_json::Value> {
    Ok(sqlx::query_scalar("SELECT jsonb_build_array(
        (SELECT to_jsonb(i) FROM game_item_instances i WHERE item_instance_id=encode($1,'hex')::uuid),
        (SELECT to_jsonb(e) FROM game_item_container_entries e WHERE item_instance_id=encode($1,'hex')::uuid),
        (SELECT to_jsonb(l) FROM game_item_character_inbox_locations l WHERE item_instance_id=encode($1,'hex')::uuid),
        (SELECT to_jsonb(r) FROM game_mail_operations r WHERE root_item_instance_id=encode($1,'hex')::uuid),
        (SELECT to_jsonb(c) FROM game_character_inbox_counters c WHERE character_id=encode($2,'hex')::uuid),
        (SELECT count(*) FROM game_mail_outbox),
        (SELECT jsonb_agg(jsonb_build_array(to_jsonb(e),to_jsonb(i),to_jsonb(t)) ORDER BY e.placement_ordinal)
           FROM game_item_nested_entries e JOIN game_item_instances i USING(item_instance_id)
           LEFT JOIN game_item_texts t USING(item_instance_id)
          WHERE e.parent_item_instance_id=encode($1,'hex')::uuid))")
        .bind(parcel.as_slice()).bind(native::id(RECIPIENT).as_slice())
        .fetch_one(&h.pool).await?)
}

async fn assert_delivery(h: &native::Harness, parcel: [u8; 16], label: [u8; 16]) -> TestResult {
    let actual: (String, String, Vec<u8>, String, String, bool) = sqlx::query_as(
        "SELECT r.before_item->>'definition_production_key', i.definition_production_key,
                uuid_send(l.character_id), child.definition_production_key, t.text,
                EXISTS(SELECT 1 FROM game_item_container_entries s WHERE s.item_instance_id=i.item_instance_id)
         FROM game_item_character_inbox_locations l
         JOIN game_item_instances i USING(item_instance_id)
         JOIN game_mail_operations r ON r.root_item_instance_id=i.item_instance_id
         JOIN game_item_nested_entries e ON e.parent_item_instance_id=i.item_instance_id
         JOIN game_item_instances child ON child.item_instance_id=e.item_instance_id
         JOIN game_item_texts t ON t.item_instance_id=child.item_instance_id
         WHERE i.item_instance_id=encode($1,'hex')::uuid AND child.item_instance_id=encode($2,'hex')::uuid")
        .bind(parcel.as_slice()).bind(label.as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(
        actual,
        (
            PARCEL.into(),
            STAMPED_PARCEL.into(),
            native::id(RECIPIENT).to_vec(),
            LABEL.into(),
            ADDRESS.into(),
            false,
        )
    );
    Ok(())
}

// The item-loop owner resolves weights and container facts against this fixture pin.
struct MailContent;

const MAIL_CONTENT_DIGEST: [u8; 32] = [1; 32];

impl crate::durability::item_transfer::ItemWeightLookup for MailContent {
    fn generation_digest(&self) -> [u8; 32] {
        crate::durability::item_weight_lookup::GENERATION_DIGEST
    }

    fn weight_of(
        &self,
        definition: &crate::durability::item_mint::TypedDefinitionRef,
    ) -> Result<u32, crate::durability::item_transfer::ItemWeightRefused> {
        use crate::durability::item_loop_move::ItemLoopContent;
        self.loop_facts(definition)
            .and_then(|facts| facts.weight)
            .ok_or(crate::durability::item_transfer::ItemWeightRefused::Unknown)
    }
}

impl crate::durability::item_loop_move::ItemLoopContent for MailContent {
    fn loop_content_digest(&self) -> [u8; 32] {
        MAIL_CONTENT_DIGEST
    }

    fn loop_facts(
        &self,
        definition: &crate::durability::item_mint::TypedDefinitionRef,
    ) -> Option<crate::durability::item_transfer::ItemDefinitionFacts> {
        let facts = match definition.production_key.as_str() {
            native::BACKPACK => native::backpack_facts(),
            PARCEL | STAMPED_PARCEL => crate::durability::item_transfer::ItemDefinitionFacts {
                container_capacity: Some(10),
                ..native::facts(
                    definition.production_key.as_str(),
                    ItemStackClass::NonStackable,
                )
            },
            LABEL => native::facts(LABEL, ItemStackClass::NonStackable),
            _ => return None,
        };
        (&facts.definition == definition).then_some(facts)
    }
}

async fn seed_recipient_backpack(h: &native::Harness, sender_backpack: [u8; 16]) -> TestResult {
    let mut seed = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *seed)
        .await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
        SELECT encode($2,'hex')::uuid,world_id,definition_family,definition_production_key,definition_revision_ref,1,1,encode($3,'hex')::uuid
          FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(sender_backpack.as_slice()).bind(native::id(228).as_slice()).bind(native::id(229).as_slice())
        .execute(&mut *seed).await?;
    sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id)
        VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
        .bind(native::id(RECIPIENT).as_slice()).bind(native::id(228).as_slice())
        .bind(native::id(native::WORLD).as_slice()).bind(native::id(230).as_slice()).execute(&mut *seed).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(native::id(native::WORLD).as_slice()).bind(native::id(native::CHANNEL).as_slice()).execute(&mut *seed).await?;
    seed.commit().await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(native::id(native::WORLD).as_slice()).bind(native::id(native::CHANNEL).as_slice())
        .bind(MAIL_CONTENT_DIGEST.as_slice()).bind([2_u8; 32].as_slice()).bind([3_u8; 32].as_slice())
        .execute(&h.pool).await?;
    Ok(())
}

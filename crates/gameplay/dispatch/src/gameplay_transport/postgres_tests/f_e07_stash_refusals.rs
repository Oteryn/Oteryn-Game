use super::full_world_support::*;
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::weather_wire_fixtures::fixture_access::serve_input;
use oteryn_protocol_oteryn::{self as wire, CommandStatus, MessageType, stash::*};

#[test]
fn stash_refuses_stow_without_a_reachable_locker_and_preserves_the_stack() -> TestResult {
    run_refusal(Refusal::NoLocker)
}

#[test]
fn stash_refuses_quantity_stow_without_the_actions_capability_and_preserves_the_stack() -> TestResult
{
    run_refusal(Refusal::MissingCapability)
}

#[test]
fn stash_refuses_to_stow_carried_armor_and_preserves_it() -> TestResult {
    run_refusal(Refusal::Armor)
}

#[test]
fn stash_refuses_a_source_in_depot_custody_and_keeps_it_in_its_box() -> TestResult {
    run_refusal(Refusal::DepotCustody)
}

#[derive(Clone, Copy)]
enum Refusal {
    NoLocker,
    MissingCapability,
    Armor,
    DepotCustody,
}

fn run_refusal(case: Refusal) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let name = match case {
        Refusal::NoLocker => {
            "stash_refuses_stow_without_a_reachable_locker_and_preserves_the_stack"
        }
        Refusal::MissingCapability => {
            "stash_refuses_quantity_stow_without_the_actions_capability_and_preserves_the_stack"
        }
        Refusal::Armor => "stash_refuses_to_stow_carried_armor_and_preserves_it",
        Refusal::DepotCustody => "stash_refuses_a_source_in_depot_custody_and_keeps_it_in_its_box",
    };
    scenario_thread::run(name, move || {
        world_scenario!(
            "f_e07_stash_refusals",
            |h,
             _request,
             seal,
             authority,
             world_id,
             native,
             world,
             cells,
             room,
             pin,
             deps,
             actor,
             session,
             owner,
             fence,
             admitted| {
                let armor = id(95);
                if matches!(case, Refusal::Armor) {
                    let mut tx = h.pool.begin().await?;
                    sqlx::query("SET LOCAL session_replication_role=replica")
                        .execute(&mut *tx)
                        .await?;
                    let inserted = sqlx::query(
                        "WITH armor AS (
                            INSERT INTO game_item_instances
                                (item_instance_id,world_id,definition_family,definition_production_key,
                                 definition_revision_ref,quantity,lifecycle,minted_transaction_id)
                            SELECT encode($1,'hex')::uuid,world_id,'Item','oteryn:item.tibia.i811',
                                   'definition-r1',1,1,minted_transaction_id
                            FROM game_item_instances WHERE definition_production_key=$2 AND lifecycle=1
                            RETURNING item_instance_id
                        )
                        INSERT INTO game_item_container_entries
                            (character_id,world_id,parent_item_instance_id,item_instance_id,
                             placement_ordinal,placed_transaction_id)
                        SELECT e.character_id,e.world_id,e.parent_item_instance_id,armor.item_instance_id,
                               e.placement_ordinal+1,e.placed_transaction_id
                        FROM armor CROSS JOIN game_item_container_entries e
                        WHERE e.character_id=encode($3,'hex')::uuid",
                    )
                    .bind(armor.as_slice())
                    .bind(GOLD)
                    .bind(fence.character_id.as_bytes().as_slice())
                    .execute(&mut *tx)
                    .await?;
                    assert_eq!(inserted.rows_affected(), 1);
                    tx.commit().await?;
                }
                let before = ledger(&h).await?;
                let (_, quantity, gold_item) = before
                    .backpack
                    .iter()
                    .find(|(key, _, _)| key == GOLD)
                    .ok_or("carried gold")?;
                assert_eq!(*quantity, 100);
                if !matches!(case, Refusal::NoLocker) {
                    for _ in LOCKER_CELL.x..ENTRY.0 {
                        step_west(&mut owner, actor, session).await?;
                    }
                    assert_eq!(position(&owner, actor).await?, LOCKER_CELL);
                }

                admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                    owner.offered_capabilities(),
                    &[4, 6, 18, 37, CAPABILITY_STASH_V1],
                )
                .ok_or("selected stash capability")?;
                let mut view = SessionItemView::resume(ItemViewContinuity::default());
                view.snapshot(
                    owner
                        .observe_character_inventory(actor, session)
                        .await
                        .ok_or("inventory")?,
                    None,
                )
                .map_err(debug)?;
                let handle = |item| {
                    view.table()
                        .handle(&ItemKey::Instance(item))
                        .ok_or("carried item handle")
                };
                if matches!(case, Refusal::DepotCustody) {
                    let source = Some(ItemKey::Instance(*gold_item));
                    let command = |command_id| UseCommand {
                        game_session_id: session,
                        command_id,
                        item_fence: Some(fence),
                    };
                    let handle = handle(*gold_item)?;
                    let moved = owner
                        .depot(
                            actor,
                            command(1),
                            DepotIntent {
                                town: Some(0),
                                box_number: DEPOT_BOX,
                                page: 0,
                                action: DepotAction::Deposit(handle),
                            },
                            source,
                        )
                        .await
                        .ok_or("depot move")?;
                    assert_eq!(moved.reply.outcome, DepotOutcome::Moved);
                    let deposited = ledger(&h).await?;
                    assert!(deposited.backpack.is_empty());
                    super::journal_inventory::runtime_role(&h.root).await?;
                    let refused = owner
                        .stash_filtered(
                            actor,
                            command(2),
                            StashIntent {
                                page: 0,
                                action: StashAction::Stow(handle),
                            },
                            None,
                            source,
                            true,
                        )
                        .await?;
                    assert_eq!(refused.outcome, StashOutcome::Stale);
                    assert!(refused.rows.is_empty());
                    assert_eq!(ledger(&h).await?, deposited);
                    let location: (i32, i16, i64) = sqlx::query_as(
                        "SELECT town_id,box_number,quantity
                         FROM game_item_character_depot_locations
                         JOIN game_item_instances USING(item_instance_id)
                         WHERE item_instance_id=encode($1,'hex')::uuid AND lifecycle=1",
                    )
                    .bind(gold_item.as_slice())
                    .fetch_one(&h.pool)
                    .await?;
                    assert_eq!(location, (0, i16::from(DEPOT_BOX), *quantity));
                    eprintln!("POSTGRES_CASE_COMPLETED {name}");
                    drop(owner);
                    drop(authority);
                    drop(seal);
                    return h.cleanup().await;
                }
                let action = match case {
                    Refusal::NoLocker => StashAction::Stow(handle(*gold_item)?),
                    Refusal::MissingCapability => StashAction::StowQuantity {
                        handle: handle(*gold_item)?,
                        amount: 1,
                    },
                    Refusal::Armor => StashAction::Stow(handle(armor)?),
                    Refusal::DepotCustody => {
                        return Err("depot custody case already handled".into());
                    }
                };
                let mut input = Vec::new();
                for (command_id, action) in [(1, StashAction::Browse), (2, action)] {
                    let payload =
                        encode_stash_intent(StashIntent { page: 0, action }).map_err(debug)?;
                    let frame = wire::encode_client_command(
                        1,
                        &wire::ClientCommandValue {
                            command_id,
                            command_type: COMMAND_TYPE_STASH_INTENT,
                            payload: &payload,
                        },
                    )
                    .map_err(debug)?;
                    input.extend(u32::try_from(frame.len())?.to_be_bytes());
                    input.extend(frame);
                }

                super::journal_inventory::runtime_role(&h.root).await?;
                let (end, output) = serve_input(&owner, admitted, &input).await?;
                let mut cursor = output.as_slice();
                let mut replies = Vec::new();
                while !cursor.is_empty() {
                    let length =
                        u32::from_be_bytes(cursor.get(..4).ok_or("frame length")?.try_into()?)
                            as usize;
                    let frame = cursor.get(4..4 + length).ok_or("frame body")?;
                    cursor = &cursor[4 + length..];
                    let envelope = wire::decode_wire_envelope(frame).map_err(debug)?;
                    if envelope.message_type() != MessageType::CommandResult {
                        continue;
                    }
                    let result = wire::decode_command_result(envelope.payload()).map_err(debug)?;
                    let outcome = if result.status == CommandStatus::Accepted {
                        let reply = decode_stash_reply(result.payload).map_err(debug)?;
                        assert!(reply.rows.is_empty());
                        Some(reply.outcome)
                    } else {
                        assert!(result.payload.is_empty());
                        None
                    };
                    replies.push((result.command_id, result.status, outcome));
                }
                let accepted = |command, outcome| (command, CommandStatus::Accepted, Some(outcome));
                let expected = match case {
                    Refusal::NoLocker => [
                        accepted(1, StashOutcome::NoLocker),
                        accepted(2, StashOutcome::NoLocker),
                    ],
                    Refusal::MissingCapability => [
                        accepted(1, StashOutcome::Opened),
                        (2, CommandStatus::Rejected, None),
                    ],
                    Refusal::Armor => [
                        accepted(1, StashOutcome::Opened),
                        accepted(2, StashOutcome::Unsupported),
                    ],
                    Refusal::DepotCustody => {
                        return Err("depot custody case already handled".into());
                    }
                };
                assert_eq!(replies, expected, "{end}");
                assert_eq!(ledger(&h).await?, before);
                let balance: i64 =
                    sqlx::query_scalar("SELECT count(*) FROM game_character_stash_balances")
                        .fetch_one(&h.pool)
                        .await?;
                assert_eq!(balance, 0);
                eprintln!("POSTGRES_CASE_COMPLETED {name}");
                drop(owner);
                drop(authority);
                drop(seal);
                h.cleanup().await
            }
        )
    })
}

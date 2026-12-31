use super::*;

#[test]
fn imbuement_activity_handoff_discards_old_item_and_material_reply() -> Result<(), Error> {
    use oteryn_client_runtime::{imbuement_details as wire, raw_feature::GatedCommandResult};
    let (link, _receiver, _outbox) = play_channel();
    let item = NonZeroU64::new(7).ok_or("item")?;
    let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
    mailbox.imbue.selected = true;
    mailbox.imbue.details_selected = true;
    mailbox.imbue.item = Some(item);
    mailbox.imbue.window = Some(imbuement::ImbuementWindow {
        slot_count: 1,
        applied: vec![],
        offers: vec![],
        clear_gold: 15000,
    });
    let command = oteryn_client_ui::imbue::details::request(&mut mailbox.imbue).ok_or("query")?;
    mailbox.cancel_activity_requests();
    assert!(mailbox.imbue.selected && mailbox.imbue.details_selected);
    assert!(mailbox.imbue.item.is_none() && mailbox.imbue.window.is_none());
    assert!(mailbox.imbue.details_pending.is_none());
    oteryn_client_ui::imbue::details::apply(
        &mut mailbox.imbue,
        &command,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_client_runtime::raw_feature::CommandStatus::Accepted,
            payload: wire::encode_reply(&wire::Reply {
                item,
                quotes: vec![],
            })
            .map_err(|e| format!("{e:?}"))?,
        },
    );
    assert!(mailbox.imbue.details.is_none());
    drop(mailbox);
    Ok(())
}

/// Exercises the production live picker and the actual session-loop Feature reply route.
#[test]
fn imbuement_live_picker_and_material_reply_reach_run_session() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                let requests = Arc::new(Mutex::new(Vec::new()));
                let (link, incoming, outbox) = play_channel();
                let task = tokio::spawn(run_session(
                    Peer {
                        requests: requests.clone(),
                        details: true,
                        catalogue: false,
                    },
                    incoming,
                    outbox,
                ));
                ready(&link, &requests, 0).await?;
                tokio::time::timeout(Duration::from_secs(3), async {
                    while crate::play::feature_0068_imbue::input::carried_items(
                        &crate::play::mailbox::lock(&link.mailbox),
                    )
                    .is_empty()
                    {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                assert!(!link.imbue_carried_item(NonZeroU64::new(999).ok_or("unknown item")?));
                assert!(
                    requests
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .is_empty()
                );
                assert!(link.imbue_carried_item(NonZeroU64::new(42).ok_or("carried item")?));
                ready(&link, &requests, 1).await?;
                assert_eq!(
                    requests.lock().unwrap_or_else(PoisonError::into_inner)[0]
                        .item
                        .get(),
                    42
                );
                assert!(link.imbue_panel().details_selected);
                link.imbue_details_request();
                tokio::time::timeout(Duration::from_secs(3), async {
                    while link.imbue_panel().details.is_none() {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                assert!(link.imbue_slot(1));
                let panel = link.imbue_panel();
                assert!(panel.details_pending.is_none());
                assert!(panel.can_apply());
                let text = oteryn_client_ui::imbue::selected_detail_text(&panel);
                assert!(text.contains("25"));
                assert!(text.contains("i11466"));
                drop(link);
                task.await?;
                Ok::<(), Error>(())
            })?
        })?
        .join()
        .map_err(|_| "Imbuement live route test thread panicked")?
}

#[test]
fn imbuement_picker_excludes_equipped_handles_and_clears_selection_on_equip() -> Result<(), Error> {
    use crate::play::mailbox::lock;
    use oteryn_client_runtime::equipment::{EquipmentSlot, EquippedItem, ItemEntry};
    let (link, mut commands, outbox) = play_channel();
    outbox.imbue_initialize(true);
    let item = ItemEntry {
        appearance_id: 1,
        handle: NonZeroU64::MIN,
        item_definition_ref: std::num::NonZeroU32::MIN,
        count: std::num::NonZeroU32::MIN,
        sub_type: 0,
    };
    lock(&link.mailbox).depot.items.inventory.entries.push(item);
    assert_eq!(link.imbue_carried_items(), vec![item]);
    assert!(link.imbue_carried_item(item.handle));
    assert!(outbox.fixture_imbue_request(commands.try_recv()?).is_some());
    {
        let mut mailbox = lock(&link.mailbox);
        mailbox.depot.items.inventory.entries.clear();
        mailbox.depot.items.inventory.equipment.push(EquippedItem {
            slot: EquipmentSlot::Head,
            item,
        });
    }
    outbox.imbue_items_changed();
    assert!(link.imbue_carried_items().is_empty());
    assert!(link.imbue_panel().item.is_none());
    assert!(!link.imbue_carried_item(item.handle));
    assert!(commands.try_recv().is_err());
    Ok(())
}

/// Closing the window leaves its request on the way; an item picked after reopening waits for it.
#[test]
fn an_item_picked_after_reopening_is_asked_for_when_the_old_answer_is_here() -> Result<(), Error> {
    use crate::play::feature_0068_imbue::input::ImbueViewAction;
    use crate::play::mailbox::lock;
    use oteryn_client_runtime::equipment::ItemEntry;
    let (link, mut commands, outbox) = play_channel();
    outbox.imbue_initialize(true);
    let first = ItemEntry {
        appearance_id: 1,
        handle: NonZeroU64::MIN,
        item_definition_ref: std::num::NonZeroU32::MIN,
        count: std::num::NonZeroU32::MIN,
        sub_type: 0,
    };
    let second = ItemEntry {
        handle: NonZeroU64::new(2).ok_or("second item")?,
        ..first
    };
    {
        let mut mailbox = lock(&link.mailbox);
        mailbox.depot.items.inventory.entries.extend([first, second]);
        mailbox.imbue.open = true;
    }
    assert!(link.imbue_carried_item(first.handle));
    assert!(outbox.fixture_imbue_request(commands.try_recv()?).is_some());
    assert!(link.imbue_dispatch_bound(&link.imbue_panel(), ImbueViewAction::Close));
    link.open_imbue();
    assert!(link.imbue_carried_item(second.handle));
    assert!(commands.try_recv().is_err(), "the first request is on its way");
    outbox.imbue_result(&ImbueResponse {
        status: CommandStatus::Accepted,
        success: Vec::new(),
        reply: Some(imbuement::ImbuementReply {
            result: imbuement::ImbuementResult::Ok,
            window: None,
        }),
    });
    lock(&link.mailbox).drain_panel_reads();
    let request = outbox
        .fixture_imbue_request(commands.try_recv()?)
        .ok_or("the second item's offers")?;
    assert_eq!(request.item, second.handle);
    assert_eq!(request.action, imbuement::ImbuementAction::Query);
    Ok(())
}

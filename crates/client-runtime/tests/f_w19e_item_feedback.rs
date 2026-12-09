// This test reuses admission and frame helpers from the item-action fixture.
#[allow(dead_code)]
#[path = "support/world_item_actions.rs"]
mod support;

use oteryn_client_runtime::world_interaction::{self, Action, Command, Selection, Target};
use oteryn_session::{ItemEntry, item_view, read_frame, write_frame};
use std::{num::NonZeroU32, time::Duration};
use support::{BoxError, ORIGIN, envelope, field, handle, joined, message, run, scalar};

#[test]
fn f_w19e_winning_losing_and_rust_removal_use_replies_update_client_inventory()
-> Result<(), BoxError> {
    run(|| async {
        // All three server outcomes use the Committed payload [8, 1].
        // The inventory delta distinguishes a win, a loss, and successful rust removal.
        for (rust, reward, text) in [
            (false, Some(5958), "Use: completed"),
            (false, None, "Use: completed"),
            (true, Some(3358), "Use with: completed"),
        ] {
            let (mut session, mut peer) = joined().await?;
            let source = handle(2);
            let target = handle(3);
            let command = if rust {
                Command {
                    target: Target::Item(target),
                    action: Action::UseOn(source),
                    selection: Some(Selection {
                        position: ORIGIN,
                        binding: None,
                    }),
                }
            } else {
                Command {
                    target: Target::Item(source),
                    action: Action::Use,
                    selection: None,
                }
            };
            let mut inventory = session.inventory().cloned().ok_or("admitted inventory")?;
            let used = if rust { 9016 } else { 5957 };
            let item = |handle, definition| -> Result<ItemEntry, BoxError> {
                Ok(ItemEntry {
                    appearance_id: 0,
                    handle,
                    item_definition_ref: NonZeroU32::new(definition).ok_or("definition")?,
                    count: NonZeroU32::MIN,
                    sub_type: 0,
                })
            };
            inventory.entries = vec![item(source, used)?];
            if rust {
                inventory.entries[0].count = NonZeroU32::new(2).ok_or("remover stack")?;
                inventory.entries.push(item(target, 8894)?);
            }
            let inventory_delta = |sequence, base, new, payload: &[u8]| {
                envelope(
                    9,
                    1,
                    sequence,
                    &message(&[
                        scalar(1, 9),
                        scalar(2, base),
                        scalar(3, new),
                        scalar(4, 1),
                        field(5, payload),
                    ]),
                )
            };
            let before = item_view::encode_character_inventory_with_equip_drop(&inventory, true)
                .map_err(|error| format!("initial inventory: {error:?}"))?;
            write_frame(&mut peer, &inventory_delta(41, 1, 2, &before)).await?;
            session.wait_for_events(Duration::from_secs(1)).await?;
            assert_eq!(session.inventory(), Some(&inventory));

            let sent = if rust {
                world_interaction::use_with_payload(source, &Target::Item(target))?
            } else {
                world_interaction::world_object::encode_use_item_intent(source)
            };
            inventory.entries = reward
                .map(|definition| item(handle(4), definition))
                .transpose()?
                .into_iter()
                .collect();
            if rust {
                inventory.entries.push(item(source, 9016)?);
            }
            let after = item_view::encode_character_inventory_with_equip_drop(&inventory, true)
                .map_err(|error| format!("resulting inventory: {error:?}"))?;
            let server = tokio::spawn(async move {
                let request = message(&[scalar(1, 7), scalar(2, 2), field(4, &sent)]);
                assert_eq!(read_frame(&mut peer).await?, envelope(7, 1, 0, &request));
                let result = message(&[scalar(1, 7), scalar(2, 1), field(5, &[8, 1])]);
                write_frame(&mut peer, &envelope(8, 1, 42, &result)).await?;
                write_frame(&mut peer, &inventory_delta(43, 2, 3, &after)).await?;
                Ok::<_, BoxError>(peer)
            });
            assert_eq!(world_interaction::send(&mut session, &command).await?, text);
            let _peer = server.await??;
            session.wait_for_events(Duration::from_secs(1)).await?;
            assert_eq!(session.inventory(), Some(&inventory));
            assert_eq!(world_interaction::item_current(&session, source), rust);
            assert!(!world_interaction::item_current(&session, target));
        }
        Ok(())
    })
}

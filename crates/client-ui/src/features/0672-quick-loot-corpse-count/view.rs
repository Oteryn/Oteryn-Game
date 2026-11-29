use super::QuickLootResult;

/// The one-line loot notice of a finished run, for the Loot channel tab.
#[must_use]
pub fn result_notice(result: &QuickLootResult) -> String {
    let accepted = result.items.iter().filter(|item| item.accepted).count();
    let total = result.items.len();
    match result.committed_corpse_count {
        Some(1) => lfmt!("Looted {} of {} items from 1 corpse", accepted, total),
        Some(count) => lfmt!(
            "Looted {} of {} items from {} corpses",
            accepted,
            total,
            count
        ),
        None => lfmt!("\r\nLooted {} of {} items", accepted, total)
            .trim()
            .to_owned(),
    }
}

#[cfg(test)]
pub(super) fn i07_repeat_notice_uses_committed_corpse_count()
-> Result<(), Box<dyn std::error::Error>> {
    use super::{
        Action, Panel, QuickLootItemResult, apply_result, encode_quick_loot_result, request,
    };
    use oteryn_client_runtime::server_mechanic::{CommandStatus, ServerMechanicResponse};

    let mut panel = Panel {
        selected: true,
        ..Panel::default()
    };
    assert!(request(&mut panel, Action::LootAll).is_some());
    let payload = encode_quick_loot_result(&QuickLootResult {
        committed_corpse_count: Some(1),
        items: [(1, true), (2, true), (3, false)]
            .into_iter()
            .map(|(id, accepted)| QuickLootItemResult {
                item: [id; 16],
                accepted,
            })
            .collect(),
    })
    .map_err(|error| format!("{error:?}"))?;
    assert!(apply_result(
        &mut panel,
        &ServerMechanicResponse {
            command_id: 1,
            status: CommandStatus::Accepted,
            server_sequence: 1,
            payload,
        }
    ));
    assert_eq!(
        result_notice(panel.result.as_ref().ok_or("I07 loot result")?),
        "Looted 2 of 3 items from 1 corpse"
    );
    Ok(())
}

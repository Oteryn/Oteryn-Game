//! Later replies must not wipe a confirmed pair quote or an undismissed outcome.
use super::*;
use crate::item_forge::{exaltation, preview, reply, resource_dialog::Content};
use oteryn_client_runtime::raw_feature::CommandStatus as PreviewStatus;
use oteryn_client_runtime::{
    cui3::item_forge::Operation,
    forge_preview as wire,
    raw_feature::{FeatureCommand, GatedCommandResult},
};

fn item(id: u64) -> Result<wire::Item, &'static str> {
    Ok(wire::Item {
        handle: std::num::NonZeroU64::new(id).ok_or("handle")?,
        definition_ref: id as u32,
        appearance: 0,
        name: format!("Sword {id}"),
        classification: 1,
        tier: 1,
        maximum_tier: 10,
        container: false,
    })
}

#[test]
fn a_refused_item_list_read_keeps_the_confirmed_quote() -> Result<(), &'static str> {
    let mut p = ItemForgePanel {
        selected: true,
        operation: Operation::Fusion,
        first_item: 2,
        second_item: 3,
        ..Default::default()
    };
    p.preview.selected = true;
    let quote = wire::Quote {
        selection: p.selection().ok_or("selection")?,
        first: item(2)?,
        second: item(3)?,
        resources: Default::default(),
        cost: wire::Cost {
            gold: 0,
            dust: 0,
            cores: 0,
        },
        target_tier: 2,
        success_percent: 50,
        protection_percent: 0,
    };
    p.preview.quote = Some(quote.clone());
    let request = wire::Request {
        nonce: 1,
        selection: wire::Selection::Browse { after: 0 },
    };
    p.preview.pending = Some(request);
    preview::apply(
        &mut p,
        &FeatureCommand {
            capability: wire::CAPABILITY_FORGE_PREVIEW_V1,
            kind: wire::COMMAND_TYPE_FORGE_PREVIEW,
            payload: request.encode().ok_or("request")?,
        },
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: PreviewStatus::Rejected,
            payload: vec![],
        },
    );
    assert_eq!(p.preview.quote, Some(quote));
    Ok(())
}

#[test]
fn a_history_reply_keeps_the_undismissed_outcome() -> Result<(), &'static str> {
    let mut p = ItemForgePanel {
        selected: true,
        ..Default::default()
    };
    let history = Request {
        operation: Operation::QueryHistory,
        occurrence: [0; 16],
        first_item: None,
        second_item: None,
        boost: false,
        protect: false,
        history_limit: 20,
    };
    request(&mut p, command(history.encode().ok_or("request")?.to_vec())).ok_or("send")?;
    exaltation::show_result(
        &mut p,
        history,
        reply::Receipt {
            operation: Operation::Fusion,
            succeeded: true,
            applied: true,
            reason: None,
            bonus: 0,
            resources: None,
        },
    );
    apply_result(
        &mut p,
        &ServerMechanicResponse {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: b"[]".to_vec(),
        },
    );
    assert!(matches!(
        p.resource_dialog.content,
        Some(Content::Exaltation { .. })
    ));
    Ok(())
}

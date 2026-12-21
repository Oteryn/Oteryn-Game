use super::{Error, Peer, dispatch_registered_stash};
use crate::play::play_channel;
use oteryn_client_assets::{
    AppearanceIndex, AssetStore, Catalog,
    world::{MANIFEST_PATH, MANIFEST_SHA256},
};
use oteryn_client_runtime::{depot::ItemEntry, stash::stash};
use oteryn_client_ui::stash::Intent;

#[tokio::test]
async fn supply_stash_refuses_non_stackable_stow_as_unsupported() -> Result<(), Error> {
    let (link, mut commands, outbox) = play_channel();
    outbox.stash_initialize(true);
    // Both carried entries have a count of one. Only their appearance stackability differs.
    let sword = ItemEntry {
        appearance_id: 3272,
        handle: 1u64.try_into()?,
        item_definition_ref: 3272u32.try_into()?,
        count: 1u32.try_into()?,
        sub_type: 0,
    };
    let gold = ItemEntry {
        appearance_id: 3031,
        handle: 2u64.try_into()?,
        item_definition_ref: 3031u32.try_into()?,
        ..sword
    };
    {
        let mut mailbox = crate::play::mailbox::lock(&outbox.0);
        mailbox.stash.open = true;
        mailbox.stash.carried = vec![sword, gold];
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let store = AssetStore::open_pinned(
        &root.join("content/assets/files"),
        &root.join(MANIFEST_PATH),
        MANIFEST_SHA256,
    )?;
    let appearances = AppearanceIndex::load(&store, &Catalog::load(&store)?)?;
    let stackable = |appearance| {
        appearances
            .get(u32::from(appearance))
            .map(|item| item.stackable)
    };
    assert_eq!(stackable(sword.appearance_id), Some(false));
    assert_eq!(stackable(gold.appearance_id), Some(true));
    assert!(!link.stash_stow_bound(
        &link.stash_panel(),
        Intent::Stow(sword.handle),
        stackable(sword.appearance_id),
    ));
    let panel = link.stash_panel();
    assert_eq!(panel.carried, [sword, gold]);
    assert_eq!(
        panel.feedback.as_deref(),
        Some("Only stackable items can be stowed in the Supply Stash.")
    );
    assert!(!panel.pending);
    assert!(matches!(
        commands.try_recv(),
        Err(tokio::sync::mpsc::error::TryRecvError::Empty)
    ));

    assert!(link.stash_stow_bound(
        &panel,
        Intent::Stow(gold.handle),
        stackable(gold.appearance_id),
    ));
    assert!(link.stash_panel().pending);
    let mut peer = Peer {
        logout_gate: crate::play::mailbox::lock(&outbox.0).logout_gate(),
        // This peer accepts stow only for the exact carried handle.
        prices: true,
        carried: Some(gold),
        ..Default::default()
    };
    let response = dispatch_registered_stash(&mut commands, &outbox, &mut peer).await?;
    assert_eq!(response.reply.outcome, stash::StashOutcome::Committed);
    assert_eq!(response.reply.stowed_quantity, 1);
    assert!(!link.stash_panel().pending);
    Ok(())
}

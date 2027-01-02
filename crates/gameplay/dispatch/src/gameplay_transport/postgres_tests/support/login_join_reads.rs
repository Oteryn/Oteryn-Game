//! The join projections read the same facts from the read pool as from the write holder.
use super::fixture::{Harness, debug};
use super::{TestResult, death_ml_loss_composed_fixtures};
use crate::durability::activity_handoff::ActivityHandoffOwner;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::quest_tracker::QuestTrackerEntry;
use crate::foundation::{GameSessionId, RuntimeScopeRefV1};
use crate::gameplay_transport::ComposedFreshAdmission;

/// `h.root` has no read pool, so each of its reads runs on the write holder.
pub(super) async fn check_join_reads(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
) -> TestResult {
    let fence = death_ml_loss_composed_fixtures::current_fence(owner, session).await?;
    let item = fence.item_fence();
    let RuntimeScopeRefV1::Channel {
        channel_id: channel,
        ..
    } = fence.runtime_scope
    else {
        return Err("the first entry must be in a Channel".into());
    };
    let (character, node) = (owner.character, &h.node);
    let tracked = vec![QuestTrackerEntry {
        quest_key: "oteryn:quest.join-reads".into(),
        mission: Some(("catalogue".into(), 3)),
    }];
    let written = h
        .root
        .quest_tracker(character, node, item, true, Some(tracked), None)
        .await?;
    assert_eq!(written.map(|rows| rows.len()), Some(1));

    let pooled = h.root.clone().with_test_read_connections(2);
    let mut seen = Vec::new();
    for root in [&h.root, &pooled] {
        let state = root
            .observe_current_character(character, fence.character_id)
            .await
            .map_err(debug)?;
        let store = FreshAdmissionStore::from_root(root.clone());
        let current = store.observe_current_session(session).await?;
        let (locked, _) = store.current_session_at(session).await?;
        assert_eq!(current, locked);
        let lineage = ActivityHandoffOwner::new(root.clone())
            .observe_transfer_lineage(session)
            .await
            .map_err(debug)?;
        assert!(!lineage, "an ordinary login has no activity handoff");
        let tracker = root
            .quest_tracker(character, node, item, true, None, None)
            .await?;
        assert_eq!(tracker.as_ref().map(Vec::len), Some(1));
        let creatures = root.read_cyclopedia_trackers(character, node, item).await?;
        assert!(creatures.is_some());
        let marks = root
            .read_character_quest_map_marks(character, node, fence)
            .await
            .map_err(debug)?;
        seen.push((
            marks,
            format!("{tracker:?}"),
            creatures,
            root.read_account_achievements(character, *state.account_id.as_bytes(), 64)
                .await
                .map_err(debug)?,
            root.read_character_known_spells(character, fence.character_id)
                .await?,
            root.observe_session_character_name(character, session)
                .await
                .map_err(debug)?,
            root.read_quick_loot_settings(character, node, item, channel)
                .await?,
        ));
    }
    assert_eq!(seen[0], seen[1]);

    let mut stale = item;
    stale.connection_generation =
        crate::foundation::ConnectionGeneration::new(item.connection_generation.get() + 1)
            .map_err(debug)?;
    let refused = pooled
        .quest_tracker(character, node, stale, true, None, None)
        .await?;
    assert!(refused.is_none());
    let refused = pooled
        .read_cyclopedia_trackers(character, node, stale)
        .await?;
    assert!(refused.is_none());
    let refused = pooled
        .read_quick_loot_settings(character, node, stale, channel)
        .await;
    assert!(refused.is_err());
    eprintln!("PG_EXECUTED join_reads");
    Ok(())
}

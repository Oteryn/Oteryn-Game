//! Core part of `gameplay_transport::quick_loot`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::connection::AdmittedSession;
use crate::gameplay_transport::AdmissionOwners;
use oteryn_protocol_oteryn::quick_loot as wire;

impl AdmissionOwners<'_, '_, '_> {
    pub async fn read_quick_loot_filter_snapshot(
        &self,
        admitted: AdmittedSession,
    ) -> Option<(u64, Vec<u8>)> {
        let fence = admitted.item_fence?;
        if fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
        {
            return None;
        }
        let index = {
            let runtime = self.runtime.lock().await;
            super::item_ref_admission::pinned_index(&runtime, self.active_generation)?
        };
        let (revision, settings) = super::AdmissionRetryBudget::for_command(self.root)
            .retry_durability("quick_loot_filter_snapshot", || {
                self.root.read_quick_loot_settings(
                    self.character,
                    self.holder,
                    fence,
                    admitted.channel_id,
                )
            })
            .await
            .ok()?;
        let resolve = |keys: std::collections::BTreeSet<String>| {
            keys.iter()
                .filter_map(|key| {
                    let revision = index.revision(key)?;
                    index
                        .definition_ref(crate::content::item_ref::ITEM_FAMILY, key, revision)
                        .map(std::num::NonZeroU32::get)
                })
                .collect()
        };
        let snapshot = wire::QuickLootFilterSnapshot {
            active_mode: if settings.accept_only {
                wire::QuickLootFilterMode::Accept
            } else {
                wire::QuickLootFilterMode::Skip
            },
            skipped_definition_refs: resolve(settings.skipped_items),
            accepted_definition_refs: resolve(settings.accepted_items),
        };
        Some((
            revision,
            wire::encode_quick_loot_filter_snapshot(&snapshot).ok()?,
        ))
    }
}

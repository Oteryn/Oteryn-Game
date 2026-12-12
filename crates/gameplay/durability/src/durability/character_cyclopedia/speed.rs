//! Derive the bonus from fenced, persisted completion; never retain a drifting count.
use super::*;
use std::collections::BTreeMap;
impl storage::CanonicalProgress {
    fn completed_areas(&self, subareas: &[(u32, u32)]) -> BTreeSet<u32> {
        let mut areas = BTreeMap::<u32, bool>::new();
        for &(area, subarea) in subareas {
            let done = self
                .subareas
                .get(&subarea)
                .map_or(self.legacy.discovered, |p| p.discovered);
            *areas.entry(area).or_insert(true) &= done;
        }
        areas
            .into_iter()
            .filter_map(|(id, done)| done.then_some(id))
            .collect()
    }
}

/// A projection of persisted discovery, never an authorization to mint.
#[derive(Default)]
pub struct DiscoverySummary {
    pub speed: u16,
    pub completed_areas: u32,
}

impl DiscoverySummary {
    /// Charos, https://www.tibiawiki.com.br/index.php?oldid=443653
    /// Return cumulative entitlement so that a late first visit loses no tier.
    pub fn discoverer_reward(
        &self,
    ) -> Option<oteryn_gameplay_quests::quest::reward_callbacks::OutfitReward> {
        let addons = match self.completed_areas {
            0..=9 => return None,
            10..=14 => 0,
            15..=19 => 1,
            _ => 3,
        };
        Some(
            oteryn_gameplay_quests::quest::reward_callbacks::OutfitReward {
                outfit: "oteryn:outfit.discoverer".into(),
                addons,
                sex: None,
            },
        )
    }
}

impl DurabilityRoot {
    pub async fn read_cyclopedia_speed(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        subareas: &[(u32, u32)],
        current_area: Option<u32>,
    ) -> Result<u16, CharacterProgressionError> {
        Ok(self
            .read_discovery_summary(authority, node, fence, subareas, current_area)
            .await?
            .speed)
    }

    pub async fn read_discovery_summary(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        subareas: &[(u32, u32)],
        current_area: Option<u32>,
    ) -> Result<DiscoverySummary, CharacterProgressionError> {
        if subareas.is_empty() || subareas.len() > 512 {
            return Ok(DiscoverySummary::default());
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();
        let subareas = subareas.to_vec();
        self.try_issue_semantic_pass()?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_type2_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            lock_admission_relations(&mut tx).await?;
            if let Err(error) = assert_gameplay_fence(&mut tx, &fence, &node).await? {
                return Ok(Err(error));
            }
            let row = sqlx::query("SELECT catalogue_digest,progress::text FROM game_character_cyclopedia WHERE character_id=encode($1,'hex')::uuid FOR SHARE")
                .bind(fence.character_id.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
            let mut areas = BTreeSet::new();
            if let Some(row) = row {
                if !BasicArea::reads_content_digest(&row.try_get::<Vec<u8>,_>("catalogue_digest")?) {
                    return Err(DurabilityError::InvalidStoredState);
                }
                let text: String = row.try_get("progress")?;
                if text.len() > 262144 { return Err(DurabilityError::InvalidStoredState); }
                let progress = storage::CanonicalProgress::decode(&text)?;
                areas = progress.completed_areas(&subareas);
            }
            let rules = crate::domain::cyclopedia::DiscoverySpeed::embedded().ok_or(DurabilityError::InvalidStoredState)?;
            let completed = areas.len() as u32;
            let total = subareas.iter().map(|(area,_)| *area).collect::<std::collections::BTreeSet<_>>().len() as u32;
            let eligible = current_area.is_some_and(|area| areas.contains(&area));
            let bonus = rules.bonus(completed, total, eligible);
            tx.commit(deadline).await?;
            Ok(Ok(DiscoverySummary { speed: bonus, completed_areas: completed }))
        })).await?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measuring_tibia_counts_whole_areas_once_and_preserves_late_claims() {
        let mut progress = storage::CanonicalProgress::default();
        let mut membership = Vec::new();
        for id in 1..=42 {
            membership.push(((id + 1) >> 1, id));
            progress.subareas.insert(
                id,
                MapProgress {
                    discovered: true,
                    exploration: None,
                },
            );
        }
        for n in 0_usize..=42 {
            let completed = progress.completed_areas(&membership);
            assert_eq!(completed.len(), (42 - n) / 2);
            let summary = DiscoverySummary {
                completed_areas: completed.len() as u32,
                speed: 0,
            };
            let reward = summary.discoverer_reward();
            let expected = match n {
                0..=2 => Some(3),
                3..=12 => Some(1),
                13..=22 => Some(0),
                _ => None,
            };
            assert_eq!(reward.as_ref().map(|r| r.addons), expected);
            if let Some(reward) = reward {
                assert_eq!(
                    reward.grant_key(0),
                    "oteryn:outfit.discoverer/quest-grant/0"
                );
            }
            progress.subareas.remove(&(n as u32 + 1));
        }
    }
}

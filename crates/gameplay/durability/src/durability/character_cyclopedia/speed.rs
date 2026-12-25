//! Derive the bonus from fenced, persisted completion; never retain a drifting count.
use super::*;

/// The fenced discovery row of one Character. Every bonus is derived from it on use.
#[derive(Default)]
pub struct CyclopediaDiscovery {
    /// Absent while the Character has no row.
    row: Option<DiscoveryRow>,
}

struct DiscoveryRow {
    occurrence: String,
    bundle: Vec<u8>,
    progress: storage::CanonicalProgress,
}

impl CyclopediaDiscovery {
    /// The write that produced this row: every save stores its own occurrence.
    #[must_use]
    pub fn occurrence(&self) -> Option<&str> {
        self.row.as_ref().map(|row| row.occurrence.as_str())
    }

    /// The earned reward and the contribution at the actor's current area. `None` only when
    /// the embedded bonus rules are absent.
    #[must_use]
    pub fn speed(&self, subareas: &[(u32, u32)], current_area: Option<u32>) -> Option<(u16, u16)> {
        let Some(row) = &self.row else {
            return Some((0, 0));
        };
        if subareas.is_empty() || subareas.len() > 512 {
            return Some((0, 0));
        }
        let completion = row.progress.completion(subareas);
        let mains = completion.mains();
        let rules = crate::domain::cyclopedia::DiscoverySpeed::embedded()?;
        let eligible = current_area.is_some_and(|area| completion.area(area).is_complete());
        let earned = rules.bonus(mains.completed as u32, mains.total as u32, true);
        Some((earned, if eligible { earned } else { 0 }))
    }

    /// True when a landing on `at` inside `subarea` would store the same progress again.
    ///
    /// Any doubt is `false`: a missing row or subarea, another bundle, legacy progress still
    /// to be split, or a point that this landing finds.
    #[must_use]
    pub fn landing_changes_nothing(
        &self,
        bundle: &[u8; 32],
        subareas: &[(u32, u32)],
        subarea: u32,
        at: Point,
    ) -> bool {
        let Some(row) = &self.row else {
            return false;
        };
        let progress = &row.progress;
        if row.bundle != bundle
            || (progress.legacy.discovered
                && subareas
                    .iter()
                    .any(|(_, id)| !progress.subareas.contains_key(id)))
        {
            return false;
        }
        let Some(state) = progress.subareas.get(&subarea) else {
            return false;
        };
        let Some(exploration) = &state.exploration else {
            // Without an exploration, only an undiscovered subarea draws its points now.
            return state.discovered;
        };
        let Some(radius) = BasicArea::embedded().map(|area| area.found_radius.unsigned_abs())
        else {
            return false;
        };
        exploration.found.count_ones() < 7
            && matches!(exploration.points.len(), 7 | 8)
            && !exploration.points.iter().enumerate().any(|(index, point)| {
                exploration.found & (1 << index) == 0
                    && point.floor == at.floor
                    && point.x.abs_diff(at.x) <= radius
                    && point.y.abs_diff(at.y) <= radius
            })
    }
}

impl DurabilityRoot {
    /// Reads the discovery row under the current gameplay fence.
    pub async fn read_cyclopedia_discovery(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
    ) -> Result<CyclopediaDiscovery, CharacterProgressionError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_type2_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            lock_admission_relations(&mut tx).await?;
            if let Err(error) = assert_gameplay_fence(&mut tx, &fence, &node).await? {
                return Ok(Err(error));
            }
            let row = sqlx::query("SELECT bundle_digest,catalogue_digest,progress::text,occurrence::text FROM game_character_cyclopedia WHERE character_id=encode($1,'hex')::uuid FOR SHARE")
                .bind(fence.character_id.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
            let Some(row) = row else {
                tx.commit_read(deadline).await?;
                return Ok(Ok(CyclopediaDiscovery::default()));
            };
            if !BasicArea::reads_content_digest(&row.try_get::<Vec<u8>,_>("catalogue_digest")?) {
                return Err(DurabilityError::InvalidStoredState);
            }
            let text: String = row.try_get("progress")?;
            if text.len() > 262144 { return Err(DurabilityError::InvalidStoredState); }
            let row = DiscoveryRow {
                occurrence: row.try_get("occurrence")?,
                bundle: row.try_get("bundle_digest")?,
                progress: storage::CanonicalProgress::decode(&text)?,
            };
            tx.commit_read(deadline).await?;
            Ok(Ok(CyclopediaDiscovery { row: Some(row) }))
        })).await?
    }

    /// Returns the earned reward and the contribution at the actor's current area.
    pub async fn read_cyclopedia_speed(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        subareas: &[(u32, u32)],
        current_area: Option<u32>,
    ) -> Result<(u16, u16), CharacterProgressionError> {
        if subareas.is_empty() || subareas.len() > 512 {
            return Ok((0, 0));
        }
        self.read_cyclopedia_discovery(authority, node, fence)
            .await?
            .speed(subareas, current_area)
            .ok_or_else(|| DurabilityError::InvalidStoredState.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::cyclopedia::Exploration;

    const BUNDLE: [u8; 32] = [7; 32];

    fn point(x: i32) -> Point {
        Point { x, y: 10, floor: 7 }
    }

    fn row(state: MapProgress) -> CyclopediaDiscovery {
        let mut progress = storage::CanonicalProgress::default();
        progress.subareas.insert(2, state);
        CyclopediaDiscovery {
            row: Some(DiscoveryRow {
                occurrence: "occurrence".into(),
                bundle: BUNDLE.to_vec(),
                progress,
            }),
        }
    }

    fn exploring(found: u8) -> CyclopediaDiscovery {
        row(MapProgress {
            discovered: false,
            exploration: Some(Exploration {
                points: (0..7).map(point).collect(),
                found,
            }),
        })
    }

    #[test]
    fn only_a_landing_that_stores_the_same_progress_is_skipped() {
        let roster = [(1, 2)];
        let nothing =
            |copy: &CyclopediaDiscovery, at| copy.landing_changes_nothing(&BUNDLE, &roster, 2, at);
        assert!(!nothing(&CyclopediaDiscovery::default(), point(100)));
        assert!(nothing(&exploring(0), point(100)));
        assert!(!nothing(&exploring(0), point(3)), "finds a new point");
        assert!(nothing(&exploring(1 << 3), point(3)), "already found");
        assert!(
            !nothing(&row(MapProgress::default()), point(100)),
            "draws points"
        );
        let done = row(MapProgress {
            discovered: true,
            exploration: None,
        });
        assert!(nothing(&done, point(3)));
        assert!(!done.landing_changes_nothing(&[8; 32], &roster, 2, point(3)));
        assert!(!done.landing_changes_nothing(&BUNDLE, &roster, 3, point(3)));
    }

    #[test]
    fn legacy_progress_still_to_split_is_never_skipped() {
        let mut copy = row(MapProgress {
            discovered: true,
            exploration: None,
        });
        if let Some(row) = &mut copy.row {
            row.progress.legacy.discovered = true;
        }
        assert!(copy.landing_changes_nothing(&BUNDLE, &[(1, 2)], 2, point(3)));
        assert!(!copy.landing_changes_nothing(&BUNDLE, &[(1, 2), (1, 3)], 2, point(3)));
    }

    #[test]
    fn a_missing_row_earns_nothing() {
        assert_eq!(
            CyclopediaDiscovery::default().speed(&[(1, 2)], Some(1)),
            Some((0, 0))
        );
        assert_eq!(CyclopediaDiscovery::default().occurrence(), None);
    }
}

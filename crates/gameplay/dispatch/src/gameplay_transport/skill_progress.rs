//! C14 authoritative trained progress projection.
use super::capabilities::OfferedCapability;
use oteryn_protocol_oteryn::skill_progress::CAPABILITY_SKILL_PROGRESS_V1;

/// Preserve bundle membership and withhold the read when the training formula is absent.
pub(super) fn offered(base: &[OfferedCapability], available: bool) -> Vec<OfferedCapability> {
    base.iter()
        .copied()
        .filter(|entry| available || entry.id != CAPABILITY_SKILL_PROGRESS_V1)
        .collect()
}

macro_rules! authority_methods {
    () => {
        fn skill_progress_available(&self) -> bool {
            false
        }
        fn skill_progress_query(
            &self,
            _admitted: $crate::gameplay_transport::AdmittedSession,
            _command_id: u64,
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        fn skill_progress_available(&self) -> bool {
            self.active_generation
                .and_then(|active| active.native_gameplay())
                .and_then(|native| native.training_formula())
                .is_some()
        }
        async fn skill_progress_query(
            &self,
            admitted: connection::AdmittedSession,
            command_id: u64,
        ) -> Option<Vec<u8>> {
            self.skill_progress_page(admitted, command_id).await
        }
    };
}
pub(super) use composed_methods;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::skill_progress::{
    percent, project_skill,
};

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

    #[test]
    fn skill_progress_offer_requires_the_native_formula_and_preserves_bundle_membership() {
        let base = [
            OfferedCapability {
                id: 168,
                requires: &[],
            },
            OfferedCapability {
                id: CAPABILITY_SKILL_PROGRESS_V1,
                requires: &[],
            },
        ];
        assert_eq!(offered(&base, false).len(), 1);
        assert_eq!(offered(&base, true).len(), 2);
        assert!(offered(&[], true).is_empty());
    }
    struct Formula;
    impl oteryn_gameplay_domain::domain::character_build::BuildFormula for Formula {
        fn required(&self, _vocation: &str, family: usize, level: u16) -> Option<u64> {
            (level <= 1000).then_some(if family == 0 { 20_000 } else { 8 })
        }
        fn digest(&self) -> [u8; 32] {
            [0; 32]
        }
        fn content_revision(&self) -> &str {
            "skill-progress-test"
        }
    }

    #[test]
    fn skill_progress_matches_donor_rounding_unreachable_and_overflow_edges() {
        assert_eq!(project_skill(&Formula, "paladin", 0, 30, 1, false).percent, 1);
        assert_eq!(project_skill(&Formula, "paladin", 3, 100, 5, false).percent, 6250);
        assert_eq!(project_skill(&Formula, "paladin", 3, 100, 8, false).percent, 10000);
        assert_eq!(project_skill(&Formula, "paladin", 3, 100, 9, false).percent, 0);
        assert_eq!(
            project_skill(&Formula, "paladin", 3, 100, i64::MAX.unsigned_abs(), false).percent,
            0
        );
        let capped = project_skill(&Formula, "paladin", 0, 1000, 123, false);
        assert_eq!((capped.required, capped.percent), (0, 0));
    }
}

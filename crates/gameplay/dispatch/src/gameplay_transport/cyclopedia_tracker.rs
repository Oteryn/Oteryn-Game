//! P22: Cyclopedia Bestiary (383) and Bosstiary (384) tracker commands.
//!
//! Crystal `parseCyclopediaMonsterTracker` (protocolgame.cpp:2782-2816) acts only on a known
//! boss (with a credited kill) or a known Bestiary race; every accepted change answers with the
//! refreshed list (player.cpp:836, :857), built as `refreshCyclopediaMonsterTracker`
//! (protocolgame.cpp:3171-3209). A stored creature the loaded content no longer knows is left
//! out of the refresh, as Crystal's load skips it (iologindata_load_player.cpp:556, :973).
//!
//! State domain 98 pushes both trackers on join (player.cpp:11560-11563) and one tracker after
//! a credited kill of a creature on it (iobestiary.cpp:504-507, io_bosstiary.cpp:194).

use super::{ComposedFreshAdmission, connection::AdmittedSession};
#[cfg(test)]
#[allow(unused_imports)]
use crate::domain::CharacterId;
#[cfg(test)]
use crate::durability::cyclopedia_tracker::TrackerKind;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::cyclopedia_tracker::TRACKER_JOIN_READ_BARRIER;
use oteryn_protocol_oteryn::cyclopedia_tracker::{TrackerRequest, TrackerSnapshot};

macro_rules! authority_methods {
    () => {
        fn cyclopedia_tracker(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _command_type: u32,
            _request: oteryn_protocol_oteryn::cyclopedia_tracker::TrackerRequest,
        ) -> impl std::future::Future<
            Output = Result<
                Option<oteryn_protocol_oteryn::cyclopedia_tracker::TrackerSnapshot>,
                $crate::durability::DurabilityError,
            >,
        > {
            async { Ok(None) }
        }

        /// The domain 98 join snapshot; `None` is a server fault.
        fn cyclopedia_tracker_snapshot(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }

        /// Join waits for both stored trackers within the admission deadline.
        fn cyclopedia_tracker_join(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
        ) -> impl std::future::Future<Output = Result<Option<Vec<u8>>, ()>> {
            async move { self.cyclopedia_tracker_snapshot(admitted).await.map(Some).ok_or(()) }
        }

        /// The trackers to push after settled kills; consumes the session's kill marks even
        /// when domain 98 is not `selected`.
        fn cyclopedia_tracker_refresh(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _selected: bool,
        ) -> impl std::future::Future<
            Output = Vec<oteryn_protocol_oteryn::cyclopedia_tracker::TrackerSnapshot>,
        > {
            async { Vec::new() }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn cyclopedia_tracker(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            command_type: u32,
            request: oteryn_protocol_oteryn::cyclopedia_tracker::TrackerRequest,
        ) -> Result<
            Option<oteryn_protocol_oteryn::cyclopedia_tracker::TrackerSnapshot>,
            $crate::durability::DurabilityError,
        > {
            self.execute_cyclopedia_tracker(admitted, command_type, request)
                .await
        }

        async fn cyclopedia_tracker_snapshot(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
        ) -> Option<Vec<u8>> {
            $crate::gameplay_transport::AdmissionRetryBudget::for_command(self.root)
                .retry_unavailable(async || {
                    self.cyclopedia_tracker_domain_snapshot(admitted).await
                        .ok_or($crate::gameplay_transport::connection::AdmissionRefusal::Unavailable)
                })
                .await
                .ok()
        }

        async fn cyclopedia_tracker_join(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
        ) -> Result<Option<Vec<u8>>, ()> {
            self.cyclopedia_tracker_for_publication(admitted).await
        }

        async fn cyclopedia_tracker_refresh(
            &self,
            admitted: $crate::gameplay_transport::connection::AdmittedSession,
            selected: bool,
        ) -> Vec<oteryn_protocol_oteryn::cyclopedia_tracker::TrackerSnapshot> {
            self.refresh_cyclopedia_tracker(admitted, selected).await
        }
    };
}
pub(super) use composed_methods;

#[cfg(test)]
pub use oteryn_gameplay_dispatch_core::gameplay_transport::cyclopedia_tracker::TrackerRefresh;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn cyclopedia_tracker_domain_snapshot(
        &self,
        admitted: AdmittedSession,
    ) -> Option<Vec<u8>> {
        self.progression()
            .cyclopedia_tracker_domain_snapshot(admitted)
            .await
    }

    pub(super) async fn cyclopedia_tracker_for_publication(
        &self,
        admitted: AdmittedSession,
    ) -> Result<Option<Vec<u8>>, ()> {
        self.progression()
            .cyclopedia_tracker_for_publication(admitted)
            .await
    }

    pub(in crate::gameplay_transport) async fn refresh_cyclopedia_tracker(
        &self,
        admitted: AdmittedSession,
        selected: bool,
    ) -> Vec<TrackerSnapshot> {
        self.progression()
            .refresh_cyclopedia_tracker(admitted, selected)
            .await
    }

    pub(in crate::gameplay_transport) async fn execute_cyclopedia_tracker(
        &self,
        admitted: AdmittedSession,
        command_type: u32,
        request: TrackerRequest,
    ) -> Result<Option<TrackerSnapshot>, crate::durability::DurabilityError> {
        self.progression()
            .execute_cyclopedia_tracker(admitted, command_type, request)
            .await
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod activity_refresh_tests {
    use super::*;

    #[test]
    fn activity_tracker_moves_both_kinds_without_losing_other_characters_or_new_marks()
    -> Result<(), String> {
        let character = |last| {
            let mut bytes = [0x11; 16];
            bytes[6] = 0x70;
            bytes[8] = 0x80;
            bytes[15] = last;
            CharacterId::from_bytes(bytes).map_err(|error| format!("{error:?}"))
        };
        let (a, b) = (character(1)?, character(2)?);
        let source = TrackerRefresh::default();
        let destination = TrackerRefresh::default();
        source.mark(a, TrackerKind::Bestiary, "oteryn:creature.rat");
        source.mark(a, TrackerKind::Bosstiary, "oteryn:boss.source");
        source.mark(b, TrackerKind::Bosstiary, "oteryn:boss.other");
        destination.mark(a, TrackerKind::Bosstiary, "oteryn:boss.destination");
        source
            .transfer_activity(&destination, a)
            .map_err(|_| "move tracker marks")?;
        assert_eq!(source.take(a), [Vec::<String>::new(), Vec::new()]);
        assert_eq!(
            source.take(b),
            [Vec::<String>::new(), vec!["oteryn:boss.other".to_owned()]]
        );
        assert_eq!(
            destination.take(a),
            [
                vec!["oteryn:creature.rat".to_owned()],
                vec![
                    "oteryn:boss.destination".to_owned(),
                    "oteryn:boss.source".to_owned()
                ],
            ]
        );
        destination.mark(a, TrackerKind::Bestiary, "oteryn:creature.new");
        source
            .transfer_activity(&destination, a)
            .map_err(|_| "retry tracker marks")?;
        assert_eq!(
            destination.take(a),
            [vec!["oteryn:creature.new".to_owned()], Vec::new()]
        );
        Ok(())
    }
}

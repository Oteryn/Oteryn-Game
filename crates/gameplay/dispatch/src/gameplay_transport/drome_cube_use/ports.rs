//! The existing ordinary USE command routes Drome items without another wire command.

#[path = "kooldown_aid.rs"]
mod kooldown_aid;

macro_rules! authority_methods {
    () => {
        /// A published definition may exclude the Drome preflight. Unknown
        /// definitions still probe for retained Cube and Kooldown Aid receipts.
        fn drome_use_candidate(
            &self,
            _definition: std::num::NonZeroU32,
        ) -> impl std::future::Future<Output = bool> {
            async { true }
        }

        fn use_drome_cube(
            &self,
            _actor: $crate::foundation::ExactActorRef,
            _command: $crate::gameplay_transport::connection::UseCommand,
            _intent: oteryn_protocol_oteryn::world_object::UseIntent,
            _source: Option<$crate::gameplay_transport::item_view::ItemKey>,
        ) -> impl std::future::Future<
            Output = Result<Option<$crate::gameplay_transport::connection::UseOutcome>, ()>,
        > {
            async { Ok(None) }
        }

        /// Classifies cancellation after the route deadline. Without owner
        /// evidence, retain the command for receipt recovery.
        fn drome_use_after_timeout(
            &self,
            _actor: $crate::foundation::ExactActorRef,
            _command: $crate::gameplay_transport::connection::UseCommand,
        ) -> impl std::future::Future<
            Output = Result<Option<$crate::gameplay_transport::connection::UseOutcome>, ()>,
        > {
            async { Err(()) }
        }
    };
}
pub(in crate::gameplay_transport) use authority_methods;

macro_rules! composed_methods {
    () => {
        async fn drome_use_candidate(&self, definition: std::num::NonZeroU32) -> bool {
            use crate::durability::item_use::concoction::kooldown_aid::KOOLDOWN_AID_KEY;
            use oteryn_gameplay_items::drome_cube::DROME_CUBE_KEY;

            let runtime = self.runtime.lock().await;
            crate::gameplay_transport::item_ref_admission::pinned_index(
                &runtime,
                self.active_generation,
            )
            .and_then(|index| index.definition_at(definition))
            .is_none_or(|(key, _)| key == DROME_CUBE_KEY || key == KOOLDOWN_AID_KEY)
        }

        async fn use_drome_cube(
            &self,
            actor: $crate::foundation::ExactActorRef,
            command: $crate::gameplay_transport::connection::UseCommand,
            intent: oteryn_protocol_oteryn::world_object::UseIntent,
            source: Option<$crate::gameplay_transport::item_view::ItemKey>,
        ) -> Result<Option<$crate::gameplay_transport::connection::UseOutcome>, ()> {
            if let Some(outcome) = self
                .use_kooldown_aid_impl(actor, command, &intent, source)
                .await?
            {
                return Ok(Some(outcome));
            }
            self.use_drome_cube_impl(actor, command, intent, source)
                .await
        }

        async fn drome_use_after_timeout(
            &self,
            actor: $crate::foundation::ExactActorRef,
            command: $crate::gameplay_transport::connection::UseCommand,
        ) -> Result<Option<$crate::gameplay_transport::connection::UseOutcome>, ()> {
            self.drome_preflight_unavailable(actor, command).await
        }
    };
}
pub(in crate::gameplay_transport) use composed_methods;

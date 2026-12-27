//! Read-only Forge projection; paid commands remain exclusively in item_forge.
use super::ComposedFreshAdmission;
use super::connection::AdmittedSession;
use super::item_view::SessionItemView;
pub use oteryn_gameplay_dispatch_items::gameplay_transport::forge_preview::Outcome;
#[cfg(test)]
use oteryn_gameplay_dispatch_items::gameplay_transport::forge_preview::operation;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::forge_preview::resource_quote;
#[cfg(test)]
use oteryn_gameplay_items::forge::ForgeOperation;
use oteryn_protocol_oteryn::forge_preview as wire;
#[cfg(test)]
use oteryn_protocol_oteryn::item_forge::Operation;
#[cfg(test)]
async fn current(owner: &ComposedFreshAdmission<'_, '_, '_>, admitted: AdmittedSession) -> bool {
    oteryn_gameplay_dispatch_items::gameplay_transport::forge_preview::current(
        &owner.items(),
        admitted,
    )
    .await
}
pub(super) async fn read(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command_id: u64,
    request: wire::Request,
    views: Option<&SessionItemView>,
) -> Outcome {
    oteryn_gameplay_dispatch_items::gameplay_transport::forge_preview::read(
        &owner.items(),
        admitted,
        command_id,
        request,
        views,
    )
    .await
}
macro_rules! authority_methods {
    () => {
        fn forge_preview_available(&self) -> bool {
            false
        }
        fn forge_preview(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _command: u64,
            _request: oteryn_protocol_oteryn::forge_preview::Request,
            _views: Option<&$crate::gameplay_transport::item_view::SessionItemView>,
        ) -> impl std::future::Future<Output = $crate::gameplay_transport::forge_preview::Outcome> {
            async { $crate::gameplay_transport::forge_preview::Outcome::Rejected }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        fn forge_preview_available(&self) -> bool {
            self.active_generation
                .and_then(|active| active.native_gameplay())
                .is_some()
        }
        async fn forge_preview(
            &self,
            admitted: connection::AdmittedSession,
            command: u64,
            request: oteryn_protocol_oteryn::forge_preview::Request,
            views: Option<&item_view::SessionItemView>,
        ) -> forge_preview::Outcome {
            forge_preview::read(self, admitted, command, request, views).await
        }
    };
}
pub(super) use composed_methods;
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    #[test]
    fn forge_preview_operation_mapping_preserves_core_flags() -> Result<(), &'static str> {
        let first = oteryn_protocol_oteryn::item_view::ItemHandle::new(1).ok_or("first")?;
        let second = oteryn_protocol_oteryn::item_view::ItemHandle::new(2).ok_or("second")?;
        assert_eq!(
            operation(wire::Selection::Pair {
                operation: Operation::Fusion,
                first,
                second,
                boost: true,
                protect: true
            }),
            Some(ForgeOperation::Fusion {
                boost: true,
                protect: true
            })
        );
        assert_eq!(
            operation(wire::Selection::Pair {
                operation: Operation::ConvergenceTransfer,
                first,
                second,
                boost: false,
                protect: false
            }),
            Some(ForgeOperation::ConvergenceTransfer)
        );
        Ok(())
    }
}
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod resource_tests {
    use super::*;
    #[test]
    fn forge_resource_quote_uses_actual_conversion_and_limit_rules() -> Result<(), &'static str> {
        let before = wire::Resources {
            dust: 100,
            dust_limit: 100,
            slivers: 50,
            cores: 2,
            ..Default::default()
        };
        let dust = resource_quote(before, Operation::DustToSlivers).ok_or("dust")?;
        assert_eq!(
            (dust.after_dust, dust.after_slivers, dust.after_cores),
            (40, 53, 2)
        );
        let cores = resource_quote(before, Operation::SliversToCores).ok_or("core")?;
        assert_eq!(
            (cores.after_dust, cores.after_slivers, cores.after_cores),
            (100, 0, 3)
        );
        let limit = resource_quote(before, Operation::DustLimit).ok_or("limit")?;
        assert_eq!((limit.after_dust, limit.after_limit), (75, 120));
        assert!(
            resource_quote(
                wire::Resources { dust: 0, ..before },
                Operation::DustToSlivers
            )
            .is_none()
        );
        assert!(
            resource_quote(
                wire::Resources {
                    slivers: 49,
                    ..before
                },
                Operation::SliversToCores
            )
            .is_none()
        );
        assert!(
            resource_quote(
                wire::Resources {
                    dust: 325,
                    dust_limit: 4_600,
                    ..before
                },
                Operation::DustLimit
            )
            .is_none()
        );
        Ok(())
    }
}

#[path = "forge_preview/effects.rs"]
mod effects_reader;

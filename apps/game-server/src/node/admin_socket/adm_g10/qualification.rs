//! Invoke the production node caller after the Unix peer boundary in routed PG cases.
use super::{Config, Owner};
use crate::character_recovery_fence::SealedCharacterRecoveryFence;
use crate::durability::DurabilityRoot;
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::runtime_scope_assignment::NodeRegistrationFact;
use oteryn_admin_contracts::{NodeAdminReply, NodeAdminRequest};
use oteryn_gameplay_content::content::native_gameplay::NativeGameplayState;

pub struct AdmG10Route<'a, 'f, 's> {
    pub root: &'a DurabilityRoot,
    pub authority: &'a ReconciledCharacterAuthority<'f, 's>,
    pub registration: NodeRegistrationFact,
    pub world: String,
    pub channel: String,
    pub generation: u64,
    pub native: Option<&'a NativeGameplayState>,
}

impl AdmG10Route<'_, '_, '_> {
    pub async fn process(&self, request: NodeAdminRequest) -> NodeAdminReply {
        self.process_with_recovery(request, None).await
    }

    pub async fn process_with_recovery(
        &self,
        request: NodeAdminRequest,
        recovery: Option<&SealedCharacterRecoveryFence<'_>>,
    ) -> NodeAdminReply {
        if self.root.await_ready().await.is_err() {
            return NodeAdminReply::NotIssued {
                code: oteryn_admin_contracts::ErrorCode::AdmBusy,
            };
        }
        let config = Config {
            stats_set: true,
            gm_grant: true,
            maximum_gm_lifetime_seconds: 7200,
        };
        let scope = super::Scope {
            spawn: None,
            raid: None,
            world: self.world.clone(),
            channel: self.channel.clone(),
            registration: self.registration,
            generation: self.generation,
            staff_rename_recovery: None,
            value_changes: match recovery {
                Some(seal) => Owner::capture_offline(seal, self.native, &config),
                None => Owner::capture(self.root, self.authority, self.native, &config),
            },
            messages: None,
            saves: None,
        };
        DurabilityRoot::with_holder_owner(super::super::execute_with_recovery(
            self.root, &scope, request, recovery,
        ))
        .await
    }
}

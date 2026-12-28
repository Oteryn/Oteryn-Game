//! Core part of `gameplay_transport::equipment_move`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod equipment_effects_owner;

use super::item_ref_admission::{NativeItemWeights, pinned_index};
use super::timed_item_clock::ClockCheckpointError;
use crate::content::native_gameplay::NativeGameplayState;
use crate::content::{ReferenceItemField, ReferenceItemTarget};
use crate::domain::timed_item_host::resolve_timed_definition;
use crate::durability::character_equipment::EquipmentMoveContent;
use crate::foundation::ChannelRuntimeV1;

impl super::AdmissionRetryBudget<'_> {
    pub async fn retry_equipment_checkpoint<T>(
        &self,
        mut step: impl AsyncFnMut() -> Result<T, ClockCheckpointError>,
    ) -> super::CheckoutOutcome<T, ClockCheckpointError> {
        loop {
            let outcome = ClockCheckpointError::classify(step().await);
            if !matches!(outcome, super::CheckoutOutcome::Busy(_))
                || !self
                    .retries_unavailable(super::connection::AdmissionRefusal::Unavailable)
                    .await
            {
                return outcome;
            }
        }
    }
}

/// The pre-durable checks of one move, under the caller's runtime lock: a living actor with no
/// pending spell commit, and a Channel content pin that is the generation whose policies decide
/// the move. `None` refuses it before any durable read.
pub fn native_for_move<'g>(
    runtime: &ChannelRuntimeV1,
    generation: Option<&'g crate::content::ActiveGeneration>,
    dead: bool,
    pending_spell_commit: bool,
) -> Option<&'g NativeGameplayState> {
    if dead || pending_spell_commit {
        return None;
    }
    pinned_index(runtime, generation)?;
    let native = generation?.native_gameplay()?;
    (native.source_digest() == runtime.content_pin().server_artifact_digest()).then_some(native)
}

impl oteryn_gameplay_domain::domain::equipment_policy_abi::policy_registration::Registered
    for NativeItemWeights<'_>
{
}

impl oteryn_gameplay_domain::domain::equipment_policy_abi::EquipmentPolicyLookup
    for NativeItemWeights<'_>
{
    fn source_digest(&self) -> [u8; 32] {
        self.0.source_digest()
    }
    fn equipment_policy(
        &self,
        key: &str,
        revision: &str,
    ) -> Option<oteryn_gameplay_domain::domain::equipment_policy_abi::QualifiedEquipmentPolicy>
    {
        self.0.equipment_policy(key, revision)
    }

    fn worn_equipment_policy(
        &self,
        key: &str,
        revision: &str,
    ) -> Option<oteryn_gameplay_domain::domain::equipment_policy_abi::QualifiedEquipmentPolicy>
    {
        self.0.worn_equipment_policy(key, revision)
    }
}

/// A plain item names a Known definition with container semantics `NotApplicable`; a container
/// or an item with unknown container semantics never enters a slot in this slice.
impl EquipmentMoveContent for NativeItemWeights<'_> {
    fn full_timed_values(
        &self,
        definition: &crate::durability::item_mint::TypedDefinitionRef,
    ) -> Option<crate::domain::timed_item::TimedValues> {
        super::timed_item_content::facts(self.0, definition).map(|(facts, _)| facts.full)
    }

    fn equipment_stack_class(
        &self,
        production_key: &str,
        revision_ref: &str,
    ) -> crate::durability::item_transfer::ItemStackClass {
        let definition = crate::durability::item_mint::TypedDefinitionRef {
            family: "Item".to_owned(),
            production_key: production_key.to_owned(),
            revision_ref: revision_ref.to_owned(),
        };
        oteryn_gameplay_items::item_ref_admission::generation_item_facts(self.0, &definition)
            .map(|facts| facts.stack)
            .unwrap_or(crate::durability::item_transfer::ItemStackClass::Unknown)
    }

    fn is_plain_item(&self, production_key: &str, revision_ref: &str) -> bool {
        self.0
            .item_policy(production_key, revision_ref)
            .is_some_and(|policy| {
                matches!(
                    policy.record().semantics.container,
                    ReferenceItemField::NotApplicable
                )
            })
    }

    fn is_quiver_item(&self, key: &str, revision: &str) -> bool {
        crate::durability::item_loop_move::ItemLoopContent::is_quiver(
            self,
            &crate::durability::item_mint::TypedDefinitionRef {
                family: "Item".into(),
                production_key: key.into(),
                revision_ref: revision.into(),
            },
        )
    }
    fn is_ammunition_item(&self, key: &str, revision: &str) -> bool {
        crate::durability::item_loop_move::ItemLoopContent::is_ammunition(
            self,
            &crate::durability::item_mint::TypedDefinitionRef {
                family: "Item".into(),
                production_key: key.into(),
                revision_ref: revision.into(),
            },
        )
    }
    /// Refuse timed forms the owner cannot host. Supported carried/equipped budgets
    /// are checkpointed by the production move path below.
    fn supports_absolute_deadline(&self, key: &str, revision: &str) -> bool {
        let Some(policy) = self.0.item_policy(key, revision) else {
            return false;
        };
        policy.record().semantics.charges == ReferenceItemField::NotApplicable
            && matches!(&policy.record().semantics.temporal, ReferenceItemField::Known(temporal)
                if temporal.consumption_mode == ReferenceItemField::Known(crate::content::ReferenceTemporalMode::DurableAbsoluteDeadline))
            && crate::durability::spell_items_abi::QualifiedItemDefinition::from_native_policy(
                policy,
            )
            .is_ok()
    }

    fn is_timed_item(&self, production_key: &str, revision_ref: &str) -> bool {
        let Some(policy) = self.0.item_policy(production_key, revision_ref) else {
            return true;
        };
        let Ok(definition) = ReferenceItemTarget::new(production_key, revision_ref) else {
            return true;
        };
        let typed = crate::durability::item_mint::TypedDefinitionRef {
            family: "Item".into(),
            production_key: production_key.into(),
            revision_ref: revision_ref.into(),
        };
        if super::timed_item_content::facts(self.0, &typed).is_some() {
            return false;
        }
        if matches!(&policy.record().semantics.temporal, ReferenceItemField::Known(temporal)
            if temporal.consumption_mode == ReferenceItemField::Known(crate::content::ReferenceTemporalMode::DurableAbsoluteDeadline))
        {
            return true;
        }
        let paired = matches!(&policy.record().semantics.use_transform, ReferenceItemField::Known(transforms)
            if transforms.targets.iter().any(|target| target.kind == crate::content::ReferenceTransformKind::Equip
                && matches!(target.target, ReferenceItemField::Known(_))));
        paired
            || !matches!(
                resolve_timed_definition(&definition, &policy.record().semantics),
                Ok(None)
            )
    }
}

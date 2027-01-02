//! Selective USE_WITH probe. Observations never grant mutation authority.
use super::house_furnishing::{destroy_remains, destroy_roll_succeeds, is_destroy_weapon};
use super::house_query::host::{HouseHost, HouseOwner};
use super::house_query::host::{UseCommand, UseOutcome};
use crate::content::ReferenceItemField;
use crate::durability::house_furniture_destroy::{HouseDestroyCommand, HouseDestroyOutcome};
use crate::durability::house_scope_handoff::HouseId;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::spell_item_transaction::begin_spell_owner_transaction;
use crate::durability::{CheckoutOutcome, DurabilityError};
use crate::foundation::ExactActorRef;
use oteryn_gameplay_entities::carrier::ChannelRuntimeV1;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};

fn furniture_actor_idle(
    runtime: &ChannelRuntimeV1,
    states: &super::house_query::host::ChannelSpellStates,
    actor: ExactActorRef,
    session: crate::foundation::GameSessionId,
) -> bool {
    if let Ok(facts) = runtime.house_player_control_facts(actor, session) {
        facts.control_loss.is_none()
            && runtime
                .assert_house_actor_spell_unreserved(actor, session)
                .is_ok()
            && !states.has_pending_spell_commit(actor, session)
    } else {
        runtime
            .player_control_facts(actor, session)
            .is_ok_and(|facts| facts.control_loss.is_none())
            && states.spell_idle(runtime, actor, session)
    }
}

pub mod wooden_bars;

#[derive(Debug, Clone)]
pub struct Candidate {
    pub command: HouseDestroyCommand,
    pub decision_root: [u8; 32],
}
pub fn item_id(definition: &TypedDefinitionRef) -> Option<u32> {
    (definition.family == "Item").then_some(())?;
    definition
        .production_key
        .strip_prefix("oteryn:item.tibia.i")?
        .parse()
        .ok()
}

pub fn destroy_roll(root: [u8; 32], occurrence: [u8; 16], label: &str) -> Option<u8> {
    // Rejection sampling removes the modulo bias of an eighty-way u64 draw.
    let root = GameplayDecisionRoot::from_bytes(root);
    let occurrence = DecisionOccurrenceId::from_bytes(occurrence);
    let mut draw_index = 0;
    loop {
        let draw = deterministic_decision_u64(&root, occurrence, label, draw_index).ok()?;
        if draw < u64::MAX - u64::MAX % 80 {
            return u8::try_from(draw % 80 + 1).ok();
        }
        draw_index = draw_index.checked_add(1)?;
    }
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static HOUSE_DESTROY_ACL_CHECKOUT: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

impl<H: HouseHost> HouseOwner<'_, '_, '_, '_, H> {
    pub async fn observe_house_destroy_impl(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        source: [u8; 16],
        target: [u8; 16],
    ) -> Option<Candidate> {
        let fence = command.item_fence?;
        let house = {
            let runtime = self.runtime.lock().await;
            let state = runtime
                .house_actor_state(actor, command.game_session_id)
                .ok()?;
            if state.scope != fence.runtime_scope
                || state.generation != fence.scope_ownership_generation
                || state.lease.generation() != fence.character_lease_generation
                || state.lease.character_id().as_bytes() != fence.character_id.as_bytes()
            {
                return None;
            }
            HouseId::new(fence.runtime_scope.world_id(), &state.house)?
        };
        let observation = self
            .root
            .observe_house_destroy(
                house.clone(),
                source,
                target,
                command.game_session_id,
                command.command_id,
            )
            .await
            .ok()??;
        let native = self.active_generation?.native_gameplay()?;
        let index = native.item_index()?;
        let exact = |definition: &TypedDefinitionRef| {
            index.definition_ref(
                &definition.family,
                &definition.production_key,
                &definition.revision_ref,
            )
        };
        exact(&observation.source)?;
        exact(&observation.target)?;
        if !is_destroy_weapon(item_id(&observation.source)?) {
            return None;
        }
        let remains = destroy_remains(item_id(&observation.target)?)?;
        let policy = native.item_policy(
            &observation.source.production_key,
            &observation.source.revision_ref,
        )?;
        let ReferenceItemField::Known(weapon) = &policy.record().semantics.weapon else {
            return None;
        };
        let ReferenceItemField::Known(attack) = weapon.attack else {
            return None;
        };
        if !(0..=65535).contains(&attack.0) {
            return None;
        }
        let definition = |id| {
            let key = format!("oteryn:item.tibia.i{id}");
            Some(TypedDefinitionRef {
                family: "Item".into(),
                revision_ref: index.revision(&key)?.into(),
                production_key: key,
            })
        };
        Some(Candidate {
            decision_root: native.source_digest(),
            command: HouseDestroyCommand {
                house,
                command: command.command_id,
                game_session_id: command.game_session_id,
                source,
                source_definition: observation.source,
                target,
                target_definition: observation.target,
                expected_revision: observation.revision,
                expected_acl_revision: observation.acl_revision,
                roll: 1,
                attack: attack.0,
                expected_success: false,
                remains: definition(remains.item_id)?,
                decay_target: definition(remains.decay_target)?,
                duration_ms: remains.duration_ms,
            },
        })
    }
    async fn can_attempt_house_destroy(
        &self,
        fence: CurrentCharacterItemFence,
        house: &HouseId,
    ) -> CheckoutOutcome<bool> {
        if house.runtime_scope().ok() != Some(fence.runtime_scope) {
            return CheckoutOutcome::Acquired(false);
        }
        let Some(active) = self.active_generation else {
            return CheckoutOutcome::Failed(DurabilityError::Unavailable);
        };
        #[cfg(any(test, feature = "test-support"))]
        if let Ok(barrier) = HOUSE_DESTROY_ACL_CHECKOUT.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        let pass = match self.root.checkout_semantic_pass().checkout_outcome() {
            CheckoutOutcome::Acquired(pass) => pass,
            CheckoutOutcome::Busy(busy) => return CheckoutOutcome::Busy(busy),
            CheckoutOutcome::Failed(error) => return CheckoutOutcome::Failed(error),
        };
        let world = *house.world_id().as_bytes();
        let key = house.house_key().to_owned();
        let content_digest = active.identity().server_artifact_digest();
        // The ACL editor's item fence excludes named-House sessions. Use the same
        // access owner as the destroy transaction, which rechecks under its write locks.
        pass.run(move |holder, deadline| {
            Box::pin(async move {
                let mut tx = begin_spell_owner_transaction(holder, deadline).await?;
                let allowed = sqlx::query_scalar(
                    "SELECT count(*) = 1 AND coalesce(bool_and(a.role IN ('OWNER','SUBOWNER')
                        AND a.content_fenced IS FALSE AND p.content_digest = $4), false)
                     FROM game_house_access(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid) a
                     JOIN game_house_properties p ON p.world_id=encode($1,'hex')::uuid
                         AND p.house_key=$2 AND p.state IN (3,4)",
                )
                .bind(world.as_slice())
                .bind(key)
                .bind(fence.character_id.as_bytes().as_slice())
                .bind(content_digest.as_slice())
                .fetch_one(&mut *tx)
                .await?;
                tx.rollback().await?;
                Ok(allowed)
            })
        })
        .await
        .map_or_else(CheckoutOutcome::Failed, CheckoutOutcome::Acquired)
    }

    pub async fn destroy_house_furniture_impl(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        input: HouseDestroyCommand,
    ) -> Option<Result<UseOutcome, DurabilityError>> {
        let fence = command.item_fence?;
        let _permit = self.host.optional_spell_lane_permit().await?;
        {
            let runtime = self.runtime.lock().await;
            let states = self.host.spell_states().lock().await;
            if states.is_dead(actor)
                || !furniture_actor_idle(&runtime, &states, actor, command.game_session_id)
            {
                return Some(Ok(UseOutcome::rejected()));
            }
        }
        match self.can_attempt_house_destroy(fence, &input.house).await {
            CheckoutOutcome::Acquired(true) => {}
            CheckoutOutcome::Acquired(false) => return Some(Ok(UseOutcome::rejected())),
            CheckoutOutcome::Busy(busy) => {
                super::house_query::host::park_command(busy);
                return Some(Err(DurabilityError::HolderBusy(busy)));
            }
            CheckoutOutcome::Failed(error) => {
                super::house_query::host::operator_event(&format!(
                    "house furniture destroy ACL unavailable: {error:?}"
                ));
                super::house_query::host::record_read_failed();
                return Some(Ok(UseOutcome::rejected()));
            }
        }
        if !self.host.bind_use_receipt_owner(
            command,
            Some(super::house_query::host::UseReceipt::HouseDestroy(
                std::sync::Arc::new(input.clone()),
            )),
        ) {
            return Some(Ok(UseOutcome::rejected()));
        }
        let result = match self
            .root
            .destroy_house_furniture(self.holder, fence, input)
            .await
        {
            Ok(result) => result,
            Err(error) => {
                super::house_query::host::operator_event(&format!(
                    "house furniture destroy acknowledgement unavailable: {error:?}"
                ));
                if let Some(busy) = super::house_query::host::checkout_outcome(&error) {
                    super::house_query::host::park_command(busy);
                } else if super::house_query::host::record_use_error(&error) {
                    return None;
                }
                return Some(Ok(UseOutcome::rejected()));
            }
        };
        Some(Ok(UseOutcome {
            disposition: match result {
                HouseDestroyOutcome::Committed | HouseDestroyOutcome::FailedRoll => {
                    UseDisposition::Committed
                }
                HouseDestroyOutcome::NoAccess => UseDisposition::Rejected,
                HouseDestroyOutcome::Stale => UseDisposition::StaleState,
            },
            ..UseOutcome::rejected()
        }))
    }
}

impl<H: HouseHost> HouseOwner<'_, '_, '_, '_, H> {
    pub async fn expire_house_furniture_on_tick(
        &self,
        actor: ExactActorRef,
        session: crate::foundation::GameSessionId,
        admitted_fence: Option<CurrentCharacterItemFence>,
    ) -> Option<()> {
        let house = {
            let runtime = self.runtime.lock().await;
            let state = runtime.house_actor_state(actor, session).ok()?;
            HouseId::new(state.scope.world_id(), &state.house)?
        };
        if !self.root.observe_due_house_furniture(&house).await.ok()? {
            return Some(());
        }
        let fence = match admitted_fence {
            Some(fence) => fence,
            None => self
                .root
                .observe_current_gameplay_fence(self.character, session, false)
                .await
                .ok()??
                .item_fence(),
        };
        // The expiry transaction locks and rechecks the House property and item
        // custody itself. A periodic pass must not queue behind a gameplay writer.
        self.root
            .try_expire_house_furniture(self.holder, fence, house)
            .await
            .ok()?;
        Some(())
    }
}

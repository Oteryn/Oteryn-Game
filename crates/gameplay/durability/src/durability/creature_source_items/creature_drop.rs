//! What a creature loses when it is hurt: one plain item on its tile. Its commit runs outside
//! the monster turn, under the spell lane and only when the holder is free, so no fight waits
//! for the database.
use super::*;
use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::spell_item_transaction::assert_creature_event_scope_in_transaction;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, MovementLocalPosition};

const UGLY_MONSTER: &str = "oteryn:creature.ugly_monster";
const REVISION: &str = "definition-r1";
/// creaturescripts_ugly_monster.lua of the pinned donor. Migration 5313 admits this source only.
const UGLY_MONSTER_SOURCE: [u8; 32] = [
    0x3d, 0x0f, 0xf9, 0xb7, 0xa8, 0x92, 0xcd, 0xe2, 0xb5, 0xdf, 0xaa, 0xd7, 0x0d, 0xd3, 0x83, 0xea,
    0xd7, 0x6d, 0xd6, 0x22, 0xd8, 0x1f, 0xae, 0x60, 0xdd, 0x5f, 0x3d, 0x96, 0x35, 0x48, 0x02, 0x86,
];

/// One rolled drop. The item keeps its identity over every repeat of the commit.
#[derive(Debug, Clone)]
pub struct CreatureDropCallback {
    cause: CreatureGroundCause,
    target: SpellGroundTarget,
    definition: QualifiedItemDefinition,
}

impl CreatureDropCallback {
    /// `hit` names this one drop of the creature.
    pub fn prepare(
        runtime: &ChannelRuntimeV1,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        (actor, at): (ExactActorRef, MovementLocalPosition),
        (creature, item): (&str, &str),
        hit: u64,
    ) -> Result<Self> {
        let binding = runtime.binding();
        let pin = runtime.content_pin();
        let scope = binding.runtime_scope();
        if creature != UGLY_MONSTER
            || actor.runtime_scope() != scope
            || native.source_digest() != pin.server_artifact_digest()
        {
            return Err(SpellItemError::Rejected("creature drop source"));
        }
        let policy = native
            .item_policy(item, REVISION)
            .ok_or(SpellItemError::Rejected("creature drop Item policy"))?;
        let attributes = &policy.record().attributes;
        if attributes.blocks_movement == Some(true) || attributes.blocks_projectile == Some(true) {
            return Err(SpellItemError::Rejected("creature drop blocks its tile"));
        }
        let definition = QualifiedItemDefinition::from_native_policy(policy)
            .map_err(SpellItemError::Rejected)?;
        if !definition.materializable
            || !definition.ground_destination
            || definition.container_capacity.is_some()
            || definition.decay.is_some()
            || !definition.decay_chain.is_empty()
        {
            return Err(SpellItemError::Rejected("creature drop is no plain Item"));
        }
        let target = SpellGroundTarget::for_native_tile_read(room, runtime, at)
            .map_err(SpellItemError::Rejected)?;
        let cast = Sha256::new()
            .chain_update(b"oteryn:creature-drop:v1")
            .chain_update(actor.placement_identity())
            .chain_update(actor.actor_local_generation().to_be_bytes())
            .chain_update(hit.to_be_bytes())
            .chain_update(UGLY_MONSTER_SOURCE)
            .chain_update(pin.server_artifact_digest())
            .finalize()
            .into();
        let creature = TypedDefinitionRef {
            family: "Creature".into(),
            production_key: creature.into(),
            revision_ref: REVISION.into(),
        };
        let cause = CreatureGroundCause {
            world: *binding.world_id().as_bytes(),
            scope,
            scope_generation: binding.scope_generation().get(),
            source_items: vec![definition.definition.clone()],
            placement: actor.placement_identity(),
            generation: actor.actor_local_generation(),
            ability: creature.clone(),
            creature,
            event_rule: Some(CreatureEventRule::UglyMonsterDrop),
            occurrence: format!("ugly-monster-drop:{hit}"),
            content: pin.server_artifact_digest(),
            map: pin.map_revision_digest(),
            frame: pin.frame_binding_digest(),
            body: UGLY_MONSTER_SOURCE,
            cast,
        };
        Ok(Self {
            cause,
            target,
            definition,
        })
    }

    async fn execute_in_transaction(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        authority: &SpellItemScopeAuthority,
    ) -> Result<CreatureGroundReceipt> {
        let cause = &self.cause;
        // A lost answer of an earlier COMMIT is found here, before a second item could exist.
        if let Some(prior) =
            reconcile_creature_ground_in_transaction(tx, authority, cause, || Ok(())).await?
        {
            return Ok(prior);
        }
        let prepared = PreparedCreatureGroundOperations {
            placement: cause.placement,
            generation: cause.generation,
            body: cause.body,
            cast: cause.cast,
            operations: vec![SpellItemOperation::MintGround {
                item_instance_id: super::primal_pod::identity(
                    cause,
                    b"oteryn:creature-drop-item:v1",
                ),
                definition: self.definition.clone(),
                quantity: 1,
                placement: self.target.placement(cause.occurrence.as_bytes().to_vec()),
                lifetime_millis: None,
                blocks_movement: false,
                blocks_projectile: false,
                description: None,
            }],
        };
        apply_creature_ground_in_transaction(
            tx,
            authority,
            cause,
            super::primal_pod::identity(cause, b"oteryn:creature-drop-transaction:v1"),
            super::primal_pod::identity(cause, b"oteryn:creature-drop-event:v1"),
            &prepared,
            || Ok(()),
        )
        .await
    }
}

impl DurabilityRoot {
    /// Puts the item of this drop on the Ground once, however often it is asked.
    /// It never waits for the holder, because its caller holds the spell lane.
    pub async fn commit_creature_drop(
        &self,
        node: &NodeIncarnationProof,
        permit: &SpellLanePermit,
        callback: &CreatureDropCallback,
    ) -> Result<CreatureGroundReceipt> {
        let node = node.clone();
        let mut context = (permit, callback);
        self.try_issue_semantic_pass()?
            .run_with_context(&mut context, move |holder, deadline, context| {
                Box::pin(async move {
                    let (permit, callback) = *context;
                    let mut tx = begin_spell_owner_transaction(holder, deadline).await?;
                    let outcome: Result<CreatureGroundReceipt> = async {
                        let authority = assert_creature_event_scope_in_transaction(
                            &mut tx,
                            permit,
                            &node,
                            callback.cause.scope,
                            callback.cause.scope_generation,
                        )
                        .await?;
                        callback.execute_in_transaction(&mut tx, &authority).await
                    }
                    .await;
                    match outcome {
                        Ok(receipt) => {
                            commit_creature_item_owner_transaction(tx, deadline).await?;
                            Ok(Ok(receipt))
                        }
                        Err(error) => Ok(Err(error)),
                    }
                })
            })
            .await?
    }
}

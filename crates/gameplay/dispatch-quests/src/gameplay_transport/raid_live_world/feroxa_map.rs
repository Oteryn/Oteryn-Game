//! M52 map timers run independently of announcement delivery.

use crate::durability::DurabilityError;
use crate::durability::raid_runner::RaidStepIdentity;
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::gameplay_transport::raid_live_world::{GRIMVALE, project_grimvale_portal};
use crate::map::boot::BundleCollisionIndexExt;
use crate::map::view::EntryFacts;
use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::Corpses;
use oteryn_protocol_oteryn::world_map::MapDefinition;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::result_unit_err)]
    pub async fn apply_feroxa_map_clock(&self, firing: [u8; 16], now_ms: i64) -> Result<(), ()> {
        let permit = self.host.optional_spell_lane_permit().await.ok_or(())?;
        let runtime = self.runtime.lock().await;
        let binding = runtime.binding();
        if binding.world_id() != self.world_id || binding.channel_id() != Some(self.channel_id) {
            return Err(());
        }
        let identity = RaidStepIdentity {
            firing_id: firing,
            channel: self.channel_id,
            generation: binding.scope_generation(),
            ordinal: 0,
        };
        let room = self.rooms.gate_monster_ai().ok_or(())?;
        let native = self
            .active_generation
            .and_then(|generation| generation.native_gameplay())
            .ok_or(())?;
        let pass = (match self.root.checkout_semantic_pass().checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(pass) => Ok(pass),
            crate::durability::CheckoutOutcome::Busy(busy) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(busy);
                Err(())
            }
            crate::durability::CheckoutOutcome::Failed(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::report_checkout_failure(&error);
                Err(())
            }
        })?;
        let mut context = (self, &*runtime, &permit, room, native);
        pass.run_with_context(&mut context, move |holder, deadline, context| {
            Box::pin(async move {
                use crate::durability::spell_item_transaction::assert_spell_item_scope_in_transaction; use crate::durability::spell_item_transaction::begin_spell_owner_transaction;
                let (owner, runtime, permit, room, native) = context;
                let mut tx = begin_spell_owner_transaction(holder, deadline).await?;
                let binding = runtime.binding();
                let authority = assert_spell_item_scope_in_transaction(
                    &mut tx, permit, owner.root, owner.character, owner.holder,
                    binding.runtime_scope(), binding.scope_generation().get(),
                ).await.map_err(|_| DurabilityError::Unavailable)?;
                let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) = room.movement_cells().index()
                else { return Err(DurabilityError::Unavailable); };
                let elapsed = crate::durability::raid_runner::feroxa_map_elapsed_in_transaction(
                    &mut tx, owner.holder, identity, owner.world_id, owner.reset_epoch,
                    index.map().overlay.base().digest(), now_ms,
                ).await?;
                let maps = crate::content::feroxa_source_maps::FeroxaSourceMaps::embedded()
                    .ok_or(DurabilityError::Unavailable)?;
                if maps.due(elapsed).is_none() {
                    tx.rollback().await?;
                    return Ok(());
                }
                if !crate::durability::world_event::changes::callbacks::require(
                    &mut tx, owner.world_id, owner.reset_epoch,
                    GRIMVALE.entry,
                ).await? { return Err(DurabilityError::Unavailable); }
                let item_index = native.item_index().ok_or(DurabilityError::Unavailable)?;
                let map = index.map();
                let (phase, source, tiles) = crate::map::facts::prepare_feroxa_phase(elapsed, |id| {
                    map.facts.movement_item_facts(id).or_else(|| Some(EntryFacts {
                        definition: MapDefinition::Item(item_index.definition_ref(
                            "Item", &format!("oteryn:item.tibia.i{id}"), "definition-r1",
                        )?),
                        terrain_kind: None, appearance_id: id, blocks_projectile: false,
                        pickupable: false, bound: false, count: 1, sub_type: 0,
                    }))
                }).ok_or(DurabilityError::Unavailable)?;
                let frame = crate::durability::native_world_items::SpellGroundTarget::for_native_tile_read(
                    room, runtime, MovementLocalPosition { x: GRIMVALE.origin.0,y: GRIMVALE.origin.1,floor: GRIMVALE.origin.2 },
                ).map_err(|_| DurabilityError::Unavailable)?;
                // The batch takes corpses with what is in them. While loot from any is unsaved, the
                // next poll tries again.
                let Some(corpse_write) = owner.states.corpse_write(Corpses::Any) else {
                    return Err(DurabilityError::Unavailable);
                };
                let cleared = crate::durability::raid_runner::clear_feroxa_ground_batch(
                    &mut tx, &authority, identity, phase, now_ms, &frame,
                    runtime.content_pin().server_artifact_digest(),
                ).await?;
                // Durable removal/audit commits first. An interrupted publication
                // resumes from the phase's replay barrier without deleting later drops.
                crate::durability::spell_item_transaction::commit_creature_item_owner_transaction(tx, deadline).await?;
                drop(corpse_write);
                if !cleared { return Err(DurabilityError::Unavailable); }
                let mut tx = begin_spell_owner_transaction(holder, deadline).await?;
                let _publication_authority = assert_spell_item_scope_in_transaction(
                    &mut tx, permit, owner.root, owner.character, owner.holder,
                    binding.runtime_scope(), binding.scope_generation().get(),
                ).await.map_err(|_| DurabilityError::Unavailable)?;
                crate::durability::raid_runner::feroxa_map_elapsed_in_transaction(
                    &mut tx, owner.holder, identity, owner.world_id, owner.reset_epoch,
                    map.overlay.base().digest(), now_ms,
                ).await?;
                if !crate::durability::world_event::changes::callbacks::require(
                    &mut tx, owner.world_id, owner.reset_epoch,
                    GRIMVALE.entry,
                ).await? { return Err(DurabilityError::Unavailable); }
                // An ACKed final wave already ejected its original spectators.
                // Recover its open entry without repeating those actor effects.
                let entry_open: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_world_raid_effects WHERE firing_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid AND action_kind=2 AND state=2)")
                    .bind(firing.as_slice()).bind(owner.channel_id.as_bytes().as_slice())
                    .fetch_one(&mut *tx).await?;
                let objects = owner.door.lock().await;
                if !map.publish_feroxa_phase(firing, phase, source, tiles)
                    || (entry_open && !project_grimvale_portal(map, true))
                { return Err(DurabilityError::Unavailable); }
                drop(objects);
                // The publication pass is read-only; all independently current
                // World/Channel/firing/physical Item fences remain held here.
                tx.rollback().await?;
                Ok(())
            })
        }).await.map_err(|_| ())
    }
}

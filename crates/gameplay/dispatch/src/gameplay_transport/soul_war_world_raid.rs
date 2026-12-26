//! Physical consumers of fixed source cues; no parallel map or creature store.
use super::{ComposedFreshAdmission, raid_live::RaidEffectProgress};
use crate::content::{QualifiedNativeEntryRoom, QualifiedPublishedWorldContext};
use crate::durability::monster_turn_facts::FactArea;
use crate::durability::{
    DurabilityError,
    raid_runner::{ClaustrophobicNext, ClaustrophobicRaidCue},
};
use crate::foundation::ChannelRuntimeV1;
use crate::map::boot::BundleCollisionIndexExt;
use crate::movement::monster_map::CurrentMonsterMap;
use oteryn_gameplay_dispatch_quests::gameplay_transport::soul_war_world_raid::physical_position;
use oteryn_gameplay_encounter_rules::raid::source_claustrophobic::{Effect, Raid, spec};
use sha2::Digest;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn drive_claustrophobic_raid(
        &self,
        firing: [u8; 16],
        raid: Raid,
        now_ms: i64,
        progress: &mut RaidEffectProgress,
    ) -> Result<(), ()> {
        let generation = self.runtime.lock().await.binding().scope_generation();
        // One bounded source phase is <=94 cues. A delayed turn drains all
        // already-due warnings before its source-relative Advance callback.
        for _ in 0..128 {
            let cue = match self
                .root
                .next_claustrophobic_raid_cue(
                    self.holder,
                    firing,
                    self.channel_id,
                    generation,
                    now_ms,
                )
                .await
                .map_err(|_| ())?
            {
                ClaustrophobicNext::Due(cue) => cue,
                ClaustrophobicNext::Waits(Some(due)) => {
                    // Its timers are known: no pass before the next one is due.
                    progress.wait(firing, generation, Some(due));
                    return Ok(());
                }
                ClaustrophobicNext::Waits(None) | ClaustrophobicNext::Ended => break,
            };
            if cue.event.raid() != raid {
                return Err(());
            }
            if !progress.source_applied(firing, cue.identity.ordinal) {
                self.apply_claustrophobic_cue(&cue).await?;
                progress.mark_source_applied(firing, cue.identity.ordinal);
            }
            self.root
                .acknowledge_claustrophobic_raid_cue(self.holder, &cue, now_ms)
                .await
                .map_err(|_| ())?;
        }
        if self
            .root
            .claustrophobic_raid_complete(self.holder, firing, self.channel_id, generation)
            .await
            .map_err(|_| ())?
        {
            let mut runtime = self.runtime.lock().await;
            let stamp = runtime.issue_owner_work().map_err(|_| ())?;
            runtime
                .finish_raid_run(stamp, firing, false)
                .map_err(|_| ())?;
            progress.completed_source(firing);
        }
        Ok(())
    }
    async fn apply_claustrophobic_cue(&self, cue: &ClaustrophobicRaidCue) -> Result<(), ()> {
        let room = self.effective_rooms().gate_monster_ai().ok_or(())?;
        let active = self.active_generation.ok_or(())?;
        let native = active.native_gameplay().ok_or(())?;
        let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
            room.movement_cells().index()
        else {
            return Err(());
        };
        let bundle = index.map();
        let record = spec(cue.event.raid());
        // The only Item facts a cue needs are those around its tile.
        let at = match cue.event.effect {
            Effect::Warning { at, .. } | Effect::Spawn { at, .. } => Some(at),
            Effect::KickCurrentPlayers => Some(record.exit),
            Effect::Advance | Effect::Reset => None,
        };
        let areas = {
            let runtime = self.runtime.lock().await;
            let context = active
                .qualify_published_world_context(room, runtime.content_pin())
                .ok_or(())?;
            match at {
                Some(at) => vec![FactArea::around(physical_position(&context, at).ok_or(())?)],
                None => Vec::new(),
            }
        };
        let facts = self.area_facts(room, native, &areas).await;
        if facts.is_some()
            && !self
                .root
                .prove_claustrophobic_cue(
                    self.holder,
                    cue,
                    self.world_id,
                    self.reset_epoch,
                    bundle.overlay.base().digest(),
                )
                .await
                .map_err(|_| ())?
        {
            return Err(());
        }
        let permit = self.optional_spell_lane_permit().await.ok_or(())?;
        let mut runtime = self.runtime.lock().await;
        if !native.qualifies_soul_war_callbacks(runtime.content_pin().server_artifact_digest()) {
            return Err(());
        }
        let context = active
            .qualify_published_world_context(room, runtime.content_pin())
            .ok_or(())?;
        if let Some(facts) = facts {
            let binding = runtime.binding();
            if binding.channel_id() != Some(cue.identity.channel)
                || binding.scope_generation() != cue.identity.generation
            {
                return Err(());
            }
            let objects = self.door.lock().await;
            let mut map = CurrentMonsterMap::from_facts(&facts, &runtime, room, &objects, native);
            // The proof came just before with no guard held; the acknowledgement
            // that follows proves the owner and this cue again.
            return self
                .place_claustrophobic_cue(&mut runtime, &mut map, room, cue, &context, bundle)
                .await
                .map_err(|_| ());
        }
        let pass = (match self.root.checkout_semantic_pass().checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(pass) => Ok(pass),
            crate::durability::CheckoutOutcome::Busy(busy) => {
                crate::gameplay_transport::flag_busy(busy);
                Err(())
            }
            crate::durability::CheckoutOutcome::Failed(error) => {
                crate::gameplay_transport::report_checkout_failure(&error);
                Err(())
            }
        })?;
        let mut work = (
            self,
            &mut *runtime,
            &permit,
            room,
            native,
            cue,
            &context,
            index,
        );
        pass.run_with_context(&mut work, move |holder, deadline, work| {
            Box::pin(async move {
                use crate::durability::spell_item_transaction::{
                    assert_spell_item_scope_in_transaction, begin_spell_owner_transaction,
                };
                let (owner, runtime, permit, room, native, cue, context, index) = work;
                let mut tx = begin_spell_owner_transaction(holder, deadline).await?;
                let binding = runtime.binding();
                let authority = assert_spell_item_scope_in_transaction(
                    &mut tx,
                    permit,
                    owner.root,
                    owner.character,
                    owner.holder,
                    binding.runtime_scope(),
                    binding.scope_generation().get(),
                )
                .await
                .map_err(|_| DurabilityError::Unavailable)?;
                if !crate::durability::raid_runner::claustrophobic_cue_pending_in_transaction(
                    &mut tx,
                    owner.holder,
                    cue,
                    owner.world_id,
                    owner.reset_epoch,
                    index.map().overlay.base().digest(),
                )
                .await?
                {
                    return Err(DurabilityError::Unavailable);
                }
                let objects = owner.door.lock().await;
                let mut map =
                    CurrentMonsterMap::new(&mut tx, &authority, runtime, room, &objects, native);
                owner
                    .place_claustrophobic_cue(runtime, &mut map, room, cue, context, index.map())
                    .await?;
                drop(map);
                tx.rollback()
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                Ok(())
            })
        })
        .await
        .map_err(|_| ())
    }
    async fn place_claustrophobic_cue(
        &self,
        runtime: &mut ChannelRuntimeV1,
        map: &mut CurrentMonsterMap<'_, '_>,
        room: &QualifiedNativeEntryRoom,
        cue: &ClaustrophobicRaidCue,
        context: &QualifiedPublishedWorldContext,
        bundle: &crate::map::boot::BundleMap,
    ) -> Result<(), DurabilityError> {
        self.quests()
            .place_claustrophobic_cue(runtime, map, room, cue, context, bundle)
            .await
    }
}

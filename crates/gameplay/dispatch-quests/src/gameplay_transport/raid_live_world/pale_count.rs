//! Part of `gameplay_transport::raid_live_world::pale_count`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::content::LogicalCell;
use crate::durability::raid_runner::RaidStepIdentity;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::floor::{BundleDoors, CellBlocker, prepare_quest_encounter_ejection};
use oteryn_gameplay_dispatch_core::gameplay_transport::party_skull::PartyIconUpdates;
use oteryn_gameplay_dispatch_core::gameplay_transport::raid_live_world::pale_count::PaleCountAccess;
use oteryn_gameplay_encounter_rules::raid::{
    PALE_COUNT_RAID, PaleCountLair, RaidCatalogue, RaidPosition,
};

pub struct PaleCountBlocker<'a> {
    pub inner: &'a dyn CellBlocker,
    pub closed_lair: Option<PaleCountLair>,
    pub party_walkthrough: Option<&'a PartyIconUpdates>,
}

pub fn inside(lair: PaleCountLair, position: MovementLocalPosition) -> bool {
    lair.area().contains(RaidPosition {
        x: position.x,
        y: position.y,
        floor: position.floor,
    })
}

impl PaleCountBlocker<'_> {
    /// The closed lair blocks entry only. A player still inside (offline at evacuation,
    /// or an ejection that failed) walks out on their own.
    pub fn closed_lair_from(
        access: Option<PaleCountAccess>,
        generation: crate::foundation::ScopeOwnershipGeneration,
        from: Option<MovementLocalPosition>,
    ) -> Option<PaleCountLair> {
        Self::closed_lair(access, generation)
            .filter(|lair| !from.is_some_and(|from| inside(*lair, from)))
    }

    pub fn closed_lair(
        access: Option<PaleCountAccess>,
        generation: crate::foundation::ScopeOwnershipGeneration,
    ) -> Option<PaleCountLair> {
        let access = access.filter(|access| access.identity.generation == generation);
        let now = crate::world_clock::now_utc_ms().and_then(|ms| i64::try_from(ms).ok());
        if access.is_some_and(|access| now.is_some_and(|now| access.open(now))) {
            return None;
        }
        access.map(|access| access.lair).or_else(|| {
            static LAIR: std::sync::OnceLock<Option<PaleCountLair>> = std::sync::OnceLock::new();
            *LAIR.get_or_init(|| {
                let key = crate::content::ProductionKey::new(PALE_COUNT_RAID).ok()?;
                RaidCatalogue::embedded()
                    .ok()?
                    .get(&key)
                    .filter(|raid| raid.active)?
                    .pale_count_lair
            })
        })
    }
}

impl CellBlocker for PaleCountBlocker<'_> {
    fn ground_height(&self, position: crate::map::overlay::TilePos) -> usize {
        self.inner.ground_height(position)
    }

    fn permits_house_door(&self, cell: LogicalCell) -> bool {
        self.inner.permits_house_door(cell)
    }

    fn releases_static_blocker(&self, cell: LogicalCell) -> bool {
        self.inner.releases_static_blocker(cell)
    }

    fn permits_party_walkthrough(
        &self,
        runtime: &ChannelRuntimeV1,
        (mover, session): (ExactActorRef, GameSessionId),
        (occupant, occupant_session): (ExactActorRef, GameSessionId),
    ) -> bool {
        self.party_walkthrough.is_some_and(|icons| {
            runtime.party_step_companion(
                mover,
                session,
                occupant,
                occupant_session,
                |mover, peer| icons.cached_party_step_relation(runtime, mover, peer),
            )
        })
    }

    fn blocks(&self, cell: LogicalCell) -> bool {
        self.inner.blocks(cell)
            || self.closed_lair.is_some_and(|lair| {
                i16::try_from(cell.z).is_ok_and(|floor| {
                    lair.blocks_entry(RaidPosition {
                        x: cell.x,
                        y: cell.y,
                        floor,
                    })
                })
            })
    }

    fn admits_door_entry(&self, requirement: crate::map::door::DoorEntryRequirement) -> bool {
        self.inner.admits_door_entry(requirement)
    }

    fn admits_blocked_native_transition(&self, cell: LogicalCell) -> bool {
        self.inner.admits_blocked_native_transition(cell)
    }

    fn owns_native_transition(&self, cell: LogicalCell) -> bool {
        self.inner.owns_native_transition(cell)
    }

    fn suppresses_native_teleport(&self, cell: LogicalCell) -> bool {
        self.inner.suppresses_native_teleport(cell)
    }
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::result_unit_err)]
    pub async fn project_pale_count_access(
        &self,
        lair: PaleCountLair,
        identity: RaidStepIdentity,
        now_ms: i64,
    ) -> Result<(), ()> {
        let map = self.bundle_map().ok_or(())?;
        let deadline = self
            .root
            .pale_count_deadline(
                self.holder,
                identity,
                now_ms,
                self.reset_epoch,
                map.overlay.base().digest(),
            )
            .await
            .map_err(|_| ())?;
        let runtime = self.runtime.lock().await;
        if runtime.binding().scope_generation() != identity.generation
            || runtime.owner_fence().is_err()
        {
            return Err(());
        }
        let mut states = self.states.spell_states.lock().await;
        if !states.pale_count_access.is_some_and(|current| {
            current.identity.generation == identity.generation
                && current.identity.firing_id != identity.firing_id
                && current
                    .deadline
                    .is_some_and(|close| close > now_ms && Some(close) >= deadline)
        }) {
            states.pale_count_access = Some(PaleCountAccess {
                lair,
                identity,
                deadline,
            });
        }
        Ok(())
    }

    #[allow(clippy::result_unit_err)]
    pub async fn evacuate_pale_count_lair(
        &self,
        lair: PaleCountLair,
        identity: RaidStepIdentity,
    ) -> Result<(), ()> {
        let _permit = self.host.spell_lane_permit().await.map_err(|_| ())?;
        let map = self.bundle_map().ok_or(())?;
        let mut runtime = self.runtime.lock().await;
        if runtime.binding().scope_generation() != identity.generation
            || runtime.owner_fence().is_err()
        {
            return Err(());
        }
        let mut states = self.states.spell_states.lock().await;
        if let Some(access) = states.pale_count_access
            && access.identity.firing_id != identity.firing_id
            && access.deadline.is_some()
        {
            // An obsolete LOST cleanup cannot close a newer firing's room.
            return Ok(());
        }
        states.pale_count_access = Some(PaleCountAccess {
            lair,
            identity,
            deadline: None,
        });
        let exit = lair.exit;
        let destination = MovementLocalPosition {
            x: exit.x,
            y: exit.y,
            floor: exit.floor,
        };
        let doors = BundleDoors(&map.facts);
        let now = self.owner_now().get();
        let players = runtime.positioned_melee_census().map_err(|_| ())?;
        for (actor, before, session) in players {
            let Some(session) = session else {
                continue;
            };
            let from = before.position();
            if !inside(lair, from) {
                continue;
            }
            // One blocked ejection must not strand the rest or stall the raid step;
            // the closed lair still lets that player walk out.
            let Ok(proof) = prepare_quest_encounter_ejection(
                &runtime,
                self.movement_cells(),
                actor,
                session,
                before,
                destination,
                &doors,
            ) else {
                oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                    "event=pale_count_ejection_skipped reason=ejection_refused",
                );
                continue;
            };
            let Ok(after) = runtime.commit_source_step(proof) else {
                oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                    "event=pale_count_ejection_skipped reason=commit_refused",
                );
                continue;
            };
            let after = after.position();
            states.stage_special_movement_step(
                &runtime,
                map,
                actor,
                session,
                now,
                Some(from),
                after,
                None,
            );
            use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::underwater_drown::underwater;
            states.stage_underwater_step(
                &runtime,
                actor,
                session,
                now,
                underwater(map, from),
                underwater(map, after),
            );
        }
        Ok(())
    }
}

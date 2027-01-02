//! Discovery runs on the accepted movement path, including clients with no map window open.

use crate::domain::cyclopedia::{BasicArea, MapAction, Point};
use crate::durability::DurabilityError;
use crate::durability::character_cyclopedia::MapRequest;
use crate::durability::character_progression::CharacterProgressionError;
use crate::foundation::{
    CommandId, CommandRef, ExactActorRef, GameSessionId, MovementPositionSnapshot,
};
use crate::gameplay_transport::cyclopedia::{Premium, discovery_roster};
use crate::gameplay_transport::host::{ProgressionHost, ProgressionOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::{Part, Whose};
use sha2::{Digest, Sha256};

impl<H: ProgressionHost> ProgressionOwner<'_, '_, '_, '_, H> {
    pub async fn cyclopedia_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        entered: MovementPositionSnapshot,
    ) {
        if self.cyclopedia_content().is_none() {
            return;
        }
        let retry =
            oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_command(
                self.root,
            );
        // STEP has already committed. Give a temporarily busy holder time to return
        // before the next movement can make this landing stale.
        if retry
            .retry_command_guard(async || {
                self.credit_cyclopedia_landing(actor, session, entered)
                    .await
            })
            .await
            .is_err()
        {
            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                "cyclopedia_step_unavailable",
            );
        }
    }

    pub async fn credit_cyclopedia_landing(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        entered: MovementPositionSnapshot,
    ) -> Result<(), DurabilityError> {
        if self
            .landing_changes_no_discovery(actor, session, &entered)
            .await
        {
            return Ok(());
        }
        let Some(current) =
            oteryn_gameplay_dispatch_core::gameplay_transport::character_gameplay_fence::current_once(self, session, false).await?
        else {
            return Ok(());
        };
        let mut slot = self.revision_sequencer.acquire(current.character_id).await;
        let area_at = {
            let mut runtime = self.runtime.lock().await;
            let binding = runtime.binding();
            if current.runtime_scope != binding.runtime_scope()
                || current.scope_ownership_generation != binding.scope_generation()
                || runtime.owner_fence().is_err()
                || !runtime
                    .player_control_facts(actor, session)
                    .is_ok_and(|facts| facts.control_loss.is_none())
                || !runtime
                    .read_actor_position(actor)
                    .is_ok_and(|position| position == entered)
            {
                return Ok(());
            }
            let Some(position) =
                oteryn_gameplay_dispatch_core::gameplay_transport::bundle_map_position::bundle_map_position(&mut runtime, self.movement_cells(), actor)
            else {
                return Ok(());
            };
            let at = Point {
                x: position.at.x,
                y: position.at.y,
                floor: position.at.floor,
            };
            crate::gameplay_transport::cyclopedia::content::admit_at(self, at)
                .map(|area| (area, at, position.map))
        };
        let Some((area, at, map)) = area_at else {
            return Ok(());
        };
        let binding: [u8; 32] = Sha256::new()
            .chain_update(b"oteryn:cyclopedia-step:v1")
            .chain_update(actor.placement_identity())
            .chain_update(session.as_bytes())
            .chain_update(entered.revision().to_be_bytes())
            .chain_update(self.reset_epoch.to_be_bytes())
            .finalize()
            .into();
        let mut compact = [0; 8];
        compact.copy_from_slice(&binding[..8]);
        let Ok(id) = CommandId::new(u64::from_be_bytes(compact).max(1)) else {
            return Ok(());
        };
        let occurrence =
            oteryn_gameplay_dispatch_core::gameplay_transport::npc_trade_command::derived(
                b"cyclopedia:step",
                session,
                id.get(),
            );
        let request = MapRequest {
            command: CommandRef::new(session, id),
            action: MapAction::Find,
            binding,
            occurrence,
            bundle: area.digest,
            epoch: self.reset_epoch,
            area: area.area,
            legacy_area: area.legacy_area,
            main_areas: area.main_areas,
            subarea: area.subarea,
            subareas: area.subareas,
            milestone_subareas: discovery_roster(map),
            pool: area.pool,
            at,
            fee: None,
            transaction: occurrence,
            event: occurrence,
            now: oteryn_gameplay_dispatch_core::gameplay_transport::npc_trade_command::unix_ms_now(
            ),
        };
        match slot.cursor(self.root, self.character).await {
            Ok(_) => {}
            Err(crate::durability::character_authority::CharacterAuthorityError::Unavailable(
                error,
            )) => {
                return Err(error);
            }
            Err(_) => return Ok(()),
        };
        let writing = self
            .states
            .owner_copies
            .writing(Whose::Session(session), Part::Discovery);
        let committed = slot
            .cyclopedia(
                self.root,
                self.character,
                self.holder,
                current,
                request,
                &Premium(None),
            )
            .await;
        drop(writing);
        match committed {
            Ok(commit) => {
                // Only result code 0 has reconciled the account's milestones.
                if commit.bytes.first() == Some(&0) {
                    self.states.owner_copies.settle_discovery(session);
                }
                if commit.discovered_now {
                    self.states.tutorial_sessions.notice(
                        session,
                        oteryn_protocol_oteryn::tutorial_notices::TutorialNotice::StatusText(
                            "Subarea discovered! All seven points of interest found.".into(),
                        ),
                    );
                }
                if let Some(message) = commit.area_notice {
                    self.states.tutorial_sessions.notice(
                        session,
                        oteryn_protocol_oteryn::tutorial_notices::TutorialNotice::StatusText(
                            message.into(),
                        ),
                    );
                }
            }
            Err(CharacterProgressionError::Unavailable(error)) => return Err(error),
            Err(_) => oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                "cyclopedia_step_unavailable",
            ),
        }
        Ok(())
    }

    /// True when the channel's copy proves that this landing would store the same row again.
    /// The first landing of a session is always written: it also settles the milestones of the
    /// account and the World's rows of the day.
    pub async fn landing_changes_no_discovery(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        entered: &MovementPositionSnapshot,
    ) -> bool {
        let copies = &self.states.owner_copies;
        let settled = copies.discovery_settled(session);
        let Some(copy) = copies.discovery(session) else {
            return false;
        };
        let mut runtime = self.runtime.lock().await;
        let binding = runtime.binding();
        if copy.fence.runtime_scope != binding.runtime_scope()
            || copy.fence.scope_ownership_generation != binding.scope_generation()
            || runtime.owner_fence().is_err()
            || !runtime
                .read_actor_position(actor)
                .is_ok_and(|position| position == *entered)
        {
            return false;
        }
        let Some(position) =
            oteryn_gameplay_dispatch_core::gameplay_transport::bundle_map_position::bundle_map_position(&mut runtime, self.movement_cells(), actor)
        else {
            return false;
        };
        let at = Point {
            x: position.at.x,
            y: position.at.y,
            floor: position.at.floor,
        };
        // Outside an admitted subarea there is nothing to find.
        crate::gameplay_transport::cyclopedia::content::admit_at(self, at).is_none_or(|area| {
            area.subarea.is_none_or(|subarea| {
                settled
                    && copy
                        .row
                        .landing_changes_nothing(&area.digest, &area.subareas, subarea, at)
            })
        })
    }
}

impl<H: ProgressionHost> ProgressionOwner<'_, '_, '_, '_, H> {
    /// Use the movement owner's admitted geometry and POI rules. Some masks
    /// cover too little playable ground to start a seven-point exploration.
    pub fn npc_cyclopedia_membership(&self) -> Option<Vec<(u32, u32)>> {
        let map = self.bundle_map()?;
        let table = &map.overlay.base().subareas;
        let required = BasicArea::embedded()?.generated_count;
        // A same-floor view fits at most 17 by 13 distinct tiles.
        let enough_for_any_view = required + 17 * 13;
        let mut points = std::collections::BTreeMap::<u32, Vec<Point>>::new();
        for run in &table.runs {
            let points = points.entry(run.subarea).or_default();
            for x in run.begin..run.end {
                if points.len() == enough_for_any_view {
                    break;
                }
                let point = Point {
                    x: i32::from(x),
                    y: i32::from(run.y),
                    floor: i16::from(run.floor),
                };
                if crate::gameplay_transport::cyclopedia::content::poi_walkable(
                    self.movement_cells(),
                    map,
                    point,
                ) {
                    points.push(point);
                }
            }
        }
        Some(
            table
                .areas
                .iter()
                .filter_map(|area| {
                    let parent = area.parent?;
                    let points = points.get(&area.id)?;
                    (points.len() == enough_for_any_view
                        || points.iter().any(|at| {
                            points
                                .iter()
                                .filter(|point| !point.in_window(*at))
                                .take(required)
                                .count()
                                == required
                        }))
                    .then_some((parent, area.id))
                })
                .collect(),
        )
    }
}

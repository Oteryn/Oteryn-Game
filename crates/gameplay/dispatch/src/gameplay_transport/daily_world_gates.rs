//! W05b source step events, bound to selected compiler-admitted daily layers.
use super::ComposedFreshAdmission;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{
    ExactActorRef, GameSessionId, MovementLocalPosition, MovementPositionSnapshot,
};
use crate::map::{
    boot::BundleMap,
    overlay::TilePos,
    view::{MapFacts, placement_key},
};
use oteryn_gameplay_world_change::owner::encounters::{Encounter, Passage, passage_at};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gate {
    FuryEntry,
    EncounterEntry(&'static Encounter, u64),
    To(u16, u16, i16),
    Rotating {
        destination: (u16, u16, i8),
        premium: bool,
    },
}

// Crystal 201189f fury_gates.lua:5–15; values are legacy z, as in movement's sealed proof.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct DailyWorldGatesContent {
    #[serde(rename = "source")]
    _source: &'static str,
    fury_exits: [(&'static str, u16, u16); 10],
    nightmare_exits: [(&'static str, u16, u16); 3],
    ladders: [(u16, u16, u16, i16); 16],
    nightmare_entries: [u16; 3],
    nightmare_landing: (u16, u16, i16),
    fury_landing: (i32, i32, i16),
}
// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static GATES: std::sync::LazyLock<DailyWorldGatesContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/movement/daily-world-gates.json"
    ))
    .expect("invalid daily world gates content")
});

#[test]
fn daily_world_gates_content_invariants() {
    assert_eq!(GATES.fury_exits.len(), 10);
    assert!(GATES.fury_exits.windows(2).all(|w| w[0].0 < w[1].0));
    assert_eq!(GATES.nightmare_exits.len(), 3);
    assert!(GATES.nightmare_exits.windows(2).all(|w| w[0].0 < w[1].0));
    assert_eq!(GATES.ladders.len(), 16);
    assert!(GATES.ladders.windows(2).all(|w| w[0].0 < w[1].0));
    assert_eq!(GATES.nightmare_entries.len(), 3);
    assert!(GATES.nightmare_entries.windows(2).all(|w| w[0] < w[1]));
}

fn selected_exit<const N: usize>(
    layers: &[String],
    prefix: &str,
    exits: &[(&str, u16, u16); N],
) -> Option<(u16, u16)> {
    let mut selected = layers.iter().filter_map(|key| {
        let suffix = key.strip_prefix(prefix)?;
        exits
            .iter()
            .find(|(name, _, _)| *name == suffix)
            .map(|(_, x, y)| (*x, *y))
    });
    let one = selected.next()?;
    selected.next().is_none().then_some(one)
}

pub(super) fn nightmare_entry_active(map: &BundleMap, variant: &str) -> bool {
    let layers = map.overlay.base().active_layers();
    selected_exit(layers, "nightmare_isle/", &GATES.nightmare_exits).is_some()
        && layers
            .iter()
            .any(|layer| layer.strip_prefix("nightmare_isle/") == Some(variant))
}

fn gate(map: &BundleMap, at: MovementLocalPosition) -> Option<Gate> {
    let pos = TilePos {
        x: at.x.try_into().ok()?,
        y: at.y.try_into().ok()?,
        floor: i8::try_from(at.floor).ok()?.checked_neg()?,
    };
    let tile = map.overlay.base().tile(pos.x, pos.y, pos.floor)?;
    let active = map.overlay.base().active_layers();
    if let Some(epoch) = map.overlay.base().layer_epoch()
        && let Some(passage) = passage_at(active, (pos.x, pos.y, i8::try_from(at.floor).ok()?))
    {
        return Some(match passage {
            Passage::Entry(encounter) => Gate::EncounterEntry(encounter, epoch),
            Passage::Exit((x, y, z)) => Gate::To(x, y, i16::from(z)),
        });
    }
    let fury = selected_exit(active, "fury_gates/", &GATES.fury_exits);
    let fury_exit = selected_exit(
        map.overlay.base().exit_layers(),
        "fury_gates/",
        &GATES.fury_exits,
    );
    let nightmare = selected_exit(active, "nightmare_isle/", &GATES.nightmare_exits);
    let mut found = None;
    for ordinal in 0..tile.depths().iter().filter(|d| **d == 0).count() {
        let key = placement_key(pos, u8::try_from(ordinal).ok()?)?;
        if map.facts.base_hidden(key) {
            continue;
        }
        let matches = |unique, action| map.facts.quest_callback_matches(key, unique, action, None);
        let selected = if let Some((x, y)) =
            fury_exit.filter(|_| matches(None, Some(PORTALS.fury_exit_action)))
        {
            Some(Gate::To(x, y, PORTALS.exit_floor))
        } else if fury.is_some() && matches(None, Some(PORTALS.fury_entry_action)) {
            Some(Gate::FuryEntry)
        } else if let Some((x, y)) =
            nightmare.filter(|_| matches(Some(PORTALS.nightmare_exit_uid), None))
        {
            Some(Gate::To(x, y, PORTALS.exit_floor))
        } else if nightmare.is_some()
            && GATES
                .nightmare_entries
                .iter()
                .any(|id| matches(Some(*id), None))
        {
            let (x, y, z) = GATES.nightmare_landing;
            Some(Gate::To(x, y, z))
        } else if nightmare.is_some() {
            GATES
                .ladders
                .iter()
                .find(|(id, _, _, _)| matches(None, Some(*id)))
                .map(|(_, x, y, z)| Gate::To(*x, *y, *z))
        } else {
            None
        };
        if let Some(selected) = selected {
            // Ambiguous native placements never acquire an incidental registration order.
            if found.is_some() {
                return None;
            }
            found = Some(selected);
        }
    }
    found
}

fn rotating_gate(map: &BundleMap, at: MovementLocalPosition, epoch: u64) -> Option<Gate> {
    use oteryn_gameplay_world_change::rotating_passage::passages;

    let base = map.overlay.base();
    if epoch == 0 || base.layer_epoch() != Some(epoch) {
        return None;
    }
    let x = u16::try_from(at.x).ok()?;
    let y = u16::try_from(at.y).ok()?;
    let z = i8::try_from(at.floor).ok()?;
    let floor = z.checked_neg()?;
    let pos = TilePos { x, y, floor };
    let tile = base.tile(x, y, floor)?;
    let mut matches = passages().iter().filter_map(|passage| {
        let (destination, entering) =
            passage.composed_destination(base.active_layers(), (x, y, z))?;
        let mut markers = (0..tile.depths().iter().filter(|d| **d == 0).count())
            .filter_map(|ordinal| placement_key(pos, u8::try_from(ordinal).ok()?))
            .filter(|key| {
                !map.facts.base_hidden(*key)
                    && map
                        .facts
                        .quest_callback_matches(*key, None, None, Some(passage.marker))
            });
        markers.next()?;
        markers.next().is_none().then_some(Gate::Rotating {
            destination,
            premium: entering && passage.requires_premium,
        })
    });
    let selected = matches.next()?;
    matches.next().is_none().then_some(selected)
}

fn fury_admitted(premium: bool, promoted: bool, level: u32) -> bool {
    premium && promoted && level >= PORTALS.min_level
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn step_daily_world_gate(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
    ) -> MovementPositionSnapshot {
        let Some(map) = self.bundle_map() else {
            return entered;
        };
        let Some(selected) = gate(map, entered.position()) else {
            return entered;
        };
        self.commit_daily_gate(permit, actor, session, origin, entered, selected)
            .await
    }

    pub(super) async fn step_rotating_daily_passage(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
    ) -> Option<MovementPositionSnapshot> {
        let selected = rotating_gate(self.bundle_map()?, entered.position(), self.reset_epoch)?;
        Some(
            self.commit_daily_gate(permit, actor, session, origin, entered, selected)
                .await,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "fenced source step and resolved passage"
    )]
    async fn commit_daily_gate(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
        selected: Gate,
    ) -> MovementPositionSnapshot {
        let Some(map) = self.bundle_map() else {
            return entered;
        };
        let rotating = matches!(selected, Gate::Rotating { .. });
        let needs_premium = matches!(selected, Gate::Rotating { premium: true, .. });
        // Resolve current durable owners before taking Channel guards; the movement snapshot
        // and the current state are checked again under the mutation owner lock below.
        let access = if selected == Gate::FuryEntry || needs_premium {
            Some(self.refresh_and_apply_spell_access(actor, session).await)
        } else {
            None
        };
        let promoted = if selected == Gate::FuryEntry {
            match self.current_quest_fence(session).await {
                Ok(Some(fence)) => self
                    .root
                    .read_promotion_for_session(self.character, self.holder, fence.item_fence())
                    .await
                    .unwrap_or(false),
                _ => false,
            }
        } else {
            false
        };
        let encounter_fence = if let Gate::EncounterEntry(encounter, epoch) = selected
            && epoch == self.reset_epoch
            && let Ok(Some(fence)) = self.current_quest_fence(session).await
            && self
                .root
                .admit_world_encounter_entry(
                    self.character,
                    self.holder,
                    fence.item_fence(),
                    epoch,
                    encounter,
                )
                .await
                .is_ok_and(|admitted| admitted)
        {
            Some(fence)
        } else {
            None
        };
        let policy = match self.special_movement_policy(permit, actor, session).await {
            Ok(policy) => policy,
            Err(busy) => {
                crate::gameplay_transport::flag_busy(busy);
                return entered;
            }
        };
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if runtime.read_actor_position(actor) != Ok(entered)
            || states.is_dead(actor)
            || states.has_pending_spell_commit(actor, session)
            || if rotating {
                rotating_gate(map, entered.position(), self.reset_epoch) != Some(selected)
            } else {
                gate(map, entered.position()) != Some(selected)
            }
        {
            return entered;
        }
        let now = self.owner_now();
        let premium = !needs_premium
            || (access
                .as_ref()
                .is_some_and(|view| view.premium_gate().premium_current())
                && states
                    .get(&runtime, actor, session)
                    .is_some_and(|state| state.hunting_premium_current(now.get())));
        let destination = match selected {
            Gate::To(x, y, floor) => MovementLocalPosition {
                x: i32::from(x),
                y: i32::from(y),
                floor,
            },
            Gate::Rotating {
                destination: (x, y, z),
                ..
            } if premium => MovementLocalPosition {
                x: i32::from(x),
                y: i32::from(y),
                floor: i16::from(z),
            },
            Gate::Rotating { .. } => origin.position(),
            Gate::EncounterEntry(encounter, _) => {
                if encounter_fence.is_some_and(|fence| {
                    runtime.binding().runtime_scope() == fence.runtime_scope
                        && runtime.binding().scope_generation() == fence.scope_ownership_generation
                        && runtime
                            .bound_attacker_lease(actor, session)
                            .is_ok_and(|lease| {
                                lease.character_id().as_bytes() == fence.character_id.as_bytes()
                                    && lease.generation() == fence.character_lease_generation
                            })
                }) {
                    let (x, y, floor) = encounter.entry.1;
                    MovementLocalPosition {
                        x: i32::from(x),
                        y: i32::from(y),
                        floor: i16::from(floor),
                    }
                } else {
                    origin.position()
                }
            }
            Gate::FuryEntry => {
                let admitted = states.get(&runtime, actor, session).is_some_and(|state| {
                    fury_admitted(
                        access
                            .as_ref()
                            .is_some_and(|view| view.premium_gate().premium_current())
                            && state.hunting_premium_current(now.get()),
                        promoted && state.wheel_promoted(),
                        state.character_facts().level,
                    )
                });
                if admitted {
                    let (x, y, floor) = GATES.fury_landing;
                    MovementLocalPosition { x, y, floor }
                } else {
                    origin.position()
                }
            }
        };
        let closed = crate::map::floor::BundleDoors(&map.facts);
        let pz_blocked =
            crate::gameplay_transport::pvp_live::pz_blocked(&states, actor, session, now);
        let Ok(proof) = crate::map::floor::prepare_quest_callback_teleport(
            &runtime,
            self.movement_cells(),
            actor,
            session,
            entered,
            destination,
            pz_blocked,
            &closed,
        ) else {
            return entered;
        };
        let Ok(snapshot) = runtime.commit_source_step(proof) else {
            return entered;
        };
        states.stage_special_movement_step(
            &runtime,
            map,
            actor,
            session,
            now.get(),
            Some(entered.position()),
            snapshot.position(),
            policy,
        );
        states.stage_underwater_step(
            &runtime,
            actor,
            session,
            now.get(),
            crate::gameplay_transport::paced_movement::underwater_drown::underwater(
                map,
                entered.position(),
            ),
            crate::gameplay_transport::paced_movement::underwater_drown::underwater(
                map,
                snapshot.position(),
            ),
        );
        if selected == Gate::FuryEntry && destination == origin.position() {
            self.states
                .chat
                .push_quest_feedback(session, PORTALS.refusal);
        }
        if needs_premium && !premium {
            self.states
                .chat
                .push_quest_feedback(session, "This entrance requires Premium.");
        }
        snapshot
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "daily_world_gates/tests.rs"]
mod tests;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PortalsContent {
    fury_exit_action: u16,
    fury_entry_action: u16,
    nightmare_exit_uid: u16,
    min_level: u32,
    exit_floor: i16,
    refusal: &'static str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static PORTALS: std::sync::LazyLock<PortalsContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/movement/portal-admission.json"
    ))
    .expect("invalid movement/portal-admission content")
});

#[test]
fn load_portals_content() {
    assert!(!PORTALS.refusal.is_empty());
}

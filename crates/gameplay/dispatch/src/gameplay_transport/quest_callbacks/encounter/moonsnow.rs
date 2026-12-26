//! Owner-cycle work for the solo eastern Citadel encounter.
use super::*;
use oteryn_protocol_oteryn::{analyser::AnalyserDamageSource, zones_nologout::ServerMessage};

pub(super) const ENTRY: &str = "oteryn:quest-callback/authored-shards/magnolia-entry";
const FLOCK_DELAY_US: u64 = 70_000_000;
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct MoonsnowContent {
    #[serde(rename = "source")]
    _source: &'static str,
    flock_cells: [(i32, i32); 8],
    jaracal: &'static str,
    corridor_x: (i32, i32),
    corridor_y: (i32, i32),
    fiddle_x: (i32, i32),
    fiddle_y: (i32, i32),
    floor: i16,
}
// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static FLOCK: std::sync::LazyLock<MoonsnowContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../../content/encounters/moonsnow.json"
    ))
    .expect("invalid moonsnow content")
});

#[test]
fn moonsnow_content_invariants() {
    assert_eq!(FLOCK.flock_cells.len(), 8);
    assert!(
        FLOCK
            .flock_cells
            .iter()
            .enumerate()
            .all(|(i, row)| !FLOCK.flock_cells[..i].iter().any(|prior| prior == row))
    );
}

pub(super) struct Attempt {
    boss: ExactActorRef,
    initial_birds: [ExactActorRef; 2],
    birds_due: u64,
    escape_open: bool,
}

impl Attempt {
    pub(super) fn contains_escape_corridor(&self, at: MovementLocalPosition) -> bool {
        self.escape_open
            && at.floor == FLOCK.floor
            && (FLOCK.corridor_x.0..=FLOCK.corridor_x.1).contains(&at.x)
            && (FLOCK.corridor_y.0..=FLOCK.corridor_y.1).contains(&at.y)
    }

    pub(super) fn new(
        runtime: &mut ChannelRuntimeV1,
        actors: &[ExactActorRef],
        now: u64,
    ) -> Result<Self, crate::foundation::CarrierError> {
        let [boss, first, second] = *actors else {
            return Err(crate::foundation::CarrierError::PlanConflict);
        };
        if ![first, second]
            .iter()
            .all(|actor| runtime.matches_live_creature_identity(*actor, FLOCK.jaracal.as_bytes()))
        {
            return Err(crate::foundation::CarrierError::CreatureTargetMismatch);
        }
        runtime.arm_moonsnow_magnolia(boss)?;
        Ok(Self {
            boss,
            initial_birds: [first, second],
            birds_due: now.saturating_add(FLOCK_DELAY_US),
            escape_open: false,
        })
    }

    fn delay_birds(&mut self, runtime: &ChannelRuntimeV1, now: u64) -> bool {
        if !runtime.moonsnow_first_life(self.boss)
            || self
                .initial_birds
                .iter()
                .any(|actor| runtime.contains_live_creature(*actor))
        {
            return false;
        }
        self.birds_due = now.saturating_add(FLOCK_DELAY_US);
        true
    }

    fn bring_birds(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        creatures: &mut Vec<ExactActorRef>,
        now: u64,
    ) -> bool {
        if self.birds_due > now || !runtime.moonsnow_first_life(self.boss) {
            return false;
        }
        self.birds_due = now.saturating_add(FLOCK_DELAY_US);
        creatures.retain(|actor| runtime.contains_live_creature(*actor));
        let living = creatures
            .iter()
            .filter(|actor| {
                runtime.matches_live_creature_identity(**actor, FLOCK.jaracal.as_bytes())
            })
            .count();
        let capacity = 4_usize.saturating_sub(living);
        let Ok(policy) = runtime.companion_policy(FLOCK.jaracal) else {
            return false;
        };
        let life = policy.maximum_health;
        if capacity == 0 || creatures.try_reserve(capacity).is_err() {
            return false;
        }
        let before = creatures.len();
        for (x, y) in FLOCK.flock_cells {
            if creatures.len() - before == capacity {
                break;
            }
            let at = MovementLocalPosition {
                x,
                y,
                floor: FLOCK.floor,
            };
            if runtime.native_summon_cell_free(at)
                && let Ok(actor) = runtime.admit_encounter_actor(FLOCK.jaracal, life, at)
            {
                if runtime
                    .install_creature_policy(actor, FLOCK.jaracal)
                    .is_ok()
                {
                    creatures.push(actor);
                } else {
                    let _ = runtime.remove_encounter_actor(actor);
                }
            }
        }
        creatures.len() > before
    }
}

fn say(owner: &ComposedFreshAdmission<'_, '_, '_>, session: GameSessionId, line: &str) {
    owner
        .states
        .server_messages
        .send_current(session, ServerMessage::StatusText(line.into()));
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport::quest_callbacks) fn tick_moonsnow(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        visits: &mut EncounterVisits,
        map: &BundleMap,
    ) {
        let now = self.owner_now().get();
        let scope = runtime.encounter_owner_scope();
        let mut show_escape = false;
        for visit in visits.returns.iter_mut().map(|pending| &mut pending.visit) {
            let (Some(attempt), [(player, session)]) =
                (&mut visit.moonsnow, visit.participants.as_slice())
            else {
                continue;
            };
            if visit.abandonment_scope != Some(scope)
                || !runtime.read_actor_position(*player).is_ok_and(|cell| {
                    let at = cell.position();
                    room_contains(&visit.room, at) || attempt.contains_escape_corridor(at)
                })
                || states.is_dead(*player)
            {
                continue;
            }
            if !attempt.escape_open && runtime.retains_corpse_projection(attempt.boss) {
                attempt.escape_open = true;
                say(self, *session, "The chamber collapses. Find a way out.");
            }
            show_escape |= attempt.escape_open;
            if runtime.moonsnow_revival_due(attempt.boss) {
                if states
                    .apply_creature_damage_kind(
                        runtime,
                        *player,
                        *session,
                        5000,
                        crate::player_lethal::PlayerHitKind::Ice,
                        crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now),
                        AnalyserDamageSource::Creature(None),
                    )
                    .is_some()
                {
                    runtime.finish_moonsnow_revival(attempt.boss);
                    say(
                        self,
                        *session,
                        "You have defeated me, come here and take your prize!",
                    );
                    if let Some(at) = runtime
                        .read_actor_position(*player)
                        .ok()
                        .and_then(|at| native(at.position()))
                    {
                        map.facts.emit_movement_effect(at, 43);
                    }
                }
            } else if attempt.bring_birds(runtime, &mut visit.creatures, now) {
                say(self, *session, "Come feast, my darlings!");
            }
        }
        super::escape_sources::sync(map, show_escape);
    }

    pub(in crate::gameplay_transport) fn play_moonsnow_fiddle(
        &self,
        runtime: &ChannelRuntimeV1,
        player: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        let Ok(position) = runtime.read_actor_position(player) else {
            return false;
        };
        let Ok(mut visits) = self.states.quest_callbacks.encounters.lock() else {
            return false;
        };
        let scope = runtime.encounter_owner_scope();
        let Some(visit) = visits
            .returns
            .iter_mut()
            .map(|pending| &mut pending.visit)
            .find(|visit| {
                visit.abandonment_scope == Some(scope)
                    && visit.participants.as_slice() == [(player, session)]
                    && visit.moonsnow.is_some()
                    && room_contains(&visit.room, position.position())
            })
        else {
            return false;
        };
        let played = visit
            .moonsnow
            .as_mut()
            .is_some_and(|attempt| attempt.delay_birds(runtime, self.owner_now().get()));
        if played {
            say(
                self,
                session,
                "The old song... What is this? I strictly forbade anyone from playing it! ... Ah, the pain of remembering!",
            );
        }
        played
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn try_moonsnow_fiddle(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: super::super::super::item_view::ItemKey,
    ) -> Option<UseOutcome> {
        use super::super::super::item_view::ItemKey;
        let ItemKey::Instance(id) = item else {
            return None;
        };
        let fence = command.item_fence?;
        if super::super::super::use_admission::rules_out(command, Some(item), |definition| {
            definition.production_key == "oteryn:item.tibia.i28493"
        }) {
            return None;
        }
        let in_room = |at: MovementLocalPosition| {
            at.floor == FLOCK.floor
                && (FLOCK.fiddle_x.0..=FLOCK.fiddle_x.1).contains(&at.x)
                && (FLOCK.fiddle_y.0..=FLOCK.fiddle_y.1).contains(&at.y)
        };
        if !self
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .is_ok_and(|at| in_room(at.position()))
        {
            return None;
        }
        let _permit = self.optional_spell_lane_permit().await?;
        let inventory = self
            .root
            .read_item_use_inventory(self.character, self.holder, fence)
            .await
            .ok()?;
        let selected = inventory
            .backpack
            .iter()
            .flat_map(|bag| bag.entries.iter())
            .chain(inventory.nested.iter().map(|(_, item)| item))
            .any(|entry| {
                entry.item.item_instance_id == id
                    && entry.item.definition.production_key == "oteryn:item.tibia.i28493"
            });
        if !selected {
            return None;
        }
        let (runtime, states) = self.lock_callback_guards().await;
        let played = !states.is_dead(actor)
            && states.spell_idle(&runtime, actor, command.game_session_id)
            && self
                .states
                .player_trades
                .physical(command.game_session_id, Some(id))
            && self.play_moonsnow_fiddle(&runtime, actor, command.game_session_id);
        Some(UseOutcome {
            disposition: if played {
                UseDisposition::Committed
            } else {
                UseDisposition::NotPossible
            },
            ..UseOutcome::rejected()
        })
    }
}

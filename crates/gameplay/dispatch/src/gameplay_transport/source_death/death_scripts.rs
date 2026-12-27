//! Copied creature scripts that add, move or heal creatures of the Channel. Crystal 201189f8
//! data-global/scripts/quests: forgotten_knowledge/creaturescripts_thorn_knight_death.lua:12-28,
//! heart_of_destruction/creaturescripts_charging_out_death.lua:3-12,
//! heart_of_destruction/creaturescripts_charged_anomaly_death.lua:6-30,
//! heart_of_destruction/creaturescripts_anomaly_transform.lua and the ferumbras_ascension
//! disgusting_ooze_death, bone_capsule and possessed_tree scripts. Their say lines are not copied.
use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, MovementLocalPosition, ThinkOccurrence};
use sha2::{Digest, Sha256};

/// Health percent at which the Anomaly of each stage turns into its charged form.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct DeathScriptsContent {
    #[serde(rename = "source")]
    _source: &'static str,
    anomaly_thresholds: [i128; 4],
    anomaly_removed: [i64; 4],
    anomaly_transform_tiles: [[i32; 3]; 5],
    events: [&'static str; 6],
    outburst_tile: [[i32; 3]; 1],
    capsule_heal: [i64; 2],
    ragiaz_tiles: [[i32; 3]; 2],
    summons: [&'static str; 4],
    mounted_forms: [&'static str; 2],
    shielded_forms: [&'static str; 1],
    charged_anomaly: &'static str,
    anomaly: &'static str,
    charging_outburst: &'static str,
    bone_capsule: &'static str,
    disgusting_ooze: &'static str,
    possessed_tree: &'static str,
    mounted_thorn_knight: &'static str,
    outburst: &'static str,
    spark_of_destruction: &'static str,
    ragiaz: &'static str,
}
// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static SCRIPTS: std::sync::LazyLock<DeathScriptsContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/encounters/death-scripts.json"
    ))
    .expect("invalid death scripts content")
});

#[test]
fn death_scripts_content_invariants() {
    assert_eq!(SCRIPTS.anomaly_thresholds.len(), 4);
    assert!(SCRIPTS.anomaly_thresholds.windows(2).all(|w| w[0] > w[1]));
    assert_eq!(SCRIPTS.anomaly_removed.len(), 4);
    assert!(SCRIPTS.anomaly_removed.windows(2).all(|w| w[0] < w[1]));
    assert_eq!(SCRIPTS.anomaly_transform_tiles.len(), 5);
    assert!(
        SCRIPTS
            .anomaly_transform_tiles
            .iter()
            .enumerate()
            .all(|(i, row)| !SCRIPTS.anomaly_transform_tiles[..i]
                .iter()
                .any(|prior| prior == row))
    );
    assert_eq!(SCRIPTS.events.len(), 6);
    assert!(
        SCRIPTS
            .events
            .iter()
            .enumerate()
            .all(|(i, row)| !SCRIPTS.events[..i].iter().any(|prior| prior == row))
    );
    assert_eq!(SCRIPTS.outburst_tile.len(), 1);
    assert!(SCRIPTS.outburst_tile.windows(2).all(|w| w[0] < w[1]));
    assert_eq!(SCRIPTS.ragiaz_tiles.len(), 2);
    assert!(SCRIPTS.ragiaz_tiles.windows(2).all(|w| w[0] < w[1]));
    assert_eq!(SCRIPTS.summons.len(), 4);
    // The possessed tree draws one by its place, so the rows keep the donor's order.
    assert!(
        SCRIPTS
            .summons
            .iter()
            .enumerate()
            .all(|(i, row)| !SCRIPTS.summons[..i].contains(row))
    );
    assert_eq!(SCRIPTS.mounted_forms.len(), 2);
    assert!(
        SCRIPTS
            .mounted_forms
            .iter()
            .enumerate()
            .all(|(i, row)| !SCRIPTS.mounted_forms[..i].iter().any(|prior| prior == row))
    );
    assert_eq!(SCRIPTS.shielded_forms.len(), 1);
    assert!(
        SCRIPTS
            .shielded_forms
            .iter()
            .enumerate()
            .all(|(i, row)| !SCRIPTS.shielded_forms[..i].iter().any(|prior| prior == row))
    );
}

const POSSESSED_TREE_RESPAWN_US: u64 = 60_000_000;
/// A bound on waiting trees; the donor has one tree per room.
const POSSESSED_TREES_MAX: usize = 16;

pub(in crate::gameplay_transport) fn is_death_script(event: &str) -> bool {
    SCRIPTS.events.contains(&event)
}

/// The fixed donor tiles of a script that does not only spawn where its creature died.
pub(in crate::gameplay_transport) fn donor_positions(
    creature: &str,
) -> Option<(PinnedActivitySourceRoom, &'static [[i32; 3]])> {
    match creature {
        key if key == SCRIPTS.charging_outburst => Some((
            PinnedActivitySourceRoom::CallbackOutburst,
            &SCRIPTS.outburst_tile,
        )),
        key if key == SCRIPTS.charged_anomaly => Some((
            PinnedActivitySourceRoom::CallbackAnomaly,
            &SCRIPTS.anomaly_transform_tiles[4..],
        )),
        // The new capsule, then the tile of Ragiaz.
        key if key == SCRIPTS.bone_capsule => Some((
            PinnedActivitySourceRoom::CallbackRagiaz,
            &SCRIPTS.ragiaz_tiles,
        )),
        _ => None,
    }
}

/// Script state of one Channel binding.
#[derive(Debug, Default)]
pub(in crate::gameplay_transport) struct DeathScripts {
    /// The donor's ChargedAnomaly storage: the transforms of the running Anomaly fight.
    anomaly_stage: usize,
    /// The Anomaly which the last charged death brought back. Any other Anomaly is a new
    /// fight and starts at stage zero, as the donor's lever resets the storage.
    returned_anomaly: Option<ExactActorRef>,
    /// Possessed trees waiting to grow again, by their due time.
    trees: Vec<(u64, MovementLocalPosition)>,
    /// The latest births, for the boss fight whose room they stand in.
    births: Vec<ScriptBirth>,
}

/// Creatures that one script brought, and the creature they stand for.
#[derive(Debug)]
pub(in crate::gameplay_transport) struct ScriptBirth {
    pub(in crate::gameplay_transport) replaced: Option<ExactActorRef>,
    pub(in crate::gameplay_transport) born: Vec<ExactActorRef>,
}

/// Without a boss fight nobody takes the births, so only the latest stay.
const BIRTHS_MAX: usize = 64;

impl DeathScripts {
    fn note_birth(&mut self, replaced: Option<ExactActorRef>, born: &[ExactActorRef]) {
        if born.is_empty() {
            return;
        }
        if self.births.len() >= BIRTHS_MAX {
            self.births.remove(0);
        }
        self.births.push(ScriptBirth {
            replaced,
            born: born.to_vec(),
        });
    }

    pub(in crate::gameplay_transport) fn take_births(&mut self) -> Vec<ScriptBirth> {
        std::mem::take(&mut self.births)
    }

    /// Run the script of the dead `creature`. `fixed` holds its donor tiles on this map,
    /// empty outside its room, and `outburst_health` is the stored Outburst health while its
    /// restore is still due. A refused birth is passed, as the donor ignores a failed
    /// Game.createMonster.
    pub(in crate::gameplay_transport) fn run(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        creature: &str,
        dead: ExactActorRef,
        fixed: &[MovementLocalPosition],
        outburst_health: Option<u64>,
        now: u64,
    ) -> Vec<ExactActorRef> {
        let mut born = Vec::new();
        let dead_at = runtime
            .read_movement_actor_position(dead)
            .ok()
            .map(|at| at.position());
        match creature {
            key if key == SCRIPTS.mounted_thorn_knight || key == SCRIPTS.mounted_forms[0] => {
                let Some(at) = dead_at else {
                    return born;
                };
                let forms: &[&str] = if creature == SCRIPTS.mounted_thorn_knight {
                    &SCRIPTS.mounted_forms
                } else {
                    &SCRIPTS.shielded_forms
                };
                for form in forms {
                    born.extend(spawn(runtime, form, at, |maximum| maximum));
                }
            }
            key if key == SCRIPTS.charging_outburst => {
                // Stored health zero would kill the new Outburst at once.
                if let (Some(&at), Some(health)) = (fixed.first(), outburst_health)
                    && let Ok(health) = i64::try_from(health)
                    && health > 0
                {
                    born.extend(spawn(runtime, SCRIPTS.outburst, at, |maximum| {
                        health.min(maximum)
                    }));
                }
            }
            key if key == SCRIPTS.charged_anomaly => {
                let removed = self
                    .anomaly_stage
                    .checked_sub(1)
                    .and_then(|index| SCRIPTS.anomaly_removed.get(index))
                    .copied()
                    .unwrap_or(0);
                if let Some(&at) = fixed.first() {
                    born.extend(spawn(runtime, SCRIPTS.anomaly, at, |maximum| {
                        maximum.saturating_sub(removed).max(1)
                    }));
                    self.returned_anomaly = born.first().copied();
                }
            }
            // math.random(20) < 3 splits the ooze in two.
            key if key == SCRIPTS.disgusting_ooze => {
                if let Some(at) = dead_at
                    && draw(runtime, dead, "ooze", 1, 20) < 3
                {
                    for _ in 0..2 {
                        born.extend(spawn(runtime, creature, at, |maximum| maximum));
                    }
                }
            }
            key if key == SCRIPTS.bone_capsule => {
                if let &[capsule, ragiaz_tile] = fixed {
                    born.extend(spawn(runtime, creature, capsule, |maximum| maximum));
                    if let Some(at) = dead_at {
                        move_and_heal_ragiaz(runtime, dead, ragiaz_tile, at);
                    }
                }
            }
            key if key == SCRIPTS.possessed_tree => {
                let Some(at) = dead_at else {
                    return born;
                };

                let pick = usize::try_from(draw(runtime, dead, "tree", 0, 3)).unwrap_or(0);
                if let Some(summon) = SCRIPTS.summons.get(pick) {
                    born.extend(spawn(runtime, summon, at, |maximum| maximum));
                }
                if self.trees.len() < POSSESSED_TREES_MAX {
                    self.trees
                        .push((now.saturating_add(POSSESSED_TREE_RESPAWN_US), at));
                }
            }
            _ => {}
        }
        self.note_birth(None, &born);
        born
    }

    /// AnomalyTransform onThink: below the threshold of its stage the Anomaly leaves, and
    /// four sparks and its charged form come, all or none. `tiles` are
    /// the four sparks and charged form on this map.
    pub(in crate::gameplay_transport) fn transform_anomaly(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        anomaly: ExactActorRef,
        tiles: [MovementLocalPosition; 5],
    ) {
        let stage = if self.returned_anomaly == Some(anomaly) {
            self.anomaly_stage
        } else {
            0
        };
        let Some(&threshold) = SCRIPTS.anomaly_thresholds.get(stage) else {
            return;
        };
        if !runtime.contains_live_creature(anomaly)
            || runtime.native_summon_master(anomaly).is_some()
        {
            return;
        }
        let Ok(snapshot) = runtime.companion_snapshot(anomaly) else {
            return;
        };
        if snapshot.state.master.is_some()
            || i128::from(snapshot.health) * 100
                > i128::from(snapshot.state.policy.maximum_health) * threshold
        {
            return;
        }
        let spark = SCRIPTS.spark_of_destruction;
        let born = runtime.companion_policy(spark).and_then(|policy| {
            let spark_health = policy.maximum_health;
            let charged_health = runtime
                .companion_policy(SCRIPTS.charged_anomaly)?
                .maximum_health;
            let [a, b, c, d, center] = tiles;
            runtime.commit_quest_creature_wave(
                &[
                    (spark, spark_health, a),
                    (spark, spark_health, b),
                    (spark, spark_health, c),
                    (spark, spark_health, d),
                    (SCRIPTS.charged_anomaly, charged_health, center),
                ],
                Some(anomaly),
                false,
                || true,
            )
        });
        match born {
            Ok(born) => {
                self.note_birth(Some(anomaly), &born);
                self.anomaly_stage = stage + 1;
                self.returned_anomaly = None;
            }
            Err(error) => super::super::operator_event(&format!(
                "event=source_anomaly_transform_refused reason={error:?}"
            )),
        }
    }

    /// Run [`Self::transform_anomaly`] for the Anomalies which think in the qualified room.
    pub(in crate::gameplay_transport) fn think(
        &mut self,
        active: &crate::content::ActiveGeneration,
        runtime: &mut ChannelRuntimeV1,
        room: &crate::content::QualifiedNativeEntryRoom,
        occurrences: &[ThinkOccurrence],
    ) {
        for occurrence in occurrences {
            if !runtime.matches_live_creature_identity(occurrence.actor, SCRIPTS.anomaly.as_bytes())
            {
                continue;
            }
            let Some(context) = active.qualify_callback_source_context(
                room,
                runtime.content_pin(),
                PinnedActivitySourceRoom::CallbackAnomaly,
            ) else {
                return;
            };
            let mut tiles = [MovementLocalPosition {
                x: 0,
                y: 0,
                floor: 0,
            }; 5];
            for (tile, point) in tiles.iter_mut().zip(SCRIPTS.anomaly_transform_tiles) {
                let Some((x, y, floor)) = context.source_frame().physical_position(point) else {
                    return;
                };
                *tile = MovementLocalPosition { x, y, floor };
            }
            self.transform_anomaly(runtime, occurrence.actor, tiles);
        }
    }

    pub(in crate::gameplay_transport) fn next_due(&self) -> Option<u64> {
        self.trees.iter().map(|tree| tree.0).min()
    }

    /// Grow again the possessed trees which are due through `through`.
    pub(in crate::gameplay_transport) fn grow_due_trees(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        through: u64,
    ) {
        let mut grown = Vec::new();
        self.trees.retain(|&(due, at)| {
            if due > through {
                return true;
            }
            grown.extend(spawn(runtime, SCRIPTS.possessed_tree, at, |maximum| {
                maximum
            }));
            false
        });
        self.note_birth(None, &grown);
    }
}

/// A draw which is fixed for one death.
fn draw(
    runtime: &ChannelRuntimeV1,
    dead: ExactActorRef,
    purpose: &str,
    minimum: i64,
    maximum: i64,
) -> i64 {
    let digest = Sha256::new()
        .chain_update(runtime.content_pin().server_artifact_digest())
        .chain_update(format!("{dead:?}"))
        .chain_update(purpose)
        .finalize();
    let mut bytes = [0; 8];
    bytes.copy_from_slice(&digest[..8]);
    crate::spell::uniform_draw(u64::from_le_bytes(bytes), minimum, maximum)
}

/// BoneCapsule: Ragiaz on his tile goes to the dead capsule and heals 25000 to 35000.
fn move_and_heal_ragiaz(
    runtime: &mut ChannelRuntimeV1,
    dead: ExactActorRef,
    ragiaz_tile: MovementLocalPosition,
    to: MovementLocalPosition,
) {
    let ragiaz_key = SCRIPTS.ragiaz;
    let Ok(census) = runtime.source_registered_creature_census() else {
        return;
    };
    let Some((ragiaz, at)) = census.into_iter().find(|(actor, at)| {
        at.position() == ragiaz_tile
            && runtime.matches_live_creature_identity(*actor, ragiaz_key.as_bytes())
    }) else {
        return;
    };
    if let Err(error) = runtime
        .borrow_movement_position()
        .commit_creature_relocation(ragiaz, at, to)
    {
        super::super::operator_event(&format!(
            "event=source_bone_capsule_teleport_refused reason={error:?}"
        ));
    }
    let amount = u64::try_from(draw(
        runtime,
        dead,
        "capsule",
        SCRIPTS.capsule_heal[0],
        SCRIPTS.capsule_heal[1],
    ))
    .unwrap_or(0);
    let healed = runtime.companion_policy(ragiaz_key).and_then(|policy| {
        let maximum = u64::try_from(policy.maximum_health).unwrap_or(0);
        runtime.commit_source_creature_heal_batch(
            runtime.content_pin().server_artifact_digest(),
            &[(ragiaz, ragiaz_key.into(), maximum, amount)],
        )
    });
    if let Err(error) = healed {
        super::super::operator_event(&format!(
            "event=source_bone_capsule_heal_refused reason={error:?}"
        ));
    }
}

fn spawn(
    runtime: &mut ChannelRuntimeV1,
    creature: &str,
    at: MovementLocalPosition,
    health: impl FnOnce(i64) -> i64,
) -> Vec<ExactActorRef> {
    runtime
        .companion_policy(creature)
        .and_then(|policy| {
            runtime.commit_quest_creature_spawn(&[(creature, health(policy.maximum_health), at)])
        })
        .unwrap_or_else(|error| {
            super::super::operator_event(&format!(
                "event=source_death_script_birth_refused creature={creature} reason={error:?}"
            ));
            Vec::new()
        })
}

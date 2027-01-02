//! NPC-LOAD-1: the World Bundle's NPC placements become the Channel's NPC actors at boot
//! (NPC-PLACE-1 §7, NPC-BEHAVIOUR-0 §3.1).
//!
//! The format v4 NPC frame is read from the same verified bundle bytes the boot checks, bound
//! to the NPC catalogue the node loaded (`--npc-data-project`), and placed once, at Channel
//! start, through [`ChannelRuntimeV1::place_npcs`], the same carrier seam the NPC actors have
//! always used: one actor per placement in frame order. The world-clock owner reconciles
//! admitted day/night and weekday NPCs through the same fenced native placement APIs.
//!
//! §7 decides what an unloadable NPC does. A loaded catalogue whose digest is not the bundle's
//! `catalogue_sha256` refuses every World: the operator asked for NPCs and both inputs come from
//! one release. In a production World the bundle is also refused when no catalogue is loaded, or
//! when an NPC is held by the catalogue or not in it. Outside production those cases are logged:
//! a node started without `--npc-data-project` places no NPC, and an NPC the catalogue does not
//! admit is skipped by key.

use super::super::boot_report::Refusal;
use super::{BootError, event};
use crate::foundation::{
    ChannelRuntimeV1, MovementFacing, NpcPlacement, NpcPlacementError, NpcPlacementTable,
    NpcPlacements,
};
use crate::gameplay_transport::NpcTalkBook;
use crate::map::{facts::BundleFacts, overlay::TilePos};
use oteryn_gameplay_world_change::daily::DailyWorldChanges;
use oteryn_world_bundle::{bundle, npc};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

pub(super) type EventContactPresence = std::collections::BTreeMap<&'static str, bool>;

#[path = "bundle_npcs/conditional.rs"]
mod conditional;
mod day_night;
#[path = "bundle_npcs/event_contacts.rs"]
mod event_contacts;
mod seasonal;
pub(super) use seasonal::is_brutus_tile;
#[path = "bundle_npcs/weekday.rs"]
mod weekday;

/// W05c: NPCs that stand only by day or only by night. Donor
/// `data-global/scripts/world_changes/spawns_npc_by_time.lua:3-130` (zimbadev/crystalserver
/// @201189f8): a day NPC spawns at `LIGHT_STATE_SUNRISE` and leaves at `LIGHT_STATE_SUNSET`, a
/// night NPC the reverse (`onPeriodChange`, :134-174). Crystal's periods start at its world
/// minutes 360 and 1050 (`game.hpp:967-968`, `game.cpp:9061-9073`), the same instants as this
/// world clock's `SUNRISE_START` and `SUNSET_START`. Positions are the donor's `(x, y, z)`.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct BundleNpcsContent {
    #[serde(rename = "source")]
    _source: &'static str,
    spawns: [(&'static str, SpawnCell, TimedPeriod); TIMED_COUNT],
    viola: &'static str,
}
// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static TIMED: std::sync::LazyLock<BundleNpcsContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/npcs/timed-spawns.json"
    ))
    .expect("invalid bundle npcs content")
});
const TIMED_COUNT: usize = 21;
type TimedSpawn = (&'static str, (u16, u16, i8), TimedPeriod);
static TIMED_NPCS: std::sync::LazyLock<[TimedSpawn; TIMED_COUNT]> =
    std::sync::LazyLock::new(|| {
        TIMED
            .spawns
            .map(|(key, cell, period)| (key, cell.resolve(key), period))
    });

/// Resolves the timed cells, which reads the placement shards, before the node serves.
pub(super) fn preload_content() {
    std::sync::LazyLock::force(&TIMED_NPCS);
}

/// A schedule either names a unique authored floor or supplies its own event cell.
#[derive(serde::Deserialize, Clone, Copy)]
pub(super) enum SpawnCell {
    Placement(i8),
    Fixed(u16, u16, i8),
}
impl SpawnCell {
    // Ambiguous or missing embedded placement data is a build defect.
    #[allow(clippy::expect_used)]
    pub(super) fn resolve(self, key: &str) -> (u16, u16, i8) {
        let floor = match self {
            Self::Fixed(x, y, z) => return (x, y, z),
            Self::Placement(z) => z,
        };
        // Project only the cell and speaker from each world declaration.
        #[derive(serde::Deserialize)]
        struct Shard {
            records: Vec<Record>,
        }
        #[derive(serde::Deserialize)]
        struct Record {
            declaration: Declaration,
        }
        #[derive(serde::Deserialize)]
        struct Declaration {
            npc: String,
            cell: Cell,
        }
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Cell {
            x: u16,
            y: u16,
            floor: i8,
        }
        static CELLS: std::sync::LazyLock<Vec<Declaration>> = std::sync::LazyLock::new(|| {
            let mut cells: Vec<_> = [
                include_str!(
                    "../../../../../content/world/npc-placements/placements-00000-00055.json"
                ),
                include_str!(
                    "../../../../../content/world/npc-placements/placements-00500-00999.json"
                ),
                include_str!(
                    "../../../../../content/world/npc-placements/placements-01000-01203.json"
                ),
            ]
            .into_iter()
            .flat_map(|source| {
                serde_json::from_str::<Shard>(source)
                    .expect("invalid NPC placements")
                    .records
            })
            .map(|r| r.declaration)
            .collect();
            cells.sort_unstable_by(|a, b| a.npc.cmp(&b.npc));
            cells
        });
        let first = CELLS.partition_point(|d| d.npc.as_str() < key);
        let mut matches = CELLS[first..]
            .iter()
            .take_while(|d| d.npc == key)
            .filter(|d| d.cell.floor == floor);
        let cell = &matches
            .next()
            .expect("missing scheduled NPC placement")
            .cell;
        assert!(
            matches.next().is_none(),
            "ambiguous scheduled NPC placement"
        );
        (cell.x, cell.y, floor)
    }
}
#[test]
fn bundle_npcs_content_invariants() {
    assert_eq!(TIMED.spawns.len(), 21);
    assert!(
        TIMED
            .spawns
            .iter()
            .enumerate()
            .all(|(i, row)| !TIMED.spawns[..i].iter().any(|prior| prior.0 == row.0))
    );
    assert_eq!(TIMED_NPCS.len(), TIMED_COUNT);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
enum TimedPeriod {
    Day,
    Night,
}

/// Admitted day/night and source-qualified weekday NPCs kept on the map by the world clock.
#[derive(Debug)]
pub(super) struct TimedNpcSpawns {
    admitted: [bool; TIMED_COUNT],
    day_night: day_night::Transition,
    weekday: Option<weekday::WeekdayNpcSpawns>,
    seasonal: seasonal::SeasonalNpcSpawns,
    conditional: conditional::ConditionalNpcSpawns,
    event_contacts: event_contacts::EventContacts,
}

impl TimedNpcSpawns {
    pub(super) fn from_boot(boot: Option<&NpcBoot>) -> Self {
        let mut admitted = [false; TIMED_COUNT];
        if let Some(NpcBoot::Place { admitted: keys, .. }) = boot {
            for (index, (key, _, _)) in TIMED_NPCS.iter().enumerate() {
                admitted[index] = keys.contains(*key);
            }
        }
        Self {
            admitted,
            day_night: day_night::Transition::default(),
            weekday: weekday::WeekdayNpcSpawns::from_boot(boot),
            seasonal: seasonal::SeasonalNpcSpawns::default(),
            conditional: conditional::ConditionalNpcSpawns::default(),
            event_contacts: event_contacts::EventContacts::default(),
        }
    }

    pub(super) fn with_seasonal(
        mut self,
        boot: Option<&NpcBoot>,
        events: &[String],
        enterable: impl Fn(crate::map::overlay::TilePos) -> bool,
        bundle: Option<&crate::map::boot::BundleWorld>,
    ) -> Self {
        self.conditional = conditional::ConditionalNpcSpawns::admit(boot, &enterable, bundle);
        self.event_contacts = event_contacts::EventContacts::admit(boot, &enterable);
        self.seasonal = seasonal::SeasonalNpcSpawns::admit(boot, events, enterable);
        self
    }

    pub(super) fn with_calendar(mut self, calendar: Option<(u8, u8)>) -> Self {
        self.conditional.set_calendar(calendar);
        self
    }

    pub(super) async fn refresh_event_contacts(
        &mut self,
        root: &crate::durability::DurabilityRoot,
        world: crate::foundation::WorldId,
    ) -> Result<(), crate::durability::DurabilityError> {
        let active = Self::read_event_contacts(root, world, self.event_contact_events()).await?;
        self.set_event_contacts_active(&active);
        Ok(())
    }

    pub(super) fn event_contact_events(&self) -> BTreeSet<&'static str> {
        self.event_contacts.events()
    }

    pub(super) async fn read_event_contacts(
        root: &crate::durability::DurabilityRoot,
        world: crate::foundation::WorldId,
        events: BTreeSet<&'static str>,
    ) -> Result<EventContactPresence, crate::durability::DurabilityError> {
        let mut active = EventContactPresence::new();
        for event in events {
            active.insert(event, root.world_change_active(world, event).await?);
        }
        Ok(active)
    }

    pub(super) fn set_event_contacts_active(&mut self, active: &EventContactPresence) {
        self.event_contacts.set_active(active);
    }

    pub(super) fn set_brutus_present(&mut self, present: bool) {
        self.seasonal.set_brutus_present(present);
    }

    pub(super) fn is_empty(&self) -> bool {
        !self.admitted.iter().any(|admitted| *admitted)
            && self.weekday.is_none()
            && self.seasonal.is_empty()
            && self.conditional.is_empty()
            && self.event_contacts.is_empty()
    }

    pub(super) fn pending_arrival(&self, now: u64) -> Option<u64> {
        self.day_night.pending_arrival(now)
    }

    /// One world-clock step at `now_utc_ms` (boot and every world tick): the clock the
    /// transport's light uses (`snapshot.rs`), not a second one. `None` when the clock is
    /// unreadable; otherwise whether every admitted NPC is where its period puts it.
    pub(super) fn tick(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        now_utc_ms: u64,
    ) -> Option<Result<(), NpcPlacementError>> {
        self.tick_with_effects(runtime, now_utc_ms, None)
    }

    pub(super) fn tick_with_effects(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        now_utc_ms: u64,
        effects: Option<&BundleFacts>,
    ) -> Option<Result<(), NpcPlacementError>> {
        let minute = crate::world_clock::WorldClockSource::new(
            crate::world_clock::DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS,
        )
        .tibian_minute(now_utc_ms)?;
        let unix_ms = i64::try_from(now_utc_ms).ok()?;
        let daily = self.reconcile_at(runtime, minute, now_utc_ms, effects);
        let weekly = self
            .weekday
            .map_or(Ok(()), |weekday| weekday.tick(runtime, unix_ms));
        Some(daily.and(weekly).and(self.seasonal.tick(runtime)))
    }

    /// Removes the NPCs out of period, then places those in period that are missing. Each NPC
    /// is reconciled on its own: one that cannot move now (its cell occupied) keeps the rest
    /// going and is retried on the next tick; the first such error is returned.
    fn reconcile_at(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        tibian_minute: u32,
        now: u64,
        effects: Option<&BundleFacts>,
    ) -> Result<(), NpcPlacementError> {
        let day = oteryn_gameplay_world::world_clock::in_world_time(
            tibian_minute,
            oteryn_gameplay_world::world_clock::SUNRISE_START,
            oteryn_gameplay_world::world_clock::SUNSET_START,
        );
        if self.admitted.iter().any(|admitted| *admitted) {
            self.day_night.observe(day, now);
        }
        let wanted = |period: TimedPeriod| (period == TimedPeriod::Day) == day;
        let mut outcome = Ok(());
        let mut present = BTreeSet::new();
        for npc in runtime.visible_entities().npcs {
            let Some(key) = runtime.npc_key(npc.actor) else {
                continue;
            };
            if TIMED_NPCS
                .iter()
                .zip(self.admitted)
                .any(|((timed_key, _, period), admitted)| {
                    admitted && key == *timed_key && !wanted(*period)
                })
            {
                let removed = runtime.remove_dynamic_npc_actor(npc.actor);
                if removed.is_ok() {
                    self.day_night.departure(effects, npc.position);
                }
                outcome = outcome.and(removed);
            } else {
                present.insert(key.to_owned());
            }
        }
        if self.pending_arrival(now).is_none() {
            for (index, (key, (x, y, z), period)) in TIMED_NPCS.iter().enumerate() {
                if !self.admitted[index] || !wanted(*period) || present.contains(*key) {
                    continue;
                }
                let at = TilePos {
                    x: *x,
                    y: *y,
                    floor: -*z,
                };
                let placed = runtime.place_dynamic_npc(
                    key,
                    NpcPlacement {
                        floor: at.floor,
                        y: at.y,
                        x: at.x,
                        direction: MovementFacing::South,
                    },
                );
                if placed.is_ok() {
                    self.day_night.effect(effects, at);
                }
                outcome = outcome.and(placed.map(|_| ()));
            }
        }
        outcome
            .and(self.conditional.tick(runtime))
            .and(self.event_contacts.tick(runtime))
    }

    #[cfg(test)]
    fn reconcile(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        tibian_minute: u32,
    ) -> Result<(), NpcPlacementError> {
        let now = u64::from(tibian_minute) * crate::world_clock::TIBIAN_MINUTE_MS;
        self.reconcile_at(runtime, tibian_minute, now, None)
    }
}

/// The NPC frame of a verified bundle and the catalogue digest its compiler classified with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct BundleNpcs {
    table: NpcPlacementTable,
    catalogue_sha256: String,
}

/// The NPCs the loaded catalogue admits (in it and not held) and the catalogue's digest over
/// the same files the compiler hashed ([`npc::catalogue_sha256`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LoadedNpcCatalogue {
    admitted: BTreeSet<String>,
    catalogue_sha256: String,
    /// What the admitted NPCs say (NPC-CMD-1a).
    talk: Arc<NpcTalkBook>,
}

/// What the Channel does with the bundle's NPCs at start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum NpcBoot {
    /// Place the table; an NPC outside `admitted` refuses (production) or is skipped.
    Place {
        table: NpcPlacementTable,
        /// The bundle catalogue digest already matched by `bind`, retained for native boot.
        catalogue_sha256: String,
        admitted: BTreeSet<String>,
        production: bool,
        talk: Arc<NpcTalkBook>,
    },
    /// Outside production only: no NPC actor, for the logged reason.
    Skip {
        reason: &'static str,
        npcs: usize,
        placements: usize,
    },
}

impl NpcBoot {
    /// Whether the loaded catalogue admits `key` for a placement at Channel start.
    pub(super) fn admits(&self, key: &str) -> bool {
        matches!(self, Self::Place { admitted, .. } if admitted.contains(key))
    }

    fn placement_at(&self, key: &str, at: crate::map::overlay::TilePos) -> Option<NpcPlacement> {
        let Self::Place { table, .. } = self else {
            return None;
        };
        table
            .npcs
            .iter()
            .find(|npc| npc.key == key)?
            .placements
            .iter()
            .copied()
            .find(|p| (p.x, p.y, p.floor) == (at.x, at.y, at.floor))
    }
}

fn facing(direction: npc::Direction) -> MovementFacing {
    match direction {
        npc::Direction::North => MovementFacing::North,
        npc::Direction::East => MovementFacing::East,
        npc::Direction::South => MovementFacing::South,
        npc::Direction::West => MovementFacing::West,
    }
}

fn refused(error: oteryn_world_bundle::Error) -> BootError {
    BootError::WorldBundle(crate::map::boot::BootRefusal::Load(
        crate::map::LoadError::from(error),
    ))
}

/// The NPC frame of the bundle bytes, verified like every other part of the bundle (a reader
/// refusal refuses the World). The sectors are verified and dropped one at a time.
pub(super) fn read(data: &[u8]) -> Result<BundleNpcs, BootError> {
    let visited = bundle::visit(data, |_, _| Ok(())).map_err(refused)?;
    let table = NpcPlacementTable {
        npcs: visited
            .npcs
            .npcs
            .into_iter()
            .map(|entry| NpcPlacements {
                key: entry.key,
                placements: entry
                    .placements
                    .into_iter()
                    .map(|placement| NpcPlacement {
                        floor: placement.floor,
                        y: placement.y,
                        x: placement.x,
                        direction: facing(placement.direction),
                    })
                    .collect(),
            })
            .collect(),
    };
    Ok(BundleNpcs {
        table,
        catalogue_sha256: visited.manifest.npcs.catalogue_sha256,
    })
}

impl BundleNpcs {
    fn placements(&self) -> usize {
        self.table
            .npcs
            .iter()
            .map(|entry| entry.placements.len())
            .sum()
    }
}

impl LoadedNpcCatalogue {
    /// The admitted keys of the catalogue loaded from `project_root` and the digest of the
    /// content tree that holds it (the project root's parent, as the compiler hashes it).
    pub(super) fn from_catalogue(
        catalogue: &crate::content::NpcDataCatalogue,
        project_root: &Path,
    ) -> Result<Self, Refusal> {
        let model = catalogue.service_model_for_project().map_err(|error| {
            Refusal::content("NPC catalogue service model", format_args!("{error:?}"))
        })?;
        let content = project_root
            .parent()
            .ok_or(BootError::ContentActivation("NPC catalogue content root"))?;
        let catalogue_sha256 = npc::catalogue_sha256(content)
            .map_err(|error| Refusal::content("NPC catalogue digest", format_args!("{error:?}")))?;
        let programs = oteryn_gameplay_quests::quest::npc_rules::NpcRuleCatalog::runtime()
            .map_err(|error| Refusal::content("NPC quest programs", format_args!("{error:?}")))?;
        let authored_npcs = oteryn_gameplay_quests::quest::authored_bindings::native_dialogue_npcs(
        )
        .map_err(|error| {
            Refusal::content("authored NPC dialogue bindings", format_args!("{error:?}"))
        })?;
        let rewards = oteryn_gameplay_quests::quest::reward_callbacks::load().map_err(|error| {
            Refusal::content("native NPC reward catalogue", format_args!("{error:?}"))
        })?;
        let native_npcs = programs
            .programs()
            .iter()
            .flat_map(|program| program.document.rules.iter().map(|rule| rule.npc.as_str()))
            .chain(
                rewards
                    .iter()
                    .filter(|reward| reward.carried_item.is_none())
                    .map(|reward| reward.npc.as_str()),
            )
            .chain([TIMED.viola, crate::durability::world_event::vintage::GRUFFY])
            .chain(authored_npcs.iter().map(String::as_str))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let mut talk = NpcTalkBook::from_model_with_native_quests(&model, &native_npcs);
        talk.bind_source_voices(catalogue, &model, |text| {
            crate::chat::ChatText::parse(text)
                .ok()
                .map(|text| text.as_str().to_owned())
        })
        .map_err(|error| Refusal::content("NPC source voices", format_args!("{error:?}")))?;
        Ok(Self {
            admitted: model
                .npcs()
                .keys()
                .map(|reference| reference.key.clone())
                .collect(),
            catalogue_sha256,
            talk: Arc::new(talk),
        })
    }
}

/// §7: binds the bundle's NPC frame to the loaded catalogue. Any World refuses a catalogue whose
/// digest is not the bundle's; a production World also refuses a non-empty frame without one.
pub(super) fn bind(
    frame: BundleNpcs,
    catalogue: Option<&LoadedNpcCatalogue>,
    production: bool,
) -> Result<NpcBoot, BootError> {
    match catalogue {
        None if frame.table.npcs.is_empty() => Ok(NpcBoot::Skip {
            reason: "no_npcs",
            npcs: 0,
            placements: 0,
        }),
        None if production => Err(BootError::ContentActivation("NPC catalogue")),
        None => Ok(NpcBoot::Skip {
            reason: "no_catalogue",
            npcs: frame.table.npcs.len(),
            placements: frame.placements(),
        }),
        Some(loaded) if loaded.catalogue_sha256 != frame.catalogue_sha256 => {
            Err(BootError::NpcCatalogueMismatch {
                bundle: frame.catalogue_sha256,
                loaded: loaded.catalogue_sha256.clone(),
            })
        }
        Some(loaded) => Ok(NpcBoot::Place {
            table: frame.table,
            catalogue_sha256: frame.catalogue_sha256,
            admitted: loaded.admitted.clone(),
            production,
            talk: Arc::clone(&loaded.talk),
        }),
    }
}

/// The bundle's NPC boot for the node: `None` without a bundle World.
pub(super) fn prepare(
    frame: Option<BundleNpcs>,
    catalogue: Option<(&crate::content::NpcDataCatalogue, &Path)>,
    production: bool,
) -> Result<Option<NpcBoot>, Refusal> {
    let Some(frame) = frame else {
        return Ok(None);
    };
    let loaded = catalogue
        .map(|(catalogue, root)| LoadedNpcCatalogue::from_catalogue(catalogue, root))
        .transpose()?;
    Ok(Some(bind(frame, loaded.as_ref(), production)?))
}

/// The verified bundle catalogue digest retained by a successful NPC boot binding.
///
/// This is the NPC-LOAD-1 digest over the compiler's catalogue files. It does not establish
/// membership in an active Content generation or substitute for the World Project tree digest.
/// Skipped or absent NPC boot state carries no verified catalogue binding.
pub(super) fn catalogue_sha256(boot: Option<&NpcBoot>) -> Option<&str> {
    match boot {
        Some(NpcBoot::Place {
            catalogue_sha256, ..
        }) => Some(catalogue_sha256.as_str()),
        _ => None,
    }
}

/// The conversation book of the placed NPCs, for the gameplay listener.
pub(super) fn talk_book(boot: Option<&NpcBoot>) -> Option<Arc<NpcTalkBook>> {
    match boot {
        Some(NpcBoot::Place { talk, .. }) => Some(Arc::clone(talk)),
        _ => None,
    }
}

/// Places the bound NPCs on the Channel once, before its creatures, and logs the outcome.
/// Returns the number of NPC actors.
pub(super) fn place(
    runtime: &mut ChannelRuntimeV1,
    boot: Option<&NpcBoot>,
    daily: Option<&DailyWorldChanges>,
) -> Result<usize, BootError> {
    if let Some(catalogue_sha256) = catalogue_sha256(boot) {
        event(&format!(
            "event=npc_catalogue state=bound catalogue_sha256={catalogue_sha256}"
        ));
    }
    match boot {
        None => Ok(0),
        Some(NpcBoot::Skip {
            reason,
            npcs,
            placements,
        }) => {
            event(&format!(
                "event=npc_actors state=skipped reason={reason} npcs={npcs} placements={placements} actors=0"
            ));
            Ok(0)
        }
        Some(NpcBoot::Place {
            table,
            admitted,
            production,
            ..
        }) => {
            let mut table = table.clone();
            // The Christmas calendar owns when the compiled Messenger cells become actors.
            table.npcs.retain(|npc| {
                (npc.key != seasonal::SEASONAL.messenger && npc.key != seasonal::SEASONAL.casper)
                    || !admitted.contains(&npc.key)
            });
            if let Some(daily) = daily {
                table.npcs.retain_mut(|npc| {
                    !admitted.contains(&npc.key)
                        || super::daily_world_changes::retain_bundle_npc(daily, npc)
                });
            }
            table.npcs.retain(|npc| {
                !admitted.contains(&npc.key)
                    || !(conditional::seasonal_merchant(&npc.key)
                        || event_contacts::owns_presence(&npc.key))
            });
            let unix_ms = crate::world_clock::now_utc_ms()
                .and_then(|now| i64::try_from(now).ok())
                .unwrap_or_else(|| {
                    super::coded_event(
                        "event=npc_placement_clock_unavailable",
                        super::BootErrorKind::ClockSkew,
                    );
                    0
                });
            oteryn_gameplay_entities::rashid_schedule::rotate_placements(&mut table, unix_ms);
            let outcome = runtime
                .place_npcs(&table, |key| admitted.contains(key), *production)
                .map_err(|error| match error {
                    NpcPlacementError::NpcNotAdmitted(_) => {
                        BootError::ContentActivation("NPC not admitted by the NPC catalogue")
                    }
                    _ => BootError::Readiness("NPC actor placement"),
                })?;
            for key in &outcome.not_admitted {
                event(&format!(
                    "event=npc_actor_skipped reason=not_admitted npc_key={key}"
                ));
            }
            let placements: usize = table.npcs.iter().map(|entry| entry.placements.len()).sum();
            event(&format!(
                "event=npc_actors state=placed npcs={} placements={placements} actors={} not_admitted={}",
                table.npcs.len(),
                outcome.actors.len(),
                outcome.not_admitted.len(),
            ));
            Ok(outcome.actors.len())
        }
    }
}

#[cfg(test)]
#[path = "bundle_npcs/travel_origin_tests.rs"]
mod travel_origin_tests;

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic, reason = "test fixtures")]
pub(crate) mod tests {
    use super::*;
    use crate::foundation::{ChannelId, NodeId, WorldId};

    #[test]
    fn rapanaio_ferry_voices_speak_the_literal_destinations() -> Result<(), String> {
        use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};

        let content = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
        let catalogue = NpcDataCatalogue::load(
            content,
            std::ffi::OsStr::new("world"),
            npc_catalogue_preproduction_limits(),
        )
        .map_err(|error| error.to_string())?;
        let bound = super::LoadedNpcCatalogue::from_catalogue(&catalogue, &content.join("world"))
            .map_err(|error| error.to_string())?;
        for (key, text) in [
            ("oteryn:npc.rapanaio_boat", "Passage to Evil Isle."),
            ("oteryn:npc.rapanaio_isle_of_evil", "Passage to Kazordoon."),
        ] {
            let profile = bound
                .talk
                .source_voices()
                .get(key)
                .ok_or_else(|| format!("missing ambient passage announcement for {key}"))?;
            assert_eq!((profile.interval_ms, profile.chance_ppm), (15_000, 500_000));
            let [line] = profile.lines.as_slice() else {
                return Err(format!("expected exactly one source voice for {key}"));
            };
            assert_eq!(line.text, text);
            assert_eq!(line.mode, crate::content::ProjectV2SpeechMode::Say);
        }
        Ok(())
    }

    #[test]
    fn placed_merchants_with_literal_focus_expose_their_assigned_stock() -> Result<(), String> {
        use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};

        let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
        let catalogue = NpcDataCatalogue::load(
            content,
            std::ffi::OsStr::new("world"),
            npc_catalogue_preproduction_limits(),
        )
        .map_err(|error| error.to_string())?;
        let model = catalogue
            .service_model_for_project()
            .map_err(|error| error.to_string())?;
        let bound = LoadedNpcCatalogue::from_catalogue(&catalogue, &content.join("world"))
            .map_err(|error| error.to_string())?;
        let mut unavailable = Vec::new();
        for stem in [
            "ashtamor",
            "augustin",
            "avriel",
            "beatrice",
            "bertha",
            "dal_the_huntress_day",
            "dal_the_huntress_night",
            "eddy",
            "edvard",
            "feizuhl",
            "fiona",
            "fral_the_butcher_day",
            "fral_the_butcher_night",
            "hamish",
            "harog",
            "iwan",
            "jakahr",
            "jehan_the_baker_day",
            "jehan_the_baker_night",
            "jezzara",
            "lailene",
            "leonora",
            "luna",
            "mehkesh",
            "memech",
            "mirabell",
            "onfroi_night",
            "perod",
            "quero",
            "red_lilly",
            "richard",
            "rudolph",
            "scott",
            "talila",
            "timur",
            "tokel",
            "vera",
            "wes_the_blacksmith_day",
            "wes_the_blacksmith_night",
            "yoem",
            "zora",
        ] {
            let key = format!("oteryn:npc.{stem}");
            let (_, npc) = model
                .npcs()
                .iter()
                .find(|(reference, _)| reference.key == key)
                .ok_or_else(|| format!("missing source NPC {key}"))?;
            let stock: Vec<_> = npc
                .services
                .iter()
                .filter_map(|service| model.services().get(service))
                .flat_map(|service| &service.offers)
                .collect();
            assert!(!stock.is_empty(), "missing admitted stock for {key}");
            if !bound.talk.get(&key).is_some_and(|entry| {
                entry.matches_greeting("hi")
                    && stock.iter().all(|offer| entry.offers().contains(offer))
            }) {
                unavailable.push(stem);
            }
        }
        assert!(
            unavailable.is_empty(),
            "unreachable merchant stock: {unavailable:?}"
        );
        Ok(())
    }

    #[test]
    fn arito_opens_his_tavern_and_binds_the_nomad_task() -> Result<(), String> {
        use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
        use oteryn_gameplay_npc::quest_greetings;
        use oteryn_gameplay_quests::quest::reward_callbacks;

        let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
        let catalogue = NpcDataCatalogue::load(
            content,
            std::ffi::OsStr::new("world"),
            npc_catalogue_preproduction_limits(),
        )
        .map_err(|error| error.to_string())?;
        let bound = LoadedNpcCatalogue::from_catalogue(&catalogue, &content.join("world"))
            .map_err(|error| error.to_string())?;
        let arito = "oteryn:npc.arito";
        let entry = bound.talk.get(arito).ok_or("Arito must open his tavern")?;
        assert!(entry.matches_greeting("hi"));
        let model = catalogue
            .service_model_for_project()
            .map_err(|error| error.to_string())?;
        let (_, merchant) = model
            .npcs()
            .iter()
            .find(|(key, _)| key.key == arito)
            .ok_or("Arito's catalogue record")?;
        let assigned: Vec<_> = merchant
            .services
            .iter()
            .filter_map(|key| model.services().get(key))
            .flat_map(|service| &service.offers)
            .cloned()
            .collect();
        // Six ordinary goods and four separately admitted mug variants.
        assert_eq!(assigned.len(), 10);
        assert_eq!(entry.offers(), assigned);
        let stage = "oteryn:quest-progress/quest/u8_1/tibia_tales/aritos_task";
        let tracks = std::collections::BTreeMap::from([(stage.into(), 2)]);
        assert_eq!(
            quest_greetings::select(arito, Some(&tracks)),
            Some("Thank god you are back!! Did you find....err...what we were talking about??")
        );
        let quests = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state(
            catalogue.project_revision(),
        )
        .map_err(|error| format!("{error:?}"))?;
        let callbacks = reward_callbacks::resolved_callbacks(quests.catalogue())?;
        let accept = callbacks
            .iter()
            .find(|row| row.npc == arito && row.key.ends_with("/accept"))
            .ok_or("missing native Arito acceptance")?;
        assert!(
            accept
                .inventory
                .iter()
                .any(|rule| rule.item == "oteryn:item.tibia.i7533" && rule.minimum == 1)
        );
        assert!(accept.storage.iter().any(|rule| rule.track == stage
            && rule.minimum == 0
            && rule.maximum == 0
            && rule.set == 1));
        let report = callbacks
            .iter()
            .find(|row| row.npc == arito && row.key.ends_with("/acquitted"))
            .ok_or("missing native Arito report")?;
        for callback in [accept, report] {
            assert!(quests.catalogue().transition(&callback.key).is_some());
        }
        assert!(report.storage.iter().any(|rule| rule.track == stage
            && rule.minimum == 2
            && rule.maximum == 2
            && rule.set == 3));
        let reward = report.give.as_ref().ok_or("Arito's platinum reward")?;
        assert_eq!(
            (reward.item.as_str(), reward.count),
            ("oteryn:item.tibia.i3035", 50)
        );
        Ok(())
    }

    #[test]
    fn donor_walk_profiles_have_native_speed_and_terrain_facts() -> Result<(), String> {
        use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};

        let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
        let catalogue = NpcDataCatalogue::load(
            content,
            std::ffi::OsStr::new("world"),
            npc_catalogue_preproduction_limits(),
        )
        .map_err(|error| error.to_string())?;
        let bound = LoadedNpcCatalogue::from_catalogue(&catalogue, &content.join("world"))
            .map_err(|error| error.to_string())?;
        let walks = bound.talk.source_walks().ok_or("bound NPC walking book")?;
        for (stem, interval_ms, radius_tiles) in [
            ("atui", 2000, 2),
            ("brom", 2000, 2),
            ("brutus", 2000, 2),
            ("ellipses", 1500, 2),
            ("eustacios_spy_rat", 2000, 1),
            ("gunther", 2000, 2),
            ("harlow", 2000, 2),
            ("ra_clette", 2000, 2),
            ("roughington", 2000, 2),
            ("shadowpunch", 2000, 2),
            ("sniff", 2000, 2),
            ("victor", 2000, 2),
        ] {
            let key = format!("oteryn:npc.{stem}");
            let profile = walks
                .profile(&key)
                .ok_or_else(|| format!("missing walk profile for {key}"))?;
            assert_eq!(
                (
                    profile.interval_ms,
                    profile.radius_tiles,
                    profile.base_speed
                ),
                (interval_ms, radius_tiles, 55),
                "{key}"
            );
            assert!(
                walks.terrain_qualified(&key),
                "no terrain facts bound for {key}"
            );
        }
        Ok(())
    }

    const SMITH: &str = "oteryn:npc.smith";
    const TRADER: &str = "oteryn:npc.trader";

    fn digest(seed: &str) -> String {
        npc::catalogue_digest(&[("npcs/definitions/seed.json", seed.as_bytes())])
    }

    fn timed_keys(runtime: &ChannelRuntimeV1) -> Vec<&str> {
        let mut keys: Vec<_> = runtime
            .visible_entities()
            .npcs
            .iter()
            .filter_map(|npc| runtime.npc_key(npc.actor))
            .collect();
        keys.sort_unstable();
        keys
    }

    /// A one-floor synthetic bundle (native floor -7, legacy `z` 7) of walkable grass on row
    /// 0, x 1..=7, carrying `npcs` and compiled against the catalogue digest `catalogue`.
    fn bundle_with_npcs(npcs: &npc::Table, catalogue: &str) -> Vec<u8> {
        use oteryn_world_bundle_compiler::bundle::{
            self, BuildClass, Extent, Family, Identity, Manifest, NpcCounts, PaletteEntry, Sector,
            Terrain, TerrainKind,
        };
        use oteryn_world_bundle_compiler::sector::{Attrs, Item, Tile};
        let manifest = Manifest {
            subareas: Default::default(),
            format: bundle::FORMAT.into(),
            min_reader_version: bundle::VERSION,
            projection_class: "server".into(),
            compiler_version: "engineering".into(),
            build_class: BuildClass::Production,
            identity: Identity {
                project_format_version: "OTERYN_WORLD_PROJECT/v2".into(),
                world_schema_version: "world-schema-1".into(),
                content_revision: "rev-1".into(),
                ..Identity::default()
            },
            world: Extent {
                min_x: 0,
                min_y: 0,
                max_x: 32,
                max_y: 32,
                floors: vec![-7],
            },
            palette: vec![PaletteEntry {
                key: "terrain:grass".into(),
                family: Family::Terrain,
                id: 0,
                terrain: Some(Terrain {
                    kind: TerrainKind::Ground,
                    walkable: Some(true),
                    ground_speed: Some(150),
                    blocks_projectile: None,
                }),
            }],
            draft_areas: Vec::new(),
            skipped_provisional_keys: Vec::new(),
            dropped_teleports: Vec::new(),
            spawns: Default::default(),
            npcs: NpcCounts {
                npcs: u32::try_from(npcs.npcs.len()).expect("npcs"),
                placements: u32::try_from(npcs.placement_count()).expect("placements"),
                catalogue_sha256: catalogue.to_owned(),
                ..NpcCounts::default()
            },
        };
        let sector = Sector {
            floor: -7,
            sx: 0,
            sy: 0,
            tiles: (1..=7)
                .map(|x| Tile {
                    x,
                    y: 0,
                    flags: 0,
                    house: 0,
                    zones: Vec::new(),
                    items: vec![Item {
                        palette: 0,
                        depth: 0,
                        attrs: Attrs::default(),
                    }],
                })
                .collect(),
        };
        bundle::write_with_npcs(&manifest, &[sector], &Default::default(), npcs)
            .expect("written bundle")
    }

    fn two_npcs() -> npc::Table {
        let at = |x, direction| npc::Placement {
            floor: -7,
            x,
            y: 0,
            direction,
        };
        npc::Table {
            npcs: vec![
                npc::Npc {
                    key: SMITH.into(),
                    placements: vec![at(2, npc::Direction::South)],
                },
                npc::Npc {
                    key: TRADER.into(),
                    placements: vec![at(5, npc::Direction::West)],
                },
            ],
        }
    }

    fn loaded(admitted: &[&str], catalogue: &str) -> LoadedNpcCatalogue {
        LoadedNpcCatalogue {
            admitted: admitted.iter().map(|key| (*key).to_owned()).collect(),
            catalogue_sha256: catalogue.to_owned(),
            talk: Arc::default(),
        }
    }

    fn channel_runtime() -> ChannelRuntimeV1 {
        channel_runtime_with(8)
    }

    pub(super) fn channel_runtime_with(capacity: usize) -> ChannelRuntimeV1 {
        let world = WorldId::decode(&[1, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1])
            .expect("world");
        let channel = ChannelId::decode(&[1, 0, 0, 0, 0, 2, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2])
            .expect("channel");
        let node =
            NodeId::decode(&[1, 0, 0, 0, 0, 3, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 3]).expect("node");
        ChannelRuntimeV1::from_committed_assignment(
            world,
            channel,
            node,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            capacity,
            oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin::test(world),
        )
        .expect("runtime")
    }

    /// NPC-LOAD-1: a synthetic bundle with two NPCs boots two NPC actors bound to the Channel's
    /// own scope, in frame order, on the bundle's cells, and the join snapshot sees both.
    #[test]
    fn a_bundle_with_two_npcs_boots_two_npc_actors_bound_to_the_channel_scope() -> Result<(), String>
    {
        let catalogue = digest("v1");
        let frame = read(&bundle_with_npcs(&two_npcs(), &catalogue)).expect("frame");
        let boot = bind(frame, Some(&loaded(&[SMITH, TRADER], &catalogue)), true).expect("bind");
        assert_eq!(catalogue_sha256(Some(&boot)), Some(catalogue.as_str()));
        let mut runtime = channel_runtime();
        assert_eq!(place(&mut runtime, Some(&boot), None).expect("placed"), 2);
        assert_eq!(catalogue_sha256(Some(&boot)), Some(catalogue.as_str()));
        let binding = runtime.binding();
        // W02: the scoped binding now returns Option; this fixture still requires Channel.
        let channel = binding.channel_id().ok_or("pinned Channel NPC fixture")?;
        let visible = runtime.visible_entities();
        assert_eq!(visible.npcs.len(), 2);
        let keys: Vec<_> = visible
            .npcs
            .iter()
            .map(|entry| {
                assert_eq!(entry.actor.world_id(), binding.world_id());
                assert_eq!(entry.actor.channel_id(), Some(channel));
                assert_eq!(entry.actor.scope_generation(), binding.scope_generation());
                (
                    runtime.npc_key(entry.actor).expect("npc key").to_owned(),
                    (entry.position.x, entry.position.y, entry.position.floor),
                )
            })
            .collect();
        assert_eq!(
            keys,
            [
                (SMITH.to_owned(), (2, 0, 7)),
                (TRADER.to_owned(), (5, 0, 7))
            ]
        );
        assert!(visible.creatures.is_empty());
        // Placement runs once, at Channel start.
        assert!(matches!(
            place(&mut runtime, Some(&boot), None),
            Err(BootError::Readiness("NPC actor placement"))
        ));
        Ok(())
    }

    fn repository_npc_boot(x: u16, y: u16) -> Result<Option<NpcBoot>, Box<dyn std::error::Error>> {
        use crate::content::{
            NpcDataCatalogue, capture_world_project, npc_catalogue_preproduction_limits,
        };
        use oteryn_world_bundle_compiler::{compile, project, source};
        use std::ffi::OsStr;

        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
        let project = source::project_regions(root, &[(x / 256, y / 256)])?;
        let (registry, palette) = source::registry(root, &project)?;
        let identity = serde_json::from_slice(&source::read(
            &root.join("content/world/pins/oteryn.identity.json"),
        )?)?;
        let compiled = compile::compile(
            &compile::Input {
                regions: &project.regions,
                palette: &palette,
                identity,
                world: source::world_extent(root)?,
                build_class: bundle::BuildClass::NonProduction,
                draft_areas: project::draft_areas(&project.index)?,
                families: &project.families,
            },
            &registry,
        )?;
        let content = root.join("content");
        let limits = npc_catalogue_preproduction_limits();
        let snapshot = capture_world_project(&content, OsStr::new("world"), limits)?;
        let catalogue = NpcDataCatalogue::from_project(snapshot, limits.project)?;
        let frame = read(&compiled.bytes).map_err(|error| error.to_string())?;
        Ok(prepare(
            Some(frame),
            Some((&catalogue, &content.join("world"))),
            false,
        )
        .map_err(|error| error.to_string())?)
    }

    #[test]
    fn chip_is_absent_at_bundle_boot_when_lumberjack_is_inactive()
    -> Result<(), Box<dyn std::error::Error>> {
        let chip = "oteryn:npc.chip";
        let boot = repository_npc_boot(32418, 31702)?;
        let Some(NpcBoot::Place { table, .. }) = boot.as_ref() else {
            return Err("repository NPC bundle did not bind".into());
        };
        assert!(table.npcs.iter().any(|npc| {
            npc.key == chip
                && npc
                    .placements
                    .iter()
                    .any(|p| (p.x, p.y, p.floor) == (32418, 31702, -7))
        }));
        let mut runtime = channel_runtime_with(128);
        let mut contacts = event_contacts::EventContacts::admit(boot.as_ref(), |_| true);
        assert!(
            !contacts.is_empty(),
            "Chip's event contact must be admitted"
        );
        place(&mut runtime, boot.as_ref(), None).map_err(|error| error.to_string())?;
        contacts
            .tick(&mut runtime)
            .map_err(|error| format!("{error:?}"))?;
        assert!(!timed_keys(&runtime).contains(&chip));
        Ok(())
    }

    #[test]
    fn rottin_wood_boots_from_repository_npc_placement() -> Result<(), Box<dyn std::error::Error>> {
        assert_repository_npc_boots("oteryn:npc.rottin_wood", (32_652, 32_201, 7))
    }

    #[test]
    fn dorian_boots_on_global_floor_eight() -> Result<(), Box<dyn std::error::Error>> {
        assert_repository_npc_boots("oteryn:npc.dorian", (32_318, 32_209, 8))
    }

    fn assert_repository_npc_boots(
        key: &str,
        (x, y, floor): (u16, u16, i16),
    ) -> Result<(), Box<dyn std::error::Error>> {
        let boot = repository_npc_boot(x, y)?;
        let mut runtime = channel_runtime_with(128);
        place(&mut runtime, boot.as_ref(), None).map_err(|error| error.to_string())?;
        let visible = runtime.visible_entities();
        let positions: Vec<_> = visible
            .npcs
            .iter()
            .filter(|entry| runtime.npc_key(entry.actor) == Some(key))
            .map(|entry| (entry.position.x, entry.position.y, entry.position.floor))
            .collect();
        assert_eq!(positions, [(i32::from(x), i32::from(y), floor)]);
        Ok(())
    }

    pub(crate) fn place_rashid_for_clock_test(
        mut placements: Vec<NpcPlacement>,
    ) -> Result<crate::foundation::MovementLocalPosition, String> {
        use oteryn_gameplay_entities::rashid_schedule::RASHID_NPC_KEY;
        placements.sort_unstable_by_key(|at| (at.floor, at.y, at.x));
        let mut boot = timed_boot(&[RASHID_NPC_KEY]);
        let NpcBoot::Place { table, .. } = &mut boot else {
            return Err("Rashid boot fixture has no placements".into());
        };
        table.npcs.push(NpcPlacements {
            key: RASHID_NPC_KEY.into(),
            placements,
        });
        let mut runtime = channel_runtime();
        assert_eq!(
            place(&mut runtime, Some(&boot), None).map_err(|err| err.to_string())?,
            1
        );
        let visible = runtime.visible_entities();
        let npc = visible.npcs.first().ok_or("placed Rashid")?;
        assert_eq!(runtime.npc_key(npc.actor), Some(RASHID_NPC_KEY));
        Ok(npc.position)
    }

    #[test]
    fn conditional_rows_still_require_catalogue_admission() {
        for key in [
            "oteryn:npc.stan",
            "oteryn:npc.valentina",
            "oteryn:npc.chip",
            "oteryn:npc.rascalio",
        ] {
            let mut boot = timed_boot(&[]);
            if let NpcBoot::Place { table, .. } = &mut boot {
                table.npcs.push(NpcPlacements {
                    key: key.into(),
                    placements: vec![NpcPlacement {
                        x: 1,
                        y: 1,
                        floor: -7,
                        direction: MovementFacing::North,
                    }],
                });
            }
            assert!(matches!(
                place(&mut channel_runtime(), Some(&boot), None),
                Err(BootError::ContentActivation(
                    "NPC not admitted by the NPC catalogue"
                ))
            ));
        }
    }

    fn timed_boot(keys: &[&str]) -> NpcBoot {
        NpcBoot::Place {
            table: NpcPlacementTable::default(),
            catalogue_sha256: digest("v1"),
            admitted: keys.iter().map(|key| (*key).to_owned()).collect(),
            production: true,
            talk: Arc::new(NpcTalkBook::default()),
        }
    }

    #[test]
    fn christmas_messengers_share_the_season_with_santa_on_distinct_cells() {
        let messenger = "oteryn:npc.messenger_of_santa";
        let santa = "oteryn:npc.santa_claus";
        let mut boot = timed_boot(&[messenger, santa]);
        let NpcBoot::Place { table, .. } = &mut boot else {
            unreachable!("timed boot has a placement table");
        };
        table.npcs.push(NpcPlacements {
            key: messenger.into(),
            placements: [
                (32654, 31665, -8),
                (32308, 31837, -8),
                (32641, 31892, -9),
                (32356, 32210, -7),
                (32916, 32070, -9),
            ]
            .into_iter()
            .map(|(x, y, floor)| NpcPlacement {
                x,
                y,
                floor,
                direction: MovementFacing::South,
            })
            .collect(),
        });
        let mut runtime = channel_runtime_with(32);
        assert_eq!(
            place(&mut runtime, Some(&boot), None).expect("static boot"),
            0
        );

        let mut closed = seasonal::SeasonalNpcSpawns::admit(Some(&boot), &[], |_| true);
        closed.tick(&mut runtime).expect("out of season");
        assert!(runtime.visible_entities().npcs.is_empty());

        let christmas = ["christmas".into()];
        let mut active = seasonal::SeasonalNpcSpawns::admit(Some(&boot), &christmas, |at| {
            (at.x, at.y, at.floor) != (32654, 31665, -8)
        });
        active.tick(&mut runtime).expect("seasonal placements");
        active.tick(&mut runtime).expect("idempotent retry");
        let positions: BTreeSet<_> = runtime
            .visible_entities()
            .npcs
            .into_iter()
            .filter(|npc| runtime.npc_key(npc.actor) == Some(messenger))
            .map(|npc| (npc.position.x, npc.position.y, npc.position.floor))
            .collect();
        assert_eq!(
            positions,
            BTreeSet::from([
                (32308, 31837, 8),
                (32641, 31892, 9),
                (32356, 32210, 7),
                (32916, 32070, 9),
            ])
        );
        assert_eq!(runtime.visible_entities().npcs.len(), 19);
    }

    #[test]
    fn lumberjack_contact_requires_the_admitted_chip_and_source_tile() {
        let boot = timed_boot(&["oteryn:npc.chip"]);
        let checked = std::cell::Cell::new(None);
        let contacts = event_contacts::EventContacts::admit(Some(&boot), |tile| {
            checked.set(Some(tile));
            true
        });
        assert!(!contacts.is_empty());
        assert_eq!(
            checked.get(),
            Some(crate::map::overlay::TilePos {
                x: 32418,
                y: 31702,
                floor: -7
            })
        );
        assert!(event_contacts::EventContacts::admit(Some(&boot), |_| false).is_empty());
        assert!(event_contacts::EventContacts::admit(None, |_| true).is_empty());
    }

    #[test]
    fn seasonal_shops_use_the_reset_calendar_and_donor_anchors() {
        let stan = "oteryn:npc.stan";
        let valentina = "oteryn:npc.valentina";
        let mut boot = timed_boot(&[stan, valentina]);
        if let NpcBoot::Place { table, .. } = &mut boot {
            table.npcs = vec![NpcPlacements {
                key: stan.into(),
                placements: vec![NpcPlacement {
                    x: 32944,
                    y: 32110,
                    floor: -6,
                    direction: MovementFacing::South,
                }],
            }];
        }
        for (month, day, expected) in [
            (1, 31, &[][..]),
            (2, 1, &[(stan, 32944, 32110, 6)][..]),
            (
                2,
                14,
                &[(stan, 32944, 32110, 6), (valentina, 32271, 32052, 7)][..],
            ),
            (2, 15, &[(stan, 32944, 32110, 6)][..]),
            (3, 1, &[][..]),
        ] {
            let mut runtime = channel_runtime_with(8);
            place(&mut runtime, Some(&boot), None).expect("load bundle placements");
            assert!(runtime.visible_entities().npcs.is_empty());
            let mut timed = TimedNpcSpawns::from_boot(Some(&boot))
                .with_seasonal(Some(&boot), &[], |_| true, None)
                .with_calendar(Some((month, day)));
            timed.reconcile(&mut runtime, 720).expect("first placement");
            timed.reconcile(&mut runtime, 0).expect("idempotent retry");
            let mut actual = runtime
                .visible_entities()
                .npcs
                .into_iter()
                .map(|npc| {
                    assert_eq!(
                        runtime
                            .read_movement_actor_position(npc.actor)
                            .expect("seasonal NPC")
                            .facing(),
                        Some(MovementFacing::North)
                    );
                    (
                        runtime.npc_key(npc.actor).expect("source actor"),
                        npc.position.x,
                        npc.position.y,
                        npc.position.floor,
                    )
                })
                .collect::<Vec<_>>();
            actual.sort_unstable();
            assert_eq!(actual, expected, "calendar date {month}/{day}");
        }
    }

    #[test]
    fn w05d_santa_placements_require_active_calendar_catalogue_and_real_tiles() {
        let santa = "oteryn:npc.santa_claus";
        let boot = timed_boot(&[santa]);
        let mut runtime = channel_runtime_with(32);
        assert!(seasonal::SeasonalNpcSpawns::admit(Some(&boot), &[], |_| true).is_empty());
        assert!(
            seasonal::SeasonalNpcSpawns::admit(None, &["christmas".into()], |_| true).is_empty()
        );
        assert!(
            seasonal::SeasonalNpcSpawns::admit(Some(&boot), &["christmas".into()], |_| false)
                .is_empty()
        );
        let mut seasonal =
            seasonal::SeasonalNpcSpawns::admit(Some(&boot), &["christmas".into()], |_| true);
        seasonal.tick(&mut runtime).expect("source placements");
        seasonal.tick(&mut runtime).expect("idempotent retry");
        assert_eq!(runtime.visible_entities().npcs.len(), 15);
        let evidence: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../docs/reference/content-prep/season-20261107/seasonal-calendar-source.json"
        )))
        .expect("retained structured placement evidence");
        let santa_source = evidence["records"]
            .as_array()
            .expect("source records")
            .iter()
            .find(|record| record["title"] == "Santa Claus")
            .expect("pinned Santa source");
        let expected: BTreeSet<_> = santa_source["placements"]
            .as_array()
            .expect("source placements")
            .iter()
            .map(|row| {
                (
                    i32::try_from(row["x"].as_i64().expect("source x")).expect("coordinate"),
                    i32::try_from(row["y"].as_i64().expect("source y")).expect("coordinate"),
                    i16::try_from(row["z"].as_i64().expect("source floor")).expect("floor"),
                )
            })
            .collect();
        let actual: BTreeSet<_> = runtime
            .visible_entities()
            .npcs
            .into_iter()
            .map(|npc| (npc.position.x, npc.position.y, npc.position.floor))
            .collect();
        assert_eq!(
            actual, expected,
            "all native actors must use retained source coordinates"
        );

        // The normal NPC movement owner may move Santa off the source cell;
        // reconciliation must retain the exact live actor rather than clone it.
        let santa = runtime.visible_entities().npcs[0].actor;
        let before = runtime
            .borrow_movement_position()
            .read(santa)
            .expect("placed actor");
        let mut moved = before.position();
        moved.x += 1;
        runtime
            .borrow_movement_position()
            .commit_cardinal(before, moved)
            .expect("Santa wanders");
        seasonal
            .tick(&mut runtime)
            .expect("retains wandering actor");
        assert_eq!(runtime.visible_entities().npcs.len(), 15);
        assert_eq!(
            runtime
                .borrow_movement_position()
                .read(santa)
                .expect("same actor")
                .position(),
            moved
        );
    }

    #[test]
    fn w05d_cake_bakers_use_all_five_source_positions_and_retry_without_duplicates() {
        let keys = [
            "oteryn:npc.benny_the_baker",
            "oteryn:npc.biff_the_baker",
            "oteryn:npc.brian_the_baker",
            "oteryn:npc.balduin_the_baker",
            "oteryn:npc.billy_the_baker",
        ];
        let boot = timed_boot(&keys);
        let mut runtime = channel_runtime_with(16);
        let mut seasonal =
            seasonal::SeasonalNpcSpawns::admit(Some(&boot), &["piece_of_cake".into()], |_| true);
        seasonal.tick(&mut runtime).expect("five source bakers");
        seasonal
            .tick(&mut runtime)
            .expect("idempotent reconciliation");
        let visible = runtime.visible_entities();
        assert_eq!(visible.npcs.len(), 5);
        for key in keys {
            assert_eq!(
                visible
                    .npcs
                    .iter()
                    .filter(|npc| runtime.npc_key(npc.actor) == Some(key))
                    .count(),
                1
            );
        }
    }

    #[test]
    fn w05d_brutus_follows_saved_projection_independently_of_calendar_and_actor_wandering() {
        let key = "oteryn:npc.brutus_the_baker";
        let boot = timed_boot(&[key]);
        let mut runtime = channel_runtime_with(8);
        let mut seasonal = seasonal::SeasonalNpcSpawns::admit(Some(&boot), &[], |_| true);
        assert!(
            !seasonal.is_empty(),
            "inactive eligible Brutus must keep projection refresh alive"
        );
        seasonal.tick(&mut runtime).expect("initially absent");
        assert!(runtime.visible_entities().npcs.is_empty());
        seasonal.set_brutus_present(true);
        seasonal
            .tick(&mut runtime)
            .expect("committed next-save flag");
        let visible = runtime.visible_entities();
        let npc = &visible.npcs[0];
        assert_eq!(
            (npc.position.x, npc.position.y, npc.position.floor),
            (33303, 32064, 7)
        );
        let before = runtime
            .borrow_movement_position()
            .read(npc.actor)
            .expect("current Brutus");
        let mut moved = before.position();
        moved.x += 1;
        runtime
            .borrow_movement_position()
            .commit_cardinal(before, moved)
            .expect("native wandering");
        seasonal.tick(&mut runtime).expect("retains exact actor");
        assert_eq!(runtime.visible_entities().npcs.len(), 1);
        seasonal.set_brutus_present(false);
        seasonal.tick(&mut runtime).expect("source cleanup");
        assert!(runtime.visible_entities().npcs.is_empty());
        seasonal.tick(&mut runtime).expect("idempotent cleanup");
        // Reallocation may reuse its carrier slot: a historical actor reference
        // must never remove the successor when an old cleanup retries.
        seasonal.set_brutus_present(true);
        seasonal.tick(&mut runtime).expect("new occurrence");
        let successor = runtime.visible_entities().npcs[0].actor;
        assert_ne!(npc.actor, successor);
        runtime
            .remove_dynamic_npc_actor(npc.actor)
            .expect("stale no-op");
        assert_eq!(runtime.npc_key(successor), Some(key));
    }

    #[test]
    fn w05d_brutus_force_placement_retains_existing_actor_on_exact_source_tile() {
        let boot = timed_boot(&["oteryn:npc.brutus_the_baker"]);
        let mut runtime = channel_runtime_with(8);
        let blocker = runtime
            .place_dynamic_npc(
                "oteryn:npc.obstruction",
                NpcPlacement {
                    x: 33303,
                    y: 32064,
                    floor: -7,
                    direction: MovementFacing::South,
                },
            )
            .expect("existing actor");
        let mut seasonal = seasonal::SeasonalNpcSpawns::admit(Some(&boot), &[], |_| true);
        seasonal.set_brutus_present(true);
        seasonal
            .tick(&mut runtime)
            .expect("source force flag permits overlap");
        assert_eq!(runtime.visible_entities().npcs.len(), 2);
        seasonal.set_brutus_present(false);
        seasonal
            .tick(&mut runtime)
            .expect("remove exact Brutus only");
        assert_eq!(runtime.visible_entities().npcs.len(), 1);
        assert_eq!(runtime.npc_key(blocker), Some("oteryn:npc.obstruction"));
    }

    /// The UTC instant of world minute `minute` on the production world clock.
    fn at_minute(minute: u64) -> u64 {
        let now = minute * crate::world_clock::TIBIAN_MINUTE_MS;
        let clock = crate::world_clock::WorldClockSource::new(
            crate::world_clock::DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS,
        );
        assert_eq!(clock.tibian_minute(now), u32::try_from(minute % 1_440).ok());
        now
    }

    fn period_keys(period: TimedPeriod) -> Vec<&'static str> {
        let mut keys: Vec<_> = TIMED_NPCS
            .iter()
            .filter(|(_, _, of)| *of == period)
            .map(|(key, _, _)| *key)
            .collect();
        keys.sort_unstable();
        keys
    }

    #[test]
    fn world_time_tick_swaps_day_and_night_npcs_at_sunrise_and_sunset() {
        let keys: Vec<&str> = TIMED_NPCS.iter().map(|(key, _, _)| *key).collect();
        let mut timed = TimedNpcSpawns::from_boot(Some(&timed_boot(&keys)));
        let mut runtime = channel_runtime_with(32);
        let (day, night) = (
            period_keys(TimedPeriod::Day),
            period_keys(TimedPeriod::Night),
        );
        assert_eq!((day.len(), night.len()), (9, 12));
        let delay = day_night::ARRIVAL_DELAY_MS;
        for (now, expected) in [
            (at_minute(359), night.as_slice()),
            (at_minute(360), &[]),
            (at_minute(360) + delay, &day),
            (at_minute(1_049), &day),
            (at_minute(1_050), &[]),
            (at_minute(1_050) + delay, &night),
            (at_minute(1_439), &night),
            (at_minute(1_440 + 360), &[]),
            (at_minute(1_440 + 360) + delay, &day),
        ] {
            timed
                .tick(&mut runtime, now)
                .expect("clock")
                .expect("reconciled");
            assert_eq!(timed_keys(&runtime), expected, "world tick at {now}");
        }
        // Talila (night) and Valindara (day) share one cell: the swap frees it first.
        let valindara = runtime
            .visible_entities()
            .npcs
            .iter()
            .find(|npc| runtime.npc_key(npc.actor) == Some("oteryn:npc.valindara"))
            .map(|npc| (npc.position.x, npc.position.y, npc.position.floor));
        assert_eq!(valindara, Some((33_504, 32_222, 7)));
        // The NPCs the catalogue does not admit are never placed.
        let mut timed = TimedNpcSpawns::from_boot(Some(&timed_boot(&["oteryn:npc.talila"])));
        let mut runtime = channel_runtime_with(32);
        timed
            .tick(&mut runtime, at_minute(359))
            .expect("clock")
            .expect("night");
        assert_eq!(timed_keys(&runtime), ["oteryn:npc.talila"]);
        assert!(TimedNpcSpawns::from_boot(None).is_empty());
    }

    #[test]
    fn world_time_tick_waits_five_seconds_between_departure_and_arrival() {
        let talila = "oteryn:npc.talila";
        let valindara = "oteryn:npc.valindara";
        let mut timed = TimedNpcSpawns::from_boot(Some(&timed_boot(&[talila, valindara])));
        let mut runtime = channel_runtime_with(8);
        let sunrise = at_minute(u64::from(crate::world_clock::SUNRISE_START));
        let delay_ms = day_night::ARRIVAL_DELAY_MS;
        let facts = BundleFacts::default();
        let (_, (x, y, z), _) = TIMED_NPCS
            .iter()
            .find(|entry| entry.0 == valindara)
            .expect("schedule");
        let at = TilePos {
            x: *x,
            y: *y,
            floor: -*z,
        };
        let walked = TilePos { x: at.x + 1, ..at };
        for (now, expected, effect_tiles) in [
            (sunrise - 1, &[talila][..], &[][..]),
            (sunrise, &[], &[walked][..]),
            (sunrise + delay_ms - 1, &[], &[walked][..]),
            (sunrise + delay_ms, &[valindara], &[walked, at][..]),
            (sunrise + delay_ms + 1, &[valindara], &[walked, at][..]),
        ] {
            timed
                .tick_with_effects(&mut runtime, now, Some(&facts))
                .expect("clock")
                .expect("reconciled");
            assert_eq!(timed_keys(&runtime), expected, "world tick at {now}");
            let effects: Vec<_> = facts
                .movement_effects_since(0)
                .into_iter()
                .map(|(_, position, effect)| (position, effect))
                .collect();
            assert_eq!(
                effects,
                effect_tiles
                    .iter()
                    .map(|&tile| (tile, day_night::TELEPORT_EFFECT))
                    .collect::<Vec<_>>()
            );
            if now < sunrise {
                let actor = runtime.visible_entities().npcs[0].actor;
                let mut movement = runtime.borrow_movement_position();
                let before = movement.read(actor).expect("Talila position");
                let mut moved = before.position();
                moved.x = i32::from(walked.x);
                movement
                    .commit_cardinal(before, moved)
                    .expect("Talila walks");
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn world_time_arrival_runs_while_presence_refresh_is_pending() -> Result<(), &'static str>
    {
        verify_world_time_transition(2, 0).await
    }

    #[tokio::test(start_paused = true)]
    async fn world_time_transition_runs_when_first_presence_refresh_stalls()
    -> Result<(), &'static str> {
        verify_world_time_transition(1, 0).await
    }

    #[tokio::test(start_paused = true)]
    async fn world_time_transition_runs_during_an_earlier_stalled_refresh()
    -> Result<(), &'static str> {
        verify_world_time_transition(1, 1).await
    }

    async fn verify_world_time_transition(
        stalled_refresh: u32,
        ticks_before_sunrise: u32,
    ) -> Result<(), &'static str> {
        use oteryn_foundation::CancellationToken;
        use std::cell::Cell;
        use std::time::Duration;
        use tokio::sync::{Mutex, Notify};
        use tokio::time::{Instant, sleep_until};

        let talila = "oteryn:npc.talila";
        let valindara = "oteryn:npc.valindara";
        let sunrise = at_minute(u64::from(crate::world_clock::SUNRISE_START));
        let delay = Duration::from_millis(day_night::ARRIVAL_DELAY_MS);
        let tick_ms = crate::world_clock::TIBIAN_MINUTE_MS;
        let start_utc = sunrise - tick_ms * u64::from(ticks_before_sunrise);
        let until_sunrise = Duration::from_millis(tick_ms) * ticks_before_sunrise;
        let mut timed = TimedNpcSpawns::from_boot(Some(&timed_boot(&[talila, valindara])));
        let mut runtime = channel_runtime();
        timed
            .tick(&mut runtime, start_utc - 1)
            .ok_or("clock")?
            .map_err(|_| "boot roster")?;
        assert_eq!(timed_keys(&runtime), [talila]);
        let runtime = Mutex::new(runtime);
        let facts = BundleFacts::default();
        let stop = CancellationToken::new();
        let start = Instant::now();
        let refreshes = Cell::new(0);
        let refresh_pending = Notify::new();

        let serving = super::super::supervision::timed_npc_loop(
            &runtime,
            timed,
            Some(&facts),
            &stop,
            || Some(start_utc + u64::try_from(start.elapsed().as_millis()).ok()?),
            async |_| {
                refreshes.set(refreshes.get() + 1);
                if refreshes.get() == stalled_refresh {
                    refresh_pending.notify_one();
                    std::future::pending::<()>().await;
                }
                (Ok(false), Ok(EventContactPresence::new()))
            },
        );
        let verify_arrival = async {
            tokio::time::timeout(delay, refresh_pending.notified())
                .await
                .map_err(|_| "expected refresh did not start")?;
            let departure = start + until_sunrise;
            sleep_until(departure).await;
            assert!(
                timed_keys(&*runtime.lock().await).is_empty(),
                "Talila departs at sunrise"
            );
            assert_eq!(facts.movement_effects_since(0).len(), 1);

            let arrival = departure + delay;
            sleep_until(arrival - Duration::from_millis(1)).await;
            assert!(timed_keys(&*runtime.lock().await).is_empty());
            assert_eq!(facts.movement_effects_since(0).len(), 1);

            sleep_until(arrival).await;
            assert_eq!(timed_keys(&*runtime.lock().await), [valindara]);
            assert_eq!(facts.movement_effects_since(0).len(), 2);
            assert_eq!(refreshes.get(), stalled_refresh);
            Ok(())
        };
        tokio::select! {
            biased;
            () = serving => Err("timed NPC loop stopped"),
            result = verify_arrival => result,
        }
    }

    #[test]
    fn a_timed_npc_that_cannot_stand_yet_does_not_hold_back_the_others() {
        let mut timed = TimedNpcSpawns::from_boot(Some(&timed_boot(&[
            "oteryn:npc.valindara",
            "oteryn:npc.evrard_the_miller",
        ])));
        let mut runtime = channel_runtime_with(32);
        // Someone stands on Valindara's cell at sunrise.
        runtime
            .place_dynamic_npc(
                "oteryn:npc.blocker",
                NpcPlacement {
                    floor: -7,
                    y: 32_222,
                    x: 33_504,
                    direction: MovementFacing::South,
                },
            )
            .expect("blocker");
        assert_eq!(
            timed.tick(&mut runtime, at_minute(360)).expect("clock"),
            Err(NpcPlacementError::CellOccupied)
        );
        assert_eq!(
            timed_keys(&runtime),
            ["oteryn:npc.blocker", "oteryn:npc.evrard_the_miller"]
        );
        // The next tick places her once the cell is free.
        runtime
            .remove_dynamic_npc("oteryn:npc.blocker")
            .expect("free");
        timed
            .tick(&mut runtime, at_minute(361))
            .expect("clock")
            .expect("placed");
        assert_eq!(
            timed_keys(&runtime),
            ["oteryn:npc.evrard_the_miller", "oteryn:npc.valindara"]
        );
    }

    #[test]
    fn timed_npc_blocked_arrival_emits_only_on_successful_retry() -> Result<(), String> {
        let valindara = "oteryn:npc.valindara";
        let (_, (x, y, z), _) = TIMED_NPCS
            .iter()
            .find(|entry| entry.0 == valindara)
            .ok_or("Valindara schedule")?;
        let tile = TilePos {
            x: *x,
            y: *y,
            floor: -*z,
        };
        let mut timed = TimedNpcSpawns::from_boot(Some(&timed_boot(&[valindara])));
        let mut runtime = channel_runtime();
        let facts = BundleFacts::default();
        let sunrise = at_minute(u64::from(crate::world_clock::SUNRISE_START));
        assert_eq!(
            timed.tick_with_effects(&mut runtime, sunrise - 1, Some(&facts)),
            Some(Ok(()))
        );
        assert_eq!(
            timed.tick_with_effects(&mut runtime, sunrise, Some(&facts)),
            Some(Ok(()))
        );
        let arrival = sunrise + day_night::ARRIVAL_DELAY_MS;
        let blocker = runtime
            .place_dynamic_npc(
                "oteryn:npc.rascalio",
                NpcPlacement {
                    x: tile.x,
                    y: tile.y,
                    floor: tile.floor,
                    direction: MovementFacing::South,
                },
            )
            .map_err(|error| format!("{error:?}"))?;

        assert_eq!(
            timed.tick_with_effects(&mut runtime, arrival, Some(&facts)),
            Some(Err(NpcPlacementError::CellOccupied))
        );
        assert_eq!(runtime.visible_entities().npcs.len(), 1);
        assert!(facts.movement_effects_since(0).is_empty());

        runtime
            .remove_dynamic_npc_actor(blocker)
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(
            timed.tick_with_effects(&mut runtime, arrival + 1, Some(&facts)),
            Some(Ok(()))
        );
        assert_eq!(runtime.visible_entities().npcs.len(), 1);
        assert_eq!(timed_keys(&runtime), [valindara]);
        assert_eq!(
            facts.movement_effects_since(0),
            [(1, tile, day_night::TELEPORT_EFFECT)]
        );
        assert_eq!(
            timed.tick_with_effects(&mut runtime, arrival + 2, Some(&facts)),
            Some(Ok(()))
        );
        assert_eq!(runtime.visible_entities().npcs.len(), 1);
        assert_eq!(timed_keys(&runtime), [valindara]);
        assert!(facts.movement_effects_since(1).is_empty());
        Ok(())
    }

    /// §7: an NPC the loaded catalogue does not have refuses a production World and leaves the
    /// Channel without any NPC actor; outside production only that NPC is skipped.
    #[test]
    fn an_unknown_npc_refuses_a_production_world_and_is_skipped_outside_it() {
        let catalogue = digest("v1");
        let bytes = bundle_with_npcs(&two_npcs(), &catalogue);
        let only_smith = loaded(&[SMITH], &catalogue);

        let boot = bind(read(&bytes).expect("frame"), Some(&only_smith), true).expect("bind");
        let mut runtime = channel_runtime();
        assert!(matches!(
            place(&mut runtime, Some(&boot), None),
            Err(BootError::ContentActivation(
                "NPC not admitted by the NPC catalogue"
            ))
        ));
        assert!(runtime.visible_entities().npcs.is_empty());
        // The read-only digest proves the catalogue binding, not admission or placement.
        assert_eq!(catalogue_sha256(Some(&boot)), Some(catalogue.as_str()));

        let boot = bind(read(&bytes).expect("frame"), Some(&only_smith), false).expect("bind");
        let mut runtime = channel_runtime();
        assert_eq!(place(&mut runtime, Some(&boot), None).expect("placed"), 1);
        let visible = runtime.visible_entities();
        assert_eq!(visible.npcs.len(), 1);
        assert_eq!(runtime.npc_key(visible.npcs[0].actor), Some(SMITH));
    }

    /// §7: no catalogue refuses a production World and places no NPC outside it.
    #[test]
    fn a_missing_catalogue_refuses_production_and_places_nothing_outside_it() {
        let bytes = bundle_with_npcs(&two_npcs(), &digest("v1"));
        assert_eq!(catalogue_sha256(None), None);
        assert!(matches!(
            bind(read(&bytes).expect("frame"), None, true),
            Err(BootError::ContentActivation("NPC catalogue"))
        ));
        let boot = bind(read(&bytes).expect("frame"), None, false).expect("bind");
        assert_eq!(catalogue_sha256(Some(&boot)), None);
        assert!(matches!(
            boot,
            NpcBoot::Skip {
                reason: "no_catalogue",
                npcs: 2,
                placements: 2,
            }
        ));
        let mut runtime = channel_runtime();
        assert_eq!(place(&mut runtime, Some(&boot), None).expect("skipped"), 0);
        assert!(runtime.visible_entities().npcs.is_empty());
        // A bundle without NPCs needs no catalogue, in production too.
        let empty = bundle_with_npcs(&npc::Table::default(), &digest("v1"));
        let boot = bind(read(&empty).expect("frame"), None, true).expect("empty boot");
        assert_eq!(catalogue_sha256(Some(&boot)), None);
        assert!(matches!(
            boot,
            NpcBoot::Skip {
                reason: "no_npcs",
                ..
            }
        ));
    }

    /// §7: a catalogue the bundle was not compiled against refuses every World by name.
    #[test]
    fn a_mismatched_catalogue_refuses_every_world() {
        let other = loaded(&[SMITH, TRADER], &digest("v2"));
        for npcs in [two_npcs(), npc::Table::default()] {
            let bytes = bundle_with_npcs(&npcs, &digest("v1"));
            for production in [true, false] {
                let error = bind(read(&bytes).expect("frame"), Some(&other), production)
                    .expect_err("mismatch");
                assert_eq!((error.code().number, error.exit_code()), (2017, 23));
                let text = error.to_string();
                assert!(text.contains(&digest("v1")) && text.contains(&digest("v2")));
            }
        }
    }

    /// A bundle the reader refuses is refused as a World bundle, not read as having no NPCs.
    #[test]
    fn a_damaged_bundle_is_refused() {
        let mut bytes = bundle_with_npcs(&two_npcs(), &digest("v1"));
        let last = bytes.len() - 1;
        bytes[last] ^= 0xFF;
        assert!(matches!(read(&bytes), Err(BootError::WorldBundle(_))));
    }
    #[test]
    fn live_rashid_tick_follows_server_save_before_and_after_voice_rotation() -> Result<(), String>
    {
        use oteryn_gameplay_entities::rashid_schedule::{
            RASHID_NPC_KEY, destination_at, trade_available,
        };
        for save in [1_795_856_400_000_i64, 1_785_571_200_000] {
            let mut boot = timed_boot(&[RASHID_NPC_KEY]);
            if let NpcBoot::Place { table, .. } = &mut boot {
                table.npcs.push(NpcPlacements {
                    key: RASHID_NPC_KEY.into(),
                    placements: [save - 1, save]
                        .map(|now| destination_at(now).placement)
                        .into(),
                });
            }
            for voice_first in [false, true] {
                let mut scheduled = TimedNpcSpawns::from_boot(Some(&boot));
                let mut runtime = channel_runtime_with(8);
                let mut tick = |runtime: &mut ChannelRuntimeV1, now: i64| {
                    scheduled
                        .tick(runtime, u64::try_from(now).map_err(|e| e.to_string())?)
                        .ok_or("world clock")?
                        .map_err(|e| format!("{e:?}"))
                };
                tick(&mut runtime, save - 1)?;
                let friday = runtime.visible_entities().npcs[0];
                assert!(trade_available(RASHID_NPC_KEY, friday.position, save - 1));
                if voice_first {
                    assert_eq!(runtime.rotate_rashid_at(save), Ok(true));
                }
                tick(&mut runtime, save)?;
                let actors = runtime.visible_entities().npcs;
                assert_eq!(actors.len(), 1);
                let saturday = actors[0];
                assert!(trade_available(RASHID_NPC_KEY, saturday.position, save));
                assert_ne!(friday.position, saturday.position);
                if voice_first {
                    assert_eq!(saturday.actor, friday.actor);
                }
            }
        }
        Ok(())
    }

    #[test]
    fn questpc8_weekday_npc_ticks_preserve_actor_then_rotate_and_retry() {
        use oteryn_gameplay_entities::rashid_schedule::{RASHID_NPC_KEY, destination_at};
        const MONDAY: i64 = 4 * 86_400_000 + 9 * 3_600_000;
        let placements = (0..7)
            .map(|day| destination_at(MONDAY + day * 86_400_000).placement)
            .collect();
        let mut boot = timed_boot(&[RASHID_NPC_KEY]);
        if let NpcBoot::Place { table, .. } = &mut boot {
            table.npcs.push(NpcPlacements {
                key: RASHID_NPC_KEY.into(),
                placements,
            });
        }
        let mut scheduled = TimedNpcSpawns::from_boot(Some(&boot));
        assert!(
            !scheduled.is_empty(),
            "the compiled weekday NPC must be reconciled by the live clock"
        );
        let mut runtime = channel_runtime_with(8);
        let mut previous = None;
        for day in 0..8 {
            let now = MONDAY + day * 86_400_000;
            scheduled
                .tick(&mut runtime, u64::try_from(now).expect("timestamp"))
                .expect("clock")
                .expect("weekday NPC");
            let actors = runtime.visible_entities().npcs;
            assert_eq!(actors.len(), 1);
            let actor = actors[0].actor;
            let expected = destination_at(now).placement;
            assert_eq!(
                (
                    actors[0].position.x,
                    actors[0].position.y,
                    actors[0].position.floor
                ),
                (
                    i32::from(expected.x),
                    i32::from(expected.y),
                    -i16::from(expected.floor)
                )
            );
            if let Some(old) = previous {
                assert!(
                    runtime.borrow_movement_position().read(old).is_err(),
                    "the prior day's identity cannot survive rotation"
                );
            }
            scheduled
                .tick(&mut runtime, u64::try_from(now + 1000).expect("timestamp"))
                .expect("clock")
                .expect("same day");
            assert_eq!(
                runtime.visible_entities().npcs[0].actor,
                actor,
                "a repeated tick cannot duplicate or replace the actor"
            );
            previous = Some(actor);
        }
        let now = MONDAY + 8 * 86_400_000;
        let target = destination_at(now).placement;
        runtime
            .place_dynamic_npc("oteryn:npc.blocker", target)
            .expect("blocker");
        assert_eq!(
            scheduled
                .tick(&mut runtime, u64::try_from(now).expect("timestamp"))
                .expect("clock"),
            Err(NpcPlacementError::CellOccupied)
        );
        assert_eq!(timed_keys(&runtime), ["oteryn:npc.blocker"]);
        runtime
            .remove_dynamic_npc("oteryn:npc.blocker")
            .expect("free cell");
        scheduled
            .tick(&mut runtime, u64::try_from(now + 1000).expect("timestamp"))
            .expect("clock")
            .expect("retry");
        assert_eq!(timed_keys(&runtime), [RASHID_NPC_KEY]);
        // A catalogue key alone cannot manufacture a placement not admitted by the bundle.
        assert!(TimedNpcSpawns::from_boot(Some(&timed_boot(&[RASHID_NPC_KEY]))).is_empty());
    }
    #[test]
    fn questpc8_weekday_npc_wandering_keeps_identity_until_destination_changes() {
        use oteryn_gameplay_entities::rashid_schedule::{RASHID_NPC_KEY, destination_at};
        const MONDAY: i64 = 4 * 86_400_000 + 9 * 3_600_000;
        let mut boot = timed_boot(&[RASHID_NPC_KEY]);
        if let NpcBoot::Place { table, .. } = &mut boot {
            table.npcs.push(NpcPlacements {
                key: RASHID_NPC_KEY.into(),
                placements: (0..7)
                    .map(|day| destination_at(MONDAY + day * 86_400_000).placement)
                    .collect(),
            });
        }
        let mut scheduled = TimedNpcSpawns::from_boot(Some(&boot));
        let mut runtime = channel_runtime_with(8);
        scheduled
            .tick(&mut runtime, MONDAY as u64)
            .expect("clock")
            .expect("Monday");
        let actor = runtime.visible_entities().npcs[0].actor;
        let before = runtime
            .borrow_movement_position()
            .read(actor)
            .expect("Rashid");
        let mut wandered = before.position();
        wandered.x += 1;
        runtime
            .borrow_movement_position()
            .commit_cardinal(before, wandered)
            .expect("native wander");
        scheduled
            .tick(&mut runtime, (MONDAY + 2500) as u64)
            .expect("clock")
            .expect("same day");
        assert_eq!(runtime.visible_entities().npcs.len(), 1);
        assert_eq!(
            runtime.visible_entities().npcs[0].actor,
            actor,
            "wandering must preserve conversation and shop references"
        );
        assert_eq!(
            runtime
                .borrow_movement_position()
                .read(actor)
                .expect("same actor")
                .position(),
            wandered
        );
        scheduled
            .tick(&mut runtime, (MONDAY + 86_400_000) as u64)
            .expect("clock")
            .expect("Tuesday");
        assert_eq!(runtime.visible_entities().npcs.len(), 1);
        assert_ne!(runtime.visible_entities().npcs[0].actor, actor);
        assert!(runtime.borrow_movement_position().read(actor).is_err());
        let expected = destination_at(MONDAY + 86_400_000).placement;
        let position = runtime.visible_entities().npcs[0].position;
        assert_eq!(
            (position.x, position.y, position.floor),
            (
                i32::from(expected.x),
                i32::from(expected.y),
                -i16::from(expected.floor)
            )
        );
    }

    #[test]
    fn questpc8_weekday_npc_missing_bundle_cell_or_admission_cannot_spawn() {
        use oteryn_gameplay_entities::rashid_schedule::{RASHID_NPC_KEY, destination_at};
        const MONDAY: i64 = 4 * 86_400_000 + 9 * 3_600_000;
        let mut boot = timed_boot(&[RASHID_NPC_KEY]);
        if let NpcBoot::Place { table, .. } = &mut boot {
            table.npcs.push(NpcPlacements {
                key: RASHID_NPC_KEY.into(),
                placements: (1..7)
                    .map(|day| destination_at(MONDAY + day * 86_400_000).placement)
                    .collect(),
            });
        }
        let mut scheduled = TimedNpcSpawns::from_boot(Some(&boot));
        let mut runtime = channel_runtime_with(8);
        scheduled
            .tick(&mut runtime, u64::try_from(MONDAY).expect("timestamp"))
            .expect("clock")
            .expect("missing cell");
        assert!(runtime.visible_entities().npcs.is_empty());
        scheduled
            .tick(
                &mut runtime,
                u64::try_from(MONDAY + 86_400_000).expect("timestamp"),
            )
            .expect("clock")
            .expect("admitted cell");
        assert_eq!(timed_keys(&runtime), [RASHID_NPC_KEY]);
        scheduled
            .tick(
                &mut runtime,
                u64::try_from(MONDAY + 7 * 86_400_000).expect("timestamp"),
            )
            .expect("clock")
            .expect("missing cell next week");
        assert!(runtime.visible_entities().npcs.is_empty());
        if let NpcBoot::Place { admitted, .. } = &mut boot {
            admitted.clear();
        }
        assert!(
            TimedNpcSpawns::from_boot(Some(&boot)).is_empty(),
            "bundle coordinates cannot replace catalogue admission"
        );
    }
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/node/serve/bundle_npcs/m38_hoaxette_tests.rs"
    ));
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/node/serve/bundle_npcs/m38_rascalio_tests.rs"
    ));
}

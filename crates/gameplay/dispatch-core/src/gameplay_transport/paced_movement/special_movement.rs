//! Core part of `gameplay_transport::paced_movement::special_movement`, moved unchanged from `oteryn-gameplay-dispatch`.

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrapRow {
    pub open: u16,
    pub closed: u16,
    pub minimum_damage: u32,
    pub maximum_damage: u32,
    pub element: TrapElement,
    pub optional_pvp_player_immune: bool,
    pub player_immune: bool,
}

#[derive(serde::Deserialize)]
pub enum TrapElement {
    Physical,
    Earth,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpecialTiles<'a> {
    pub traps: [TrapRow; 6],
    pub swimming_look_type: u32,
    pub swimming_ground_ids: [u16; 12],
    pub sewer_tile: (u16, u16, i8),
    pub snow_decay_us: u64,
    pub long_decay: [u16; 4],
    pub short_decay: [u16; 2],
    pub reopen: [u16; 4],
    pub snow_offset: u16,
    pub pillow_speech: &'a str,
    pub bath_item: &'a str,
    pub curse: &'a str,
    pub bath: u16,
    pub plate: u16,
    pub sewer: u16,
    pub pillow: u16,
    pub snow: u16,
    pub footprint: u16,
    pub first_snow: u16,
    pub last_snow: u16,
    pub filled_bath: u16,
    pub empty_bath: u16,
    pub rift: u16,
    pub long_us: u64,
    pub short_us: u64,
    pub bath_exit: u16,
    pub bath_entry: u16,
    pub trap_hit: u16,
    pub pressure: [(u16, u16); 6],
    pub decay: [u16; 3],
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static SPECIAL_TILES: std::sync::LazyLock<SpecialTiles<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/movement/special-tiles.json"
        ))
        .expect("invalid special-tiles content")
    });

#[test]
fn loads_special_tiles() {
    assert!(
        SPECIAL_TILES
            .traps
            .iter()
            .all(|row| row.minimum_damage <= row.maximum_damage && trap(row.open).is_some())
    );
}

pub mod door;
pub mod effects;

use crate::content::ReferenceResistanceKind;
use crate::durability::CheckoutOutcome;
use crate::durability::CheckoutResult;
use crate::durability::HolderBusy;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
use crate::map::boot::BundleMap;
use crate::map::overlay::TilePos;
use crate::map::view::EntryFacts;
use crate::map::view::MapFacts;
use crate::map::view::placement_key;
pub use door::DepartedDoorway;
use oteryn_gameplay_domain::domain::appearance::AppearanceSelection;
use oteryn_gameplay_domain::domain::appearance::Colours;
use oteryn_gameplay_domain::domain::condition::ConditionType;
use oteryn_gameplay_domain::domain::condition::DotElement;
use oteryn_gameplay_domain::domain::condition::StatusKind;
use oteryn_gameplay_foundation::foundation::condition::ApplicationFacts;
use oteryn_gameplay_foundation::foundation::condition::ConditionDefinition;
use oteryn_gameplay_foundation::foundation::condition::ConditionSourceKind;
use oteryn_simulation_determinism::DecisionOccurrenceId;
use oteryn_simulation_determinism::GameplayDecisionRoot;
use oteryn_simulation_determinism::deterministic_decision_u64;
use sha2::Digest;
use sha2::Sha256;
use std::num::NonZeroU64;

pub fn swimming_look_type() -> u32 {
    SPECIAL_TILES.swimming_look_type
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trap {
    pub closed: u16,
    pub minimum_damage: u32,
    pub maximum_damage: u32,
    pub element: ReferenceResistanceKind,
    pub optional_pvp_player_immune: bool,
    pub player_immune: bool,
}

pub fn trap(id: u16) -> Option<Trap> {
    let row = SPECIAL_TILES.traps.iter().find(|row| row.open == id)?;
    Some(Trap {
        closed: row.closed,
        minimum_damage: row.minimum_damage,
        maximum_damage: row.maximum_damage,
        element: match row.element {
            TrapElement::Physical => ReferenceResistanceKind::Physical,
            TrapElement::Earth => ReferenceResistanceKind::Earth,
        },
        optional_pvp_player_immune: row.optional_pvp_player_immune,
        player_immune: row.player_immune,
    })
}

pub fn tile_position(position: MovementLocalPosition) -> Option<TilePos> {
    Some(TilePos {
        x: position.x.try_into().ok()?,
        y: position.y.try_into().ok()?,
        floor: i8::try_from(position.floor).ok()?.checked_neg()?,
    })
}

// Crystal 9f5a72c6 data-global/scripts/quests/devil_helmet/movements_sewer.lua:
// 1,5-23,27-45. A player entering uid25030 creates sewer435 if absent;
// leaving removes one sewer. Use the committed movement turn, not quest flags.
fn quest_sewer_step(
    map: &BundleMap,
    origin: Option<&TileEntries>,
    destination: &[(u64, EntryFacts)],
) -> bool {
    use crate::map::view::{EntrySource, compose_tile};
    let position = TilePos {
        x: SPECIAL_TILES.sewer_tile.0,
        y: SPECIAL_TILES.sewer_tile.1,
        floor: SPECIAL_TILES.sewer_tile.2,
    };
    if map.facts.house_tile(position) {
        return false;
    }
    let is_plate = |entries: &[(u64, EntryFacts)]| {
        entries.iter().any(|(key, _)| {
            map.facts
                .quest_callback_matches(*key, Some(SPECIAL_TILES.plate), None, None)
        })
    };
    let sewer = || {
        compose_tile(&map.overlay, &map.facts, position).map(|tile| {
            tile.and_then(|tile| {
                tile.entries
                    .into_iter()
                    .find(|entry| entry.facts.appearance_id == SPECIAL_TILES.sewer)
            })
        })
    };
    let mut changed = false;
    // Source StepOut precedes StepIn, including travel between registered tiles.
    if origin.is_some_and(|tile| is_plate(&tile.entries))
        && let Ok(Some(entry)) = sewer()
    {
        changed |= match entry.source {
            EntrySource::Base { placement_key, .. } => map.facts.apply_quest_callback(
                placement_key,
                map.facts.object_revision(placement_key),
                entry.facts,
                &[placement_key],
                &[],
                false,
                None,
            ),
            EntrySource::Added(id) => {
                map.facts
                    .remove_movement_item(position, id.get(), SPECIAL_TILES.sewer)
            }
            EntrySource::Ground(_) | EntrySource::House(_) => false,
        };
    }
    if is_plate(destination)
        && matches!(sewer(), Ok(None))
        && map
            .overlay
            .base()
            .tile(position.x, position.y, position.floor)
            .is_some()
    {
        changed |= map
            .facts
            .create_movement_item(position, SPECIAL_TILES.sewer, 0, || true);
    }
    changed
}

pub struct TileEntries {
    pub protection_zone: bool,
    pub entries: Vec<(u64, EntryFacts)>,
}

pub fn tile_entries(map: &BundleMap, position: MovementLocalPosition) -> Option<TileEntries> {
    let pos = tile_position(position)?;
    let protection_zone = map.zone_flags(pos)?.1;
    let mut appearances = Vec::new();
    if let Some(tile) = map.facts.phase_tile(pos).ok()? {
        // Timed World maps replace the whole stack, including ordinals which
        // never existed in the immutable bundle. Read the same phase as rendering.
        for entry in tile.entries {
            if let crate::map::view::EntrySource::Base { placement_key, .. } = entry.source {
                appearances.push((placement_key, entry.facts));
            }
        }
    } else {
        let tile = map.overlay.base().tile(pos.x, pos.y, pos.floor)?;
        let mut ordinal = 0_u8;
        for (&id, &depth) in tile.ids().iter().zip(tile.depths()) {
            if depth != 0 {
                continue;
            }
            if let Some(entry) = map.facts.base_entry(pos, ordinal, id) {
                let key = placement_key(pos, ordinal)?;
                if !map.facts.base_hidden(key) {
                    appearances.push((key, entry));
                }
            }
            ordinal = ordinal.checked_add(1)?;
        }
    }
    appearances.extend(
        map.facts
            .movement_items(pos)
            .into_iter()
            .filter_map(|entry| match entry.source {
                crate::map::view::EntrySource::Added(id) if id.get() >> 62 == 2 => {
                    Some((id.get(), entry.facts))
                }
                _ => None,
            }),
    );
    Some(TileEntries {
        protection_zone,
        entries: appearances,
    })
}

pub fn transform(map: &BundleMap, key: u64, appearance: u16) -> bool {
    if key >> 62 == 2 {
        return map.facts.compare_transform_movement_item(
            key,
            map.facts.object_revision(key),
            appearance,
        );
    }
    let Some(replacement) = map.facts.quest_callback_replacement(key, appearance) else {
        return false;
    };
    map.facts.apply_quest_callback(
        key,
        map.facts.object_revision(key),
        replacement,
        &[],
        &[],
        false,
        None,
    )
}

// Crystal items.xml:4473-4491 and 77102-77110 give both states the same duration.
pub fn transform_trap(
    map: &BundleMap,
    key: u64,
    before: EntryFacts,
    appearance: u16,
    now: u64,
    wake: &tokio::sync::Notify,
) -> bool {
    let period = match before.appearance_id {
        id if SPECIAL_TILES.long_decay.contains(&id) => NonZeroU64::new(SPECIAL_TILES.long_us),
        id if SPECIAL_TILES.short_decay.contains(&id) => NonZeroU64::new(SPECIAL_TILES.short_us),
        _ => None,
    };
    let Some(period) = period.filter(|_| key >> 62 != 2) else {
        return transform(map, key, appearance);
    };
    let Some(after) = map.facts.quest_callback_replacement(key, appearance) else {
        return false;
    };
    let expected = map.facts.object_revision(key);
    let changed = map
        .facts
        .cycle_base_movement_item(key, expected, after, before, now, period);
    if changed {
        wake.notify_one();
    }
    changed
}

pub fn has_swimming_ground(entries: &[(u64, EntryFacts)]) -> bool {
    entries.iter().any(|(_, entry)| {
        SPECIAL_TILES
            .swimming_ground_ids
            .contains(&entry.appearance_id)
    })
}

pub fn swimming_selection() -> AppearanceSelection<String> {
    AppearanceSelection {
        outfit_key: "environment.swimming".to_owned(),
        colours: Colours::default(),
        addons: 0,
        mount_key: None,
    }
}

pub fn swimming_definition() -> Option<ConditionDefinition> {
    let selection = swimming_selection();
    ConditionDefinition::new_permanent_outfit(&selection.outfit_key, 1, swimming_look_type())?
        .with_appearance(selection)
}

/// Crystal yellow_pillow.lua:3-10 and utils_definitions.hpp:390 (MONSTER_SAY = 36).
pub fn pillow_speech(id: u16, player: bool, ghost: bool) -> Option<(&'static str, u8, u16)> {
    (id == SPECIAL_TILES.pillow && player && !ghost).then_some((SPECIAL_TILES.pillow_speech, 36, 3))
}

pub fn snow_transform(id: u16, player: bool, ghost: bool) -> Option<u16> {
    if !player || ghost {
        return None;
    }
    match id {
        id if id == SPECIAL_TILES.snow => Some(SPECIAL_TILES.footprint),
        id if (SPECIAL_TILES.first_snow..=SPECIAL_TILES.last_snow).contains(&id) => {
            id.checked_add(SPECIAL_TILES.snow_offset)
        }
        _ => None,
    }
}

fn bath_definition(runtime: &ChannelRuntimeV1, map: &BundleMap) -> Option<ConditionDefinition> {
    // Boot resolves this Item through the active served definition index, including unplaced items.
    let item = map.facts.movement_item_facts(SPECIAL_TILES.bath)?;
    if !matches!(
        item.definition,
        oteryn_protocol_oteryn::world_map::MapDefinition::Item(_)
    ) {
        return None;
    }
    ConditionDefinition::new_permanent_item_outfit("environment.bath", 1)?.with_item_appearance(
        SPECIAL_TILES.bath_item,
        "definition-r1",
        runtime.content_pin().server_artifact_digest(),
    )
}

pub fn movement_policy_outcome(policy: CheckoutResult<bool>) -> Result<Option<bool>, HolderBusy> {
    match policy.checkout_outcome() {
        CheckoutOutcome::Acquired(value) => Ok(Some(value)),
        CheckoutOutcome::Busy(busy) => Err(busy),
        CheckoutOutcome::Failed(error) => {
            crate::gameplay_transport::report_checkout_failure(&error);
            Ok(None)
        }
    }
}

pub fn command_movement_policy<T>(policy: Result<Option<T>, HolderBusy>) -> Option<T> {
    match policy {
        Ok(policy) => policy,
        Err(busy) => {
            crate::gameplay_transport::park_command(busy);
            None
        }
    }
}

pub fn snow_at(map: &BundleMap, position: MovementLocalPosition, ghost: bool) -> bool {
    if ghost {
        return false;
    }
    tile_entries(map, position).is_some_and(|tile| {
        tile.entries
            .iter()
            .any(|(_, entry)| snow_transform(entry.appearance_id, true, false).is_some())
    })
}

/// A footprint changes one concrete placement at a concrete step-out. Position
/// revisions distinguish successive steps without relying on clock resolution.
pub struct SnowDeparture {
    key: u64,
    before: EntryFacts,
    after: u16,
    placement_revision: u64,
    event: [u8; 16],
}

impl SnowDeparture {
    pub fn event(&self) -> [u8; 16] {
        self.event
    }

    pub fn publish(&self, map: &BundleMap, now: u64) -> bool {
        map.facts.object_revision(self.key) == self.placement_revision
            && map.facts.start_movement_decay(
                self.key,
                self.before,
                self.after,
                now,
                SPECIAL_TILES.snow_decay_us,
            )
    }
}

pub fn snow_footprint_event(
    actor: [u8; 16],
    session: GameSessionId,
    origin_revision: u64,
    key: u64,
    placement_revision: u64,
) -> [u8; 16] {
    let digest = Sha256::new()
        .chain_update(b"oteryn:snow-footprint")
        .chain_update(actor)
        .chain_update(session.as_bytes())
        .chain_update(origin_revision.to_be_bytes())
        .chain_update(key.to_be_bytes())
        .chain_update(placement_revision.to_be_bytes())
        .finalize();
    let mut event = [0; 16];
    event.copy_from_slice(&digest[..16]);
    event
}

pub fn snow_departures(
    map: &BundleMap,
    actor: ExactActorRef,
    session: GameSessionId,
    origin: crate::foundation::MovementPositionSnapshot,
    now: u64,
    ghost: bool,
) -> Result<Vec<SnowDeparture>, crate::movement::MovementError> {
    let Some(tile) = tile_entries(map, origin.position()) else {
        return Ok(Vec::new());
    };
    tile.entries
        .into_iter()
        .filter_map(|(key, before)| {
            let after = snow_transform(before.appearance_id, true, ghost)?;
            map.facts.movement_item_facts(after)?;
            let revision = map.facts.object_revision(key);
            if now.checked_add(SPECIAL_TILES.snow_decay_us).is_none()
                || !map.facts.quest_callback_capacity(key, revision, 2)
            {
                return Some(Err(crate::movement::MovementError::NotQualified));
            }
            let event = snow_footprint_event(
                actor.placement_identity(),
                session,
                origin.revision(),
                key,
                revision,
            );
            Some(Ok(SnowDeparture {
                key,
                before,
                after,
                placement_revision: revision,
                event,
            }))
        })
        .collect()
}

pub fn publish_snow_departures(
    states: &ChannelSpellStates,
    map: &BundleMap,
    now: u64,
    departures: &[SnowDeparture],
) {
    for departure in departures {
        if departure.publish(map, now) {
            states.owner_wake.notify_one();
        } else {
            crate::gameplay_transport::operator_event("snowbunny_footprint_projection_refused");
        }
    }
}

pub fn swimming_at(map: &BundleMap, position: MovementLocalPosition) -> bool {
    tile_entries(map, position).is_some_and(|tile| has_swimming_ground(&tile.entries))
}

pub fn ghost_swimming_blocked(
    runtime: &ChannelRuntimeV1,
    map: &BundleMap,
    actor: ExactActorRef,
    destination: MovementLocalPosition,
) -> bool {
    runtime
        .actor_staff_visibility(actor)
        .is_ok_and(|(ghost, _, _)| ghost)
        && swimming_at(map, destination)
}

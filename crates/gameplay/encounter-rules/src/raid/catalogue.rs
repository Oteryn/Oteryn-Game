//! Generated raid catalogue admission and deterministic firing realization.
//! Source citations and unresolved facts remain in content; only fully bound
//! records can produce a definition for the production runner.
use super::{
    Announcement, AnnouncementKind, CHECK_INTERVAL_MS, LUA_RAID_ACTIVE_IDLE_MS,
    LUA_RAID_CHECKS_PER_DAY, MAX_CANDIDATES, MAX_CREATURES, MAX_WAVES, RaidArea,
    RaidCalendarWindow, RaidDefinition, RaidEndPolicy, RaidError, RaidPolicy, RaidPosition,
    RaidRandom, Wave, WaveEntry,
};
use oteryn_gameplay_content::content::ProductionKey;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

const CATALOGUE: &str = include_str!("../../../../../content/encounters/raids/catalogue.json");
const SCHEMA: &str = "OTERYN_RAID_CATALOGUE/v1";
const COORDINATE_FRAME: &str = "global-target-2026-09-27";

#[derive(Debug, Clone, Deserialize)]
pub struct RaidCatalogue {
    schema: String,
    records: Vec<CatalogueRaid>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogueKind {
    City,
    Area,
    Boss,
    MultiVariant,
    Calendar,
}

/// Northern Darama Raids (Tibia Fandom archive): the lair opens four minutes
/// after the first announcement and closes fifteen minutes after it.
pub const PALE_COUNT_RAID: &str = "raid:darashia.thepalecount";
pub const PALE_COUNT_OPEN_DELAY_MS: i64 = 4 * 60_000;
pub const PALE_COUNT_EXIT_DELAY_MS: i64 = 15 * 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaleCountLair {
    pub from: CataloguePosition,
    pub to: CataloguePosition,
    pub exit: CataloguePosition,
}

impl PaleCountLair {
    pub fn area(self) -> RaidArea {
        RaidArea {
            from: self.from.position(),
            to: self.to.position(),
        }
    }

    fn validate(self) -> Result<(), RaidError> {
        self.area().validate()?;
        if self.area().contains(self.exit.position())
            || [self.from, self.to, self.exit].into_iter().any(|at| {
                !(0..=65_535).contains(&at.x)
                    || !(0..=65_535).contains(&at.y)
                    || !(0..=15).contains(&at.floor)
            })
        {
            return Err(RaidError::InvalidDefinition);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct CatalogueRaid {
    pub key: String,
    pub kind: CatalogueKind,
    pub active: bool,
    pub inactive_reasons: Vec<String>,
    pub schedule: CatalogueSchedule,
    pub variant_group: Option<String>,
    pub variants: Vec<CatalogueVariant>,
    pub end: CatalogueEnd,
    #[serde(default)]
    pub requires_world_change: Option<CatalogueWorldChange>,
    #[serde(default)]
    pub defeat_gate: Option<RaidDefeatGate>,
    #[serde(default)]
    pub pale_count_lair: Option<PaleCountLair>,
}

/// A two-phase raid can use different waves and coordinates in each phase.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "phase", rename_all = "snake_case", deny_unknown_fields)]
pub enum RaidDefeatGate {
    BeforeFirstDefeat,
    AfterFirstDefeat { opening_raid: String },
}

impl RaidDefeatGate {
    pub fn is_open(&self, defeated: bool, already_fired_this_reset: bool) -> bool {
        match self {
            Self::BeforeFirstDefeat => !defeated && !already_fired_this_reset,
            Self::AfterFirstDefeat { .. } => defeated,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogueWorldChange {
    pub key: String,
    pub variant: Option<String>,
}
impl CatalogueWorldChange {
    fn validate(&self) -> Result<(), RaidError> {
        if !matches!(self.key.as_str(), "fury_gates" | "grimvale")
            || (self.key == "grimvale" && self.variant.as_deref() != Some("full_moon"))
            || self.variant.as_ref().is_some_and(|v| {
                v.is_empty()
                    || v.len() > 64
                    || !v.bytes().all(|b| {
                        b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-')
                    })
            })
        {
            return Err(RaidError::InvalidDefinition);
        }
        Ok(())
    }
    pub fn satisfied_by(&self, layers: &[String]) -> bool {
        let prefix = format!("{}/", self.key);
        layers.iter().any(|layer| {
            layer.strip_prefix(&prefix).is_some_and(|variant| {
                self.variant
                    .as_deref()
                    .is_none_or(|required| variant == required)
            })
        })
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CatalogueSchedule {
    LegacyXml {
        interval_s: u32,
        margin_ms: u64,
        repeat: bool,
        source_order: u16,
    },
    Lua {
        allowed_weekdays: Vec<u8>,
        min_active_players: u32,
        check_interval_ms: u32,
        active_idle_ms: u32,
        checks_per_day: u32,
        min_gap_ms: u64,
        max_checks_per_day: Option<u32>,
        initial_chance_milli_percent: u32,
        target_chance_per_day_milli_percent: u32,
        max_chance_per_check_milli_percent: u32,
    },
    Calendar {
        window: Option<CatalogueWindow>,
        interval_ms: Option<u32>,
        #[serde(default)]
        repeat: bool,
    },
    PostSave {
        window: CatalogueWindow,
    },
    Unknown,
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct CatalogueWindow {
    pub start_month: u8,
    pub start_day: u8,
    pub end_month: u8,
    pub end_day: u8,
}

impl CatalogueWindow {
    pub fn window(self) -> RaidCalendarWindow {
        RaidCalendarWindow {
            start_month: self.start_month,
            start_day: self.start_day,
            end_month: self.end_month,
            end_day: self.end_day,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct CatalogueVariant {
    pub key: String,
    pub announcements: Vec<CatalogueAnnouncement>,
    pub waves: Vec<CatalogueWave>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CatalogueAnnouncement {
    pub delay_ms: u32,
    pub text: String,
    pub kind: CatalogueAnnouncementKind,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogueAnnouncementKind {
    Warning,
    Advance,
    Unknown,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CatalogueWave {
    pub delay_ms: u32,
    pub entries: Vec<CatalogueEntry>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CatalogueEntry {
    pub creature: String,
    pub amount: CatalogueAmount,
    pub area_anchor: String,
    pub area: CatalogueArea,
    #[serde(default)]
    pub area_choices: Vec<CatalogueArea>,
    pub boss: bool,
    pub spawn_mode: CatalogueSpawnMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogueSpawnMode {
    Single,
    Area,
    /// Flower Month:25 requests share250 attempts, Crystal flower_month.lua:28-46.
    SharedArea,
    Zone,
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct CatalogueAmount {
    pub min: u16,
    pub max: u16,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CatalogueArea {
    pub from: CataloguePosition,
    pub to: CataloguePosition,
    pub coordinate_frame: Option<String>,
    pub regions: Vec<CatalogueRegion>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CatalogueRegion {
    pub path: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct CataloguePosition {
    pub x: i32,
    pub y: i32,
    pub floor: i16,
}

impl CataloguePosition {
    pub fn position(self) -> RaidPosition {
        RaidPosition {
            x: self.x,
            y: self.y,
            floor: self.floor,
        }
    }
}

impl CatalogueArea {
    pub fn bound(&self) -> Result<RaidArea, RaidError> {
        let area = RaidArea {
            from: self.from.position(),
            to: self.to.position(),
        };
        area.validate()?;
        if self.coordinate_frame.as_deref() != Some(COORDINATE_FRAME)
            || self.regions.is_empty()
            || [area.from, area.to].iter().any(|at| {
                !(0..=65_535).contains(&at.x)
                    || !(0..=65_535).contains(&at.y)
                    || !(0..=15).contains(&at.floor)
            })
            || self.regions.iter().any(|region| {
                !region.path.starts_with("content/world/placements/region-")
                    || region.sha256.len() != 64
                    || !region.sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
            })
        {
            return Err(RaidError::InvalidDefinition);
        }
        Ok(area)
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CatalogueEnd {
    UntilReset,
    DespawnAfter { despawn_after_ms: u32 },
    BossDeathOrTimeout { despawn_after_ms: u32 },
    Unknown,
}

impl CatalogueEnd {
    pub fn policy(&self) -> Result<RaidEndPolicy, RaidError> {
        match *self {
            Self::UntilReset => Ok(RaidEndPolicy::UntilReset),
            Self::DespawnAfter { despawn_after_ms } if despawn_after_ms > 0 => {
                Ok(RaidEndPolicy::DespawnAfter {
                    after_last_wave_ms: despawn_after_ms,
                })
            }
            Self::BossDeathOrTimeout { despawn_after_ms } if despawn_after_ms > 0 => {
                Ok(RaidEndPolicy::BossDeathOrTimeout {
                    after_last_wave_ms: despawn_after_ms,
                })
            }
            _ => Err(RaidError::InvalidDefinition),
        }
    }

    fn despawn_after_ms(&self) -> Option<u32> {
        match *self {
            Self::DespawnAfter { despawn_after_ms }
            | Self::BossDeathOrTimeout { despawn_after_ms } => Some(despawn_after_ms),
            Self::UntilReset | Self::Unknown => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectedRaid {
    pub definition: RaidDefinition,
    pub variant_index: usize,
    pub areas: BTreeMap<ProductionKey, RaidArea>,
    pub boss_entries: BTreeSet<(u16, u16)>,
    pub spawn_modes: BTreeMap<(u16, u16), CatalogueSpawnMode>,
    pub end_policy: RaidEndPolicy,
    pub pale_count_lair: Option<PaleCountLair>,
}

impl RaidCatalogue {
    pub fn embedded() -> Result<Self, RaidError> {
        Self::from_json(CATALOGUE)
    }

    pub fn from_json(source: &str) -> Result<Self, RaidError> {
        let catalogue: Self =
            serde_json::from_str(source).map_err(|_| RaidError::InvalidDefinition)?;
        if catalogue.schema != SCHEMA
            || catalogue.records.is_empty()
            || catalogue.records.len() > MAX_CANDIDATES
        {
            return Err(RaidError::InvalidDefinition);
        }
        let mut keys = BTreeSet::new();
        for record in &catalogue.records {
            if !keys.insert(record.production_key()?)
                || record.active != record.inactive_reasons.is_empty()
                || record
                    .inactive_reasons
                    .iter()
                    .any(|reason| reason.trim().is_empty())
            {
                return Err(RaidError::InvalidDefinition);
            }
            if record.active {
                record.validate()?;
                if let Some(RaidDefeatGate::AfterFirstDefeat { opening_raid }) = &record.defeat_gate
                    && !catalogue.records.iter().any(|other| {
                        other.key == *opening_raid
                            && other.active
                            && other.defeat_gate == Some(RaidDefeatGate::BeforeFirstDefeat)
                    })
                {
                    return Err(RaidError::InvalidDefinition);
                }
            }
        }
        Ok(catalogue)
    }

    pub fn records(&self) -> &[CatalogueRaid] {
        &self.records
    }

    pub fn active(&self) -> impl Iterator<Item = &CatalogueRaid> {
        self.records.iter().filter(|raid| raid.active)
    }

    pub fn get(&self, key: &ProductionKey) -> Option<&CatalogueRaid> {
        self.records.iter().find(|raid| raid.key == key.as_str())
    }
}

impl CatalogueRaid {
    pub fn production_key(&self) -> Result<ProductionKey, RaidError> {
        ProductionKey::new(&self.key).map_err(|_| RaidError::InvalidDefinition)
    }

    pub fn validate(&self) -> Result<(), RaidError> {
        if !self.active || !self.inactive_reasons.is_empty() || self.variants.is_empty() {
            return Err(RaidError::InvalidDefinition);
        }
        if (self.key == PALE_COUNT_RAID) != self.pale_count_lair.is_some() {
            return Err(RaidError::InvalidDefinition);
        }
        if let Some(lair) = self.pale_count_lair {
            lair.validate()?;
            if !matches!(self.end, CatalogueEnd::DespawnAfter { .. }) {
                return Err(RaidError::InvalidDefinition);
            }
        }
        if let Some(required) = &self.requires_world_change {
            required.validate()?;
            if required.key == "grimvale" && self.key != "raid:edron.feroxa" {
                return Err(RaidError::InvalidDefinition);
            }
        }
        if self.defeat_gate.as_ref().is_some_and(|gate| {
            self.kind != CatalogueKind::Boss
                || !matches!(self.schedule, CatalogueSchedule::LegacyXml { .. })
                || matches!(gate, RaidDefeatGate::AfterFirstDefeat { opening_raid }
                    if opening_raid == &self.key || ProductionKey::new(opening_raid).is_err())
        }) {
            return Err(RaidError::InvalidDefinition);
        }
        match &self.schedule {
            CatalogueSchedule::LegacyXml { interval_s: 0, .. } | CatalogueSchedule::Unknown => {
                return Err(RaidError::InvalidDefinition);
            }
            CatalogueSchedule::Lua {
                allowed_weekdays,
                check_interval_ms,
                active_idle_ms,
                checks_per_day,
                max_checks_per_day,
                initial_chance_milli_percent,
                target_chance_per_day_milli_percent,
                max_chance_per_check_milli_percent,
                ..
            } if allowed_weekdays.is_empty()
                || allowed_weekdays.iter().any(|day| !(1..=7).contains(day))
                // Crystal data/libs/systems/raids.lua:14-15,90-102. These
                // scheduler constants have no source-supported per-raid override.
                || i64::from(*check_interval_ms) != CHECK_INTERVAL_MS
                || u64::from(*active_idle_ms) != LUA_RAID_ACTIVE_IDLE_MS
                || *checks_per_day != LUA_RAID_CHECKS_PER_DAY
                || *max_checks_per_day == Some(0)
                || *initial_chance_milli_percent > 100_000
                || *target_chance_per_day_milli_percent > 100_000
                || *max_chance_per_check_milli_percent > 100_000 =>
            {
                return Err(RaidError::InvalidDefinition);
            }
            CatalogueSchedule::Calendar {
                window,
                interval_ms,
                ..
            } => {
                window
                    .ok_or(RaidError::InvalidCalendar)?
                    .window()
                    .validate()?;
                if interval_ms.is_none_or(|interval| interval == 0) {
                    return Err(RaidError::InvalidCalendar);
                }
            }
            CatalogueSchedule::PostSave { window } => window.window().validate()?,
            _ => {}
        }
        let mut variants = BTreeSet::new();
        for (index, variant) in self.variants.iter().enumerate() {
            if !variants.insert(&variant.key) || variant.waves.len() > MAX_WAVES {
                return Err(RaidError::InvalidDefinition);
            }
            // Validate each variant at its maximum requested population, not a
            // lucky small sample that could hide an invalid range or capacity.
            self.realize(index, None)?.definition.deadline(0)?;
        }
        Ok(())
    }

    pub fn select(&self, seed: [u8; 32], firing: [u8; 16]) -> Result<SelectedRaid, RaidError> {
        if !self.active || !self.inactive_reasons.is_empty() {
            return Err(RaidError::InvalidDefinition);
        }
        let random = RaidRandom::new(seed, firing);
        let index = random.variant(self.variants.len())?;
        self.realize(index, Some(&random))
    }

    fn realize(
        &self,
        index: usize,
        random: Option<&RaidRandom>,
    ) -> Result<SelectedRaid, RaidError> {
        let variant = self
            .variants
            .get(index)
            .ok_or(RaidError::InvalidDefinition)?;
        let mut areas = BTreeMap::new();
        let mut boss_entries = BTreeSet::new();
        let mut spawn_modes = BTreeMap::new();
        let mut waves = Vec::with_capacity(variant.waves.len());
        for (wave_index, wave) in variant.waves.iter().enumerate() {
            let wave_index = u16::try_from(wave_index).map_err(|_| RaidError::Exhausted)?;
            let mut entries = Vec::with_capacity(wave.entries.len());
            for (entry_index, entry) in wave.entries.iter().enumerate() {
                let entry_index = u16::try_from(entry_index).map_err(|_| RaidError::Exhausted)?;
                if entry.amount.min == 0
                    || entry.amount.min > entry.amount.max
                    || entry.amount.max > MAX_CREATURES
                {
                    return Err(RaidError::InvalidDefinition);
                }
                if entry.spawn_mode == CatalogueSpawnMode::SharedArea
                    && (entry.creature != "oteryn:creature.dryad"
                        || entry.amount.min != 25
                        || entry.amount.max != 25
                        || wave.entries.len() != 1)
                {
                    return Err(RaidError::InvalidDefinition);
                }
                let creature = ProductionKey::new(&entry.creature)
                    .map_err(|_| RaidError::InvalidDefinition)?;
                let anchor = ProductionKey::new(&entry.area_anchor)
                    .map_err(|_| RaidError::InvalidDefinition)?;
                // Crystal a_piece_of_cake_config.lua:394-400 independently selects
                // one of two city bases for each golem, then draws its +/-3 tile.
                // A bounding rectangle joining both bases would admit invented tiles.
                // The primary source area must remain valid even when the
                // source's city-base choices determine the selected area.
                let primary_area = entry.area.bound()?;
                let area = if entry.area_choices.is_empty() {
                    primary_area
                } else {
                    if self.key != "oteryn:raid.piece_of_cake"
                        || entry.creature != "oteryn:creature.cake_golem"
                        || entry.area_choices.len() != 2
                        || entry.amount.min != 1
                        || entry.amount.max != 1
                    {
                        return Err(RaidError::InvalidDefinition);
                    }
                    for choice in &entry.area_choices {
                        choice.bound()?;
                    }
                    let selected = if let Some(random) = random {
                        random.area_choice(wave_index, entry_index, entry.area_choices.len())?
                    } else {
                        0
                    };
                    entry.area_choices[selected].bound()?
                };
                // The Kazordoon mapper marks an approximate location. Preserve the
                // source cell and let the live zone selector exclude occupied,
                // blocked and House tiles before drawing the single Hare.
                let (area, mode) = if self.key == "oteryn:raid.kazordoon_raids.the_halloween_hare"
                    && entry.spawn_mode == CatalogueSpawnMode::Single
                    && area.from == area.to
                {
                    let mut zone = area;
                    zone.from.x = zone
                        .from
                        .x
                        .checked_sub(1)
                        .ok_or(RaidError::InvalidDefinition)?;
                    zone.from.y = zone
                        .from
                        .y
                        .checked_sub(1)
                        .ok_or(RaidError::InvalidDefinition)?;
                    zone.to.x = zone
                        .to
                        .x
                        .checked_add(1)
                        .ok_or(RaidError::InvalidDefinition)?;
                    zone.to.y = zone
                        .to
                        .y
                        .checked_add(1)
                        .ok_or(RaidError::InvalidDefinition)?;
                    zone.validate()?;
                    (zone, CatalogueSpawnMode::Zone)
                } else {
                    (area, entry.spawn_mode)
                };
                if areas
                    .insert(anchor.clone(), area)
                    .is_some_and(|existing| existing != area)
                {
                    return Err(RaidError::InvalidDefinition);
                }
                let count = if let Some(random) = random {
                    random.amount(wave_index, entry_index, entry.amount.min, entry.amount.max)?
                } else {
                    entry.amount.max
                };
                spawn_modes.insert((wave_index, entry_index), mode);
                if entry.boss {
                    boss_entries.insert((wave_index, entry_index));
                }
                entries.push(WaveEntry {
                    creature,
                    count,
                    area_anchor: anchor,
                });
            }
            waves.push(Wave {
                delay_ms: wave.delay_ms,
                entries,
            });
        }
        let announcements = variant
            .announcements
            .iter()
            .map(|announcement| {
                Ok(Announcement {
                    delay_ms: announcement.delay_ms,
                    text: announcement.text.clone(),
                    kind: match announcement.kind {
                        CatalogueAnnouncementKind::Warning => AnnouncementKind::Warning,
                        CatalogueAnnouncementKind::Advance => AnnouncementKind::Advance,
                        CatalogueAnnouncementKind::Unknown => {
                            return Err(RaidError::InvalidDefinition);
                        }
                    },
                })
            })
            .collect::<Result<Vec<_>, RaidError>>()?;
        let policy = match self.schedule {
            CatalogueSchedule::LegacyXml { interval_s, .. } => RaidPolicy::Random {
                mean_interval_s: interval_s,
                min_gap_s: 0,
            },
            CatalogueSchedule::Lua { .. }
            | CatalogueSchedule::Calendar { .. }
            | CatalogueSchedule::PostSave { .. } => RaidPolicy::SourceScheduled,
            CatalogueSchedule::Unknown => return Err(RaidError::InvalidDefinition),
        };
        let definition = RaidDefinition {
            policy,
            despawn_after_ms: self.end.despawn_after_ms(),
            announcements,
            waves,
        };
        definition.validate()?;
        if self.pale_count_lair.is_some() {
            let first = definition
                .announcement_sequence(0)?
                .first()
                .map(|(at, _)| *at)
                .ok_or(RaidError::InvalidDefinition)?;
            if definition.deadline(0)? != first + PALE_COUNT_EXIT_DELAY_MS
                || definition
                    .waves
                    .iter()
                    .any(|wave| i64::from(wave.delay_ms) < first)
            {
                return Err(RaidError::InvalidDefinition);
            }
        }
        Ok(SelectedRaid {
            definition,
            variant_index: index,
            areas,
            boss_entries,
            spawn_modes,
            end_policy: self.end.policy()?,
            pale_count_lair: self.pale_count_lair,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raid::{RaidRunAction, RaidRunCursor};

    #[test]
    fn iceberg_raid_waves_wait_for_their_offsets_and_expire()
    -> Result<(), Box<dyn std::error::Error>> {
        let catalogue = RaidCatalogue::embedded()?;
        let raid = catalogue
            .get(&ProductionKey::new("raid:porthope.chakoya_iceberg")?)
            .ok_or("iceberg raid")?
            .select([1; 32], [2; 16])?;
        let definition = raid.definition;
        let mut cursor = RaidRunCursor::default();
        let announcement_at = i64::from(definition.announcements[0].delay_ms);
        let announcement = cursor
            .next_due(&definition, 0, announcement_at)?
            .ok_or("iceberg announcement")?;
        assert!(matches!(
            announcement.action,
            RaidRunAction::Announce { .. }
        ));
        cursor = cursor.commit(&announcement)?;
        assert_eq!(definition.waves.len(), 3);
        for (index, wave) in definition.waves.iter().enumerate() {
            let due = i64::from(wave.delay_ms);
            assert!(cursor.next_due(&definition, 0, due - 1)?.is_none());
            let step = cursor
                .next_due(&definition, 0, due)?
                .ok_or("iceberg wave")?;
            assert!(matches!(step.action, RaidRunAction::SpawnWave { .. }));
            assert_eq!(step.due_at_ms, due);
            assert_eq!(due, 2_000 + 90_000 * i64::try_from(index)?);
            cursor = cursor.commit(&step)?;
        }
        let deadline = definition.deadline(0)?;
        assert!(cursor.next_due(&definition, 0, deadline - 1)?.is_none());
        assert_eq!(
            cursor
                .next_due(&definition, 0, deadline)?
                .ok_or("expiry")?
                .action,
            RaidRunAction::Complete
        );
        Ok(())
    }

    #[test]
    fn q115_opening_and_prison_raid_follow_world_defeat() -> Result<(), Box<dyn std::error::Error>>
    {
        let catalogue = RaidCatalogue::embedded()?;
        let opening = catalogue
            .get(&ProductionKey::new("raid:roshamuul.gaz_haragoth_opening")?)
            .ok_or("opening raid")?;
        let prison = catalogue
            .get(&ProductionKey::new("raid:roshamuul.gaz_haragoth")?)
            .ok_or("prison raid")?;
        let first = opening.defeat_gate.as_ref().ok_or("opening gate")?;
        let later = prison.defeat_gate.as_ref().ok_or("prison gate")?;
        assert!(opening.active && prison.active);
        assert_eq!(first, &RaidDefeatGate::BeforeFirstDefeat);
        assert_eq!(
            later,
            &RaidDefeatGate::AfterFirstDefeat {
                opening_raid: opening.key.clone()
            }
        );
        for (defeated, fired, hill, prison) in [
            (false, false, true, false),
            (false, true, false, false),
            (true, false, false, true),
            (true, true, false, true),
        ] {
            assert_eq!(first.is_open(defeated, fired), hill);
            assert_eq!(later.is_open(defeated, fired), prison);
        }
        Ok(())
    }

    #[test]
    fn every_active_catalogue_raid_parses_and_inactive_has_reasons()
    -> Result<(), Box<dyn std::error::Error>> {
        let catalogue = RaidCatalogue::embedded()?;
        // RAIDS-GLOBAL 2026-11-01 replaces the former single-Badger catalogue:
        // 160 Crystal XML definitions + Sugar Mommy + 78 unresolved wiki identities,
        // plus Crystal a_piece_of_cake_config.lua:394-400's seasonal raid.
        // Train 8 admits Ab'Dendriel Dragons and Warwolves, Ankrahmun Cobras, Gargoyles,
        // Nomads and Terramites, and Carlin Amazons, Lesser Undeads, Trolls and Undeads (10),
        // plus Blightfather, Kazordoon Goblins, Liberty Bay Quaras, Port Hope Serpent Spawns,
        // Svargrond Barbarians, Ghazbaran, Thais Orcs, Venore Hunters and Old Widow (9),
        // plus Oteryn's iceberg raid.
        // Regenerate pins: tools/content-migration/refresh_season_creature_inventory.py.
        assert_eq!(catalogue.records().len(), 246);
        assert_eq!(catalogue.active().count(), 165);
        for record in catalogue.records() {
            if record.active {
                record.select([7; 32], [9; 16])?.definition.validate()?;
            } else {
                assert!(!record.inactive_reasons.is_empty());
                assert!(record.select([7; 32], [9; 16]).is_err());
            }
        }
        Ok(())
    }

    #[test]
    fn crystal_xml_raids_preserve_evidence_and_follow_reviewed_admissions()
    -> Result<(), Box<dyn std::error::Error>> {
        let catalogue = RaidCatalogue::embedded()?;
        for (key, admitted) in [
            ("raid:abdendriel.chayenne", false),
            ("raid:abdendriel.dragons", true),
            ("raid:abdendriel.warwolves", true),
            ("raid:ankrahmun.cobras", true),
            ("raid:ankrahmun.gargoyles", true),
            ("raid:ankrahmun.nomads", true),
            ("raid:ankrahmun.terramites", true),
            ("raid:carlin.amazons", true),
            ("raid:carlin.lesserundeads", true),
            ("raid:carlin.trolls", true),
            ("raid:carlin.undeads", true),
            ("raid:farmine.blightfather", true),
            ("raid:farmine.zulazzathecorruptor", false),
            ("raid:kazordoon.goblins", true),
            ("raid:libertybay.quaras", true),
            ("raid:oramond.ravenger", false),
            ("raid:porthope.gorga", false),
            ("raid:porthope.serpentspawns", true),
            ("raid:svargrond.barbarianssvargrond1", true),
            ("raid:svargrond.ghazbaran", true),
            ("raid:thais.orcs", true),
            ("raid:venore.hunters", true),
        ] {
            let raid = catalogue.get(&ProductionKey::new(key)?).ok_or(key)?;
            assert!(
                matches!(raid.schedule, CatalogueSchedule::LegacyXml { .. }),
                "{key}"
            );
            assert_eq!(raid.active, admitted, "{key}");
            assert_eq!(raid.inactive_reasons.is_empty(), admitted, "{key}");
            let selection = raid.select([1; 32], [2; 16]);
            if admitted {
                selection?.definition.validate()?;
            } else {
                assert!(selection.is_err(), "{key}");
            }
        }
        let orc_sam = catalogue
            .get(&ProductionKey::new("raid:venore.orcsambackpack")?)
            .ok_or("Orc Sam raid")?;
        assert!(matches!(
            orc_sam.schedule,
            CatalogueSchedule::LegacyXml { .. }
        ));
        assert!(orc_sam.active);
        orc_sam.select([1; 32], [2; 16])?.definition.validate()?;
        Ok(())
    }

    #[test]
    fn halloween_hare_searches_adjacent_tiles_around_the_mapper_landmark()
    -> Result<(), Box<dyn std::error::Error>> {
        let catalogue = RaidCatalogue::embedded()?;
        let key = ProductionKey::new("oteryn:raid.kazordoon_raids.the_halloween_hare")?;
        let selected = catalogue
            .get(&key)
            .ok_or("Halloween Hare")?
            .select([1; 32], [2; 16])?;
        assert_eq!(
            selected.spawn_modes.get(&(0, 0)),
            Some(&CatalogueSpawnMode::Zone)
        );
        let area = selected.areas.values().next().ok_or("Hare zone")?;
        assert_eq!(
            (area.from.x, area.from.y, area.from.floor),
            (32623, 32017, 7)
        );
        assert_eq!((area.to.x, area.to.y, area.to.floor), (32625, 32019, 7));
        Ok(())
    }

    #[test]
    fn halloween_raids_keep_source_cells_and_require_anchored_schedule()
    -> Result<(), Box<dyn std::error::Error>> {
        let catalogue = RaidCatalogue::embedded()?;
        for (key, last_day, post_save, cells) in [
            (
                "kazordoon_raids.the_halloween_hare",
                (10, 31),
                true,
                &[(32624, 32018)][..],
            ),
            (
                "northern_darama_raids.the_mutated_pumpkin",
                (11, 2),
                false,
                &[(33115, 32398), (33095, 32381), (33092, 32418)][..],
            ),
        ] {
            let key = ProductionKey::new(&format!("oteryn:raid.{key}"))?;
            let raid = catalogue.get(&key).ok_or("Halloween raid")?;
            let window = match raid.schedule {
                CatalogueSchedule::PostSave { window } if post_save => {
                    assert!(raid.active);
                    assert!(raid.inactive_reasons.is_empty());
                    window
                }
                CatalogueSchedule::Calendar {
                    window: Some(window),
                    interval_ms,
                    repeat,
                } if !post_save => {
                    assert_eq!(interval_ms, None);
                    assert!(!repeat);
                    assert!(
                        raid.inactive_reasons
                            .iter()
                            .any(|reason| reason == "calendar_firing_anchor_unbound:server_open")
                    );
                    window
                }
                _ => return Err("Halloween calendar window".into()),
            };
            assert_eq!((window.start_month, window.start_day), (10, 31));
            assert_eq!((window.end_month, window.end_day), last_day);
            assert_eq!(raid.variants.len(), cells.len());
            for (variant, &(x, y)) in raid.variants.iter().zip(cells) {
                let area = &variant.waves[0].entries[0].area;
                assert_eq!((area.from.x, area.from.y, area.from.floor), (x, y, 7));
                assert_eq!((area.to.x, area.to.y, area.to.floor), (x, y, 7));
            }
            assert_eq!(raid.select([1; 32], [2; 16]).is_ok(), post_save);
            for variant in &raid.variants {
                assert_eq!(variant.announcements.len(), 1);
                assert_eq!(variant.waves.len(), 1);
                assert_eq!(variant.waves[0].entries[0].amount.min, 1);
                assert_eq!(variant.waves[0].entries[0].amount.max, 1);
            }
        }
        Ok(())
    }

    #[test]
    fn old_widow_with_reviewed_canary_clock_allows_selection()
    -> Result<(), Box<dyn std::error::Error>> {
        let catalogue = RaidCatalogue::embedded()?;
        let raid = catalogue
            .get(&ProductionKey::new("raid:venore.the_old_widow")?)
            .ok_or("Old Widow raid")?;
        assert!(matches!(
            raid.schedule,
            CatalogueSchedule::Lua {
                min_active_players: 3,
                checks_per_day: 1_380,
                initial_chance_milli_percent: 20,
                target_chance_per_day_milli_percent: 20,
                max_chance_per_check_milli_percent: 800,
                ..
            }
        ));
        assert!(raid.active);
        assert!(raid.inactive_reasons.is_empty());
        raid.select([1; 32], [1; 16])?.definition.validate()?;
        Ok(())
    }

    #[test]
    fn old_widow_refuses_second_successful_roll_while_first_is_alive()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::raid::{RaidAction, RaidRunAction, RaidRunCursor, RaidSchedule};
        use oteryn_protocol_oteryn::WorldId;

        let catalogue = RaidCatalogue::embedded()?;
        let key = ProductionKey::new("raid:venore.the_old_widow")?;
        let raid = catalogue.get(&key).ok_or("Old Widow raid")?;
        let mut firing_id = [1; 16];
        firing_id[6] = 0x71;
        firing_id[8] = 0x81;
        let world = WorldId::decode(&firing_id).map_err(|error| format!("world: {error:?}"))?;
        let bundle_digest = [1; 32];
        let definition = raid.select(bundle_digest, firing_id)?.definition;
        let first_check_ms = CHECK_INTERVAL_MS;
        let started = RaidSchedule::initial(1, 0)?.plan_with_advance_warning(
            world,
            &key,
            &definition,
            RaidAction::ResolvedCheck {
                now_ms: first_check_ms,
                selected: true,
                firing_id,
                bundle_digest,
            },
        )?;
        let firing = started
            .after()
            .latest_firing
            .as_ref()
            .ok_or("first firing")?;
        let boss_at_ms =
            firing.fired_at_ms + i64::from(definition.waves.last().ok_or("boss wave")?.delay_ms);
        let next_check_ms = boss_at_ms + CHECK_INTERVAL_MS;
        let closed = started.after().plan(
            world,
            &key,
            &definition,
            RaidAction::Close {
                now_ms: next_check_ms,
            },
        )?;
        firing_id[15] = 2;
        let retried = closed.after().plan_with_advance_warning(
            world,
            &key,
            &definition,
            RaidAction::ResolvedCheck {
                now_ms: next_check_ms,
                selected: true,
                firing_id,
                bundle_digest,
            },
        )?;
        assert_eq!(retried.after().latest_firing.as_ref(), Some(firing));
        assert_eq!(firing.deadline_ms, boss_at_ms + 86_400_000);

        let mut cursor = RaidRunCursor::default();
        let mut boss_spawned = false;
        while let Some(step) = cursor.next_due(&definition, firing.fired_at_ms, next_check_ms)? {
            assert!(!matches!(step.action, RaidRunAction::Complete));
            boss_spawned |= matches!(
                step.action,
                RaidRunAction::SpawnWave {
                    boss_step: true,
                    ..
                }
            );
            cursor = cursor.commit(&step)?;
        }
        assert!(boss_spawned);
        let end = cursor
            .next_due(&definition, firing.fired_at_ms, firing.deadline_ms)?
            .ok_or("completion at the donor deadline")?;
        assert_eq!(end.action, RaidRunAction::Complete);

        let completed = retried.after().plan(
            world,
            &key,
            &definition,
            RaidAction::Close {
                now_ms: firing.deadline_ms,
            },
        )?;
        let restarted = completed.after().plan_with_advance_warning(
            world,
            &key,
            &definition,
            RaidAction::ResolvedCheck {
                now_ms: firing.deadline_ms,
                selected: true,
                firing_id,
                bundle_digest,
            },
        )?;
        assert_eq!(
            restarted
                .after()
                .latest_firing
                .as_ref()
                .map(|firing| firing.firing_id),
            Some(firing_id)
        );
        Ok(())
    }

    #[test]
    fn gorga_raid_is_held_with_its_exact_crystal_spawn_as_evidence()
    -> Result<(), Box<dyn std::error::Error>> {
        let catalogue = RaidCatalogue::embedded()?;
        let raid = catalogue
            .get(&ProductionKey::new("raid:porthope.gorga")?)
            .ok_or("Gorga raid is missing")?;
        assert!(raid.select([7; 32], [9; 16]).is_err());
        let [variant] = raid.variants.as_slice() else {
            return Err("expected one Gorga raid variant".into());
        };
        let [source_wave] = variant.waves.as_slice() else {
            return Err("expected one Gorga donor wave".into());
        };
        let [source_entry] = source_wave.entries.as_slice() else {
            return Err("expected one Gorga donor entry".into());
        };
        assert_eq!(source_wave.delay_ms, 1_000);
        assert_eq!(source_entry.creature.as_str(), "oteryn:creature.gorga");
        assert_eq!(source_entry.amount.min, 1);
        assert_eq!(source_entry.amount.max, 1);
        let at = source_entry.area.from;
        assert_eq!((at.x, at.y, at.floor), (32867, 32829, 1));
        assert_eq!(source_entry.area.to.position(), at.position());
        Ok(())
    }

    #[test]
    fn catalogue_capacity_accepts_512_and_rejects_513() -> Result<(), Box<dyn std::error::Error>> {
        let mut source: serde_json::Value = serde_json::from_str(CATALOGUE)?;
        let template = source["records"]
            .as_array()
            .ok_or("records")?
            .iter()
            .find(|record| record["key"] == "raid:badger")
            .ok_or("badger")?
            .clone();
        let mut records = Vec::with_capacity(MAX_CANDIDATES);
        for index in 0..MAX_CANDIDATES {
            let mut record = template.clone();
            record["key"] = serde_json::json!(format!("raid:capacity-{index}"));
            records.push(record);
        }
        source["records"] = serde_json::Value::Array(records);
        let maximum = RaidCatalogue::from_json(&serde_json::to_string(&source)?)?;
        assert_eq!(maximum.records().len(), MAX_CANDIDATES);
        let mut excess = template;
        excess["key"] = serde_json::json!("raid:capacity-excess");
        source["records"]
            .as_array_mut()
            .ok_or("records")?
            .push(excess);
        assert!(RaidCatalogue::from_json(&serde_json::to_string(&source)?).is_err());
        Ok(())
    }

    #[test]
    fn inactive_reason_and_native_area_cannot_be_bypassed() -> Result<(), Box<dyn std::error::Error>>
    {
        let mut source: serde_json::Value = serde_json::from_str(CATALOGUE)?;
        let records = source["records"].as_array_mut().ok_or("records")?;
        let inactive = records
            .iter_mut()
            .find(|r| r["active"] == false)
            .ok_or("inactive")?;
        inactive["inactive_reasons"] = serde_json::json!([]);
        assert!(RaidCatalogue::from_json(&serde_json::to_string(&source)?).is_err());
        let mut source: serde_json::Value = serde_json::from_str(CATALOGUE)?;
        let records = source["records"].as_array_mut().ok_or("records")?;
        let active = records
            .iter_mut()
            .find(|r| r["active"] == true)
            .ok_or("active")?;
        active["variants"][0]["waves"][0]["entries"][0]["area"]["regions"] = serde_json::json!([]);
        assert!(RaidCatalogue::from_json(&serde_json::to_string(&source)?).is_err());
        Ok(())
    }

    #[test]
    fn a_firing_selects_one_variant_and_replays_same_amounts()
    -> Result<(), Box<dyn std::error::Error>> {
        let catalogue = RaidCatalogue::embedded()?;
        let mut raid = catalogue
            .get(&ProductionKey::new("raid:badger")?)
            .ok_or("badger")?
            .clone();
        let mut variant = raid.variants[0].clone();
        variant.key = "alternate-source-variant".into();
        variant.waves[0].entries[0].amount = CatalogueAmount { min: 2, max: 5 };
        raid.variants.push(variant);
        raid.validate()?;
        let selected = raid.select([3; 32], [5; 16])?;
        assert_eq!(selected, raid.select([3; 32], [5; 16])?);
        assert_eq!(selected.definition.waves.len(), 1);
        assert!(selected.variant_index < 2);
        Ok(())
    }

    #[test]
    fn registered_variants_keep_source_order_and_only_selected_record_spawns()
    -> Result<(), Box<dyn std::error::Error>> {
        // Crystal raids.xml:68-70 registers these separately. The source
        // scheduler checks them in order and starts only one (raids.cpp:128-141).
        let catalogue = RaidCatalogue::embedded()?;
        let mut selected = Vec::new();
        for (offset, suffix) in [1, 2, 3].into_iter().enumerate() {
            let key = ProductionKey::new(&format!("raid:farmine.fleabringer{suffix}"))?;
            let raid = catalogue.get(&key).ok_or("Fleabringer variant")?;
            assert_eq!(raid.kind, CatalogueKind::MultiVariant);
            assert_eq!(
                raid.variant_group.as_deref(),
                Some("raid-group:farmine.fleabringer")
            );
            assert_eq!(raid.variants.len(), 1);
            let CatalogueSchedule::LegacyXml { source_order, .. } = raid.schedule else {
                return Err("source schedule identity".into());
            };
            assert_eq!(usize::from(source_order), 54 + offset);
            let realization = raid.select([3; 32], [5; 16])?;
            assert_eq!(realization.definition.waves.len(), 3);
            assert_eq!(realization.areas.len(), 3);
            selected.push(realization);
        }
        for sibling in &selected[1..] {
            assert!(
                sibling
                    .areas
                    .keys()
                    .all(|anchor| !selected[0].areas.contains_key(anchor))
            );
        }
        Ok(())
    }

    #[test]
    fn source_maxima_and_admitted_trolls_keep_post_spawn_announcement_order()
    -> Result<(), Box<dyn std::error::Error>> {
        let catalogue = RaidCatalogue::embedded()?;
        let walkers = catalogue
            .get(&ProductionKey::new("raid:oramond.walkers")?)
            .ok_or("walkers")?;
        assert_eq!(walkers.select([1; 32], [1; 16])?.definition.waves.len(), 50);
        let vampires = catalogue
            .get(&ProductionKey::new("raid:yalahar.vampires")?)
            .ok_or("vampires")?;
        let vampires = vampires.select([1; 32], [1; 16])?;
        assert_eq!(
            vampires
                .definition
                .waves
                .iter()
                .flat_map(|wave| &wave.entries)
                .map(|entry| entry.count)
                .sum::<u16>(),
            500
        );
        let trolls = catalogue
            .get(&ProductionKey::new("raid:carlin.trolls")?)
            .ok_or("trolls")?;
        let definition = trolls.select([1; 32], [1; 16])?.definition;
        let mut cursor = RaidRunCursor::default();
        let mut last_announcement = None;
        let mut complete = None;
        while let Some(step) = cursor.next_due(&definition, 0, 1_000_000)? {
            match step.action {
                RaidRunAction::Announce { .. } => last_announcement = Some(step.due_at_ms),
                RaidRunAction::Complete => complete = Some(step.due_at_ms),
                RaidRunAction::SpawnWave { .. } => {}
            }
            cursor = cursor.commit(&step)?;
        }
        assert_eq!(last_announcement, Some(183_000));
        assert_eq!(complete, last_announcement);
        Ok(())
    }
}

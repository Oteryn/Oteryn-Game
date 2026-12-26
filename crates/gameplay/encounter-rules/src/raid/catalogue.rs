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

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct AdmissionData {
    shared_creature: String,
    choice_creature: String,
    choice_raid: String,
    hare_raid: String,
    feroxa_raid: String,
    shared_amount: u16,
    choice_count: usize,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static ADMISSION: std::sync::LazyLock<AdmissionData> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/encounters/raids/special-admission.json"
    ))
    .expect("invalid encounters/raids/special-admission")
});

#[test]
fn admission_content_loads() {
    assert!(ADMISSION.shared_amount > 0 && ADMISSION.choice_count > 0);
}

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

// Public constants and const fn callers require compile-time values. Read the
// ordered scalar fields here and verify the same document with serde below.
const RAID_CONSTANTS_JSON: &str =
    include_str!("../../../../../content/encounters/raids/raid-constants.json");

#[derive(Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RaidConstants {
    pub(super) inferno_first: &'static str,
    pub(super) inferno_second: &'static str,
    pub(super) inferno_third: &'static str,
    pub(super) brachiodemon: &'static str,
    pub(super) infernal_demon: &'static str,
    pub(super) infernal_phantom: &'static str,
    pale_count: &'static str,
    pale_count_open_ms: i64,
    pale_count_exit_ms: i64,
}

pub(super) const RAID_CONSTANTS: RaidConstants = {
    struct Reader(&'static str);
    impl Reader {
        const fn space(&mut self) {
            while matches!(
                self.0.as_bytes().first(),
                Some(b' ' | b'\n' | b'\r' | b'\t')
            ) {
                self.0 = self.0.split_at(1).1;
            }
        }
        const fn token(&mut self, expected: &str) {
            self.space();
            let (head, tail) = self.0.split_at(expected.len());
            let mut i = 0;
            while i < expected.len() {
                assert!(
                    head.as_bytes()[i] == expected.as_bytes()[i],
                    "unexpected raid field"
                );
                i += 1;
            }
            self.0 = tail;
        }
        const fn key(&mut self, field: &str) -> &'static str {
            self.token(field);
            self.token(":");
            self.token("\"");
            let mut i = 0;
            while self.0.as_bytes()[i] != b'"' {
                let c = self.0.as_bytes()[i];
                assert!(c.is_ascii_graphic() && c != b'\\');
                i += 1;
            }
            assert!(i > 0);
            let (value, tail) = self.0.split_at(i);
            self.0 = tail.split_at(1).1;
            self.token(",");
            value
        }
        const fn delay(&mut self, field: &str) -> i64 {
            self.token(field);
            self.token(":");
            self.space();
            let mut value = 0_i64;
            assert!(self.0.as_bytes()[0] != b'0');
            while let Some(b'0'..=b'9') = self.0.as_bytes().first() {
                value = value * 10 + (self.0.as_bytes()[0] - b'0') as i64;
                self.0 = self.0.split_at(1).1;
            }
            assert!(value > 0);
            value
        }
    }
    let mut r = Reader(RAID_CONSTANTS_JSON);
    r.token("{");
    let facts = RaidConstants {
        inferno_first: r.key("\"inferno_first\""),
        inferno_second: r.key("\"inferno_second\""),
        inferno_third: r.key("\"inferno_third\""),
        brachiodemon: r.key("\"brachiodemon\""),
        infernal_demon: r.key("\"infernal_demon\""),
        infernal_phantom: r.key("\"infernal_phantom\""),
        pale_count: r.key("\"pale_count\""),
        pale_count_open_ms: r.delay("\"pale_count_open_ms\""),
        pale_count_exit_ms: {
            r.token(",");
            r.delay("\"pale_count_exit_ms\"")
        },
    };
    r.token("}");
    r.space();
    assert!(r.0.is_empty());
    assert!(facts.pale_count_open_ms < facts.pale_count_exit_ms);
    facts
};

#[test]
fn raid_constants_content_loads() -> Result<(), serde_json::Error> {
    assert_eq!(
        serde_json::from_str::<RaidConstants>(RAID_CONSTANTS_JSON)?,
        RAID_CONSTANTS
    );
    Ok(())
}

/// Northern Darama Raids (Tibia Fandom archive): the lair opens four minutes
/// after the first announcement and closes fifteen minutes after it.
pub const PALE_COUNT_RAID: &str = RAID_CONSTANTS.pale_count;
pub const PALE_COUNT_OPEN_DELAY_MS: i64 = RAID_CONSTANTS.pale_count_open_ms;
pub const PALE_COUNT_EXIT_DELAY_MS: i64 = RAID_CONSTANTS.pale_count_exit_ms;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PaleCountLair {
    pub from: CataloguePosition,
    pub to: CataloguePosition,
    pub exit: CataloguePosition,
    #[serde(default)]
    pub entrance: Option<[CataloguePosition; 2]>,
}

impl PaleCountLair {
    pub fn area(self) -> RaidArea {
        RaidArea {
            from: self.from.position(),
            to: self.to.position(),
        }
    }

    pub fn blocks_entry(self, position: RaidPosition) -> bool {
        self.area().contains(position)
            || self.entrance.is_some_and(|entrance| {
                entrance.into_iter().any(|tile| tile.position() == position)
            })
    }

    fn validate(self) -> Result<(), RaidError> {
        self.area().validate()?;
        if self.blocks_entry(self.exit.position())
            || [self.from, self.to, self.exit]
                .into_iter()
                .chain(self.entrance.into_iter().flatten())
                .any(|at| {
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
            if required.key == "grimvale" && self.key != ADMISSION.feroxa_raid {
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
                    && (entry.creature != ADMISSION.shared_creature
                        || entry.amount.min != ADMISSION.shared_amount
                        || entry.amount.max != ADMISSION.shared_amount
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
                    if self.key != ADMISSION.choice_raid
                        || entry.creature != ADMISSION.choice_creature
                        || entry.area_choices.len() != ADMISSION.choice_count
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
                let (area, mode) = if self.key == ADMISSION.hare_raid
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
mod tests;

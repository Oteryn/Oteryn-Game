//! Local list projections retain the entity identity and generation supplied by the server.
use oteryn_session::{EntityDetail, EntityKind, WorldSpatialEntity};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};

/// Orders local settings edits across the shell and battle threads.
pub(crate) fn next_edit() -> u64 {
    static EDIT: AtomicU64 = AtomicU64::new(1);
    EDIT.fetch_add(1, Ordering::Relaxed)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BattleSort {
    /// Tibia's display-time order: the order the creatures appeared in the battle rows.
    #[default]
    Appearance,
    AppearanceDescending,
    DistanceAscending,
    DistanceDescending,
    NameDescending,
    Name,
    HealthAscending,
    HealthDescending,
    Identity,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GuildFilter {
    #[default]
    Any,
    SameGuild,
    /// Hide confirmed guildmates while keeping players with unknown membership visible.
    OutsideGuild,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BattleListPreferences {
    pub name: String,
    pub players: bool,
    pub creatures: bool,
    pub search: String,
    pub max_health: u8,
    pub sort: BattleSort,
    pub filters_collapsed: bool,
    pub hide_npcs: bool,
    pub hide_summons: bool,
    pub hide_party: bool,
    pub hide_non_skull: bool,
    pub hidden_vocations: std::collections::BTreeSet<u8>,
    pub vocation: Option<u8>,
    pub guild: GuildFilter,
}

impl Default for BattleListPreferences {
    fn default() -> Self {
        Self {
            name: tr!("Nearby").into(),
            players: true,
            creatures: true,
            search: String::new(),
            max_health: 100,
            sort: BattleSort::Appearance,
            filters_collapsed: false,
            hide_npcs: false,
            hide_summons: false,
            hide_party: false,
            hide_non_skull: false,
            hidden_vocations: Default::default(),
            vocation: None,
            guild: GuildFilter::Any,
        }
    }
}

pub fn default_lists() -> Vec<BattleListPreferences> {
    vec![BattleListPreferences::default()]
}

/// Far more than a title shows; it only bounds what the settings file holds.
pub(super) const MAX_NAME_CHARS: usize = 255;

/// Whether the player has not named this list. The saved name keeps the language, and the
/// translation, of the day the list was made; the first list was once called "Nearby".
pub fn has_default_name(list: usize, name: &str) -> bool {
    use oteryn_client_ui::localization::{Language, translate};
    let is = |key| {
        Language::ALL
            .into_iter()
            .any(|language| name == translate(language, key))
    };
    is("Battle List") || list == 0 && (name == "blisko" || is("Nearby"))
}

pub fn validate_lists(lists: &[BattleListPreferences]) -> bool {
    (1..=4).contains(&lists.len())
        && lists.iter().all(|list| {
            !list.name.trim().is_empty()
                && list.name.chars().count() <= MAX_NAME_CHARS
                && !list.name.chars().any(char::is_control)
                && list.search.len() <= 64
                && !list.search.chars().any(char::is_control)
                && list.max_health <= 100
                && list.hidden_vocations.iter().all(|v| *v <= 5)
                && list.vocation.is_none_or(|family| family <= 5)
        })
}

pub fn health(row: &WorldSpatialEntity) -> u8 {
    match row.detail {
        EntityDetail::Actor { health_percent, .. }
        | EntityDetail::ActorWithIcons { health_percent, .. } => health_percent,
        _ => 0,
    }
}

pub fn name(row: &WorldSpatialEntity) -> &str {
    oteryn_client_ui::creature_health_hidden::name(row).unwrap_or("")
}

impl BattleListPreferences {
    /// Drops the filters of an older client that no window shows any more, so a list hides only
    /// what its buttons say.
    pub(in crate::play) fn drop_old_filters(&mut self) {
        self.search.clear();
        self.max_health = 100;
        self.vocation = None;
        if self.guild == GuildFilter::SameGuild {
            self.guild = GuildFilter::Any;
        }
    }

    pub fn rows(&self, entities: &[WorldSpatialEntity]) -> Vec<WorldSpatialEntity> {
        self.rows_at(entities, None)
    }

    fn rows_at(
        &self,
        entities: &[WorldSpatialEntity],
        own: Option<oteryn_session::ActorPosition>,
    ) -> Vec<WorldSpatialEntity> {
        let distance = |row: &WorldSpatialEntity| {
            own.map(|p| {
                u64::from(row.position.x.abs_diff(p.x).saturating_sub(1))
                    + u64::from(row.position.y.abs_diff(p.y).saturating_sub(1))
            })
        };
        // The server retains actors beyond the edges of the camera. Re-evaluate
        // on every projection, even when only the local player moved.
        let search = self.search.to_lowercase();
        let mut rows: Vec<_> = entities
            .iter()
            .filter(|row| {
                own.is_none_or(|center| {
                    let p = row.position;
                    p.floor == center.floor
                        && p.x.abs_diff(center.x) <= crate::scene::SCENE_COLUMNS / 2
                        && p.y.abs_diff(center.y) <= crate::scene::SCENE_ROWS / 2
                })
            })
            .filter(|row| {
                ((row.kind == EntityKind::Player && self.players)
                    || (row.kind == EntityKind::Creature && self.creatures)
                    || (row.kind == EntityKind::Npc && !self.hide_npcs))
                    && health(row) <= self.max_health
                    // The server still tells of an actor that has just died; nobody fights it.
                    && (row.kind == EntityKind::Npc || health(row) > 0)
                    && (search.is_empty() || name(row).to_lowercase().contains(&search))
            })
            .copied()
            .collect();
        if self.sort == BattleSort::AppearanceDescending {
            rows.reverse();
            return rows;
        }
        if self.sort == BattleSort::Appearance {
            return rows;
        }
        rows.sort_by(|a, b| {
            let order = match self.sort {
                BattleSort::DistanceAscending => distance(a).cmp(&distance(b)),
                BattleSort::DistanceDescending => distance(b).cmp(&distance(a)),
                BattleSort::NameDescending => name(b).to_lowercase().cmp(&name(a).to_lowercase()),
                BattleSort::Appearance | BattleSort::AppearanceDescending => {
                    std::cmp::Ordering::Equal
                }
                BattleSort::Name => name(a).to_lowercase().cmp(&name(b).to_lowercase()),
                BattleSort::HealthAscending => health(a).cmp(&health(b)),
                BattleSort::HealthDescending => health(b).cmp(&health(a)),
                BattleSort::Identity => a.entity.cmp(&b.entity),
            };
            order.then_with(|| a.entity.cmp(&b.entity))
        });
        rows
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BattleListsState {
    pub preferences: Vec<BattleListPreferences>,
    pub dirty: bool,
    pub edit: u64,
    pub active: usize,
    /// The player is asked for a new name of the active list.
    pub naming: bool,
    /// The numbers of the lists that the player closed; their windows still have to follow.
    pub closed: Vec<usize>,
}

impl Default for BattleListsState {
    fn default() -> Self {
        Self {
            preferences: default_lists(),
            dirty: false,
            edit: 0,
            active: 0,
            naming: false,
            closed: Vec::new(),
        }
    }
}

impl BattleListsState {
    pub fn select(&mut self, active: usize) -> bool {
        if active >= self.preferences.len() {
            return false;
        }
        self.active = active;
        self.dirty = true;
        self.edit = next_edit();
        true
    }
}

impl BattleListPreferences {
    pub fn needs_metadata(&self) -> bool {
        // A list without players has nobody whose vocation or guild matters.
        self.players
            && (!self.hidden_vocations.is_empty()
                || self.vocation.is_some()
                || self.guild != GuildFilter::Any)
    }
    pub fn rows_with_metadata(
        &self,
        entities: &[WorldSpatialEntity],
        own: Option<oteryn_session::ActorPosition>,
        metadata: &std::collections::BTreeMap<
            oteryn_session::EntityRef,
            oteryn_client_runtime::cui3::battle_metadata::PlayerMetadata,
        >,
    ) -> Vec<WorldSpatialEntity> {
        self.rows_at(entities, own)
            .into_iter()
            .filter(|row| {
                if row.kind != EntityKind::Player || !self.needs_metadata() {
                    return true;
                }
                let facts = metadata.get(&row.entity);
                let vocation = facts.and_then(|facts| facts.vocation);
                let same_guild = facts.and_then(|facts| facts.same_guild);
                !vocation.is_some_and(|v| self.hidden_vocations.contains(&v))
                    && self.vocation.is_none_or(|wanted| vocation == Some(wanted))
                    && match self.guild {
                        GuildFilter::Any => true,
                        GuildFilter::SameGuild => same_guild == Some(true),
                        GuildFilter::OutsideGuild => same_guild != Some(true),
                    }
            })
            .collect()
    }
}

//! Core part of `gameplay_transport::owner_copy`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod caster_reads;
pub mod shots;
pub mod timer_facts;
pub mod unsaved_worn;

use super::spell_access_facts::OwnedCastRead;
use crate::durability::DurabilityError;
use crate::durability::character_cyclopedia::CyclopediaDiscovery;
use crate::durability::character_equipment::EquippedItem;
use crate::durability::character_equipment::MovementEquipmentSnapshot;
use crate::durability::character_equipment::RawLifecycleDurableFacts;
use crate::durability::character_equipment::WearFacts;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::character_quick_loot::DurableQuickLootSettings;
use crate::durability::imbuement::ImbuementElapsed;
use crate::durability::owner_watch::OwnerIdentity;
use crate::durability::owner_watch::OwnerStanding;
use crate::durability::owner_watch::OwnerWatch;
use crate::durability::owner_watch::WatchedSession;
use crate::durability::spell_field_policy::FieldWorldType;
use crate::durability::spell_items_abi::DurableInventoryConsumption;
use crate::durability::spell_items_abi::InventoryCustody;
use crate::durability::task_board::BountyTalismanSnapshot;
use crate::foundation::GameSessionId;
use crate::foundation::RuntimeScopeRefV1;
use crate::foundation::ScopeOwnershipGeneration;
use crate::gameplay_transport::AdmissionOwners;
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::time::Duration;
use tokio::time::Instant;

/// Without a successful proof read for this long the channel takes no step.
pub const HOLD_AFTER: Duration = Duration::from_secs(10);

/// Consecutive proof reads that must miss a session before its connection is closed. An
/// ordinary logout or transfer settles its own connection within this time.
pub const ENDED_READS: u8 = 3;

/// How long a cast is decided from one read of its caster.
pub const CAST_FOR: Duration = Duration::from_secs(60);

/// How long the Market shows one count of a depot. It decides no offer.
const MARKET_STOCK_FOR: Duration = Duration::from_secs(10);

/// An ended session is forgotten after this many proof reads.
pub const FORGOTTEN_READS: u8 = 60;

/// Which stored value a writer changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    All,
    /// What the Character's own commands may change: everything but the access facts, whose
    /// one command names them.
    Commanded,
    /// The worn equipment, and the quiver and the talisman that depend on it.
    Worn,
    Quiver,
    Proficiency,
    Talisman,
    Discovery,
    Pvp,
    Access,
}

/// Whose stored value a writer changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Whose {
    Session(GameSessionId),
    Character([u8; 16]),
    Everyone,
}

/// The Cyclopedia row with the fence it was read under.
pub struct DiscoveryCopy {
    pub fence: CurrentCharacterGameplayFence,
    pub row: CyclopediaDiscovery,
}

/// The account and the promotion that decide the Premium access of a session.
///
/// The access transition reads the account, the fence and the promotion only. The build, the
/// level and the equipment are those of the read and may be older than the stored ones.
pub struct AccessCopy {
    pub facts: RawLifecycleDurableFacts,
    pub promoted: bool,
}

/// What the last stored cast of a session, or a background read since, found about its caster.
pub struct CastCopy {
    pub read: OwnedCastRead,
    pub promoted: bool,
    pub talisman: BountyTalismanSnapshot,
    read_at: Instant,
}

/// The copies a cast is decided from.
pub struct KeptCaster {
    pub copy: Arc<CastCopy>,
    /// The last read that asked found no black skull, and no PvP state was written since.
    pub unskulled: bool,
    /// The entries of the worn quivers after the shots since. Absent when none was read.
    pub quiver: Option<Arc<Vec<EquippedItem>>>,
}

/// The PvP deadlines on the owner clock, with the fence they were read under.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PvpCopy {
    pub fence: CurrentCharacterGameplayFence,
    /// Absent while the Character has no stored PvP state.
    pub locks: Option<PvpLocks>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PvpLocks {
    pub logout: Option<SemanticTimeMicros>,
    pub pz: Option<SemanticTimeMicros>,
    pub kill: Option<SemanticTimeMicros>,
    pub revision: u64,
}

/// An entry, its quiver and its placement ordinal there.
pub type QuiverPlaces = BTreeMap<[u8; 16], ([u8; 16], u64)>;

/// The entries of the worn quivers.
#[derive(Debug, Clone)]
pub struct QuiverCopy {
    pub entries: Arc<Vec<EquippedItem>>,
    /// The slots that hold a quiver. Another container there is not read.
    pub slots: Vec<u8>,
    /// The quiver of each entry and its placement ordinal there. May name entries that are gone.
    pub places: Arc<QuiverPlaces>,
}

impl QuiverCopy {
    pub fn matches(&self, found: &[String]) -> bool {
        found
            .iter()
            .filter(|stamp| {
                stamp
                    .split_once(':')
                    .and_then(|(slot, _)| slot.parse::<u8>().ok())
                    .is_some_and(|slot| self.slots.contains(&slot))
            })
            .cloned()
            .eq(self.entries.iter().map(EquippedItem::quiver_stamp))
    }

    /// `None` unless the debit starts from the exact stored entry and leaves some of it.
    pub fn after(&self, spent: &DurableInventoryConsumption) -> Option<Self> {
        if !matches!(spent.custody, InventoryCustody::Container { .. }) {
            return None;
        }
        let mut entries = self.entries.as_ref().clone();
        let entry = entries.iter_mut().find(|entry| {
            entry.item_instance_id == spent.item_instance_id
                && entry.quantity == spent.quantity_before
                && entry.state_revision == spent.state_revision
        })?;
        entry.quantity = Some(spent.quantity_after).filter(|left| *left > 0)?;
        entry.state_revision = entry.state_revision.checked_add(1)?;
        Some(Self {
            entries: Arc::new(entries),
            slots: self.slots.clone(),
            places: Arc::clone(&self.places),
        })
    }
}

#[derive(Debug, Clone)]
pub struct TalismanCopy {
    pub snapshot: Arc<BountyTalismanSnapshot>,
    /// Absent while the Character has no Task Board.
    pub stamp: Option<String>,
}

/// The copies a swing is decided from.
pub struct SwingCopy {
    pub worn: Arc<MovementEquipmentSnapshot>,
    pub quiver: Arc<Vec<EquippedItem>>,
    pub talisman: Option<Arc<BountyTalismanSnapshot>>,
    /// The live tracks of the session hold every stored track.
    pub proficiency: bool,
}

/// The equipment that a held swing weapon was taken from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GearMark {
    moves: u64,
    /// The proof compares the stamps of this equipment once per second.
    watched: bool,
}

/// What is known about the equipment of a [`GearMark`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GearState {
    /// The worn equipment or the quiver changed, or may have.
    Moved,
    /// Unchanged, and the next proof would find a change that no writer named.
    Watched,
    /// No writer of this channel changed it. Nothing would find another one.
    Unwatched,
}

/// The stamps of the last swing read. They stay when a copy is dropped without a named change,
/// so the next proof can still judge what was read.
pub struct Gear {
    pub worn: String,
    pub quiver: QuiverCopy,
    since: Instant,
}

impl Gear {
    fn same(&self, worn: &str, quiver: &QuiverCopy) -> bool {
        let stamps = |copy: &QuiverCopy| -> Vec<String> {
            copy.entries
                .iter()
                .map(EquippedItem::quiver_stamp)
                .collect()
        };
        self.worn == worn
            && self.quiver.slots == quiver.slots
            && stamps(&self.quiver) == stamps(quiver)
    }
}

pub struct Worn {
    pub read: Arc<MovementEquipmentSnapshot>,
    pub stamp: String,
}

/// One session. `drops` moves with every drop and is never reused within the channel.
pub struct Entry {
    drops: u64,
    pub identity: Option<OwnerIdentity>,
    pub ended: u8,
    /// The external revision of the last proof read that judged this entry.
    external: Option<u64>,
    /// A full Cyclopedia landing has committed in this session.
    pub discovery_settled: bool,
    /// The command that runs now wrote nothing stored for this Character.
    keep: bool,
    /// Moves with every change of the worn equipment or the quiver, never with a mere drop.
    gear_moves: u64,
    pub gear: Option<Gear>,
    pub worn: Option<Worn>,
    /// The light of the items last known to be worn. A dropped copy leaves it: a light does not
    /// go out while the gear is read again.
    glow: Option<(u8, u8)>,
    pub quiver: Option<QuiverCopy>,
    /// Changes of gear that are not saved yet. A dropped copy leaves them.
    worn_moves: unsaved_worn::UnsavedWorn,
    /// Plain items that an equip in memory took off, as long as the worn copy stands.
    taken_off: BTreeMap<[u8; 16], WearFacts>,
    /// Shots whose use is not saved yet. A dropped copy leaves them.
    shots: shots::UnsavedShots,
    /// The stamp of the stored tracks; `states.proficiencies` holds their live values.
    pub proficiency: Option<String>,
    pub talisman: Option<TalismanCopy>,
    pub discovery: Option<Arc<DiscoveryCopy>>,
    pub pvp: Option<PvpCopy>,
    pub access: Option<Arc<AccessCopy>>,
    cast: Option<Arc<CastCopy>>,
    pub unskulled: bool,
    caster_reads: caster_reads::CasterReads,
    /// The Quick Loot settings. Only commands of the player that need everything saved write
    /// them, so they go before each of those.
    loot_settings: Option<Arc<DurableQuickLootSettings>>,
    market_stock: Option<MarketStock>,
}

/// The units of each item key that the depot of one town can sell.
pub struct MarketStock {
    town: u16,
    counted_at: Instant,
    units: Arc<BTreeMap<String, u64>>,
}

impl Entry {
    pub fn new(drops: u64) -> Self {
        Self {
            drops,
            identity: None,
            ended: 0,
            external: None,
            discovery_settled: false,
            keep: false,
            gear_moves: drops,
            gear: None,
            worn: None,
            glow: None,
            quiver: None,
            worn_moves: unsaved_worn::UnsavedWorn::default(),
            taken_off: BTreeMap::new(),
            shots: shots::UnsavedShots::default(),
            proficiency: None,
            talisman: None,
            discovery: None,
            pvp: None,
            access: None,
            cast: None,
            unskulled: false,
            caster_reads: caster_reads::CasterReads::default(),
            loot_settings: None,
            market_stock: None,
        }
    }

    /// Takes `worn` as what the player wears now, with its light.
    fn wear(&mut self, worn: Worn) {
        self.glow = Self::light_of(&worn.read);
        self.worn = Some(worn);
    }

    /// The brightest light among the worn items.
    fn light_of(read: &MovementEquipmentSnapshot) -> Option<(u8, u8)> {
        Self::brightest(
            read.equipment()
                .items
                .iter()
                .map(|item| super::item_view::appearance_of(&item.definition)),
        )
    }

    fn brightest(worn: impl Iterator<Item = u16>) -> Option<(u8, u8)> {
        worn.filter_map(oteryn_gameplay_world::item_light::worn_item_light)
            .reduce(|best, next| if next.0 > best.0 { next } else { best })
    }

    fn move_gear(&mut self, moves: u64) {
        self.gear_moves = moves;
        self.gear = None;
    }

    /// The kept caster while it may decide a cast.
    pub fn caster(&self) -> Option<&Arc<CastCopy>> {
        self.cast
            .as_ref()
            .filter(|cast| cast.read_at.elapsed() < CAST_FOR)
            .filter(|cast| {
                self.worn
                    .as_ref()
                    .is_none_or(|worn| cast.read.wears(worn.read.equipment()))
            })
    }

    pub fn clear(&mut self, part: Part) {
        // A cast reads the worn equipment, the quiver, the talisman, the account and the
        // promotion in one. Its other values are played in memory.
        if !matches!(part, Part::Proficiency | Part::Discovery | Part::Pvp) {
            self.cast = None;
        }
        match part {
            Part::All => {
                self.clear(Part::Commanded);
                self.access = None;
                self.loot_settings = None;
            }
            Part::Commanded => {
                self.clear(Part::Worn);
                self.proficiency = None;
                self.discovery = None;
                self.market_stock = None;
                self.clear(Part::Pvp);
            }
            Part::Worn => {
                self.worn = None;
                self.quiver = None;
                self.talisman = None;
                self.taken_off.clear();
            }
            Part::Quiver => self.quiver = None,
            Part::Proficiency => self.proficiency = None,
            Part::Talisman => self.talisman = None,
            Part::Discovery => self.discovery = None,
            Part::Pvp => {
                self.pvp = None;
                self.unskulled = false;
                self.caster_reads.forget_skull();
            }
            Part::Access => self.access = None,
        }
    }
}

#[derive(Default)]
pub struct World {
    drops: u64,
    pub publication: Option<String>,
    pub field_mode: Option<FieldWorldType>,
    /// The city of the World's robbery, as the last proof read found it.
    pub robbed_city: Option<String>,
}

#[derive(Default)]
pub struct Copies {
    /// Start of the last proof read that succeeded. `None` while nothing is proven: no copy is
    /// kept or used, and no step is held back.
    pub proven: Option<Instant>,
    /// Another owner holds the scope. Final for this channel.
    replaced: bool,
    pub world: World,
    pub facts: timer_facts::Facts,
    pub ordinary: timer_facts::Ordinary,
    pub sessions: HashMap<GameSessionId, Entry>,
    drops: u64,
}

impl Copies {
    fn next_drop(&mut self) -> u64 {
        self.drops = self.drops.wrapping_add(1);
        self.drops
    }

    pub fn drop_part(&mut self, whose: Whose, part: Part) {
        let drops = self.next_drop();
        let clear = |entry: &mut Entry| {
            entry.drops = drops;
            entry.clear(part);
            // A writer that names the equipment changed it. The others only leave it to be read
            // again: the stamps of the last read stay for the next proof.
            if matches!(part, Part::Worn | Part::Quiver) {
                entry.move_gear(drops);
            }
        };
        match whose {
            Whose::Session(session) => {
                if let Some(entry) = self.sessions.get_mut(&session) {
                    clear(entry);
                }
            }
            // An entry without an identity may belong to this Character: its read still runs.
            Whose::Character(character) => self
                .sessions
                .values_mut()
                .filter(|entry| {
                    entry
                        .identity
                        .is_none_or(|identity| identity.character == character)
                })
                .for_each(clear),
            Whose::Everyone => self.sessions.values_mut().for_each(clear),
        }
    }
}

/// The state of one session's copies before a read. Empty while nothing is proven.
#[derive(Debug, Clone, Copy)]
pub struct Note(pub Option<(GameSessionId, u64)>);

impl Note {
    /// True when copies could be used at the time of the note.
    pub fn proven(self) -> bool {
        self.0.is_some()
    }
}

/// The state of the World policy copy before a read.
#[derive(Debug, Clone, Copy)]
pub struct WorldNote(pub Option<u64>);

/// What one proof read was asked about.
pub struct Round {
    pub started: Instant,
    pub sessions: Vec<(GameSessionId, u64)>,
}

/// Drops the copy when the write it covers ends, whatever the outcome.
#[must_use = "the copy is dropped when this guard ends"]
pub struct Writing<'a> {
    pub copies: &'a OwnerCopies,
    whose: Whose,
    pub part: Part,
    pub armed: bool,
}

impl Writing<'_> {
    /// The write was refused before any SQL, so the copy still states what is stored.
    pub fn never_ran(mut self) {
        self.armed = false;
    }

    /// Takes the committed imbuement times instead of dropping the worn copy, when they
    /// follow exactly from the times the copy holds.
    pub fn imbuements_debited(mut self, debits: &[ImbuementElapsed]) {
        if let (Whose::Session(session), Some(mut copies)) = (self.whose, self.copies.lock()) {
            let drops = copies.next_drop();
            if let Some(entry) = copies.sessions.get_mut(&session) {
                entry.drops = drops;
                entry.worn = entry
                    .worn
                    .take()
                    .and_then(|worn| worn.read.with_imbuement_debits(debits))
                    .map(|read| Worn {
                        stamp: read.watch_stamp(),
                        read: Arc::new(read),
                    });
                if let Some(worn) = &entry.worn {
                    if let Some(gear) = entry.gear.as_mut() {
                        gear.worn.clone_from(&worn.stamp);
                        gear.since = Instant::now();
                    }
                } else {
                    entry.clear(Part::Worn);
                    entry.move_gear(drops);
                }
            }
            self.armed = false;
        }
    }

    /// Takes the committed count of one quiver entry instead of dropping the worn copy, when
    /// it follows exactly from the entry the copy holds.
    pub fn ammunition_spent(mut self, spent: &DurableInventoryConsumption) {
        if let (Whose::Session(session), Some(mut copies)) = (self.whose, self.copies.lock()) {
            let drops = copies.next_drop();
            if let Some(entry) = copies.sessions.get_mut(&session)
                && let Some(next) = entry.quiver.as_ref().and_then(|held| held.after(spent))
            {
                entry.drops = drops;
                if let Some(gear) = entry.gear.as_mut() {
                    gear.quiver = next.clone();
                    gear.since = Instant::now();
                }
                entry.quiver = Some(next);
                self.armed = false;
            }
        }
    }
}

impl Drop for Writing<'_> {
    fn drop(&mut self) {
        if self.armed {
            self.copies.drop_part(self.whose, self.part);
        }
    }
}

/// A leaf lock, never held across an await. Only the list of the Channel is locked under it, by
/// [`OwnerCopies::shoot`] and [`OwnerCopies::equip`].
#[derive(Default)]
pub struct OwnerCopies(pub Mutex<Copies>);

impl OwnerCopies {
    pub fn lock(&self) -> Option<MutexGuard<'_, Copies>> {
        self.0.lock().ok()
    }

    pub fn proven(&self) -> Option<MutexGuard<'_, Copies>> {
        self.lock().filter(|copies| {
            !copies.replaced
                && copies
                    .proven
                    .is_some_and(|started| started.elapsed() < HOLD_AFTER)
        })
    }

    /// True while the channel must take no step: another owner holds the scope, or the last
    /// successful proof read started too long ago. A poisoned lock can prove neither, so it
    /// holds too.
    pub fn holds(&self) -> bool {
        self.lock().is_none_or(|copies| {
            copies.replaced || copies.proven.is_some_and(|at| at.elapsed() >= HOLD_AFTER)
        })
    }

    /// True once several proof reads in a row found the session absent or terminal.
    pub fn session_ended(&self, session: GameSessionId) -> bool {
        self.lock().is_some_and(|copies| {
            copies
                .sessions
                .get(&session)
                .is_some_and(|entry| entry.ended >= ENDED_READS)
        })
    }

    /// Take before a read whose value will be installed.
    pub fn note(&self, session: GameSessionId) -> Note {
        let Some(mut copies) = self.proven() else {
            return Note(None);
        };
        let first = copies.next_drop();
        let entry = copies
            .sessions
            .entry(session)
            .or_insert_with(|| Entry::new(first));
        Note(Some((session, entry.drops)))
    }

    /// False when a writer dropped the copy after `note`: the value read since may be old and
    /// must be read again.
    pub fn unmoved(&self, note: Note) -> bool {
        let Some((session, drops)) = note.0 else {
            return true;
        };
        self.lock().is_some_and(|copies| {
            copies
                .sessions
                .get(&session)
                .is_none_or(|entry| entry.drops == drops)
        })
    }

    fn install(
        &self,
        note: Note,
        session: GameSessionId,
        identity: OwnerIdentity,
        value: impl FnOnce(&mut Entry, u64),
    ) {
        let (Some((noted, drops)), Some(mut copies)) = (note.0, self.proven()) else {
            return;
        };
        let moves = copies.next_drop();
        if let Some(entry) = copies.sessions.get_mut(&noted)
            && noted == session
            && entry.drops == drops
            && entry.ended == 0
        {
            if entry.identity != Some(identity) {
                entry.clear(Part::All);
                if entry.identity.is_some() {
                    entry.move_gear(moves);
                }
                entry.identity = Some(identity);
            }
            value(entry, moves);
        }
    }

    pub fn install_worn(&self, note: Note, read: &Arc<MovementEquipmentSnapshot>) {
        let fence = read.fence();
        let worn = Worn {
            stamp: read.watch_stamp(),
            read: Arc::clone(read),
        };
        self.install(note, fence.game_session_id, fence.into(), |entry, moves| {
            if entry
                .gear
                .as_ref()
                .is_some_and(|gear| gear.worn != worn.stamp)
            {
                entry.move_gear(moves);
            }
            if entry
                .worn
                .as_ref()
                .is_some_and(|held| held.stamp != worn.stamp)
            {
                entry.clear(Part::Worn);
            }
            entry.wear(worn);
        });
    }

    /// Lets the worn items shine from a look, before the first command keeps the worn equipment.
    pub fn first_glow(&self, note: Note, read: &MovementEquipmentSnapshot) {
        let (Some((session, drops)), Some(mut copies)) = (note.0, self.proven()) else {
            return;
        };
        if let Some(entry) = copies.sessions.get_mut(&session)
            && entry.drops == drops
            && entry.ended == 0
            && entry.worn.is_none()
            && entry.glow.is_none()
        {
            entry.glow = Entry::light_of(read);
        }
    }

    /// Lets the worn items shine from the inventory that a join sends, before any other read of
    /// the gear. A light only draws, so it needs no proof. A copy that was dropped may have left
    /// an older light.
    pub fn join_glow(&self, session: GameSessionId, worn: impl Iterator<Item = u16>) {
        let Some(mut copies) = self.lock() else {
            return;
        };
        let first = copies.next_drop();
        let entry = copies
            .sessions
            .entry(session)
            .or_insert_with(|| Entry::new(first));
        if entry.worn.is_none() {
            entry.glow = Entry::brightest(worn);
        }
    }

    /// Installs one combined read. `proficiency` is absent when the tracks were not read.
    pub fn install_swing(
        &self,
        note: Note,
        read: &Arc<MovementEquipmentSnapshot>,
        quiver: QuiverCopy,
        talisman: Option<TalismanCopy>,
        proficiency: Option<String>,
    ) {
        let fence = read.fence();
        let worn = Worn {
            stamp: read.watch_stamp(),
            read: Arc::clone(read),
        };
        self.install(note, fence.game_session_id, fence.into(), |entry, moves| {
            if entry
                .gear
                .as_ref()
                .is_some_and(|gear| !gear.same(&worn.stamp, &quiver))
            {
                entry.move_gear(moves);
            }
            entry.gear = Some(Gear {
                worn: worn.stamp.clone(),
                quiver: quiver.clone(),
                since: Instant::now(),
            });
            entry.wear(worn);
            entry.quiver = Some(quiver);
            entry.talisman = talisman;
            if proficiency.is_some() {
                entry.proficiency = proficiency;
            }
        });
    }

    /// Take before a read of the worn equipment that no copy keeps.
    pub fn gear(&self, session: GameSessionId) -> Option<GearMark> {
        let mut copies = self.lock()?;
        let first = copies.next_drop();
        let entry = copies
            .sessions
            .entry(session)
            .or_insert_with(|| Entry::new(first));
        Some(GearMark {
            moves: entry.gear_moves,
            watched: false,
        })
    }

    /// The mark of the swing values read under `note`. `None` when a writer dropped them since:
    /// they may be old and must be read again.
    pub fn gear_of(&self, note: Note) -> Option<GearMark> {
        let (session, drops) = note.0?;
        let copies = self.lock()?;
        let entry = copies.sessions.get(&session)?;
        (entry.drops == drops).then_some(GearMark {
            moves: entry.gear_moves,
            watched: entry.gear.is_some(),
        })
    }

    pub fn gear_state(&self, session: GameSessionId, mark: GearMark) -> GearState {
        let Some(copies) = self.lock() else {
            return GearState::Moved;
        };
        match copies.sessions.get(&session) {
            Some(entry) if entry.gear_moves == mark.moves => {
                if mark.watched && entry.gear.is_some() {
                    GearState::Watched
                } else {
                    GearState::Unwatched
                }
            }
            _ => GearState::Moved,
        }
    }

    /// The swing copies, once the worn equipment and the quiver are both held.
    pub fn swing(&self, session: GameSessionId) -> Option<SwingCopy> {
        let copies = self.proven()?;
        let entry = copies.sessions.get(&session)?;
        Some(SwingCopy {
            worn: Arc::clone(&entry.worn.as_ref()?.read),
            quiver: Arc::clone(&entry.quiver.as_ref()?.entries),
            talisman: entry
                .talisman
                .as_ref()
                .map(|copy| Arc::clone(&copy.snapshot)),
            proficiency: entry.proficiency.is_some(),
        })
    }

    pub fn install_discovery(&self, note: Note, copy: Arc<DiscoveryCopy>) {
        let fence = copy.fence.item_fence();
        self.install(note, fence.game_session_id, (&fence).into(), |entry, _| {
            entry.discovery = Some(copy);
        });
    }

    pub fn install_pvp(&self, note: Note, copy: PvpCopy) {
        let fence = copy.fence.item_fence();
        self.install(note, fence.game_session_id, (&fence).into(), |entry, _| {
            entry.pvp = Some(copy);
        });
    }

    pub fn install_access(&self, note: Note, copy: &Arc<AccessCopy>) {
        let fence = &copy.facts.fence;
        self.install(note, fence.game_session_id, fence.into(), |entry, _| {
            entry.access = Some(Arc::clone(copy));
        });
    }

    pub fn access(&self, session: GameSessionId) -> Option<Arc<AccessCopy>> {
        self.proven()?.sessions.get(&session)?.access.clone()
    }

    /// Keeps what a stored cast or a background read found about its caster. `note` was taken
    /// before its first read; `unskulled` is absent when it did not ask for a black skull.
    pub fn install_cast(
        &self,
        note: Note,
        read: OwnedCastRead,
        (promoted, talisman): (bool, BountyTalismanSnapshot),
        unskulled: Option<bool>,
    ) {
        let fence = *read.fence();
        self.install(note, fence.game_session_id, (&fence).into(), |entry, _| {
            entry.cast = Some(Arc::new(CastCopy {
                read,
                promoted,
                talisman,
                read_at: Instant::now(),
            }));
            entry.unskulled = unskulled.unwrap_or(entry.unskulled);
            entry.caster_reads.kept(unskulled.is_some());
        });
    }

    /// The caster of the next cast. `None` once the worn equipment differs, and after
    /// [`CAST_FOR`]: the learned spells and the Wheel are read again then.
    pub fn caster(&self, session: GameSessionId) -> Option<KeptCaster> {
        let copies = self.proven()?;
        let entry = copies.sessions.get(&session)?;
        Some(KeptCaster {
            copy: Arc::clone(entry.caster()?),
            unskulled: entry.unskulled,
            quiver: entry
                .quiver
                .as_ref()
                .map(|quiver| Arc::clone(&quiver.entries)),
        })
    }

    pub fn worn(&self, session: GameSessionId) -> Option<Arc<MovementEquipmentSnapshot>> {
        let copies = self.proven()?;
        let worn = copies.sessions.get(&session)?.worn.as_ref()?;
        Some(Arc::clone(&worn.read))
    }

    /// The brightest light of the items that `session` wears. It only draws, so it needs no proof.
    pub fn glow(&self, session: GameSessionId) -> Option<(u8, u8)> {
        self.lock()?.sessions.get(&session)?.glow
    }

    pub fn loot_settings(&self, session: GameSessionId) -> Option<Arc<DurableQuickLootSettings>> {
        self.proven()?.sessions.get(&session)?.loot_settings.clone()
    }

    /// Only the running command of `session` calls this, after its own read.
    pub fn keep_loot_settings(
        &self,
        session: GameSessionId,
        settings: Arc<DurableQuickLootSettings>,
    ) {
        if let Some(mut copies) = self.proven()
            && let Some(entry) = copies.sessions.get_mut(&session)
        {
            entry.loot_settings = Some(settings);
        }
    }

    pub fn forget_loot_settings(&self, session: GameSessionId) {
        if let Some(mut copies) = self.lock()
            && let Some(entry) = copies.sessions.get_mut(&session)
        {
            entry.loot_settings = None;
        }
    }

    /// What the depot of `town` can sell, as counted for `session` a moment ago. No command that
    /// may have written an item has run since.
    pub fn market_stock(
        &self,
        session: GameSessionId,
        town: u16,
    ) -> Option<Arc<BTreeMap<String, u64>>> {
        self.proven()?
            .sessions
            .get(&session)?
            .market_stock
            .as_ref()
            .filter(|stock| stock.town == town && stock.counted_at.elapsed() < MARKET_STOCK_FOR)
            .map(|stock| Arc::clone(&stock.units))
    }

    /// Only the running command of `session` calls this, after its own count.
    pub fn keep_market_stock(
        &self,
        session: GameSessionId,
        town: u16,
        units: Arc<BTreeMap<String, u64>>,
    ) {
        if let Some(mut copies) = self.proven()
            && let Some(entry) = copies.sessions.get_mut(&session)
        {
            entry.market_stock = Some(MarketStock {
                town,
                counted_at: Instant::now(),
                units,
            });
        }
    }

    pub fn discovery(&self, session: GameSessionId) -> Option<Arc<DiscoveryCopy>> {
        self.proven()?.sessions.get(&session)?.discovery.clone()
    }

    pub fn pvp(&self, session: GameSessionId) -> Option<PvpCopy> {
        self.proven()?.sessions.get(&session)?.pvp
    }

    /// A full Cyclopedia landing committed: account milestones and the day's World rows are
    /// reconciled for this session.
    pub fn settle_discovery(&self, session: GameSessionId) {
        if let Some(mut copies) = self.proven()
            && let Some(entry) = copies.sessions.get_mut(&session)
        {
            entry.discovery_settled = true;
        }
    }

    pub fn discovery_settled(&self, session: GameSessionId) -> bool {
        self.proven().is_some_and(|copies| {
            copies
                .sessions
                .get(&session)
                .is_some_and(|entry| entry.discovery_settled)
        })
    }

    pub fn note_world(&self) -> WorldNote {
        WorldNote(self.proven().map(|copies| copies.world.drops))
    }

    pub fn install_world(&self, note: WorldNote, mode: FieldWorldType) {
        if let Some(mut copies) = self.proven()
            && note.0 == Some(copies.world.drops)
        {
            copies.world.field_mode = Some(mode);
        }
    }

    /// Whether the World's policy makes PvP optional. Only for a session whose authority a
    /// proof read confirms.
    pub fn optional_pvp(&self, session: GameSessionId) -> Option<bool> {
        self.field_mode(session)
            .map(|mode| mode == FieldWorldType::NoPvp)
    }

    pub fn field_mode(&self, session: GameSessionId) -> Option<FieldWorldType> {
        let copies = self.proven()?;
        copies.sessions.get(&session)?.identity?;
        copies.world.field_mode
    }

    /// Whether the World's current robbery concerns `city`. `None` while nothing is proven: the
    /// caller then reads the occurrence. Any Channel of the World can write it, so the answer
    /// may be as old as the last proof read and decides no money: a settlement proves the bank
    /// open again.
    pub fn robbery_in(&self, city: &str) -> Option<bool> {
        let copies = self.proven()?;
        Some(copies.world.robbed_city.as_deref() == Some(city))
    }

    /// Arm before a write of `part`.
    pub fn writing(&self, whose: Whose, part: Part) -> Writing<'_> {
        Writing {
            copies: self,
            whose,
            part,
            armed: true,
        }
    }

    pub fn drop_part(&self, whose: Whose, part: Part) {
        if let Some(mut copies) = self.lock() {
            copies.drop_part(whose, part);
        }
    }

    /// The command of `session` that runs now was answered from memory and wrote nothing that a
    /// copy holds. Only the end of the same command reads this.
    pub fn keep_after_command(&self, session: GameSessionId) {
        if let Some(mut copies) = self.lock()
            && let Some(entry) = copies.sessions.get_mut(&session)
        {
            entry.keep = true;
        }
    }

    /// A command of `session` ended. What it may have written goes from the copies.
    pub fn after_command(&self, session: GameSessionId) {
        if let Some(mut copies) = self.lock()
            && !copies
                .sessions
                .get_mut(&session)
                .is_some_and(|entry| std::mem::take(&mut entry.keep))
        {
            copies.drop_part(Whose::Session(session), Part::Commanded);
        }
    }

    pub fn forget(&self, session: GameSessionId) {
        if let Some(mut copies) = self.lock() {
            copies.sessions.remove(&session);
        }
    }

    pub fn begin_round(&self) -> Round {
        let started = Instant::now();
        let sessions = self.lock().map_or_else(Vec::new, |copies| {
            copies
                .sessions
                .iter()
                .filter(|(_, entry)| entry.ended < ENDED_READS)
                .map(|(session, entry)| (*session, entry.drops))
                .collect()
        });
        Round { started, sessions }
    }

    /// Applies one successful proof read. Returns true when another owner holds the scope.
    pub fn settle(&self, round: &Round, watch: &OwnerWatch) -> bool {
        let Some(mut copies) = self.lock() else {
            return false;
        };
        if watch.standing != OwnerStanding::Held {
            copies.drop_part(Whose::Everyone, Part::All);
            for entry in copies.sessions.values_mut() {
                entry.identity = None;
            }
            copies.world.drops = copies.drops;
            copies.world.field_mode = None;
            copies.world.robbed_city = None;
            copies.proven = None;
            copies.replaced |= watch.standing == OwnerStanding::Replaced;
            return copies.replaced;
        }
        copies.proven = Some(round.started);
        copies.world.robbed_city.clone_from(&watch.robbed_city);
        if copies.world.publication != watch.publication {
            copies.world.drops = copies.next_drop();
            copies.world.field_mode = None;
            copies.world.publication.clone_from(&watch.publication);
        }
        copies.sessions.retain(|_, entry| {
            if entry.ended >= ENDED_READS {
                entry.ended = entry.ended.saturating_add(1);
            }
            entry.ended < FORGOTTEN_READS
        });
        for (session, noted) in &round.sessions {
            let Some(found) = watch.sessions.iter().find(|row| row.session == *session) else {
                continue;
            };
            let drops = copies.next_drop();
            if let Some(entry) = copies.sessions.get_mut(session) {
                compare(entry, *noted, found, (round.started, drops));
            }
        }
        false
    }
}

/// Drops what one proof read contradicts. A copy dropped or replaced since the round began was
/// read later than the round's snapshot and is left for the next round.
fn compare(
    entry: &mut Entry,
    noted: u64,
    found: &WatchedSession,
    (started, drops): (Instant, u64),
) {
    entry.ended = if found.ended {
        entry.ended.saturating_add(1)
    } else {
        0
    };
    // Memory is ahead of the store by the gear and the shots that are not saved. No other write
    // of the worn rows runs until that gear is saved.
    let worn_behind = entry.worn_moves.await_save(found.worn.as_deref());
    let quiver = entry.shots.settled_stamps(&found.quiver);
    if found.identity == entry.identity {
        entry.shots.forget_saved(&found.quiver, started);
    }
    // The stamps of the last swing read are older than this snapshot, so another value is a
    // change, also while commands keep dropping the copies themselves.
    let changed = entry
        .gear
        .as_ref()
        .filter(|gear| gear.since < started && found.identity == entry.identity)
        .and_then(|gear| {
            if !worn_behind && found.worn.as_deref() != Some(gear.worn.as_str()) {
                Some(Part::Worn)
            } else {
                (!gear.quiver.matches(&quiver)).then_some(Part::Quiver)
            }
        });
    if let Some(part) = changed {
        entry.clear(part);
        entry.move_gear(drops);
    }
    let left = entry.drops != noted;
    if changed.is_some() {
        entry.drops = drops;
    }
    if left {
        return;
    }
    let external = entry.external.replace(found.external_revision);
    if entry.identity.is_none() {
        return;
    }
    if external != Some(found.external_revision) {
        // A writer outside the channel changed this Character and does not say which rows. The
        // first sight of a filled entry counts too: a write between its reads and this proof
        // would otherwise be taken for the revision they were read at.
        entry.drops = drops;
        entry.clear(Part::All);
    }
    if found.identity != entry.identity {
        entry.drops = drops;
        entry.identity = None;
        entry.clear(Part::All);
        entry.move_gear(drops);
        return;
    }
    let differs = [
        (
            !worn_behind
                && entry
                    .worn
                    .as_ref()
                    .is_some_and(|worn| found.worn.as_deref() != Some(worn.stamp.as_str())),
            Part::Worn,
        ),
        (
            entry
                .quiver
                .as_ref()
                .is_some_and(|copy| !copy.matches(&quiver)),
            Part::Quiver,
        ),
        (
            entry.proficiency.is_some() && found.proficiency != entry.proficiency,
            Part::Proficiency,
        ),
        (
            entry
                .talisman
                .as_ref()
                .is_some_and(|copy| found.talisman != copy.stamp),
            Part::Talisman,
        ),
        (
            entry
                .discovery
                .as_ref()
                .is_some_and(|copy| found.discovery.as_deref() != copy.row.occurrence()),
            Part::Discovery,
        ),
        (
            entry
                .pvp
                .is_some_and(|copy| found.pvp_revision != copy.locks.map(|locks| locks.revision)),
            Part::Pvp,
        ),
        (
            [
                entry.access.as_ref().map(|copy| copy.promoted),
                entry.cast.as_ref().map(|copy| copy.promoted),
            ]
            .into_iter()
            .flatten()
            .any(|promoted| found.promoted != promoted),
            Part::Access,
        ),
    ];
    for (_, part) in differs.into_iter().filter(|(differs, _)| *differs) {
        entry.drops = drops;
        entry.clear(part);
        if matches!(part, Part::Worn | Part::Quiver) {
            entry.move_gear(drops);
        }
    }
}

impl AdmissionOwners<'_, '_, '_> {
    /// Makes one proof read. True when another owner holds the scope.
    pub async fn prove_owner(
        &self,
        scope: RuntimeScopeRefV1,
        generation: ScopeOwnershipGeneration,
    ) -> Result<bool, DurabilityError> {
        let copies = &self.states.owner_copies;
        let round = copies.begin_round();
        let asked: Vec<GameSessionId> =
            round.sessions.iter().map(|(session, _)| *session).collect();
        let watch = self
            .root
            .read_owner_watch(self.character, self.holder, scope, generation, &asked)
            .await?;
        Ok(copies.settle(&round, &watch))
    }

    /// Keeps the answer of staff enforcement no older than one visibility round between two
    /// proofs. A failed read only sends the players to their own reads.
    pub async fn watch_ordinary_until(&self, until: Instant, failing: &mut bool) {
        while Instant::now() < until {
            let next = Instant::now() + timer_facts::ORDINARY_EVERY;
            if let Err(error) = self.refresh_ordinary().await
                && !*failing
            {
                super::operator_event(&format!("event=owner_watch_unavailable error={error:?}"));
                *failing = true;
            }
            tokio::time::sleep_until(next.min(until)).await;
        }
    }
}

/// One proof read per channel per second.
pub const READ_EVERY: Duration = Duration::from_secs(1);

impl AdmissionOwners<'_, '_, '_> {
    /// Makes one proof read per second. A failed read changes nothing but the age of the last
    /// proof.
    pub async fn keep_owner_proven(&self) {
        let (scope, generation) = {
            let runtime = self.runtime.lock().await;
            let binding = runtime.binding();
            (binding.runtime_scope(), binding.scope_generation())
        };
        if !matches!(scope, RuntimeScopeRefV1::Channel { .. }) {
            return std::future::pending().await;
        }
        let mut failing = false;
        loop {
            let next = Instant::now() + READ_EVERY;
            let read = match self.prove_owner(scope, generation).await {
                Ok(true) => {
                    super::operator_event("event=owner_watch_replaced");
                    self.runtime.lock().await.retire_owner_cycle();
                    return;
                }
                Ok(false) => self.refresh_timer_facts(scope.world_id()).await,
                Err(error) => Err(error),
            };
            match read {
                Ok(()) => failing = false,
                Err(error) => {
                    if !failing {
                        super::operator_event(&format!(
                            "event=owner_watch_unavailable error={error:?}"
                        ));
                    }
                    failing = true;
                }
            }
            self.watch_ordinary_until(next, &mut failing).await;
        }
    }
}

#[cfg(test)]
mod join_glow_tests {
    use super::OwnerCopies;
    use crate::foundation::GameSessionId;

    #[test]
    fn a_resume_replaces_the_light_of_a_dropped_copy() -> Result<(), String> {
        let mut id = [1; 16];
        (id[6], id[8]) = (0x70, 0x80);
        let session = GameSessionId::decode(&id).map_err(|error| format!("{error:?}"))?;
        let copies = OwnerCopies::default();
        copies.join_glow(session, [2_921].into_iter());
        assert_eq!(copies.glow(session), Some((7, 206)));
        copies.join_glow(session, [2_920].into_iter());
        assert_eq!(copies.glow(session), None);
        Ok(())
    }
}

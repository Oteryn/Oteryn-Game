//! Core part of `gameplay_transport::owner_copy::caster_reads`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::durability::character_equipment::CasterObservation;
use crate::durability::character_wheel::WheelRuleset;

/// How long after its login or its last cast a session is expected to cast.
pub const CASTS_WITHIN: Duration = Duration::from_secs(600);

/// A kept caster is read again at this age, well before [`CAST_FOR`] ends it.
pub const RENEW_AFTER: Duration = Duration::from_secs(45);

/// The reads of one session start at least this far apart, however often its copy is dropped.
pub const APART: Duration = Duration::from_secs(1);

/// The distance doubles with every read in a row that kept nothing, this many times at most.
const DOUBLED_AT_MOST: u32 = 3;

/// When the caster of one session is read.
#[derive(Default)]
pub struct CasterReads {
    /// The end of the time in which the session is expected to cast.
    until: Option<Instant>,
    /// No read starts before it.
    next: Option<Instant>,
    /// The reads since the last kept one.
    unkept: u32,
    /// Something has asked for a black skull since the last write of the PvP state.
    skull_known: bool,
}

impl CasterReads {
    pub(super) const fn forget_skull(&mut self) {
        self.skull_known = false;
    }

    /// What was read has been kept.
    pub fn kept(&mut self, asked_skull: bool) {
        self.unkept = 0;
        self.next = Some(Instant::now() + APART);
        self.skull_known |= asked_skull;
    }

    fn begin(&mut self, now: Instant) {
        self.next = Some(now + APART * (1_u32 << self.unkept.min(DOUBLED_AT_MOST)));
        self.unkept = self.unkept.saturating_add(1);
    }
}

impl Entry {
    /// Whether the caster is to be read now. `access` says that casts ask for the access facts.
    /// Gear that is not saved yet is not in the rows, so its save comes first.
    fn wants_caster(&self, now: Instant, access: bool) -> bool {
        let reads = &self.caster_reads;
        // The first proof of a filled entry drops it, so the read waits for that proof.
        self.external.is_some()
            && self.ended == 0
            && !self.worn_moves.owed()
            && reads.until.is_some_and(|until| now < until)
            && reads.next.is_none_or(|next| next <= now)
            && (!reads.skull_known
                || (access && self.access.is_none())
                || self
                    .caster()
                    .is_none_or(|cast| cast.read_at.elapsed() >= RENEW_AFTER))
    }
}

impl OwnerCopies {
    /// `session` casts now, or may soon.
    pub fn expect_casts(&self, session: GameSessionId) {
        let Some(mut copies) = self.lock() else {
            return;
        };
        let first = copies.next_drop();
        copies
            .sessions
            .entry(session)
            .or_insert_with(|| Entry::new(first))
            .caster_reads
            .until = Some(Instant::now() + CASTS_WITHIN);
    }

    /// The session whose caster is read next, with the note for that read. A session without a
    /// caster goes before one whose caster only gets old. The caller makes the read: the session
    /// is not named again before the next one is due.
    pub fn next_caster(&self, access: bool) -> Option<(GameSessionId, Note)> {
        let mut copies = self.proven()?;
        let now = Instant::now();
        let (session, entry) = copies
            .sessions
            .iter_mut()
            .filter(|(_, entry)| entry.wants_caster(now, access))
            .min_by_key(|(_, entry)| (entry.caster().is_some(), entry.caster_reads.next))?;
        entry.caster_reads.begin(now);
        Some((*session, Note(Some((*session, entry.drops)))))
    }

    /// Keeps one read as the next cast wants it, unless a write came after `note`.
    pub fn install_caster(
        &self,
        note: Note,
        read: CasterObservation,
        ruleset: Option<Arc<WheelRuleset>>,
    ) {
        let facts = read.facts;
        let access = Arc::new(AccessCopy {
            facts: RawLifecycleDurableFacts {
                account: facts.account,
                loyalty_points: facts.loyalty_points,
                equipment: facts.equipment.clone(),
                build: facts.build.clone(),
                level: facts.level,
                fence: facts.fence,
            },
            promoted: read.promoted,
        });
        let quiver = self.after_shots(facts.fence.game_session_id, read.quiver);
        self.install_cast(
            note,
            OwnedCastRead::ahead(facts, quiver, read.wheel, ruleset),
            (read.promoted, read.talisman),
            Some(!read.black_skull),
        );
        self.install_access(note, &access);
    }
}

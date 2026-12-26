//! What memory may take for the level and the total experience of a Character.
//!
//! An ordinary kill counts its experience from the value in memory and is saved later. That is
//! right only while nobody else has written the stored value, and while memory knows what it
//! still owes to the store. Both are kept here, once for each owner of a node and Character:
//!
//! - a read is kept only when no writer and no save ran since it began;
//! - a writer beside the save ([`direct_write`]) makes memory forget the value. While kills are
//!   unsaved it is refused as [`DurabilityError::RootNotReady`], which every caller tries again;
//! - every unsaved kill holds the value ([`Hold`]) until it is saved or lost.
//!
//! The save still compares the stored value with the one that the kills started from, so a mistake
//! here refuses a save and never pays twice.
use super::DurabilityError;
use super::channel_batch::ExperiencePoint;
use super::runtime_scope_assignment::{NodeIncarnationProof, NodeRegistrationFact};
use crate::domain::CharacterId;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

/// So many Characters, and those without an unsaved kill are forgotten.
const MANY: usize = 8_192;

#[derive(Debug, Default)]
struct State {
    /// What the store will hold once every unsaved kill is saved. `None`: read it first.
    point: Option<ExperiencePoint>,
    unsaved: usize,
    /// Moves with every write and every end of a kill, so an older read is never kept.
    version: u64,
}

type Shared = Arc<Mutex<State>>;
/// The Characters of each owner. Two owners never share a value: each has its own play.
type Owners = Vec<(NodeRegistrationFact, BTreeMap<[u8; 16], Shared>)>;

static OWNERS: LazyLock<Mutex<Owners>> = LazyLock::new(Mutex::default);

fn owners() -> MutexGuard<'static, Owners> {
    // Every change here is one step that cannot stop half way.
    OWNERS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn lock(shared: &Shared) -> MutexGuard<'_, State> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

fn find(owner: NodeRegistrationFact, character: CharacterId) -> Option<Shared> {
    owners()
        .iter()
        .find(|(known, _)| *known == owner)
        .and_then(|(_, characters)| characters.get(character.as_bytes()))
        .cloned()
}

/// Taken before a read of the stored value.
#[derive(Debug)]
pub struct ReadMark {
    shared: Shared,
    version: u64,
}

impl ReadMark {
    /// Keep what the read found. `false` when a writer or a save ran meanwhile, or while a kill is
    /// unsaved: memory is ahead of the store then.
    pub fn keep(&self, point: ExperiencePoint) -> bool {
        let mut state = lock(&self.shared);
        let good = state.version == self.version && state.unsaved == 0;
        if good {
            state.point = Some(point);
        }
        good
    }
}

/// The experience gate of one owner.
#[derive(Debug, Clone, Copy)]
pub struct ExperienceGate(NodeRegistrationFact);

impl ExperienceGate {
    #[must_use]
    pub const fn of(node: &NodeIncarnationProof) -> Self {
        Self::of_owner(node.fact())
    }

    #[must_use]
    pub const fn of_owner(owner: NodeRegistrationFact) -> Self {
        Self(owner)
    }

    pub fn begin_read(self, character: CharacterId) -> ReadMark {
        let mut owners = owners();
        let index = owners
            .iter()
            .position(|(owner, _)| *owner == self.0)
            .unwrap_or(owners.len());
        if index == owners.len() {
            owners.push((self.0, BTreeMap::new()));
        }
        let characters = &mut owners[index].1;
        if characters.len() >= MANY {
            // A mark that somebody still has keeps its own state, which nobody looks up again.
            characters.retain(|_, shared| lock(shared).unsaved > 0);
        }
        let shared = Arc::clone(characters.entry(*character.as_bytes()).or_default());
        drop(owners);
        let version = lock(&shared).version;
        ReadMark { shared, version }
    }

    /// The level and total of `character` now, unsaved kills included.
    #[must_use]
    pub fn point(self, character: CharacterId) -> Option<ExperiencePoint> {
        find(self.0, character).and_then(|shared| lock(&shared).point)
    }

    /// The level and total with unsaved kills. `None` when the stored value is as new.
    #[must_use]
    pub fn unsaved_point(self, character: CharacterId) -> Option<ExperiencePoint> {
        let shared = find(self.0, character)?;
        let state = lock(&shared);
        state.point.filter(|_| state.unsaved > 0)
    }

    /// One kill of `character` from `before` to `after`. `None` when `before` is not what memory
    /// has: nothing was changed then.
    #[must_use]
    pub fn take_step(
        self,
        character: CharacterId,
        before: ExperiencePoint,
        after: ExperiencePoint,
    ) -> Option<Hold> {
        let shared = find(self.0, character)?;
        let mut state = lock(&shared);
        if state.point != Some(before) {
            return None;
        }
        state.point = Some(after);
        state.unsaved += 1;
        drop(state);
        Some(Hold {
            shared,
            ended: AtomicBool::new(false),
        })
    }
}

/// A writer of the stored level or total, called inside its transaction with the rows locked and
/// before it writes. `node` is `None` for a writer that no owner of a Channel runs.
pub(super) fn direct_write(
    node: Option<&NodeIncarnationProof>,
    character: &[u8; 16],
) -> Result<(), DurabilityError> {
    let found: Vec<Shared> = owners()
        .iter()
        .filter(|(owner, _)| node.is_none_or(|node| node.fact() == *owner))
        .filter_map(|(_, characters)| characters.get(character).cloned())
        .collect();
    for shared in &found {
        if lock(shared).unsaved > 0 {
            return Err(DurabilityError::RootNotReady);
        }
    }
    for shared in &found {
        let mut state = lock(shared);
        // A kill between the two looks: its save would be refused after this write.
        if state.unsaved > 0 {
            return Err(DurabilityError::RootNotReady);
        }
        state.point = None;
        state.version += 1;
    }
    Ok(())
}

/// One unsaved kill of one Character. Dropped without [`Hold::saved`] it was lost, and the stored
/// value has to be read again.
#[derive(Debug)]
pub struct Hold {
    shared: Shared,
    ended: AtomicBool,
}

impl Hold {
    /// The save that holds this kill is committed.
    pub fn saved(&self) {
        self.end(true);
    }

    fn end(&self, saved: bool) {
        if self.ended.swap(true, Ordering::AcqRel) {
            return;
        }
        let mut state = lock(&self.shared);
        state.unsaved = state.unsaved.saturating_sub(1);
        state.version += 1;
        if !saved {
            state.point = None;
        }
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.end(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foundation::NodeId;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const LOW: ExperiencePoint = ExperiencePoint {
        level: 8,
        total: 4_200,
    };
    const HIGH: ExperiencePoint = ExperiencePoint {
        level: 9,
        total: 6_400,
    };

    /// Every case has an owner of its own, because all tests of a process share the map.
    fn gate(seed: u8) -> Result<(ExperienceGate, CharacterId), Box<dyn std::error::Error>> {
        let id = |last| {
            let mut bytes = [seed; 16];
            bytes[6] = 0x70;
            bytes[8] = 0x80;
            bytes[15] = last;
            bytes
        };
        let node = NodeId::decode(&id(1))?;
        Ok((
            ExperienceGate::of_owner(NodeRegistrationFact::new(node, 1)),
            CharacterId::from_bytes(id(2))?,
        ))
    }

    #[test]
    fn a_read_counts_only_when_nobody_wrote_since_it_began() -> TestResult {
        let (gate, character) = gate(0xa1)?;
        assert_eq!(gate.point(character), None);
        let old = gate.begin_read(character);
        assert!(direct_write(None, character.as_bytes()).is_ok());
        assert!(!old.keep(LOW));
        assert_eq!(gate.point(character), None);
        assert!(gate.begin_read(character).keep(HIGH));
        assert_eq!(gate.point(character), Some(HIGH));
        assert_eq!(gate.unsaved_point(character), None);
        Ok(())
    }

    #[test]
    fn an_unsaved_kill_keeps_every_other_writer_out() -> TestResult {
        let (gate, character) = gate(0xa2)?;
        assert!(gate.take_step(character, LOW, HIGH).is_none());
        let read = gate.begin_read(character);
        assert!(read.keep(LOW));
        assert!(gate.take_step(character, HIGH, LOW).is_none());
        let hold = gate.take_step(character, LOW, HIGH).ok_or("a step")?;
        assert_eq!(gate.unsaved_point(character), Some(HIGH));
        assert!(matches!(
            direct_write(None, character.as_bytes()),
            Err(DurabilityError::RootNotReady)
        ));
        // The store is behind, so a read of it says nothing.
        assert!(!gate.begin_read(character).keep(LOW));
        hold.saved();
        assert_eq!(gate.point(character), Some(HIGH));
        assert_eq!(gate.unsaved_point(character), None);
        // A read that began before the save may have seen the store before it.
        assert!(!read.keep(LOW));
        assert!(direct_write(None, character.as_bytes()).is_ok());
        assert_eq!(gate.point(character), None);
        // The end of a saved kill changes nothing twice.
        drop(hold);
        assert!(gate.begin_read(character).keep(LOW));
        Ok(())
    }

    #[test]
    fn a_lost_kill_makes_memory_read_again() -> TestResult {
        let (gate, character) = gate(0xa3)?;
        assert!(gate.begin_read(character).keep(LOW));
        let first = gate.take_step(character, LOW, HIGH).ok_or("a step")?;
        let second = gate.take_step(character, HIGH, HIGH).ok_or("a step")?;
        first.saved();
        drop(second);
        assert_eq!(gate.point(character), None);
        assert!(direct_write(None, character.as_bytes()).is_ok());
        Ok(())
    }

    #[test]
    fn two_owners_do_not_share_a_value() -> TestResult {
        let ((one, character), (other, _)) = (gate(0xa4)?, gate(0xa5)?);
        assert!(one.begin_read(character).keep(LOW));
        assert_eq!(other.point(character), None);
        Ok(())
    }
}

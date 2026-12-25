//! The pictures that a Channel keeps, each for one session and for a short time.
use super::{KillPicture, KillWorld};
use crate::domain::CharacterId;
use crate::foundation::GameSessionId;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// So old a picture may be. It bounds how late a writer of another process is noticed.
const FRESH: Duration = Duration::from_secs(3);

struct Copy {
    session: GameSessionId,
    picture: Arc<KillPicture>,
    used: bool,
}

/// What was forgotten while a read ran.
#[derive(Default)]
struct Touched {
    everyone: bool,
    sessions: BTreeSet<[u8; 16]>,
}

#[derive(Default)]
struct Copies {
    characters: BTreeMap<CharacterId, Copy>,
    world: Option<Arc<KillWorld>>,
    reads: BTreeMap<u64, Touched>,
    next_read: u64,
}

/// The pictures of one Channel. A leaf lock, never held over an await.
///
/// A writer in this process forgets the picture before it begins and after it ended. A picture
/// that was read meanwhile is not kept.
#[derive(Default)]
pub struct KillCopies(Mutex<Copies>);

/// The pictures of everybody whom a kill may reward.
#[derive(Clone)]
pub struct KillGroup {
    pub pictures: BTreeMap<CharacterId, Arc<KillPicture>>,
    pub world: Arc<KillWorld>,
}

/// A read of pictures on its way.
pub struct CopyRead<'c> {
    copies: &'c KillCopies,
    number: u64,
}

impl KillCopies {
    fn lock(&self) -> MutexGuard<'_, Copies> {
        // Every change here is one step that cannot stop half way.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The pictures of `wanted` and of every other Character of `local` in one of their parties.
    /// `None` when one is missing or old, or when two of a party do not show the same party.
    #[must_use]
    pub fn group(
        &self,
        wanted: &[CharacterId],
        local: &BTreeMap<CharacterId, GameSessionId>,
    ) -> Option<KillGroup> {
        let mut copies = self.lock();
        let world = Arc::clone(copies.world.as_ref()?);
        if world.read_at().elapsed() >= FRESH {
            return None;
        }
        let mut pictures = BTreeMap::new();
        for character in wanted {
            let session = local.get(character)?;
            let picture = Arc::clone(copies.fresh(*character, *session)?);
            let party = picture.party();
            for member in &party.members {
                let Ok(id) = CharacterId::from_bytes(member.character) else {
                    return None;
                };
                let Some(session) = local.get(&id) else {
                    continue;
                };
                let other = copies.fresh(id, *session)?;
                let theirs = other.party();
                if (theirs.party_id, theirs.revision, theirs.shared_xp_enabled)
                    != (party.party_id, party.revision, party.shared_xp_enabled)
                {
                    return None;
                }
                pictures.insert(id, Arc::clone(other));
            }
            pictures.insert(*character, picture);
        }
        for character in pictures.keys() {
            if let Some(copy) = copies.characters.get_mut(character) {
                copy.used = true;
            }
        }
        Some(KillGroup { pictures, world })
    }

    #[must_use]
    pub fn begin_read(&self) -> CopyRead<'_> {
        let mut copies = self.lock();
        let number = copies.next_read;
        copies.next_read += 1;
        copies.reads.insert(number, Touched::default());
        CopyRead {
            copies: self,
            number,
        }
    }

    /// Something of the Character of `session` changes or changed, or the session ended.
    pub fn forget(&self, session: GameSessionId) {
        let mut copies = self.lock();
        copies.characters.retain(|_, copy| copy.session != session);
        for touched in copies.reads.values_mut() {
            touched.sessions.insert(*session.as_bytes());
        }
    }

    /// A party changed. Whoever is in one may see another party now.
    pub fn forget_all(&self) {
        let mut copies = self.lock();
        copies.characters.clear();
        for touched in copies.reads.values_mut() {
            touched.everyone = true;
        }
    }
}

impl Copies {
    fn fresh(&self, character: CharacterId, session: GameSessionId) -> Option<&Arc<KillPicture>> {
        self.characters
            .get(&character)
            .filter(|copy| {
                copy.session == session
                    && copy.picture.read_at().elapsed() < FRESH
                    // Each kill may take the last of a bonus.
                    && !(copy.used && copy.picture.prey_ends_soon())
            })
            .map(|copy| &copy.picture)
    }
}

impl CopyRead<'_> {
    /// Keep what the read found, for the sessions that `local` names and nobody forgot meanwhile.
    pub fn keep(
        self,
        pictures: BTreeMap<CharacterId, KillPicture>,
        world: KillWorld,
        local: &BTreeMap<CharacterId, GameSessionId>,
    ) {
        let mut copies = self.copies.lock();
        let touched = copies.reads.remove(&self.number).unwrap_or_default();
        // Old ones go here, so nobody who left stays.
        let now = Instant::now();
        copies
            .characters
            .retain(|_, copy| now.saturating_duration_since(copy.picture.read_at()) < FRESH);
        copies.world = Some(Arc::new(world));
        if touched.everyone {
            return;
        }
        for (character, picture) in pictures {
            if let Some(session) = local.get(&character)
                && !touched.sessions.contains(session.as_bytes())
            {
                copies.characters.insert(
                    character,
                    Copy {
                        session: *session,
                        picture: Arc::new(picture),
                        used: false,
                    },
                );
            }
        }
    }
}

impl Drop for CopyRead<'_> {
    fn drop(&mut self) {
        self.copies.lock().reads.remove(&self.number);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "the ids are fixed and valid")]
mod tests {
    use super::*;
    use crate::durability::task_board::BountyTalismanSnapshot;
    use crate::foundation::{PartyMemberSnapshot, PartyPresence, PartySnapshot};
    use oteryn_gameplay_quests::quest::task_board::full::WantedKills;

    fn bytes(seed: u8) -> [u8; 16] {
        let mut value = [seed; 16];
        value[6] = 0x70;
        value[8] = 0x80;
        value
    }

    fn character(seed: u8) -> CharacterId {
        CharacterId::from_bytes(bytes(seed)).unwrap()
    }

    fn session(seed: u8) -> GameSessionId {
        GameSessionId::decode(&bytes(seed)).unwrap()
    }

    fn local(seeds: &[u8]) -> BTreeMap<CharacterId, GameSessionId> {
        seeds
            .iter()
            .map(|seed| (character(*seed), session(seed + 100)))
            .collect()
    }

    /// `members` is empty for a Character without a party.
    fn picture(own: u8, members: &[u8], revision: u64) -> KillPicture {
        let grouped = !members.is_empty();
        KillPicture {
            read_at: Instant::now(),
            counts: true,
            stamina: 2_520,
            daily: Vec::new(),
            store: Vec::new(),
            boost_minutes: false,
            prey: Vec::new(),
            talisman: BountyTalismanSnapshot::default(),
            wanted: WantedKills::default(),
            masteries: Vec::new(),
            party: PartySnapshot {
                world: bytes(90),
                character: bytes(own),
                party_id: grouped.then_some(bytes(80)),
                revision: grouped.then_some(revision),
                leader: members.first().map(|seed| bytes(*seed)),
                members: members
                    .iter()
                    .map(|seed| PartyMemberSnapshot {
                        character: bytes(*seed),
                        invitation_order: u64::from(*seed),
                        presence_revision: 1,
                        presence: PartyPresence::Offline,
                        channel: None,
                    })
                    .collect(),
                shared_xp_enabled: grouped,
                observed_database_micros: 1,
            },
            leader_blocked: false,
        }
    }

    fn world() -> KillWorld {
        KillWorld {
            read_at: Instant::now(),
            bonus: false,
            counted: BTreeSet::new(),
        }
    }

    fn keep(copies: &KillCopies, pictures: Vec<(u8, KillPicture)>, seeds: &[u8]) {
        let pictures = pictures
            .into_iter()
            .map(|(seed, picture)| (character(seed), picture))
            .collect();
        copies.begin_read().keep(pictures, world(), &local(seeds));
    }

    #[test]
    fn a_group_needs_every_local_member_with_the_same_party() {
        let copies = KillCopies::default();
        let here = local(&[1, 2]);
        assert!(copies.group(&[character(1)], &here).is_none());
        keep(&copies, vec![(1, picture(1, &[1, 2, 3], 4))], &[1, 2]);
        assert!(copies.group(&[character(1)], &here).is_none());
        keep(&copies, vec![(2, picture(2, &[1, 2, 3], 5))], &[1, 2]);
        assert!(copies.group(&[character(1)], &here).is_none());
        keep(&copies, vec![(2, picture(2, &[1, 2, 3], 4))], &[1, 2]);
        // The third one plays elsewhere.
        assert_eq!(
            copies
                .group(&[character(1)], &here)
                .map(|group| group.pictures.len()),
            Some(2)
        );
    }

    #[test]
    fn a_change_during_the_read_keeps_nothing_of_that_session() {
        let copies = KillCopies::default();
        let here = local(&[1, 2]);
        let read = copies.begin_read();
        copies.forget(session(101));
        read.keep(
            [
                (character(1), picture(1, &[], 0)),
                (character(2), picture(2, &[], 0)),
            ]
            .into(),
            world(),
            &here,
        );
        assert!(copies.group(&[character(1)], &here).is_none());
        assert!(copies.group(&[character(2)], &here).is_some());
        let read = copies.begin_read();
        copies.forget_all();
        read.keep([(character(2), picture(2, &[], 0))].into(), world(), &here);
        assert!(copies.group(&[character(2)], &here).is_none());
    }

    #[test]
    fn a_new_session_and_an_old_picture_are_read_again() {
        let copies = KillCopies::default();
        keep(&copies, vec![(1, picture(1, &[], 0))], &[1]);
        let newer = [(character(1), session(7))].into();
        assert!(copies.group(&[character(1)], &newer).is_none());
        assert!(copies.group(&[character(1)], &local(&[1])).is_some());
        let Some(before) = Instant::now().checked_sub(FRESH) else {
            return;
        };
        let old = KillPicture {
            read_at: before,
            ..picture(1, &[], 0)
        };
        keep(&copies, vec![(1, old)], &[1]);
        assert!(copies.group(&[character(1)], &local(&[1])).is_none());
    }

    #[test]
    fn a_prey_bonus_near_its_end_serves_one_kill() {
        let copies = KillCopies::default();
        let mut hunter = picture(1, &[], 0);
        hunter.prey = vec![super::super::PreySlot {
            creature: "oteryn:creature.rat".to_owned(),
            slot: 0,
            epoch: 1,
            grade: 1,
            percent: 13,
            premium_only: false,
            ends_soon: true,
        }];
        keep(&copies, vec![(1, hunter)], &[1]);
        assert!(copies.group(&[character(1)], &local(&[1])).is_some());
        assert!(copies.group(&[character(1)], &local(&[1])).is_none());
    }
}

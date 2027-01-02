//! One read of PostgreSQL and one drawing of the runtime serve every observer of the Channel.
use super::{PartyIconUpdates, token};
use crate::durability::world_party::PartyIconFacts;
use crate::foundation::{ChannelRuntimeV1, RuntimeScopeRefV1};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

/// A committed change that nobody announced (a skull, a level) shows after this long.
const FACTS_REFRESH: Duration = Duration::from_millis(500);
/// Facts that cannot be renewed stay in use this long.
const FACTS_KEPT: Duration = Duration::from_secs(5);
/// Shorter than the visibility tick that asks for it, so each tick sees the present positions.
const SCENE_REFRESH: Duration = Duration::from_millis(200);

/// The Channel whose rows and players were read, with its ownership generation.
pub type SceneKey = (RuntimeScopeRefV1, u64);

/// One visible player, without what depends on the observer.
pub struct PartyIconPeer {
    pub entity: EntityRef,
    pub leads: bool,
    pub party: Option<[u8; 16]>,
    pub shared_xp: bool,
    /// Whether shared experience reaches the whole party, and this player.
    pub all_eligible: bool,
    pub eligible: bool,
}

pub struct PartyIconScene {
    facts: Arc<Facts>,
    drawn: Instant,
    pub peers: BTreeMap<[u8; 16], PartyIconPeer>,
}

impl PartyIconScene {
    pub fn facts(&self) -> &PartyIconFacts {
        &self.facts.read
    }
}

pub struct Facts {
    key: SceneKey,
    started: Instant,
    read: PartyIconFacts,
}

impl std::ops::Deref for Facts {
    type Target = PartyIconFacts;
    fn deref(&self) -> &PartyIconFacts {
        &self.read
    }
}

#[derive(Default)]
pub(super) struct Board {
    facts: Option<Arc<Facts>>,
    scene: Option<Arc<PartyIconScene>>,
    reading: bool,
    refused: Option<Instant>,
}

/// What one observer does for its icons now.
pub enum IconTurn<'a> {
    Draw(Arc<Facts>),
    /// Nobody else reads: this observer reads for the whole Channel.
    Read(ReadTurn<'a>),
    /// Another observer reads, or the last read was refused.
    Wait,
}

/// The right to the Channel's one read. A dropped turn leaves it to the next observer.
pub struct ReadTurn<'a> {
    updates: &'a PartyIconUpdates,
    key: SceneKey,
    started: Instant,
}

impl ReadTurn<'_> {
    pub fn finish(self, read: PartyIconFacts) -> Arc<Facts> {
        let facts = Arc::new(Facts {
            key: self.key,
            started: self.started,
            read,
        });
        if let Ok(mut board) = self.updates.scene.lock() {
            board.facts = Some(Arc::clone(&facts));
            board.refused = None;
        }
        facts
    }

    /// The read failed for a reason that a repetition within the same tick does not cure.
    pub fn refuse(self) {
        if let Ok(mut board) = self.updates.scene.lock() {
            board.refused = Some(Instant::now());
        }
    }
}

impl Drop for ReadTurn<'_> {
    fn drop(&mut self) {
        if let Ok(mut board) = self.updates.scene.lock() {
            board.reading = false;
        }
    }
}

impl PartyIconUpdates {
    /// Reuse the Channel's existing party read without issuing another query for STEP.
    pub fn cached_party_step_relation(
        &self,
        runtime: &ChannelRuntimeV1,
        mover: [u8; 16],
        occupant: [u8; 16],
    ) -> Option<bool> {
        let binding = runtime.binding();
        let recipients = self.recipients.lock().ok()?;
        let board = self.scene.lock().ok()?;
        let facts = board.facts.as_ref()?;
        if facts.key != (binding.runtime_scope(), binding.scope_generation().get())
            || facts.started.elapsed() >= FACTS_KEPT
        {
            return None;
        }
        let mover_party = &facts.players.get(&mover)?.party;
        let occupant_party = &facts.players.get(&occupant)?.party;
        if [mover, occupant].into_iter().any(|character| {
            recipients
                .get(&token(character))
                .and_then(|recipient| recipient.told)
                .is_some_and(|told| told >= facts.started)
        }) {
            return Some(false);
        }
        let read_at = facts.started.into_std();
        if runtime.party_changed_since(mover_party, read_at)
            || runtime.party_changed_since(occupant_party, read_at)
        {
            return None;
        }
        Some(mover_party.party_id.is_some() && mover_party.party_id == occupant_party.party_id)
    }

    /// Facts read after this observer was last told of a change, or the turn to read them.
    pub fn icon_turn(&self, key: SceneKey, observer: [u8; 16]) -> IconTurn<'_> {
        let told = self
            .recipients
            .lock()
            .ok()
            .and_then(|recipients| recipients.get(&token(observer))?.told);
        let now = Instant::now();
        let Ok(mut board) = self.scene.lock() else {
            return IconTurn::Wait;
        };
        let usable = board
            .facts
            .as_ref()
            .filter(|facts| {
                facts.key == key
                    && facts.players.contains_key(&observer)
                    && told.is_none_or(|told| facts.started > told)
                    && now.duration_since(facts.started) < FACTS_KEPT
            })
            .map(Arc::clone);
        if let Some(facts) = &usable
            && now.duration_since(facts.started) < FACTS_REFRESH
        {
            return IconTurn::Draw(Arc::clone(facts));
        }
        let refused = board
            .refused
            .is_some_and(|refused| now.duration_since(refused) < FACTS_REFRESH);
        if board.reading || refused {
            return usable.map_or(IconTurn::Wait, IconTurn::Draw);
        }
        board.reading = true;
        IconTurn::Read(ReadTurn {
            updates: self,
            key,
            started: now,
        })
    }

    /// The last drawing of these facts while it is young enough.
    pub fn icon_scene(&self, facts: &Arc<Facts>) -> Option<Arc<PartyIconScene>> {
        let board = self.scene.lock().ok()?;
        board
            .scene
            .as_ref()
            .filter(|scene| {
                Arc::ptr_eq(&scene.facts, facts) && scene.drawn.elapsed() < SCENE_REFRESH
            })
            .map(Arc::clone)
    }

    pub fn draw_icon_scene(
        &self,
        facts: Arc<Facts>,
        peers: BTreeMap<[u8; 16], PartyIconPeer>,
    ) -> Arc<PartyIconScene> {
        let scene = Arc::new(PartyIconScene {
            facts,
            drawn: Instant::now(),
            peers,
        });
        if let Ok(mut board) = self.scene.lock() {
            board.scene = Some(Arc::clone(&scene));
        }
        scene
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::durability::world_party::PartyIconPlayer;
    use crate::foundation::{ChannelId, PartySnapshot, WorldId};

    fn id(tag: u8) -> [u8; 16] {
        let mut bytes = [tag; 16];
        bytes[6] = 0x70;
        bytes[8] = 0x80;
        bytes
    }

    fn facts_of(players: &[[u8; 16]]) -> PartyIconFacts {
        PartyIconFacts {
            players: players
                .iter()
                .map(|character| {
                    let party = PartySnapshot {
                        world: id(1),
                        character: *character,
                        party_id: None,
                        revision: None,
                        leader: None,
                        shared_xp_enabled: false,
                        members: Vec::new(),
                        observed_database_micros: 0,
                    };
                    let player = PartyIconPlayer {
                        party,
                        level: None,
                        skull: 0,
                        pz_blocked: false,
                    };
                    (*character, player)
                })
                .collect(),
            ..PartyIconFacts::default()
        }
    }

    #[tokio::test(start_paused = true)]
    async fn one_read_serves_the_channel_until_an_observer_is_told_of_a_change()
    -> Result<(), Box<dyn std::error::Error>> {
        let key = (
            RuntimeScopeRefV1::Channel {
                world_id: WorldId::decode(&id(1)).map_err(|error| format!("{error:?}"))?,
                channel_id: ChannelId::decode(&id(2)).map_err(|error| format!("{error:?}"))?,
            },
            1,
        );
        let [first, second, late] = [id(3), id(4), id(5)];
        let updates = PartyIconUpdates::default();
        let _subscription = updates.subscribe(second).ok_or("subscription")?;
        tokio::time::advance(Duration::from_millis(1)).await;

        let IconTurn::Read(turn) = updates.icon_turn(key, first) else {
            return Err("the first observer reads".into());
        };
        assert!(matches!(updates.icon_turn(key, second), IconTurn::Wait));
        drop(turn);
        let IconTurn::Read(turn) = updates.icon_turn(key, second) else {
            return Err("an abandoned read passes to the next observer".into());
        };
        turn.finish(facts_of(&[first, second]));
        assert!(matches!(updates.icon_turn(key, first), IconTurn::Draw(_)));
        assert!(matches!(updates.icon_turn(key, second), IconTurn::Draw(_)));

        // Only the observer that was told, or that the read does not know, needs a new one.
        tokio::time::advance(Duration::from_millis(1)).await;
        updates.publish(&token(second));
        assert!(matches!(updates.icon_turn(key, first), IconTurn::Draw(_)));
        tokio::time::advance(Duration::from_millis(1)).await;
        let IconTurn::Read(turn) = updates.icon_turn(key, second) else {
            return Err("a told observer reads".into());
        };
        assert!(matches!(updates.icon_turn(key, late), IconTurn::Wait));
        turn.finish(facts_of(&[first, second, late]));
        assert!(matches!(updates.icon_turn(key, second), IconTurn::Draw(_)));
        assert!(matches!(updates.icon_turn(key, late), IconTurn::Draw(_)));

        // A new connection is shown nothing read before it joined.
        tokio::time::advance(Duration::from_millis(1)).await;
        let _joined = updates.subscribe(late).ok_or("late subscription")?;
        assert!(matches!(updates.icon_turn(key, second), IconTurn::Draw(_)));
        tokio::time::advance(Duration::from_millis(1)).await;
        let IconTurn::Read(turn) = updates.icon_turn(key, late) else {
            return Err("a new connection reads".into());
        };
        turn.finish(facts_of(&[first, second, late]));
        assert!(matches!(updates.icon_turn(key, late), IconTurn::Draw(_)));

        // Old facts are drawn while another observer renews them, but not for ever.
        tokio::time::advance(FACTS_REFRESH).await;
        let IconTurn::Read(turn) = updates.icon_turn(key, first) else {
            return Err("facts are renewed".into());
        };
        assert!(matches!(updates.icon_turn(key, second), IconTurn::Draw(_)));
        turn.refuse();
        assert!(matches!(updates.icon_turn(key, first), IconTurn::Draw(_)));
        tokio::time::advance(FACTS_KEPT - FACTS_REFRESH - Duration::from_millis(1)).await;
        assert!(matches!(updates.icon_turn(key, first), IconTurn::Read(_)));
        tokio::time::advance(Duration::from_millis(1)).await;
        let IconTurn::Read(_turn) = updates.icon_turn(key, first) else {
            return Err("expired facts are read again".into());
        };
        assert!(matches!(updates.icon_turn(key, second), IconTurn::Wait));
        Ok(())
    }
}

//! Marks an access-list change of a House for the players inside it. The command that changed
//! the list sets the mark; each resident's own House loop compares it on its next wake.

use super::connection::AdmittedSession;
use crate::foundation::{GameSessionId, RuntimeScopeRefV1};
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// How an attempt to move a resident out ended.
pub enum HouseEviction {
    /// Nothing moved: the resident is in combat, or no owner or free cell was available.
    Stays,
    /// The exit is committed. `barrier` is the scope change for the client, when it can read one.
    Left {
        next: Box<AdmittedSession>,
        barrier: Option<Vec<u8>>,
    },
    /// The exit may have committed. Only a new connection can tell.
    Unknown,
}

/// Leaf state: no other lock is taken while one of these is held.
#[derive(Default)]
pub struct HouseAccessChanges {
    /// Changes since the start of the process, by House instance.
    changes: Mutex<HashMap<[u8; 16], u64>>,
    /// The scope change that moved each evicted session to the Channel, with its connection.
    arrivals: Mutex<HashMap<GameSessionId, (u64, Vec<u8>)>>,
}

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

impl HouseAccessChanges {
    /// Records that the guest or subowner list of the House `scope` changed.
    pub fn changed(&self, scope: RuntimeScopeRefV1) {
        if let RuntimeScopeRefV1::Instance { instance_id, .. } = scope {
            let mut changes = held(&self.changes);
            let count = changes.entry(instance_id).or_default();
            *count = count.wrapping_add(1);
        }
    }

    /// The number of changes of `scope`; zero before the first one.
    pub fn count(&self, scope: RuntimeScopeRefV1) -> u64 {
        match scope {
            RuntimeScopeRefV1::Instance { instance_id, .. } => held(&self.changes)
                .get(&instance_id)
                .copied()
                .unwrap_or_default(),
            RuntimeScopeRefV1::Channel { .. } => 0,
        }
    }

    /// The Channel snapshot of `session` must repeat `payload` on this connection.
    pub fn arrived(&self, session: GameSessionId, connection_generation: u64, payload: Vec<u8>) {
        held(&self.arrivals).insert(session, (connection_generation, payload));
    }

    /// The scope change of `session`, only for the connection that received it.
    pub fn arrival(&self, session: GameSessionId, connection_generation: u64) -> Option<Vec<u8>> {
        held(&self.arrivals)
            .get(&session)
            .filter(|(generation, _)| *generation == connection_generation)
            .map(|(_, payload)| payload.clone())
    }

    pub fn forget(&self, session: GameSessionId) {
        held(&self.arrivals).remove(&session);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foundation::{ChannelId, WorldId};

    fn uuid(last: u8) -> [u8; 16] {
        let mut value = [0; 16];
        value[6] = 0x70;
        value[8] = 0x80;
        value[15] = last;
        value
    }

    #[test]
    fn a_change_marks_only_its_own_house() -> Result<(), Box<dyn std::error::Error>> {
        let world_id = WorldId::decode(&uuid(1)).map_err(|error| format!("{error:?}"))?;
        let house = |last| RuntimeScopeRefV1::Instance {
            world_id,
            instance_id: uuid(last),
        };
        let channel = RuntimeScopeRefV1::channel(
            world_id,
            ChannelId::decode(&uuid(2)).map_err(|error| format!("{error:?}"))?,
        );
        let changes = HouseAccessChanges::default();
        assert_eq!(changes.count(house(3)), 0);
        changes.changed(house(3));
        changes.changed(house(3));
        changes.changed(channel);
        assert_eq!(changes.count(house(3)), 2);
        assert_eq!(changes.count(house(4)), 0);
        assert_eq!(changes.count(channel), 0);
        Ok(())
    }

    #[test]
    fn an_arrival_belongs_to_one_connection() -> Result<(), Box<dyn std::error::Error>> {
        let session = GameSessionId::decode(&uuid(5)).map_err(|error| format!("{error:?}"))?;
        let changes = HouseAccessChanges::default();
        changes.arrived(session, 1, vec![7]);
        assert_eq!(changes.arrival(session, 1), Some(vec![7]));
        assert_eq!(changes.arrival(session, 2), None);
        changes.forget(session);
        assert_eq!(changes.arrival(session, 1), None);
        Ok(())
    }
}

//! Core part of `gameplay_transport::inspection`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::foundation::GameSessionId;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::collections::HashMap;
use std::sync::Mutex;

const MAX_PERMISSION_SESSIONS: usize = 1024;

#[derive(Default)]
pub struct Permissions(pub Mutex<HashMap<GameSessionId, Permission>>);

pub struct Permission {
    pub entity: EntityRef,
    pub all: bool,
    pub requests: HashMap<GameSessionId, (EntityRef, tokio::time::Instant)>,
    pub grants: HashMap<GameSessionId, EntityRef>,
    pub wheel_grants: HashMap<GameSessionId, EntityRef>,
}

impl Permissions {
    pub fn with<T>(
        &self,
        session: GameSessionId,
        entity: EntityRef,
        f: impl FnOnce(&mut Permission) -> Option<T>,
    ) -> Option<T> {
        let mut book = self.0.lock().ok()?;
        if book.len() >= MAX_PERMISSION_SESSIONS && !book.contains_key(&session) {
            return None;
        }
        let entry = book.entry(session).or_insert_with(|| Permission {
            entity,
            all: false,
            requests: HashMap::new(),
            grants: HashMap::new(),
            wheel_grants: HashMap::new(),
        });
        if entry.entity != entity {
            *entry = Permission {
                entity,
                all: false,
                requests: HashMap::new(),
                grants: HashMap::new(),
                wheel_grants: HashMap::new(),
            };
        }
        entry
            .requests
            .retain(|_, (_, at)| at.elapsed() < std::time::Duration::from_secs(60));
        f(entry)
    }
    pub fn allowed(
        &self,
        owner: GameSessionId,
        observer: GameSessionId,
        entity: EntityRef,
        target: EntityRef,
    ) -> bool {
        self.0.lock().ok().is_some_and(|book| {
            book.get(&owner).is_some_and(|p| {
                p.entity == target && (p.all || p.grants.get(&observer) == Some(&entity))
            })
        })
    }
    /// Allow-all never implies wheel access. Both ends of the grant must still match.
    pub fn wheel_allowed(
        &self,
        owner: GameSessionId,
        observer: GameSessionId,
        entity: EntityRef,
        target: EntityRef,
    ) -> bool {
        self.0.lock().ok().is_some_and(|book| {
            book.get(&owner).is_some_and(|p| {
                p.entity == target
                    && p.grants.get(&observer) == Some(&entity)
                    && p.wheel_grants.get(&observer) == Some(&entity)
            })
        })
    }

    pub fn forget(&self, session: GameSessionId) {
        if let Ok(mut book) = self.0.lock() {
            book.remove(&session);
            for entry in book.values_mut() {
                entry.requests.remove(&session);
                entry.grants.remove(&session);
                entry.wheel_grants.remove(&session);
            }
        }
    }
}

#[cfg(test)]
mod wheel_tests {
    use super::*;

    #[test]
    fn wheel_requires_explicit_live_grants_for_both_generations() -> Result<(), &'static str> {
        let session = |tag: u8| {
            let mut id = [0; 16];
            id[6] = 0x70;
            id[8] = 0x80;
            id[15] = tag;
            GameSessionId::decode(&id).map_err(|_| "session")
        };
        let owner = session(1)?;
        let viewer = session(2)?;
        let target = EntityRef {
            identity: [1; 16],
            generation: 1,
        };
        let observer = EntityRef {
            identity: [2; 16],
            generation: 3,
        };
        let permissions = Permissions::default();
        permissions
            .with(owner, target, |p| {
                p.all = true;
                Some(())
            })
            .ok_or("allow all")?;
        assert!(permissions.allowed(owner, viewer, observer, target));
        assert!(!permissions.wheel_allowed(owner, viewer, observer, target));
        permissions
            .with(owner, target, |p| {
                p.grants.insert(viewer, observer);
                Some(())
            })
            .ok_or("equipment")?;
        assert!(!permissions.wheel_allowed(owner, viewer, observer, target));
        permissions
            .with(owner, target, |p| {
                p.wheel_grants.insert(viewer, observer);
                Some(())
            })
            .ok_or("wheel")?;
        assert!(permissions.wheel_allowed(owner, viewer, observer, target));
        assert!(!permissions.wheel_allowed(owner, session(3)?, observer, target));
        assert!(!permissions.wheel_allowed(
            owner,
            viewer,
            EntityRef {
                generation: 4,
                ..observer
            },
            target
        ));
        assert!(!permissions.wheel_allowed(
            owner,
            viewer,
            observer,
            EntityRef {
                generation: 2,
                ..target
            }
        ));
        permissions.forget(viewer);
        assert!(!permissions.wheel_allowed(owner, viewer, observer, target));
        Ok(())
    }
}

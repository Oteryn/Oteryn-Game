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
        });
        if entry.entity != entity {
            *entry = Permission {
                entity,
                all: false,
                requests: HashMap::new(),
                grants: HashMap::new(),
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
    pub fn forget(&self, session: GameSessionId) {
        if let Ok(mut book) = self.0.lock() {
            book.remove(&session);
            for entry in book.values_mut() {
                entry.requests.remove(&session);
                entry.grants.remove(&session);
            }
        }
    }
}

//! Core part of `gameplay_transport::admission_queue`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::CarrierError;
use super::ChannelRuntimeV1;
use super::GameSessionId;
use super::PlayerActorReservation;
use super::RuntimeScopeRefV1;
use super::connection::AdmissionRefusal;
use oteryn_protocol_oteryn::admission_queue::AdmissionQueue;
use oteryn_protocol_oteryn::admission_queue::MAX_QUEUE_POSITION;
use std::collections::VecDeque;
use std::time::Duration;
use std::time::Instant;

pub struct WaitingAdmission {
    scope: RuntimeScopeRefV1,
    pub key: [u8; 32],
    pub premium: bool,
    until: Instant,
}

#[derive(Default)]
pub struct AdmissionWaitQueue {
    pub entries: VecDeque<WaitingAdmission>,
}

impl AdmissionWaitQueue {
    /// Avoid reading Premium on the uncontended path. A pending waiter always
    /// sends the caller through the ordered reservation below.
    pub fn try_reserve_unqueued(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        session: GameSessionId,
        now: Instant,
    ) -> Result<Option<PlayerActorReservation>, AdmissionRefusal> {
        self.entries.retain(|entry| entry.until > now);
        let scope = runtime.binding().runtime_scope();
        if self.entries.iter().any(|entry| entry.scope == scope) {
            return Ok(None);
        }
        match runtime.reserve_fresh_session(session) {
            Ok(reservation) => Ok(Some(reservation)),
            Err(CarrierError::CapacityExceeded) => Ok(None),
            Err(_) => Err(AdmissionRefusal::Unavailable),
        }
    }

    pub fn reserve(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        session: GameSessionId,
        key: [u8; 32],
        premium: bool,
        now: Instant,
    ) -> Result<PlayerActorReservation, AdmissionRefusal> {
        self.entries.retain(|entry| entry.until > now);
        let scope = runtime.binding().runtime_scope();
        let waiting = if self.entries.iter().any(|entry| entry.scope == scope) {
            let queue = self.wait(scope, key, premium, now)?;
            if queue.position != 1 {
                return Err(AdmissionRefusal::Queued(queue));
            }
            Some(queue)
        } else {
            None
        };

        match runtime.reserve_fresh_session(session) {
            Err(CarrierError::CapacityExceeded) => {
                let queue = match waiting {
                    Some(queue) => queue,
                    None => self.wait(scope, key, premium, now)?,
                };
                Err(AdmissionRefusal::Queued(queue))
            }
            outcome => {
                self.entries
                    .retain(|entry| entry.scope != scope || entry.key != key);
                outcome.map_err(|_| AdmissionRefusal::Unavailable)
            }
        }
    }

    fn wait(
        &mut self,
        scope: RuntimeScopeRefV1,
        key: [u8; 32],
        premium: bool,
        now: Instant,
    ) -> Result<AdmissionQueue, AdmissionRefusal> {
        let until = now + Duration::from_secs(6);
        if let Some(index) = self
            .entries
            .iter()
            .position(|entry| entry.scope == scope && entry.key == key)
        {
            let entry = &mut self.entries[index];
            if entry.premium == premium {
                entry.until = until;
                return Ok(self.queue_position(scope, key));
            }
            // A change in entitlement joins the tail of the new class.
            self.entries.remove(index);
        } else if self.entries.len() >= MAX_QUEUE_POSITION as usize {
            return Err(AdmissionRefusal::Classified(
                crate::foundation::FoundationProtocolError::AdmissionCapacityExceeded,
            ));
        }
        let index = if premium {
            self.entries
                .iter()
                .position(|entry| entry.scope == scope && !entry.premium)
                .unwrap_or(self.entries.len())
        } else {
            self.entries.len()
        };
        self.entries.insert(
            index,
            WaitingAdmission {
                scope,
                key,
                premium,
                until,
            },
        );
        Ok(self.queue_position(scope, key))
    }

    fn queue_position(&self, scope: RuntimeScopeRefV1, key: [u8; 32]) -> AdmissionQueue {
        let position = self
            .entries
            .iter()
            .filter(|entry| entry.scope == scope)
            .take_while(|entry| entry.key != key)
            .count() as u32
            + 1;
        AdmissionQueue {
            position,
            retry_after_ms: 2_000,
        }
    }
}

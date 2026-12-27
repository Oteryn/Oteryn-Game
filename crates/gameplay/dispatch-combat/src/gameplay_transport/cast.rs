//! S17 native command composition. Account/password checks remain in Platform;
//! current Character/session facts are read from their existing owners.

pub mod viewer;

use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::cast::CastNode;
use oteryn_gameplay_social::cast::Settings;
use oteryn_gameplay_social::cast::access::CastAccessClient;
use oteryn_gameplay_social::cast::service::{Operation, Reply};
use oteryn_protocol_oteryn::cast::Message;
use std::sync::Arc;

pub struct CastRuntimeConfig {
    pub access: Arc<CastAccessClient>,
    pub node_capacity: usize,
}

pub enum CastFactsRefusal {
    HolderUnavailable,
    Gone,
}

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    pub async fn cast_wire(
        &self,
        admitted: oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession,
        kind: u32,
        payload: &[u8],
    ) -> Option<Vec<u8>> {
        let request = Message::decode(payload).ok()?;
        // Canary livestream.cpp:249: settings use the current caster. NODEBOOT-1
        // additionally bounds retries of these read/install gates while the privacy
        // worker owns the shared holder. The cast operation itself is never retried.
        let budget = AdmissionRetryBudget::for_command(self.root);
        let facts = self.host.cast_facts(admitted).await.ok()?;
        if kind == 503 {
            let change = match request {
                Message::ConsentSet { revision, allowed } => {
                    Some((i64::try_from(revision).ok()?, allowed))
                }
                Message::ConsentQuery => None,
                _ => return None,
            };
            // Plain loops: the callers' packages cannot prove a retry closure `Send`.
            let fence = loop {
                let read = oteryn_gameplay_dispatch_core::gameplay_transport::character_gameplay_fence::current(self, admitted.game_session_id, false).await;
                if let Some(fence) = read {
                    break fence;
                }
                if !budget
                    .retries_unavailable(oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal::Unavailable)
                    .await
                {
                    return None;
                }
            };
            // The Root publishes the cross-worker denial floor and commits
            // only after every media lease is invalidated or expired.
            // NODEBOOT-1: the privacy worker shares this holder. Retry only
            // its explicit busy refusal under the existing command budget.
            let value = loop {
                let read = self.root
                    .character_cast_consent(self.character, self.holder, fence, change)
                    .await
                    .map_err(|error| match error {
                        crate::durability::character_progression::CharacterProgressionError::Unavailable(error) if error.is_holder_unavailable() => oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal::Unavailable,
                        _ => oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal::Rejected,
                    });
                match read {
                    Ok(value) => break value,
                    Err(refusal) => {
                        if !budget.retries_unavailable(refusal).await {
                            return None;
                        }
                    }
                }
            };
            use crate::durability::cast_consent::CastConsentOutcome as O;
            let consent = match value {
                O::Read(v) | O::Written(v) | O::Unchanged(v) => v,
                O::Conflict(_) => return None,
            };
            if let Some(node) = self.states.casts.get() {
                let _ = node
                    .service
                    .apply(Operation::Consent(fence.character_id, consent))
                    .await;
            }
            drop(budget);
            return Message::ConsentState {
                revision: consent.revision.try_into().ok()?,
                allowed: consent.allowed,
            }
            .encode()
            .ok();
        }
        if kind == 502 && matches!(request, Message::ControlQuery) {
            let message = match self.states.casts.get() {
                Some(node) => match node
                    .service
                    .apply(Operation::State(admitted.game_session_id))
                    .await
                {
                    Ok(Reply::State(state)) => Message::CasterState {
                        cast_id: state.cast_id,
                        revision: state.revision,
                        epoch: state.epoch,
                        delay: state.delay_seconds,
                        count: state.viewers,
                    },
                    Err(oteryn_gameplay_social::cast::Error::Unavailable) => Message::End,
                    _ => return None,
                },
                None => Message::End,
            };
            return message.encode().ok();
        }
        let node = self.states.casts.get()?;
        let op = match (kind, request) {
            (
                502,
                Message::Start {
                    revision: 0,
                    access_revision,
                    delay,
                    cap,
                    password,
                },
            ) => Operation::Start(
                facts,
                Settings {
                    delay_seconds: delay,
                    viewer_cap: cap,
                    password_required: password,
                    access_revision,
                    chat_enabled: true,
                },
                self.host.activity_account(admitted)?,
            ),
            (
                502,
                Message::Update {
                    revision,
                    access_revision,
                    delay,
                    cap,
                    password,
                },
            ) => Operation::Update(
                facts,
                revision,
                Settings {
                    delay_seconds: delay,
                    viewer_cap: cap,
                    password_required: password,
                    access_revision,
                    chat_enabled: true,
                },
            ),
            (504, Message::Reply(text)) => Operation::Reply(facts, text),
            (502, Message::Stop { revision }) => Operation::Stop(facts, revision),
            (
                505,
                Message::Moderate {
                    revision,
                    subject,
                    action,
                    ..
                },
            ) => {
                let id = oteryn_gameplay_social::cast::ObserverId::from_handle(subject);
                match action {
                    1 => Operation::Mute(facts, revision, id, true),
                    2 => Operation::Mute(facts, revision, id, false),
                    3 => Operation::Kick(facts, revision, id),
                    4 => Operation::Ban(facts, revision, id),
                    _ => return None,
                }
            }
            _ => return None,
        };
        match node.service.apply(op).await.ok()? {
            Reply::State(state) => Message::CasterState {
                cast_id: state.cast_id,
                revision: state.revision,
                epoch: state.epoch,
                delay: state.delay_seconds,
                count: state.viewers,
            }
            .encode()
            .ok(),
            Reply::Applied if kind == 502 => Message::End.encode().ok(),
            Reply::Applied => {
                let Reply::State(state) = node
                    .service
                    .apply(Operation::State(admitted.game_session_id))
                    .await
                    .ok()?
                else {
                    return None;
                };
                Message::CasterState {
                    cast_id: state.cast_id,
                    revision: state.revision,
                    epoch: state.epoch,
                    delay: state.delay_seconds,
                    count: state.viewers,
                }
                .encode()
                .ok()
            }
            _ => None,
        }
    }

    pub async fn cast_chat_lines(
        &self,
        admitted: oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession,
    ) -> Vec<(u32, Vec<u8>)> {
        let Some(node) = self.states.casts.get() else {
            return Vec::new();
        };
        if node
            .service
            .apply(Operation::State(admitted.game_session_id))
            .await
            .is_err()
        {
            return Vec::new();
        }

        if self.cast_refresh_facts(node, admitted).await.is_none() {
            return Vec::new();
        }
        let Ok(Reply::Chat(mut lines)) = node
            .service
            .apply(Operation::CasterChat(admitted.game_session_id))
            .await
        else {
            return Vec::new();
        };
        if let Ok(Reply::Chat(presence)) = node
            .service
            .apply(Operation::CasterPresence(admitted.game_session_id))
            .await
        {
            lines.splice(0..0, presence);
        }
        let mut frames: Vec<_> = lines
            .into_iter()
            .filter_map(|v| {
                Message::CasterLine {
                    handle: v.handle,
                    text: format!("{}: {}", v.name, v.text),
                }
                .encode()
                .ok()
                .map(|payload| (1, payload))
            })
            .collect();
        if let Ok(Reply::Roster(Some((revision, subjects)))) = node
            .service
            .apply(Operation::CasterRoster(admitted.game_session_id))
            .await
            && let Ok(payload) = (Message::CasterRoster { revision, subjects }).encode()
        {
            frames.insert(
                0,
                (
                    oteryn_protocol_oteryn::cast::DELTA_TYPE_CAST_ROSTER,
                    payload,
                ),
            );
        }
        frames
    }
}

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    pub async fn cast_projection(
        &self,
        admitted: oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession,
    ) {
        let Some(node) = self.states.casts.get() else {
            return;
        };
        if node
            .service
            .apply(Operation::State(admitted.game_session_id))
            .await
            .is_err()
        {
            return;
        }

        let Some(facts) = self.cast_refresh_facts(node, admitted).await else {
            return;
        };
        let Ok(Reply::Capture(permit)) = node.service.apply(Operation::Capture(facts)).await else {
            return;
        };
        let result = match self.host.cast_map(admitted).await {
            Some((viewport, media)) => self
                .host
                .cast_projection_value(admitted, viewport)
                .await
                .map(|(visible, scene, consents, _)| (visible, scene, consents, media)),
            None => None,
        };
        // Current native transport, lease and scope are checked again after every
        // async preference/visibility read; a stale snapshot cannot revive a cast.
        let Some(current) = self.cast_refresh_facts(node, admitted).await else {
            return;
        };
        if current.authority != facts.authority {
            let _ = node
                .service
                .apply(Operation::Gone(admitted.game_session_id))
                .await;
            return;
        }
        if let Some((visible, scene, consents, media)) = result {
            let _ = node
                .service
                .apply(Operation::PublishView(
                    permit, current, visible, scene, media, consents,
                ))
                .await;
        } else {
            let _ = node.service.apply(Operation::Slate(current)).await;
        }
    }

    pub async fn cast_refresh_facts(
        &self,
        node: &CastNode,
        admitted: oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession,
    ) -> Option<oteryn_gameplay_social::spectate::TargetFacts> {
        let operation = match self.host.cast_facts(admitted).await {
            Ok(facts) => return Some(facts),
            // A background turn may exhaust its holder grant between capture and
            // revalidation. Clear the picture without extending cast freshness.
            Err(CastFactsRefusal::HolderUnavailable) => {
                Operation::Withhold(admitted.game_session_id, admitted.controller?.transport)
            }
            Err(CastFactsRefusal::Gone) => Operation::Gone(admitted.game_session_id),
        };
        let _ = node.service.apply(operation).await;
        None
    }
}

impl CastRuntimeConfig {
    /// Explicit operator opt-in. Protocol offers remain off until consumer and
    /// shared-host qualification are accepted; configuring a worker grants no capability.
    pub fn from_env(node: [u8; 16]) -> Result<Option<Self>, &'static str> {
        match std::env::var("OTERYN_CAST_ENABLED").as_deref() {
            Err(std::env::VarError::NotPresent) | Ok("false") => return Ok(None),
            Ok("true") => {}
            _ => return Err("invalid OTERYN_CAST_ENABLED"),
        }
        use oteryn_gameplay_node_files::secure_file::FileClass;
        use oteryn_gameplay_node_files::secure_file::effective_uid;
        use oteryn_gameplay_node_files::secure_file::read_checked;
        let url =
            std::env::var("OTERYN_CAST_PLATFORM_URL").map_err(|_| "missing cast Platform URL")?;
        let capacity = std::env::var("OTERYN_CAST_NODE_CAPACITY")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|n| (1..=4096).contains(n))
            .ok_or("invalid cast node capacity")?;
        let identity =
            std::env::var_os("OTERYN_CAST_IDENTITY_FILE").ok_or("missing cast identity file")?;
        let ca = std::env::var_os("OTERYN_CAST_PLATFORM_CA_FILE")
            .ok_or("missing cast Platform CA file")?;
        let identity = read_checked(
            std::path::Path::new(&identity),
            FileClass::Secret,
            effective_uid(),
            65536,
        )
        .map_err(|_| "invalid cast identity file")?;
        let ca = read_checked(
            std::path::Path::new(&ca),
            FileClass::Trusted,
            effective_uid(),
            65536,
        )
        .map_err(|_| "invalid cast Platform CA file")?;
        let access = CastAccessClient::new(&url, node, &identity, &ca)
            .map_err(|_| "invalid cast mTLS configuration")?;
        Ok(Some(Self {
            access: Arc::new(access),
            node_capacity: capacity,
        }))
    }
}

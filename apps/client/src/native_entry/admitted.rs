use crate::traffic::{Counting, Traffic};
use oteryn_session::{Reconnect, RecoveryState, Session};
use oteryn_session_tcp::{TcpConnect, TcpTlsStream, connect_with_nodelay};
use rustls::pki_types::CertificateDer;
use std::net::SocketAddr;
use std::sync::Arc;

/// An admitted game session on the routed World and Channel.
#[derive(Debug)]
pub struct AdmittedSession {
    pub(super) target: ReconnectTarget,
    pub(super) session: Session<Counting<TcpTlsStream>>,
    pub(super) traffic: Arc<Traffic>,
}

#[derive(Debug, Clone)]
pub(crate) struct ReconnectTarget {
    pub(super) character_id: String,
    pub(super) preference_character_id: oteryn_session::CharacterId,
    pub(super) character_name: String,
    pub(super) training_requested: bool,
    pub(super) world_id: String,
    pub(super) channel_id: String,
    /// The World's Channels as the directory listed them (chsw, capabilities 512 and 513).
    pub(super) channels: Vec<crate::character_selection::ChannelChoice>,
    pub(super) address: Option<SocketAddr>,
    pub(super) server_name: String,
    pub(super) root: CertificateDer<'static>,
    pub(super) optimized: bool,
    pub(super) client_build: String,
}

impl ReconnectTarget {
    pub(crate) async fn reconnect(self, previous: RecoveryState) -> Option<AdmittedSession> {
        if !previous.has_reconnect_proof() {
            return None;
        }
        let stream = connect_with_nodelay(
            TcpConnect {
                address: self.address?,
                server_name: &self.server_name,
                root_certificate: &self.root,
                deadline: super::CONNECT_DEADLINE,
            },
            self.optimized,
        )
        .await
        .ok()?;
        let traffic = Arc::new(Traffic::default());
        let session = Session::reconnect(
            Counting::new(stream, Arc::clone(&traffic)),
            previous,
            Reconnect {
                schema_revision: super::SCHEMA_REVISION,
                client_build_id: &self.client_build,
                deadline: super::CONNECT_DEADLINE,
                appearance_items: None,
            },
        )
        .await
        .ok()?;
        Some(AdmittedSession {
            target: self,
            session,
            traffic,
        })
    }
}

impl AdmittedSession {
    pub(crate) fn reconnect_target(&self) -> ReconnectTarget {
        self.target.clone()
    }

    pub(crate) fn bulletin(&self) -> Option<&str> {
        self.session.bulletin()
    }
    #[must_use]
    pub fn training_requested(&self) -> bool {
        self.target.training_requested
    }

    pub fn character_id(&self) -> &str {
        &self.target.character_id
    }
    #[must_use]
    pub fn character_name(&self) -> &str {
        &self.target.character_name
    }

    #[must_use]
    pub fn world_id(&self) -> &str {
        &self.target.world_id
    }

    #[must_use]
    pub fn channels(&self) -> &[crate::character_selection::ChannelChoice] {
        &self.target.channels
    }

    #[must_use]
    pub fn channel_id(&self) -> &str {
        &self.target.channel_id
    }

    /// The server-owned join map, actors and overlays.
    pub fn play_view(&self) -> Result<crate::play::PlayView, oteryn_renderer::BatchError> {
        let mut view = crate::play::PlayView::from_join(self.session.join_snapshot())?;
        view.bind_minimap_world(self.world_id());
        view.set_preference_character(*self.target.preference_character_id.as_bytes());
        view.with_join_scene(&self.session)
    }

    /// The session's byte counters, for the diagnostics overlay.
    #[must_use]
    pub fn traffic(&self) -> Arc<Traffic> {
        Arc::clone(&self.traffic)
    }

    #[must_use]
    pub fn into_session(self) -> Session<Counting<TcpTlsStream>> {
        self.session
    }
}

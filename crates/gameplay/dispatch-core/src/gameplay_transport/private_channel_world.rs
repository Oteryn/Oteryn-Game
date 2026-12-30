//! Core part of `gameplay_transport::private_channel_world`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod members;

use super::chat_intent::host::AdmittedSession;
use crate::durability::private_channel::ChannelMember;
use crate::durability::private_channel::ChannelView;
use crate::durability::private_channel::JoinedChannel;
use crate::durability::private_channel::MemberView;
use crate::foundation::GameSessionId;
use oteryn_protocol_oteryn::chat::line_extended::ChannelNotice;
use oteryn_protocol_oteryn::chat::private_channel::CAPABILITY_CHAT_PRIVATE_CHANNEL_V1;
use oteryn_protocol_oteryn::chat::private_channel::ChatChannelList;
use oteryn_protocol_oteryn::chat::private_channel_extended::ChannelListExtension;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio::time::Instant;

#[derive(Default)]
pub struct PrivateChannelRuntime {
    entries: Mutex<HashMap<GameSessionId, Binding>>,
    admissions: AtomicU64,
}

pub struct Binding {
    pub admitted: AdmittedSession,
    pub reservation: u64,
    ready: bool,
    pub joined: Vec<JoinedChannel>,
    pub shown: Option<ChatChannelList>,
    force: bool,
    /// Capabilities 494 and 495: the extension last shown and the members of the last read.
    shown_extension: Option<ChannelListExtension>,
    pub members: Option<Vec<ChannelMember>>,
    /// When the periodic refresh last read the list.
    refreshed: Option<Instant>,
}

/// Every connection reads its list this often; its own membership change shows at once.
const LIST_EVERY: Duration = Duration::from_secs(1);

/// Capabilities 494 and 495: the list delta when the list or its extension changed, and the
/// member notices since the previous read.
pub type ExtendedChannelList = (
    Option<(ChatChannelList, ChannelListExtension)>,
    Vec<ChannelNotice>,
);

fn same(left: &AdmittedSession, right: &AdmittedSession) -> bool {
    left.world_id == right.world_id
        && left.channel_id == right.channel_id
        && left.item_fence == right.item_fence
        && left.runtime_actor == right.runtime_actor
        && left.continuity.connection_generation == right.continuity.connection_generation
        && left.game_session_id == right.game_session_id
        && right
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_CHAT_PRIVATE_CHANNEL_V1)
}

impl PrivateChannelRuntime {
    /// A later admission or forget invalidates this reservation before any async work ends.
    pub fn begin(&self, admitted: AdmittedSession) -> Option<u64> {
        let mut entries = self.entries.lock().ok()?;
        if entries.get(&admitted.game_session_id).is_some_and(|entry| {
            entry.admitted.continuity.connection_generation
                > admitted.continuity.connection_generation
        }) {
            return None;
        }
        let reservation = self
            .admissions
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
                value.checked_add(1)
            })
            .ok()?
            .checked_add(1)?;
        entries.insert(
            admitted.game_session_id,
            Binding {
                admitted,
                reservation,
                ready: false,
                joined: Vec::new(),
                shown: None,
                force: true,
                shown_extension: None,
                members: None,
                refreshed: None,
            },
        );
        Some(reservation)
    }
    pub fn finish(
        &self,
        session: GameSessionId,
        reservation: u64,
        joined: Option<Vec<JoinedChannel>>,
    ) -> bool {
        let Ok(mut entries) = self.entries.lock() else {
            return false;
        };
        let Some(entry) = entries
            .get_mut(&session)
            .filter(|entry| entry.reservation == reservation)
        else {
            return false;
        };
        if let Some(joined) = joined {
            entry.ready = true;
            entry.joined = joined;
        } else {
            entries.remove(&session);
        }
        true
    }
    pub fn forget(&self, session: GameSessionId) {
        if let Ok(mut entries) = self.entries.lock() {
            entries.remove(&session);
        }
    }
    pub fn negotiated(&self, session: GameSessionId) -> bool {
        self.entries
            .lock()
            .is_ok_and(|entries| entries.get(&session).is_some_and(|entry| entry.ready))
    }
    pub fn matches(&self, admitted: &AdmittedSession) -> bool {
        self.entries.lock().is_ok_and(|entries| {
            entries
                .get(&admitted.game_session_id)
                .is_some_and(|entry| entry.ready && same(&entry.admitted, admitted))
        })
    }
    /// Queue interest is bounded to the receiver's own/joined channels. It is no disclosure
    /// grant: exclusions, session changes and epochs are proved under SQL custody at drain.
    pub fn accepts_relay(
        &self,
        session: GameSessionId,
        channel: u16,
        epoch: u64,
        sent_at: u64,
    ) -> bool {
        self.entries.lock().is_ok_and(|entries| {
            entries.get(&session).is_some_and(|entry| {
                entry.ready
                    && entry.joined.iter().any(|interest| {
                        interest.channel_id == channel
                            && interest.epoch == epoch
                            && interest.since_micros <= sent_at
                    })
            })
        })
    }
    pub fn remember(&self, admitted: &AdmittedSession, joined: Vec<JoinedChannel>) {
        if let Ok(mut entries) = self.entries.lock()
            && let Some(entry) = entries
                .get_mut(&admitted.game_session_id)
                .filter(|entry| entry.ready && same(&entry.admitted, admitted))
        {
            entry.joined = joined;
        }
    }
    /// Whether the periodic refresh reads the list now. Counts as the read when it does.
    pub fn list_due(&self, session: GameSessionId) -> bool {
        let Ok(mut entries) = self.entries.lock() else {
            return true;
        };
        let Some(entry) = entries.get_mut(&session).filter(|entry| entry.ready) else {
            return true;
        };
        if !entry.force
            && entry
                .refreshed
                .is_some_and(|read| read.elapsed() < LIST_EVERY)
        {
            return false;
        }
        entry.refreshed = Some(Instant::now());
        true
    }
    pub fn force_list(&self, session: GameSessionId) {
        if let Ok(mut entries) = self.entries.lock()
            && let Some(entry) = entries.get_mut(&session)
        {
            entry.force = true;
        }
    }
    pub fn list(&self, admitted: &AdmittedSession, view: ChannelView) -> Option<ChatChannelList> {
        let mut entries = self.entries.lock().ok()?;
        let entry = entries
            .get_mut(&admitted.game_session_id)
            .filter(|entry| entry.ready && same(&entry.admitted, admitted))?;
        entry.joined = view.joined;
        if !entry.force && entry.shown.as_ref() == Some(&view.list) {
            return None;
        }
        entry.force = false;
        entry.shown = Some(view.list.clone());
        Some(view.list)
    }
    /// The sessions of the other joined members the last read showed.
    pub fn probe(&self, admitted: &AdmittedSession) -> Vec<[u8; 16]> {
        self.entries
            .lock()
            .ok()
            .and_then(|entries| {
                let entry = entries
                    .get(&admitted.game_session_id)
                    .filter(|entry| entry.ready && same(&entry.admitted, admitted))?;
                Some(members::probe(
                    *admitted.game_session_id.as_bytes(),
                    entry.members.as_deref()?,
                ))
            })
            .unwrap_or_default()
    }
    /// The first read after admission is the baseline: it shows the list, never notices.
    pub fn list_extended(
        &self,
        admitted: &AdmittedSession,
        read: MemberView,
        joined_selected: bool,
        participants_selected: bool,
    ) -> Option<ExtendedChannelList> {
        let mut entries = self.entries.lock().ok()?;
        let entry = entries
            .get_mut(&admitted.game_session_id)
            .filter(|entry| entry.ready && same(&entry.admitted, admitted))?;
        let MemberView {
            view,
            members,
            active,
        } = read;
        entry.joined = view.joined;
        let notices = match entry.members.as_deref() {
            Some(before) if participants_selected => members::notices(
                *admitted.game_session_id.as_bytes(),
                before,
                &members,
                &active,
            ),
            _ => Vec::new(),
        };
        let extension = members::extension(
            &view.list,
            &entry.joined,
            &members,
            joined_selected,
            participants_selected,
        );
        entry.members = Some(members);
        if !entry.force
            && entry.shown.as_ref() == Some(&view.list)
            && entry.shown_extension.as_ref() == Some(&extension)
        {
            return Some((None, notices));
        }
        entry.force = false;
        entry.shown = Some(view.list.clone());
        entry.shown_extension = Some(extension.clone());
        Some((Some((view.list, extension)), notices))
    }
}

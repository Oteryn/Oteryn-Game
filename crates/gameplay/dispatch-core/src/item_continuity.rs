use oteryn_protocol_oteryn::world_spatial_entities::ENTITY_IDENTITY_BYTES;
use tokio::time::{Duration, Instant};

/// The server-internal identity of one viewed item. Never on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ItemKey {
    /// A domain-1 object (a corpse or a ground item) by its channel-wide `EntityIdentity`.
    Entity([u8; ENTITY_IDENTITY_BYTES]),
    /// A live item instance: the main backpack, its entries and a corpse's entries, and a Ground
    /// item of the map view.
    Instance([u8; 16]),
    /// An interactive base entry of the map view, never an ItemInstance.
    /// Captured source-container handles permit observation; pickup still checks physical facts.
    MapBase {
        bundle_digest: [u8; 32],
        placement_key: u64,
        reset_epoch: u64,
    },
    /// An overlay-added volatile item of the map view, by its overlay entry id.
    MapAdded(u64),
    /// An ephemeral tile browse view. It never names a durable item instance.
    BrowseField { x: i32, y: i32, floor: i16 },
}

/// `BAGS0-RL-04`: view commands per [`VIEW_COMMAND_WINDOW`].
pub const MAX_VIEW_COMMANDS_PER_WINDOW: usize = 10;
pub const VIEW_COMMAND_WINDOW: Duration = Duration::from_secs(1);

/// `BAGS0-RL-04`: the instants of one GameSession's view commands still inside the sliding
/// window. It is carried in [`ItemViewContinuity`], so a reconnect, resume or
/// transfer keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewCommandWindow([Option<Instant>; MAX_VIEW_COMMANDS_PER_WINDOW]);

impl ViewCommandWindow {
    pub const EMPTY: Self = Self([None; MAX_VIEW_COMMANDS_PER_WINDOW]);

    /// Number of recorded intents, including those that have since aged out.
    pub fn recorded_count(&self) -> usize {
        self.0.iter().flatten().count()
    }

    /// Whether one more view command fits the sliding window ending at `now`; if so it is
    /// recorded in a place that is free or has left the window.
    pub fn admit(&mut self, now: Instant) -> bool {
        let free = self.0.iter_mut().find(|slot| {
            !matches!(slot, Some(at) if now.saturating_duration_since(*at) < VIEW_COMMAND_WINDOW)
        });
        let Some(slot) = free else {
            return false;
        };
        *slot = Some(now);
        true
    }
}

impl Default for ViewCommandWindow {
    fn default() -> Self {
        Self::EMPTY
    }
}

/// The item view part of one GameSession's continuity.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ItemViewContinuity {
    /// The last handle issued in this GameSession (0: none yet).
    pub handle_counter: u64,
    /// The highest domain 9 revision the session may have seen.
    pub inventory_revision: u64,
    /// The highest domain 11 revision the session may have seen.
    pub container_revision: u64,
    /// The open corpse. A reconnect snapshot reopens it only if it is still in reach.
    pub open_corpse: Option<ItemKey>,
    /// The highest domain 14 revision the session may have seen (capability 14). The views
    /// themselves close on every reconnect and transfer.
    pub views_revision: u64,
    /// `BAGS0-RL-04`: the GameSession's recent view commands (capability 14).
    pub view_commands: ViewCommandWindow,
}

impl ItemViewContinuity {
    /// A channel transfer closes the open corpse (§4.3) and carries the rest.
    pub const fn across_channel_transfer(self) -> Self {
        Self {
            open_corpse: None,
            ..self
        }
    }
}

/// CP D1143 / ITEMLOOK1-RL-01, per GameSession, including resume and transfer.
pub const ITEM_LOOK_COMMANDS_PER_SECOND: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LookWindow([Option<Instant>; ITEM_LOOK_COMMANDS_PER_SECOND]);

impl LookWindow {
    pub const EMPTY: Self = Self([None; ITEM_LOOK_COMMANDS_PER_SECOND]);

    pub fn admit(&mut self, now: Instant) -> bool {
        let free = self.0.iter_mut().find(|slot| {
            !matches!(slot, Some(at) if now.saturating_duration_since(*at) < Duration::from_secs(1))
        });
        let Some(slot) = free else {
            return false;
        };
        *slot = Some(now);
        true
    }
}

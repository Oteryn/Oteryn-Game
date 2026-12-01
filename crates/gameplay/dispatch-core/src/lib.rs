//! Shared session state, actor bindings and owner interfaces for gameplay dispatch.

pub mod attack_seam;
pub mod authority;
pub mod capabilities;
pub mod combat_continuity;
pub mod composedadm_seam;
pub mod connection;
pub mod connection_seam;
pub mod gameplay_drain;
pub mod gameplay_idle;
pub mod input_gate;
pub mod item_continuity;
pub mod monsterprof_seam;
pub mod npccmd_seam;
pub mod quest_continuity;
pub mod questcb_seam;
pub mod rest_seam;

pub use oteryn_gameplay_durability::durability::item_transfer::CurrentCharacterItemFence;
pub use oteryn_gameplay_entities::{AuthenticatedTransportRefV1, ExactActorRef, GameSessionId};
pub use oteryn_gameplay_npc::npc_command::{NpcContinuity, NpcTalkOutcome, NpcUpdate};

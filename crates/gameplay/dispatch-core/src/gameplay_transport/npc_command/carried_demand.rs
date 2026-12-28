//! Core part of `gameplay_transport::npc_command::carried_demand`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

use super::*;

pub type Contact = (u64, u64, String);

#[derive(Clone)]
pub struct Pending {
    pub contact: Contact,
    pub returning: bool,
    pub confirmation: Option<(u64, NpcTalkIntent)>,
}

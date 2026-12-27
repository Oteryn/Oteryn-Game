//! Everything that this feature uses from the rest of the transport. Its other files name no module
//! outside it, except in tests and in the registration macros.
#[cfg(test)]
pub(in crate::gameplay_transport) use super::super::actor_spell::ChannelSpellStates;
pub(in crate::gameplay_transport) use super::super::actor_spell::SpellCastOutcome;
pub(in crate::gameplay_transport) use super::super::connection::FreshAdmissionAuthority;
#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::gameplay_transport) use super::super::first;
pub(in crate::gameplay_transport) use super::super::kill_reward::PendingKillSettlement;
pub(in crate::gameplay_transport) use super::super::npc_command::jimmy::{
    greet as greet_jimmy, remaining as jimmy_remaining,
};
pub(in crate::gameplay_transport) use super::super::npc_command::reward_callbacks::local_iriana_greeting;
/// The quest track of the Beregar victory, the room it counts in and where its winner lands.
pub(in crate::gameplay_transport) fn beregar_victory()
-> oteryn_gameplay_dispatch_social::gameplay_transport::host::BeregarVictory {
    let room = &*super::super::quest_kills::KILL_FEEDBACK;
    (room.defeated, room.room_x, room.room_y, room.reward)
}
pub(in crate::gameplay_transport) use super::super::ComposedFreshAdmission;
pub(in crate::gameplay_transport) use super::super::source_death::SoulWarAction;

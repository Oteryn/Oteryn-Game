//! Core part of `gameplay_transport::source_death`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod death_scripts;
pub mod heart;
pub mod prepare_reward;
pub mod rotten;
pub mod soul_war;
pub mod uncredited;

use super::actor_spell;
use super::attack;
use super::soul_war_callbacks::megalomania::phases::CopiedDeath as MegalomaniaDeath;
use super::*;
pub use death_scripts::DeathScripts;
pub use death_scripts::ScriptBirth;
use oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathSeal;
pub use soul_war::SoulWarAction;
pub use uncredited::PendingSourceCorpse;

/// Why a capture cannot run its event now. Only a named reason is reported.
#[derive(Debug, PartialEq, Eq)]
pub struct SourceDeathHold(pub Option<&'static str>);

impl From<()> for SourceDeathHold {
    fn from((): ()) -> Self {
        Self(None)
    }
}

/// Whether the kill of a credited death, which has no queued drop and no refusal, was
/// recorded and ended without either. `record_creature_kill` projects the death before it
/// admits a reward, so no entry can follow. Two copied handlers project their own death,
/// where a projection proves nothing.
pub fn kill_settlement_ended(runtime: &ChannelRuntimeV1, begin: &SourceCreatureDeathSeal) -> bool {
    begin.definition_key() != "oteryn:creature.outburst"
        && begin.prepare_players().is_empty()
        && runtime.retains_corpse_projection(begin.actor())
}

/// Whether a native callback can run its copied death event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceDeathPreparation {
    /// The callback owner is busy: the event waits for the next turn.
    Busy,
    Ready,
    /// This Channel or the death's own static tile can never run it.
    Unported,
}

/// One retained action payload for the canonical head's current copied event.
/// This carries no independent ordering: only the carrier's FIFO/cursor selects it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedSourceDeathAction {
    pub begin: oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathSeal,
    pub index: usize,
    pub now_us: u64,
    pub heart: Option<heart::HeartAction>,
    pub prepare_reward: Option<prepare_reward::PrepareReward>,
    pub soul_war: Option<SoulWarAction>,
    pub megalomania: Option<MegalomaniaDeath>,
    pub rotten: Option<rotten::RottenDeathAction>,
}

impl PreparedSourceDeathAction {
    pub fn begin(
        &self,
    ) -> &oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathSeal {
        &self.begin
    }

    pub fn event(&self) -> &crate::content::QualifiedNativeDeathEvent {
        &self.begin.events()[self.index]
    }

    pub fn now_us(&self) -> u64 {
        self.now_us
    }

    pub fn current_for(&self, runtime: &ChannelRuntimeV1) -> bool {
        self.begin.current_for(runtime)
            && runtime.source_creature_death_event_index(&self.begin).ok() == Some(Some(self.index))
    }
}

//! Core part of `gameplay_transport::source_death`, moved unchanged from `oteryn-gameplay-dispatch`.

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeathSources<'a> {
    pub outburst: &'a str,
    pub necromantic_focus: &'a str,
    pub mounted_thorn_knight: &'a str,
    pub the_shielded_thorn_knight: &'a str,
    pub charging_outburst: &'a str,
    pub charged_anomaly: &'a str,
    pub disgusting_ooze: &'a str,
    pub bone_capsule: &'a str,
    pub possessed_tree: &'a str,
    pub minion_of_gaz_haragoth: &'a str,
    pub corrupted_soul: &'a str,
    pub transition: &'a str,
    pub vortex: [i32; 3],
    pub sealed: u16,
    pub opened: u16,
    pub action: u16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static DEATH_SOURCES: std::sync::LazyLock<DeathSources<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../content/encounters/source-death-creatures.json"
        ))
        .expect("invalid source-death-creatures content")
    });

#[test]
fn loads_death_sources() {
    assert!(DEATH_SOURCES.sealed != DEATH_SOURCES.opened);
}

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
    begin.definition_key() != DEATH_SOURCES.outburst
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

// Static diagnostic tokens only; never include identities, payloads or raw errors.
/// Source death work crosses the spell lane and durable holder independently.
#[derive(Debug)]
pub enum KillDrainError {
    Busy(crate::durability::HolderBusy),
    Unavailable(crate::durability::DurabilityError),
}

impl KillDrainError {
    pub fn local((): ()) -> Self {
        Self::Unavailable(crate::durability::DurabilityError::Unavailable)
    }

    pub fn into_durability(self) -> crate::durability::DurabilityError {
        match self {
            Self::Busy(busy) => crate::durability::DurabilityError::HolderBusy(busy),
            Self::Unavailable(error) => error,
        }
    }

    #[track_caller]
    pub fn report(self) {
        crate::gameplay_transport::report_checkout_failure(&self.into_durability());
    }
}

impl From<crate::durability::DurabilityError> for KillDrainError {
    fn from(error: crate::durability::DurabilityError) -> Self {
        match error.holder_busy() {
            Some(busy) => Self::Busy(busy),
            None => Self::Unavailable(error),
        }
    }
}

impl From<crate::durability::character_progression::CharacterProgressionError> for KillDrainError {
    fn from(error: crate::durability::character_progression::CharacterProgressionError) -> Self {
        crate::gameplay_transport::kill_reward::progression_failure(error).into()
    }
}

impl From<crate::durability::item_mint::ItemMintError> for KillDrainError {
    fn from(error: crate::durability::item_mint::ItemMintError) -> Self {
        match error {
            crate::durability::item_mint::ItemMintError::Unavailable(error) => error.into(),
            _ => Self::local(()),
        }
    }
}

impl From<crate::durability::spell_item_transaction::SpellItemError> for KillDrainError {
    fn from(error: crate::durability::spell_item_transaction::SpellItemError) -> Self {
        crate::gameplay_transport::spell_item_durability_error(error).into()
    }
}

impl From<()> for KillDrainError {
    fn from(error: ()) -> Self {
        Self::local(error)
    }
}

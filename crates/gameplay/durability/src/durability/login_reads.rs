//! The facts one login restores, read in one snapshot instead of one durability pass each.
//!
//! They are data, not authority: the login proves its session, Character and assignment again
//! after this read, and every later write proves its own facts under its own locks.
use super::character_authority::{
    ReconciledCharacterAuthority, observe_recovery_fence, read_root_interpretation_in_transaction,
};
use super::character_build::{CharacterCastInputs, read_cast_inputs_in_transaction};
use super::character_condition_snapshot::{
    CharacterConditionSnapshot, read_conditions_in_transaction,
};
use super::character_known_spells::read_known_spells_in_transaction;
use super::character_stance::{DurableCharacterStance, read_stance_in_transaction};
use super::daily_reward_delivery::observe_streak;
use super::db::{begin_observation_transaction, commit_semantic_read};
use super::item_use::gourmet;
use super::monk_state::{DurableMonkState, read_monk_in_transaction};
use super::{DurabilityError, DurabilityRoot, offline_training_state};
use crate::character_bootstrap_intent::CharacterInterpretationV1;
use crate::domain::CharacterId;
use crate::foundation::WorldId;
use oteryn_gameplay_domain::domain::hireling::food::GourmetConditions;
use std::collections::BTreeSet;

pub struct LoginFacts {
    pub conditions: Option<CharacterConditionSnapshot>,
    pub gourmet: GourmetConditions,
    pub daily_streak: u32,
    pub cast_inputs: CharacterCastInputs,
    pub known_spells: BTreeSet<String>,
    pub monk: DurableMonkState,
    pub stamina_minutes: u16,
    pub stance: DurableCharacterStance,
    /// `None` when the Character root is not at an interpretation this node accepts.
    pub interpretation: Option<CharacterInterpretationV1>,
}

impl DurabilityRoot {
    /// `step` names the read that failed, for the refusal the caller reports.
    pub async fn read_login_facts(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character: CharacterId,
        world: WorldId,
        step: &mut &'static str,
    ) -> Result<LoginFacts, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        self.run_pooled_read(step, move |connection, deadline, step| {
            Box::pin(async move {
                *step = "conditions";
                let mut tx = begin_observation_transaction(connection, deadline).await?;
                observe_recovery_fence(&mut tx, &recovery).await?;
                let conditions = read_conditions_in_transaction(&mut tx, character).await?;
                *step = "gourmet";
                let gourmet = gourmet::read_conditions_in_transaction(&mut tx, character).await?;
                *step = "daily_streak";
                let daily_streak = observe_streak(&mut tx, character, world).await?;
                *step = "cast_facts";
                let cast_inputs = read_cast_inputs_in_transaction(&mut tx, character)
                    .await?
                    .ok_or(DurabilityError::Unavailable)?;
                *step = "known_spells";
                let known_spells = read_known_spells_in_transaction(&mut tx, character).await?;
                *step = "monk";
                let monk = read_monk_in_transaction(&mut tx, character).await?;
                *step = "stamina";
                let stamina_minutes =
                    offline_training_state::observe(&mut tx, character.as_bytes())
                        .await?
                        .stamina_minutes;
                *step = "stance";
                let stance = read_stance_in_transaction(&mut tx, character).await?;
                *step = "interpretation";
                let interpretation =
                    read_root_interpretation_in_transaction(&mut tx, *character.as_bytes())
                        .await?
                        .ok_or(DurabilityError::Unavailable)?;
                commit_semantic_read(tx, deadline).await?;
                Ok(LoginFacts {
                    conditions,
                    gourmet,
                    daily_streak,
                    cast_inputs,
                    known_spells,
                    monk,
                    stamina_minutes,
                    stance,
                    interpretation,
                })
            })
        })
        .await
    }
}

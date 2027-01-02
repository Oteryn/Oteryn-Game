//! Core part of `gameplay_transport::source_death::rotten`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::item_mint::BakragoreDeathLoot;
use oteryn_gameplay_encounters::bosses::rotten_blood::{
    bakragore_think::BAKRAGORE_KEY, chagorz_think::CHAGORZ_KEY, vemiath_think::VEMIATH_KEY,
};
use oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathSeal;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RottenDeathAction {
    pub begin: SourceCreatureDeathSeal,
    pub index: usize,
    pub loot: Option<BakragoreDeathLoot>,
}

impl RottenDeathAction {
    pub fn capture(
        runtime: &ChannelRuntimeV1,
        states: &actor_spell::ChannelSpellStates,
        native: &NativeGameplayState,
        begin: &SourceCreatureDeathSeal,
        index: usize,
    ) -> Result<Option<Self>, ()> {
        let event = begin.events().get(index).ok_or(())?;
        let key = match event.name() {
            "VemiathMechanicsDeath" => VEMIATH_KEY,
            "ChagorzMechanicsDeath" => CHAGORZ_KEY,
            "BakragoreMechanicsDeath" => BAKRAGORE_KEY,
            _ => return Ok(None),
        };
        if begin.definition_key() != key
            || index != 0
            || event.registration_index() != 1
            || begin.events().len() != 1
            || !begin.current_for(runtime)
            || runtime.source_creature_death_event_index(begin).ok() != Some(Some(index))
            || !native.qualifies_rotten_blood_callbacks(begin.content_digest())
        {
            return Err(());
        }
        let loot = if key == BAKRAGORE_KEY {
            let count = states
                .rotten_blood_callbacks
                .capture_bakragore_death_essences(runtime, begin)?;
            Some(
                BakragoreDeathLoot::from_current_death(runtime, native, begin, count)
                    .map_err(|_| ())?,
            )
        } else {
            None
        };
        Ok(Some(Self {
            begin: begin.clone(),
            index,
            loot,
        }))
    }

    pub fn current_for(&self, runtime: &ChannelRuntimeV1) -> bool {
        self.begin.current_for(runtime)
            && runtime.source_creature_death_event_index(&self.begin).ok() == Some(Some(self.index))
    }

    pub fn publish(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut actor_spell::ChannelSpellStates,
    ) -> Result<(), ()> {
        if !self.current_for(runtime) {
            return Err(());
        }
        states
            .rotten_blood_callbacks
            .publish_mechanics_death(runtime, &self.begin)
    }
}

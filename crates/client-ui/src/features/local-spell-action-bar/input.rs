// Spell-slot key intent mapping.
use oteryn_input_actions::{
    ActionId, ActionPhase, Binding, BindingMap, ContextDefinition, ContextId, ContextKind,
    InputAtom, InputChord, InputError, InputRouter, KeyCode, Modifiers, NormalizedInputEvent,
    RepeatPolicy,
};
use std::num::NonZeroU32;
pub const SPELL_SLOTS: u16 = 4;
/// F1; the registrations bind the first slots to F1 and the keys after it.
const FIRST_SLOT_KEY: u16 = 58;
const ACTION_PREFIX: &str = "client.spell.";
// oteryn-choice: configure bindings with Ctrl+Shift+I; empty fields unbind a slot.
pub fn open_key(events: &[NormalizedInputEvent]) -> bool {
    crate::registered_key::pressed("local-spell-action-bar-open", events)
}
/// Registration marker for spell-slot defaults.
pub fn default_spell_binding() {}
#[derive(Debug)]
pub struct SpellHotkeys {
    router: InputRouter,
    text: ContextId,
}
impl SpellHotkeys {
    pub fn new() -> Result<Self, InputError> {
        Self::with_repeat_policy(RepeatPolicy::Allow)
    }

    pub fn with_repeat_policy(repeat: RepeatPolicy) -> Result<Self, InputError> {
        let gameplay = ContextId::new("spell-gameplay".to_owned())?;
        let text = ContextId::new("spell-text".to_owned())?;
        let mut bindings = Vec::new();
        for slot in 1..=SPELL_SLOTS {
            bindings.push(Binding::new(
                gameplay.clone(),
                InputChord::new(
                    Modifiers::NONE,
                    vec![InputAtom::Key(KeyCode::new(FIRST_SLOT_KEY + slot - 1)?)],
                )?,
                ActionId::new(format!("{ACTION_PREFIX}{slot}"))?,
                repeat,
            ));
        }
        let map = BindingMap::new(
            vec![
                ContextDefinition::new(gameplay.clone(), ContextKind::Gameplay, 0),
                ContextDefinition::new(text.clone(), ContextKind::Text, 10),
            ],
            bindings,
            &[],
        )?;
        let mut router = InputRouter::new(map);
        router.set_context_active(&gameplay, true)?;
        Ok(Self { router, text })
    }
    pub fn set_text_active(&mut self, active: bool) -> Result<(), InputError> {
        self.router.set_context_active(&self.text, active).map(drop)
    }
    pub fn route(&mut self, events: &[NormalizedInputEvent]) -> Vec<NonZeroU32> {
        events
            .iter()
            .flat_map(|event| self.router.process(event))
            .filter(|action| matches!(action.phase(), ActionPhase::Started | ActionPhase::Repeated))
            .filter_map(|action| {
                action
                    .action()
                    .as_str()
                    .strip_prefix(ACTION_PREFIX)?
                    .parse()
                    .ok()
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "tests/input.rs"]
mod tests;

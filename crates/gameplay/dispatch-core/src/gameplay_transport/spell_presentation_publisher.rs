//! Core part of `gameplay_transport::spell_presentation_publisher`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod ambient_sounds;

use super::spell_presentations::Cue;
use super::spell_presentations::SpellPresentationOwner;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::MovementLocalPosition;
use crate::movement::interest::VisibilityPosition;
use crate::movement::interest::VisibilitySettings;
use crate::movement::interest::tibia_floor;
use oteryn_protocol_oteryn::damage_element::DamageElement;
use oteryn_protocol_oteryn::presentation::PresentationColor;
use oteryn_protocol_oteryn::presentation::PresentationEvent;
use oteryn_protocol_oteryn::presentation::PresentationEventKind;
use oteryn_protocol_oteryn::presentation::PresentationSource;
use oteryn_protocol_oteryn::presentation::PresentationValue;
use oteryn_protocol_oteryn::presentation::PresentationValueKind;
use oteryn_protocol_oteryn::world_spatial::ActorPosition;
use std::collections::VecDeque;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeContext {
    pub scope: crate::foundation::RuntimeScopeRefV1,
    pub generation: u64,
    pub content: [u8; 32],
    pub map: [u8; 32],
    pub frame: [u8; 32],
}

pub fn context(runtime: &ChannelRuntimeV1) -> Result<ScopeContext, Error> {
    runtime.owner_fence().map_err(|_| Error::Stale)?;
    let b = runtime.binding();
    let p = runtime.content_pin();
    Ok(ScopeContext {
        scope: b.runtime_scope(),
        generation: b.scope_generation().get(),
        content: p.server_artifact_digest(),
        map: p.map_revision_digest(),
        frame: p.frame_binding_digest(),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Stale,
    UnknownFrame,
    InvalidIndex,
    Bound,
    Source,
    Wire,
}

pub fn view(p: MovementLocalPosition) -> Result<VisibilityPosition, Error> {
    VisibilityPosition::new(p.x, p.y, p.floor).map_err(|_| Error::UnknownFrame)
}

pub fn wire_position(p: MovementLocalPosition) -> Option<ActorPosition> {
    Some(ActorPosition {
        x: p.x,
        y: p.y,
        floor: tibia_floor(p.floor)?,
    })
}

/// Bounded production fan-out journal. Connections keep independent cursors.
#[derive(Debug, Default)]
pub struct SoundPublisher {
    pub revision: u64,
    pub binding: Option<ScopeContext>,
    sounds: VecDeque<SoundEntry>,
    pub ambient: std::collections::BTreeMap<GameSessionId, (ExactActorRef, u8, u16, u64)>,
}

#[derive(Debug)]
pub struct SoundEntry {
    pub revision: u64,
    pub actor: ExactActorRef,
    pub position: MovementLocalPosition,
    pub kind: JournalCue,
    creature: bool,
    private: bool,
    house_scope: Option<(crate::foundation::RuntimeScopeRefV1, u64)>,
}

#[derive(Debug)]
pub enum JournalCue {
    Sound {
        cue: u16,
        secondary: u16,
    },
    ItemEffect(u16),
    Cast {
        cue: Cue,
        target: ExactActorRef,
        emission: u32,
    },
}

impl SoundPublisher {
    /// Channel outbox ownership does not change when its caster enters a House
    /// before the publisher drains the committed events.
    pub fn record(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        position: MovementLocalPosition,
        cue: u16,
        secondary: u16,
    ) {
        let Ok(binding) = context(runtime) else {
            return;
        };
        if self.binding.as_ref() != Some(&binding) {
            self.sounds.clear();
            self.ambient.clear();
            self.binding = Some(binding);
        }
        let (cue, secondary) = if cue == 0 {
            (secondary, 0)
        } else {
            (cue, secondary)
        };
        if cue == 0 {
            return;
        }
        let Some(revision) = self.revision.checked_add(1) else {
            return;
        };
        self.revision = revision;
        self.push_entry(SoundEntry {
            revision,
            actor,
            position,
            kind: JournalCue::Sound { cue, secondary },
            creature: runtime.companion_snapshot_including_dead(actor).is_ok(),
            private: false,
            house_scope: None,
        });
    }
    pub fn record_item_effect(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        position: MovementLocalPosition,
        cue: u16,
        private: bool,
    ) {
        if cue == 0 {
            return;
        }
        let before = self.revision;
        self.record(runtime, actor, position, cue, 0);
        if self.revision != before
            && let Some(entry) = self.sounds.back_mut()
        {
            entry.kind = JournalCue::ItemEffect(cue);
            entry.private = private;
        }
    }
    /// Crystal 201189f `data-global/scripts/actions/other/fish_tank.lua:3-5` emits at
    /// the item tile. The existing journal retains its actual named-House owner.
    pub fn record_house_item_effect(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        position: MovementLocalPosition,
        cue: u16,
    ) {
        if !runtime
            .house_player_control_facts(actor, session)
            .is_ok_and(|facts| facts.control_loss.is_none())
        {
            return;
        }
        let Ok(house) = runtime.house_actor_state(actor, session) else {
            return;
        };
        let before = self.revision;
        self.record_item_effect(runtime, actor, position, cue, false);
        if self.revision != before
            && let Some(entry) = self.sounds.back_mut()
        {
            entry.house_scope = Some((house.scope, house.generation.get()));
        }
    }
    pub fn capture(
        &mut self,
        owner: &mut SpellPresentationOwner,
        runtime: &ChannelRuntimeV1,
    ) -> Result<(), Error> {
        let binding = context(runtime)?;
        if self.binding.as_ref() != Some(&binding) {
            self.sounds.clear();
            self.ambient.clear();
            self.binding = Some(binding);
        }
        let mut last_decision = None;
        for committed in owner
            .take_for_current_publisher(runtime)
            .map_err(|_| Error::Stale)?
        {
            let event = committed.event;
            let actor = committed.cause.actor();
            let cue = event.cue;
            if matches!(cue, Cue::Projectile(_) | Cue::Effect(0) | Cue::Sound(0)) {
                continue;
            }
            if last_decision != Some(committed.decision_ordinal) {
                self.revision = self.revision.checked_add(1).ok_or(Error::Bound)?;
                last_decision = Some(committed.decision_ordinal);
            }
            self.push_entry(SoundEntry {
                revision: self.revision,
                actor,
                position: event.position,
                kind: JournalCue::Cast {
                    cue,
                    target: event.actor.unwrap_or(actor),
                    emission: u32::from(committed.emission_ordinal) + 1,
                },
                creature: runtime.companion_snapshot_including_dead(actor).is_ok(),
                private: false,
                house_scope: None,
            });
        }
        Ok(())
    }

    fn push_entry(&mut self, entry: SoundEntry) {
        if self.sounds.len() == oteryn_protocol_oteryn::presentation::MAX_PRESENTATION_EVENTS
            && let Some(oldest) = self.sounds.front()
        {
            let revision = oldest.revision;
            while self
                .sounds
                .front()
                .is_some_and(|item| item.revision == revision)
            {
                self.sounds.pop_front();
            }
        }
        self.sounds.push_back(entry);
    }
    /// The two independently negotiated domains retain their own bounds: at most
    /// MAX_PRESENTATION_EVENTS positional sounds plus one private ambient replacement.
    pub fn observe(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        after: u64,
        selected: bool,
    ) -> Option<(
        u64,
        Vec<oteryn_protocol_oteryn::presentation::PresentationEvent>,
    )> {
        if !selected {
            return Some((after, Vec::new()));
        }
        if self
            .binding
            .as_ref()
            .is_some_and(|binding| context(runtime).ok().as_ref() != Some(binding))
        {
            return Some((self.revision, Vec::new()));
        }
        runtime.owner_fence().ok()?;
        let (position, house_scope) = if let Ok(house) = runtime.house_actor_state(actor, session) {
            runtime.house_player_control_facts(actor, session).ok()?;
            (
                MovementLocalPosition {
                    x: house.position.x,
                    y: house.position.y,
                    floor: house.position.floor,
                },
                Some((house.scope, house.generation.get())),
            )
        } else {
            runtime.player_control_facts(actor, session).ok()?;
            (runtime.read_actor_position(actor).ok()?.position(), None)
        };
        let observer = view(position).ok()?;
        let observer_position = wire_position(position)?;
        let mut events = Vec::new();
        // The current private loop survives overflow of the transient journal.
        if let Some((subject, _, cue, revision)) = self.ambient.get(&session)
            && house_scope.is_none()
            && *subject == actor
            && *revision > after
        {
            events.push(PresentationEvent {
                decision_ordinal: 1,
                emission_ordinal: 1,
                kind: PresentationEventKind::AmbientSound {
                    cue_id: u32::from(*cue),
                },
            });
        }
        let mut decision = u32::from(!events.is_empty());
        let mut last_revision = None;
        for sound in self.sounds.iter().filter(|sound| sound.revision > after) {
            if sound.house_scope != house_scope || (sound.private && sound.actor != actor) {
                continue;
            }
            let Ok(target) = view(sound.position) else {
                continue;
            };
            if !VisibilitySettings::REFERENCE.can_see(observer, target) {
                continue;
            }
            let source = if sound.actor == actor {
                PresentationSource::Own
            } else if sound.creature {
                PresentationSource::Creatures
            } else {
                PresentationSource::Others
            };
            let position = wire_position(sound.position)?;
            let (emission_ordinal, kind) = match sound.kind {
                JournalCue::ItemEffect(cue) => (
                    1,
                    PresentationEventKind::MagicEffect {
                        position,
                        effect_id: u32::from(cue),
                        source,
                    },
                ),
                JournalCue::Sound { cue, secondary } => (
                    1,
                    PresentationEventKind::Sound {
                        position,
                        cue_id: u32::from(cue),
                        source,
                        secondary_cue_id: u32::from(secondary),
                    },
                ),
                JournalCue::Cast {
                    cue,
                    target,
                    emission,
                } => {
                    let kind = match cue {
                        Cue::Sound(cue) => PresentationEventKind::Sound {
                            position,
                            cue_id: u32::from(cue),
                            source,
                            secondary_cue_id: 0,
                        },
                        Cue::SpellWords(spell) => {
                            use oteryn_gameplay_foundation::foundation::speech::{
                                ChatPosition, SpeechMode, hears,
                            };
                            let speaker = ChatPosition {
                                x: position.x,
                                y: position.y,
                                floor: u8::try_from(position.floor).ok()?,
                            };
                            let listener = ChatPosition {
                                x: observer_position.x,
                                y: observer_position.y,
                                floor: u8::try_from(observer_position.floor).ok()?,
                            };
                            if hears(SpeechMode::Say, speaker, listener).is_none() {
                                continue;
                            }
                            PresentationEventKind::SpellWords {
                                caster: super::analyser::entity_ref(sound.actor),
                                position,
                                spell: spell.get(),
                            }
                        }
                        Cue::Damage { value, element }
                            if position.floor == observer_position.floor =>
                        {
                            PresentationEventKind::ValueText {
                                kind: if actor == sound.actor {
                                    PresentationValueKind::DamageDealt
                                } else if actor == target {
                                    PresentationValueKind::DamageReceived
                                } else {
                                    PresentationValueKind::DamageOthers
                                },
                                position,
                                target: super::analyser::entity_ref(target),
                                attacker: Some(super::analyser::entity_ref(sound.actor)),
                                primary: PresentationValue {
                                    value: value.get(),
                                    color: damage_color(element),
                                },
                                secondary: None,
                                perfect_shot: false,
                            }
                        }
                        Cue::Effect(cue) => PresentationEventKind::MagicEffect {
                            position,
                            effect_id: u32::from(cue),
                            source,
                        },
                        Cue::Projectile(_) | Cue::Damage { .. } => continue,
                    };
                    (emission, kind)
                }
            };
            if last_revision != Some(sound.revision) {
                decision += 1;
                last_revision = Some(sound.revision);
            }
            events.push(PresentationEvent {
                decision_ordinal: decision,
                emission_ordinal,
                kind,
            });
        }
        Some((self.revision, events))
    }
}

// Tibia Fandom archive, Damage § Damage Colors, revision 2026-04-29.
// The protocol uses the existing palette names for ice, earth and drowning.
pub fn damage_color(element: DamageElement) -> PresentationColor {
    match element {
        DamageElement::Physical | DamageElement::LifeDrain | DamageElement::Untyped => {
            PresentationColor::Red
        }
        DamageElement::Energy => PresentationColor::Purple,
        DamageElement::Fire => PresentationColor::Orange,
        DamageElement::Earth => PresentationColor::LightGreen,
        DamageElement::Ice => PresentationColor::SkyBlue,
        DamageElement::Holy => PresentationColor::Yellow,
        DamageElement::Death => PresentationColor::DarkRed,
        DamageElement::ManaDrain => PresentationColor::Blue,
        DamageElement::Drowning => PresentationColor::LightBlue,
    }
}

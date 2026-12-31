//! What a player sees and hears after one action, in one record: every text, magic effect,
//! missile, sound and number that reaches the client. A row compares it with the cues of Crystal
//! (its tables lie in tools/qualification/cue_audit) and reports all missing cues in one error. An action that must
//! show something and shows nothing is an error too.
use super::*;
use oteryn_dev_client::{ChatLine, DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::{
    presentation::{PresentationColor, PresentationEventKind, PresentationValueKind},
    world_spatial::ActorPosition,
    zones_nologout::ServerMessage,
};

/// One cue that the pattern shows for an action.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code, reason = "each row uses the kinds of its own subject")]
pub(super) enum Cue {
    /// The exact text, whichever way it is shown.
    Text(String),
    /// A text of this kind, such as `advance` or `local:MonsterSay`.
    TextAs(String, String),
    Effect(u32),
    EffectAt(ActorPosition, u32),
    Missile(u32),
    Sound(u32),
    Value(PresentationValueKind, PresentationColor),
}

/// Everything shown since the record started or was last emptied.
#[derive(Debug, Clone, Default)]
pub(super) struct Seen {
    /// The kind and the words.
    pub(super) texts: Vec<(String, String)>,
    pub(super) effects: Vec<(ActorPosition, u32)>,
    pub(super) missiles: Vec<(ActorPosition, ActorPosition, u32)>,
    pub(super) sounds: Vec<(ActorPosition, u32)>,
    pub(super) values: Vec<(PresentationValueKind, u64, PresentationColor)>,
}

#[allow(dead_code, reason = "each row uses the steps of its own subject")]
impl Seen {
    /// Drops what is already waiting, so that the record holds only the next action.
    pub(super) fn start(client: &mut DevClientSession) -> Self {
        drop(client.take_events());
        Self::default()
    }

    /// Nothing at all was shown.
    pub(super) fn is_empty(&self) -> bool {
        self.texts.is_empty()
            && self.effects.is_empty()
            && self.missiles.is_empty()
            && self.sounds.is_empty()
            && self.values.is_empty()
    }

    /// Adds a text that came with the answer to a command instead of an event.
    pub(super) fn answered(&mut self, text: impl Into<String>) {
        self.texts.push(("answer".to_owned(), text.into()));
    }

    /// Adds these events. Use it in `await_state`, which hands its events to the closure.
    pub(super) fn note(&mut self, events: &[SessionEvent]) {
        for event in events {
            match event {
                SessionEvent::Presentation(delta) | SessionEvent::ItemEffects(delta) => {
                    for event in &delta.value {
                        self.note_presentation(&event.kind);
                    }
                }
                SessionEvent::ChatLine(delta) => self.note_line(&delta.value),
                SessionEvent::ServerMessage(delta) => {
                    let (kind, text) = match &delta.value {
                        ServerMessage::StatusText(text) => ("status", text.clone()),
                        ServerMessage::Warning(text) => ("warning", text.clone()),
                        ServerMessage::Advance(text) => ("advance", text.clone()),
                        ServerMessage::BossDefeated(text) => ("boss-defeated", text.clone()),
                        other => ("notice", format!("{other:?}")),
                    };
                    self.texts.push((kind.to_owned(), text));
                }
                SessionEvent::NpcConversation(delta) => {
                    for line in &delta.value.lines {
                        self.texts.push(("npc".to_owned(), line.clone()));
                    }
                }
                SessionEvent::AchievementEarned(delta) => {
                    self.texts
                        .push(("achievement".to_owned(), delta.value.name.clone()));
                }
                _ => {}
            }
        }
    }

    fn note_line(&mut self, line: &ChatLine) {
        let (kind, text) = match line {
            ChatLine::Local { mode, text, .. } => (format!("local:{mode:?}"), text),
            ChatLine::Private { text, .. } => ("private".to_owned(), text),
            ChatLine::Room { text, .. } => ("room".to_owned(), text),
            ChatLine::Party { text, .. } => ("party".to_owned(), text),
            ChatLine::System { text } => ("system".to_owned(), text),
            _ => return,
        };
        self.texts.push((kind, text.clone()));
    }

    fn note_presentation(&mut self, kind: &PresentationEventKind) {
        match *kind {
            PresentationEventKind::MagicEffect {
                position,
                effect_id,
                ..
            } => self.effects.push((position, effect_id)),
            PresentationEventKind::Missile {
                from,
                to,
                missile_id,
                ..
            } => self.missiles.push((from, to, missile_id)),
            PresentationEventKind::Sound {
                position, cue_id, ..
            } => self.sounds.push((position, cue_id)),
            PresentationEventKind::ValueText {
                kind,
                primary,
                secondary,
                ..
            } => self.values.extend(
                [Some(primary), secondary]
                    .into_iter()
                    .flatten()
                    .map(|value| (kind, value.value, value.color)),
            ),
            _ => {}
        }
    }

    fn has(&self, cue: &Cue) -> bool {
        match cue {
            Cue::Text(words) => self.texts.iter().any(|(_, text)| text == words),
            Cue::TextAs(as_kind, words) => self
                .texts
                .iter()
                .any(|(kind, text)| kind == as_kind && text == words),
            Cue::Effect(id) => self.effects.iter().any(|(_, effect)| effect == id),
            Cue::EffectAt(at, id) => self.effects.contains(&(*at, *id)),
            Cue::Missile(id) => self.missiles.iter().any(|(_, _, missile)| missile == id),
            Cue::Sound(id) => self.sounds.iter().any(|(_, sound)| sound == id),
            Cue::Value(kind, color) => self
                .values
                .iter()
                .any(|(seen, _, shade)| seen == kind && shade == color),
        }
    }

    /// The cues that were not shown.
    pub(super) fn missing<'a>(&self, cues: &'a [Cue]) -> Vec<&'a Cue> {
        cues.iter().filter(|cue| !self.has(cue)).collect()
    }

    /// Records until every cue was shown, at most `limit`, and reports all missing ones at once
    /// with everything that was shown instead.
    pub(super) async fn require(
        &mut self,
        client: &mut DevClientSession,
        limit: Duration,
        cues: &[Cue],
    ) -> TestResult {
        let deadline = tokio::time::Instant::now() + limit;
        loop {
            let events = client.take_events();
            self.note(&events);
            let missing = self.missing(cues);
            if missing.is_empty() {
                return Ok(());
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(format!("not shown: {missing:?}; shown instead: {self:?}").into());
            }
            client.service_liveness(Duration::from_millis(50)).await?;
        }
    }

    /// Records for this long. Use it when the pattern has no exact cue, or must show none.
    pub(super) async fn watch(
        &mut self,
        client: &mut DevClientSession,
        time: Duration,
    ) -> TestResult {
        let deadline = tokio::time::Instant::now() + time;
        while tokio::time::Instant::now() < deadline {
            client.service_liveness(Duration::from_millis(50)).await?;
            let events = client.take_events();
            self.note(&events);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_cues_are_reported_together() {
        let mut seen = Seen::default();
        assert!(seen.is_empty());
        seen.answered("Munch.");
        seen.effects.push((
            ActorPosition {
                x: 1,
                y: 2,
                floor: 7,
            },
            13,
        ));
        let cues = [
            Cue::Text("Munch.".to_owned()),
            Cue::Effect(13),
            Cue::Effect(14),
            Cue::TextAs("advance".to_owned(), "Munch.".to_owned()),
        ];
        assert_eq!(seen.missing(&cues), [&cues[2], &cues[3]]);
        assert!(!seen.is_empty());
    }
}

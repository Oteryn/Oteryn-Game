//! Opt-in combat observations. Never print identities, names or coordinates.
use super::*;
use oteryn_session::{ActorPosition, EntityDetail, EntityRef, PresentationValueKind};

fn distance(play: &PlayView, position: ActorPosition) -> Option<u32> {
    let own = play.scene.own_identity()?;
    let at = play
        .appearances
        .iter()
        .find(|entry| entry.entity.entity.identity == own)?
        .entity
        .position;
    (at.floor == position.floor).then(|| at.x.abs_diff(position.x).max(at.y.abs_diff(position.y)))
}

fn health(play: &PlayView, target: EntityRef) -> Option<u8> {
    play.appearances.iter().find_map(|entry| {
        if entry.entity.entity != target {
            return None;
        }
        match entry.entity.detail {
            EntityDetail::Actor { health_percent, .. }
            | EntityDetail::ActorWithIcons { health_percent, .. } => Some(health_percent),
            _ => None,
        }
    })
}

impl PlayView {
    pub(in crate::play) fn trace_combat(&self, events: &[PresentationEventKind], changed: bool) {
        if (self.combat_target.current.is_none() && events.is_empty() && !changed)
            || std::env::var_os("OTERYN_TRACE_MOTION").is_none()
        {
            return;
        }
        if let Some(target) = self.combat_target.current {
            let at = self
                .entities
                .iter()
                .find(|row| row.entity == target)
                .map(|row| row.position);
            let tiles = at.and_then(|position| distance(self, position));
            let hp = health(self, target);
            eprintln!(
                "motion target changed={changed} visible={} hp_pct={hp:?} tiles={tiles:?}",
                at.is_some()
            );
        } else if changed {
            eprintln!("motion target cleared");
        }
        for &event in events {
            if let PresentationEventKind::ValueText {
                kind:
                    kind @ (PresentationValueKind::DamageDealt
                    | PresentationValueKind::DamageReceived
                    | PresentationValueKind::DamageOthers),
                attacker,
                target,
                position,
                primary,
                secondary,
                perfect_shot,
            } = event
            {
                let active = self.combat_target.current == Some(target);
                let own = attacker.map(|a| self.scene.own_identity() == Some(a.identity));
                let at_event = self
                    .entities
                    .iter()
                    .any(|e| e.entity == target && e.position == position);
                let hp = health(self, target);
                let tiles = distance(self, position);
                eprintln!(
                    "motion raw {kind:?} primary={} color={:?} secondary={:?} perfect={perfect_shot} own={own:?} active={active} at_event={at_event} hp_pct={hp:?} tiles={tiles:?}",
                    primary.value,
                    primary.color,
                    secondary.map(|v| v.value)
                );
            }
        }
    }
}

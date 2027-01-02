//! What a hit, a heal or experience did, as a line of the Server Log.
//!
//! The server sends the number with its two actors; their names stand beside them in the list of
//! the actors around, so the line needs no message of its own.
use crate::play::mailbox::Mailbox;
use oteryn_client_ui::chat::NoticeClass;
use oteryn_session::{
    EntityKind, EntityRef, PresentationEventKind, PresentationValueKind, WorldSpatialEntity,
};

/// How many actors that just left keep their name: a kill can take the actor away before its last
/// wound is told.
const GONE: usize = 64;

/// The actors that are around and the last ones that were.
#[derive(Debug, Clone, Default)]
pub(in crate::play) struct GoneActors(std::collections::VecDeque<WorldSpatialEntity>);

impl GoneActors {
    pub(in crate::play) fn note(
        &mut self,
        before: &[WorldSpatialEntity],
        now: &[WorldSpatialEntity],
    ) {
        for actor in before {
            if actor.display_name.is_some()
                && !now.iter().any(|entity| entity.entity == actor.entity)
            {
                if self.0.len() == GONE {
                    self.0.pop_front();
                }
                self.0.push_back(*actor);
            }
        }
    }
}

fn amount(value: u64, unit: &str) -> String {
    format!("{value} {unit}{}", if value == 1 { "" } else { "s" })
}

/// `text` with its first letter as a capital.
fn sentence(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

impl Mailbox {
    /// How a line calls this actor: a player by name, a monster as "a rat".
    fn combat_name(&self, actor: EntityRef) -> Option<String> {
        let entity = self
            .entities_wire
            .iter()
            .chain(self.gone_actors.0.iter().rev())
            .find(|entity| entity.entity == actor)?;
        let name = entity.display_name.as_ref()?.as_str().ok()?;
        if entity.kind != EntityKind::Creature || name.starts_with("The ") {
            return Some(name.to_owned());
        }
        let name = name.to_lowercase();
        let article = if name.starts_with(['a', 'e', 'i', 'o', 'u']) {
            "an"
        } else {
            "a"
        };
        Some(format!("{article} {name}"))
    }

    /// The line for one number, or nothing when it has none or an actor in it has no name.
    pub(super) fn combat_line(&self, event: PresentationEventKind) -> Option<(NoticeClass, String)> {
        use PresentationValueKind::{
            DamageDealt, DamageOthers, DamageReceived, Experience, ExperienceOthers, Healed,
            HealedOthers, Mana,
        };
        let PresentationEventKind::ValueText {
            kind,
            target,
            attacker,
            primary,
            secondary,
            ..
        } = event
        else {
            return None;
        };
        let own = |actor: EntityRef| self.own_actor_identity == Some(actor.identity);
        let value = primary
            .value
            .saturating_add(secondary.map_or(0, |second| second.value));
        let points = amount(value, "hitpoint");
        let by = attacker.filter(|attacker| *attacker != target);
        let text = match kind {
            DamageReceived => match by.and_then(|actor| self.combat_name(actor)) {
                Some(name) => format!("You lose {points} due to an attack by {name}."),
                None => format!("You lose {points}."),
            },
            DamageDealt => {
                let name = self.combat_name(target)?;
                format!("{} loses {points} due to your attack.", sentence(&name))
            }
            DamageOthers => {
                let name = sentence(&self.combat_name(target)?);
                match by.and_then(|actor| self.combat_name(actor)) {
                    Some(by) => format!("{name} loses {points} due to an attack by {by}."),
                    None => format!("{name} loses {points}."),
                }
            }
            Healed if own(target) => match by.and_then(|actor| self.combat_name(actor)) {
                Some(name) => format!("You were healed by {name} for {points}."),
                None if attacker == Some(target) => format!("You heal yourself for {points}."),
                None => format!("You were healed for {points}."),
            },
            // The own spell on somebody else.
            Healed => format!("You heal {} for {points}.", self.combat_name(target)?),
            HealedOthers => {
                format!("{} was healed for {points}.", sentence(&self.combat_name(target)?))
            }
            Experience => format!("You gained {}.", amount(value, "experience point")),
            ExperienceOthers => format!(
                "{} gained {}.",
                sentence(&self.combat_name(target)?),
                amount(value, "experience point")
            ),
            // The number alone does not say whether the mana was won or lost.
            Mana => return None,
        };
        let class = match kind {
            DamageOthers | HealedOthers | ExperienceOthers => NoticeClass::OthersCombat,
            _ => NoticeClass::Combat,
        };
        Some((class, text))
    }
}

#[cfg(test)]
#[path = "combat_log_tests.rs"]
mod tests;

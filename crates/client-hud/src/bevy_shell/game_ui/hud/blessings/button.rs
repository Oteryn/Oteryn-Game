//! The Blessings button beside the worn items: its colour and its text tell what the character holds.
use super::{super::super::art::ArtSlot, BLESSINGS};
use crate::bevy_shell::{gameplay_dialogs::popup::context_caption, hints::Hint, owner::HostOwner};
use bevy::prelude::*;
use std::time::Duration;

const GREY: &str = "inventory-blessings";
const GOLD: &str = "inventory-blessings-gold";
const GREEN: &str = "inventory-blessings-green";
/// The server does not push the blessings, so the button asks now and then.
const REFRESH: Duration = Duration::from_secs(60);
/// The first read lets the ones that the player waits for at the login go before it.
const FIRST: Duration = Duration::from_secs(10);

/// Gold from five blessings on and green with all seven; Twist of Fate does not count.
fn picture(held: &[String]) -> &'static str {
    let count = held
        .iter()
        .filter(|key| key.as_str() != "oteryn:blessing.twist_of_fate")
        .count();
    match count {
        7.. => GREEN,
        5..=6 => GOLD,
        _ => GREY,
    }
}

fn words(held: &[String]) -> String {
    if held.is_empty() {
        return context_caption(
            "You are currently not protected by any blessing.",
            "Obecnie nie chroni Cię żadne błogosławieństwo.",
        )
        .into();
    }
    let mut text = context_caption(
        "You are protected by the following blessings:",
        "Chronią Cię następujące błogosławieństwa:",
    )
    .to_owned();
    for (key, _, name) in BLESSINGS.iter() {
        if held
            .iter()
            .any(|held| held.strip_prefix("oteryn:blessing.") == Some(*key))
        {
            text.push_str("\n- ");
            text.push_str(name);
        }
    }
    text
}

pub(super) fn project(
    owner: NonSend<HostOwner>,
    time: Res<Time<Real>>,
    mut buttons: Query<(&mut ArtSlot, &mut Hint)>,
    mut next: Local<Option<(u64, Duration)>>,
) {
    let Some(play) = &owner.play else {
        *next = None;
        return;
    };
    let panel = play.link.blessings_panel();
    let now = time.elapsed();
    if next.is_none_or(|(generation, _)| generation != owner.generation()) {
        *next = Some((owner.generation(), now + FIRST));
    }
    if next.is_some_and(|(_, due)| now >= due)
        && !panel.open
        && !panel.pending
        && play.link.cyclopedia_character_panel().selected
        && play.link.quiet_read()
    {
        play.link.blessings_request();
        *next = Some((owner.generation(), now + REFRESH));
    }
    for (mut slot, mut hint) in &mut buttons {
        if !slot.key.starts_with(GREY) {
            continue;
        }
        let Some(held) = panel.holdings() else {
            continue;
        };
        let picture = picture(held);
        if slot.key != picture {
            slot.show(picture);
        }
        Hint::show(&mut hint, words(held));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_button_is_grey_gold_or_green_and_names_the_blessings() {
        let all: Vec<String> = BLESSINGS
            .iter()
            .map(|(key, ..)| format!("oteryn:blessing.{key}"))
            .collect();
        let without_twist: Vec<String> = all
            .iter()
            .filter(|key| !key.ends_with("twist_of_fate"))
            .cloned()
            .collect();
        assert_eq!(picture(&[]), GREY);
        assert_eq!(picture(&without_twist[..4]), GREY);
        assert_eq!(picture(&without_twist[..5]), GOLD);
        assert_eq!(picture(&without_twist), GREEN);
        assert_eq!(
            words(&[]),
            "You are currently not protected by any blessing."
        );
        let text = words(&without_twist[..2]);
        assert!(text.starts_with("You are protected by the following blessings:\n- "));
        assert_eq!(text.lines().count(), 3);
    }
}

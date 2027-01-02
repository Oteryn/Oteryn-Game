//! The hover texts of the statistics page (`tab/character/character.lua`).
use super::widgets::localized;
use bevy::prelude::Color;
use oteryn_client_ui::localization::{Language, current};

fn pl() -> bool {
    current() == Language::Pl
}

/// What is left of a bar, from hundredths of a percent.
pub(super) fn to_go(percent: u32) -> String {
    let left = 100 - (percent / 100).min(100);
    if pl() {
        format!("Pozostało {left}%")
    } else {
        format!("You have {left} percent to go")
    }
}

/// The own level of a skill and what is added to it, or nothing without a bonus.
pub(super) fn raised(level: u32, base: u32) -> Option<String> {
    (level != base).then(|| format!("{base} {:+}", i64::from(level) - i64::from(base)))
}

/// The share of experience is the server's own: 50% more needs a premium account.
pub(super) fn stamina(minutes: u64, rate: Option<u32>) -> String {
    let (hours, rest) = (minutes / 60, minutes % 60);
    let left = if pl() {
        format!("Pozostało {hours} godz. i {rest:02} min")
    } else {
        format!("You have {hours} hours and {rest:02} minutes left")
    };
    let effect = match (minutes, rate) {
        (0, _) => localized(
            "You do not receive experience or loot from monsters",
            "Nie otrzymujesz doświadczenia ani łupów z potworów",
        ),
        (1..=840, _) => localized(
            "You gain only 50% experience and no loot from monsters",
            "Zdobywasz tylko 50% doświadczenia i żadnych łupów z potworów",
        ),
        (2341.., Some(150)) => localized(
            "Now you will gain 50% more experience",
            "Zdobywasz teraz 50% więcej doświadczenia",
        ),
        (2341.., Some(_)) => localized(
            "You will not gain 50% more experience because you are not a premium player",
            "Nie zdobywasz 50% więcej doświadczenia, bo nie masz konta premium",
        ),
        _ => return left,
    };
    format!("{left}\n{effect}")
}

/// Green while the character gains more experience, black without stamina.
pub(super) fn stamina_ink(minutes: u64, rate: Option<u32>) -> Color {
    match minutes {
        0 => Color::BLACK,
        1..=840 => Color::srgb_u8(192, 0, 0),
        2341.. if rate == Some(150) => Color::srgb_u8(68, 173, 37),
        _ => Color::srgb_u8(137, 240, 19),
    }
}

/// How the XP gain rate comes about. `rate` is in hundredths of a percent; `boosts` holds the
/// lines of the running boosts, which add up to `boost` percent.
pub(super) fn xp_gain(rate: i64, boost: i64, stamina: Option<u32>, boosts: &str) -> String {
    let mut text = if pl() {
        format!(
            "Twój obecny przyrost PD wynosi {}%.\nSkłada się z:\n- podstawa: 100%",
            rate / 100
        )
    } else {
        format!(
            "Your current XP gain rate amounts to {}%.\n\
             Your XP gain rate is calculated as follows:\n- Base XP gain rate: 100%",
            rate / 100
        )
    };
    if let Some(stamina) = stamina.filter(|stamina| *stamina > 0) {
        let low = rate as f64 / f64::from(stamina) - 100. - boost as f64;
        if low >= 0.01 {
            let label = localized("Low-level bonus", "premia niskiego poziomu");
            text.push_str(&format!("\n- {label}: {low:.2}%"));
        }
    }
    let boosts = boosts.trim_end();
    if !boosts.is_empty() {
        text.push('\n');
        text.push_str(boosts);
    }
    if let Some(stamina) = stamina.filter(|stamina| *stamina != 100) {
        let label = localized("Stamina", "wytrzymałość");
        text.push_str(&format!("\n- {label}: x{}", f64::from(stamina) / 100.));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_client_ui::localization::with_language;

    #[test]
    fn the_stamina_colour_and_text_follow_the_experience_the_server_gives() {
        with_language(Language::En, || {
            for (minutes, rate, ink, text) in [
                (0, 0, Color::BLACK, "do not receive experience"),
                (840, 50, Color::srgb_u8(192, 0, 0), "only 50% experience"),
                (2341, 150, Color::srgb_u8(68, 173, 37), "gain 50% more"),
                (2341, 100, Color::srgb_u8(137, 240, 19), "not a premium"),
                (841, 100, Color::srgb_u8(137, 240, 19), "14 hours and 01"),
            ] {
                assert_eq!(stamina_ink(minutes, Some(rate)), ink, "{minutes}");
                let hint = stamina(minutes, Some(rate));
                assert!(hint.contains(text), "{hint}");
            }
        });
        let hint = with_language(Language::Pl, || stamina(125, Some(50)));
        assert!(hint.starts_with("Pozostało 2 godz. i 05 min\n"), "{hint}");
    }

    #[test]
    fn the_xp_gain_text_names_every_part_of_the_rate() {
        // Level 26: 50% for low levels; a 50% boost and x1.5 for stamina.
        let hint = with_language(Language::En, || {
            xp_gain(
                30_000,
                50,
                Some(150),
                "- Store XP boost: +50% (1:00 h remaining)\n",
            )
        });
        for line in [
            "Your current XP gain rate amounts to 300%.",
            "- Base XP gain rate: 100%",
            "- Low-level bonus: 50.00%",
            "- Store XP boost: +50% (1:00 h remaining)",
            "- Stamina: x1.5",
        ] {
            assert!(hint.lines().any(|shown| shown == line), "{hint}");
        }
        let plain = with_language(Language::En, || xp_gain(10_000, 0, Some(100), ""));
        assert!(!plain.contains("Low-level") && !plain.contains("Stamina"));
    }
}

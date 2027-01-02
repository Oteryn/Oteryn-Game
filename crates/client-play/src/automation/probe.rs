//! Compares what the player can see before and after one action of the `survey` step. This module
//! requires no renderer.
use super::survey::Verdict;
use std::collections::BTreeMap;

/// A condition that lasts this much longer than before was given again and not only read again.
const PROLONGED_MS: i64 = 1_000;

/// What the player can see around one action.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Evidence {
    /// The top item of the tile that was acted on: definition, appearance and count.
    pub thing: Option<(u32, u16, u32)>,
    pub windows: Vec<String>,
    pub dialogs: usize,
    /// The open containers with their handles.
    pub containers: Vec<(u8, u64)>,
    /// How many of each item definition the character carries.
    pub carried: BTreeMap<u32, u64>,
    pub position: (i32, i32, i16),
    pub mana: u32,
    pub soul: u32,
    /// The time that each condition has left; -1 is one without an end.
    pub conditions: BTreeMap<(u8, u8), i64>,
    /// The crosshair waits for a target.
    pub aiming: bool,
    /// Effects drawn on the character or on the tile since the action.
    pub effects: usize,
    /// The messages over the map.
    pub said: Vec<String>,
    /// Counts the messages, so that the same text twice is two answers.
    pub heard: [u64; 3],
}

impl Evidence {
    /// What the action changed. Health and mana also grow on their own, so only a loss of mana
    /// counts. `near`: the character stood next to the thing, so a step is an effect of the use
    /// and not the way to it.
    pub fn change(&self, after: &Self, near: bool) -> Option<String> {
        if self.thing != after.thing {
            return Some(format!(
                "the item on the tile {:?} -> {:?}",
                self.thing, after.thing
            ));
        }
        if let Some(window) = after
            .windows
            .iter()
            .find(|window| !self.windows.contains(window))
        {
            return Some(format!("opened {window}"));
        }
        if after.dialogs > self.dialogs {
            return Some("opened a dialog".into());
        }
        if self.containers != after.containers {
            return Some("opened or closed a container".into());
        }
        if self.carried != after.carried {
            return Some("the carried items changed".into());
        }
        if near && self.position != after.position {
            return Some("moved the character".into());
        }
        if after.mana < self.mana || after.soul < self.soul {
            return Some(format!("mana {} -> {}", self.mana, after.mana));
        }
        if let Some((icon, _)) = after.conditions.iter().find(|(icon, left)| {
            self.conditions
                .get(icon)
                .is_none_or(|before| **left > before.saturating_add(PROLONGED_MS))
        }) {
            return Some(format!("condition {}", icon.0));
        }
        if after.aiming && !self.aiming {
            return Some("the crosshair waits for a target".into());
        }
        (after.effects > self.effects).then(|| "an effect was drawn".into())
    }

    /// The messages that came over the map since. `told` holds the client's own texts since
    /// the action: only these count when they were on the screen before, as an older line can
    /// still be there beside an unrelated message.
    pub fn answer(&self, after: &Self, told: &[String]) -> Vec<String> {
        let lines = |wanted: &dyn Fn(&String) -> bool| {
            let lines = after.said.iter().filter(|line| wanted(line));
            lines.cloned().collect::<Vec<_>>()
        };
        let new = lines(&|line| !self.said.contains(line));
        if !new.is_empty() || self.heard == after.heard {
            return new;
        }
        lines(&|line| told.iter().any(|raw| same_text(line, raw)))
    }
}

fn plain(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The line on the screen is this text of the client, in the words and the language of the
/// player.
pub fn same_text(line: &str, raw: &str) -> bool {
    use oteryn_client_ui::{item_use::view::spoken, localization::feedback};
    let line = plain(line);
    !line.is_empty()
        && [Some(raw), spoken(raw)]
            .into_iter()
            .flatten()
            .any(|text| line == plain(text) || line == plain(&feedback(text)))
}

/// The server wants the character next to the thing first.
pub fn too_far(raw: &str) -> bool {
    raw.ends_with(": move closer")
}

/// An answer that says nothing about an item that is made to be used.
fn empty_answer(raw: &str) -> bool {
    const EMPTY: [&str; 5] = [
        ": completed",
        ": nothing to use here",
        ": not possible",
        ": unknown result",
        " refused",
    ];
    EMPTY.iter().any(|end| raw.ends_with(end))
}

/// Judges one use. `raw` is the client's own English text for the last use and `usable` says that
/// the client's item data marks the item as one to use.
pub fn judge_use(
    change: Option<String>,
    answer: &[String],
    raw: &str,
    usable: bool,
) -> (Verdict, String) {
    if let Some(change) = change {
        return (Verdict::Works, change);
    }
    if answer.is_empty() {
        return (
            Verdict::Broken,
            format!("silent; the client knows: {raw:?}"),
        );
    }
    let said = answer.join(" / ");
    if too_far(raw) {
        return (Verdict::NotTested, format!("out of reach: {said}"));
    }
    let only_this = answer.iter().all(|line| same_text(line, raw));
    if usable && only_this && empty_answer(raw) {
        return (Verdict::Broken, format!("changed nothing, says: {said}"));
    }
    (Verdict::Works, said)
}

/// Judges an action that only has to show something: a button of the action bar or of a window.
pub fn judge_press(change: Option<String>, answer: &[String], raw: &str) -> (Verdict, String) {
    judge_use(change, answer, raw, false)
}

/// What an action may open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opens {
    Nothing,
    /// Any window but the tutorial.
    Windows,
}

/// The state of the screen that no action may break.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sight {
    pub windows: Vec<String>,
    pub dialogs: usize,
    /// The tutorial window is open.
    pub tutorial: bool,
    /// The lines that the server sent for the tutorial.
    pub hints: Vec<String>,
    /// Drawn texts that show a key or an unfilled place.
    pub raw: Vec<String>,
    /// Windows that reach over the edge of the client.
    pub outside: Vec<String>,
}

impl Sight {
    /// What is wrong after an action that started from `self`.
    pub fn faults(&self, after: &Self, opens: Opens) -> Vec<String> {
        let mut faults = Vec::new();
        if after.tutorial && !self.tutorial {
            match after.hints.last() {
                Some(hint) if is_hint(hint) && self.hints != after.hints => {}
                hint => faults.push(format!("the tutorial opened without a hint: {hint:?}")),
            }
        }
        if opens == Opens::Nothing {
            faults.extend(
                after
                    .windows
                    .iter()
                    .filter(|window| !self.windows.contains(window))
                    .map(|window| format!("the window {window} opened")),
            );
            if after.dialogs > self.dialogs {
                faults.push("a dialog opened".into());
            }
        }
        let new = |now: &[String], before: &[String], what: &str| {
            now.iter()
                .filter(|row| !before.contains(row))
                .map(|row| format!("{what}: {row}"))
                .collect::<Vec<_>>()
        };
        faults.extend(new(&after.raw, &self.raw, "a raw text"));
        faults.extend(new(
            &after.outside,
            &self.outside,
            "outside the client window",
        ));
        faults
    }
}

/// Every line that the client makes from a hint names the tutorial.
fn is_hint(line: &str) -> bool {
    line.to_lowercase().contains("tutorial")
}

/// A text that shows a key or an unfilled place instead of words.
pub fn raw_text(text: &str) -> bool {
    ["{}", "{0}", "{1}", "slot/", "oteryn:"]
        .iter()
        .any(|part| text.contains(part))
}

#[cfg(any(test, feature = "test-support"))]
mod tests {
    use super::*;

    fn table_with_food() -> Evidence {
        Evidence {
            thing: Some((3595, 3595, 2)),
            mana: 50,
            said: vec!["You see a carrot.".into()],
            ..Evidence::default()
        }
    }

    #[test]
    fn a_use_that_leaves_everything_as_it_was_is_silent() {
        let before = table_with_food();
        let after = Evidence {
            // Regeneration is no answer, and the old message may go away.
            mana: 60,
            said: Vec::new(),
            ..before.clone()
        };
        assert_eq!(before.change(&after, true), None);
        assert!(before.answer(&after, &[]).is_empty());
        let (result, detail) = judge_use(None, &[], "Waiting for server", true);
        assert_eq!(result, Verdict::Broken);
        assert!(detail.starts_with("silent"), "{detail}");
    }

    #[test]
    fn every_visible_outcome_counts() {
        let before = table_with_food();
        let with = |edit: fn(&mut Evidence)| {
            let mut after = before.clone();
            edit(&mut after);
            before.change(&after, true).is_some()
        };
        assert!(with(|after| after.thing = Some((3595, 3595, 1))));
        assert!(with(|after| after.thing = None));
        assert!(with(|after| after.windows.push("imbuing".into())));
        assert!(with(|after| after.dialogs = 1));
        assert!(with(|after| after.containers.push((0, 7))));
        assert!(with(|after| {
            after.carried.insert(3595, 1);
        }));
        assert!(with(|after| after.position.0 = 1));
        assert!(with(|after| after.mana = 49));
        assert!(with(|after| {
            after.conditions.insert((15, 0), 9_000);
        }));
        assert!(with(|after| after.aiming = true));
        assert!(with(|after| after.effects = 1));
    }

    #[test]
    fn the_way_to_a_far_item_and_a_running_condition_are_no_outcome() {
        let mut before = table_with_food();
        before.conditions.insert((15, 0), 9_000);
        let mut after = before.clone();
        after.position.0 = 1;
        after.conditions.insert((15, 0), 8_000);
        assert_eq!(before.change(&after, false), None);
        after.conditions.insert((15, 0), 60_000);
        assert!(before.change(&after, false).is_some());
    }

    #[test]
    fn the_same_message_twice_is_two_answers() {
        let before = table_with_food();
        let mut after = before.clone();
        let look = ["You see a carrot.".to_owned()];
        assert!(before.answer(&after, &look).is_empty());
        after.heard[1] += 1;
        assert_eq!(before.answer(&after, &look), before.said);
        // The old line says nothing about an action with another text.
        assert!(before.answer(&after, &["Use: completed".into()]).is_empty());
        after.said.push("You are full.".into());
        assert_eq!(before.answer(&after, &look), ["You are full."]);
    }

    #[test]
    fn a_lamp_that_answers_with_a_bare_refusal_is_broken() {
        let judge = |said: &str, raw: &str, usable| judge_use(None, &[said.into()], raw, usable).0;
        for raw in ["Use: not possible", "Use: completed", "Use refused"] {
            assert_eq!(judge(raw, raw, true), Verdict::Broken, "{raw}");
            assert_eq!(judge(raw, raw, false), Verdict::Works, "{raw}");
        }
        for raw in ["Use: already full", "Use: locked", "You are exhausted."] {
            assert_eq!(judge(raw, raw, true), Verdict::Works, "{raw}");
        }
        // The screen shows a bare refusal in the words of the game.
        for raw in ["Use: not possible", "Use refused"] {
            assert_eq!(judge("Sorry, not possible.", raw, true), Verdict::Broken);
        }
        let nothing = "You cannot use this object.";
        let raw = "Use: nothing to use here";
        assert_eq!(judge(nothing, raw, true), Verdict::Broken);
        // The server's own line beside the bare one is an answer.
        let lines = ["Use: completed".into(), "You are full.".into()];
        assert_eq!(
            judge_use(None, &lines, "Use: completed", true).0,
            Verdict::Works
        );
        assert_eq!(
            judge("Use: move closer", "Use: move closer", true),
            Verdict::NotTested
        );
    }

    #[test]
    fn only_a_hint_may_open_the_tutorial() {
        let before = Sight::default();
        let tutorial = |line: &str| Sight {
            tutorial: true,
            hints: vec![line.into()],
            ..Sight::default()
        };
        let refusal = tutorial("This action is not permitted in a protection zone.");
        assert_eq!(before.faults(&refusal, Opens::Windows).len(), 1);
        let hint = tutorial("Tutorial hint 9: follow the tutorial path.");
        assert!(before.faults(&hint, Opens::Nothing).is_empty());
        let no_line = Sight {
            tutorial: true,
            ..Sight::default()
        };
        assert_eq!(before.faults(&no_line, Opens::Nothing).len(), 1);
    }

    #[test]
    fn unexpected_windows_and_raw_texts_are_faults() {
        let before = Sight {
            windows: vec!["chat".into()],
            raw: vec!["{}".into()],
            ..Sight::default()
        };
        let mut after = before.clone();
        assert!(before.faults(&after, Opens::Nothing).is_empty());
        after.windows.push("prey".into());
        after.dialogs = 1;
        assert_eq!(before.faults(&after, Opens::Nothing).len(), 2);
        assert!(before.faults(&after, Opens::Windows).is_empty());
        after.raw.push("slot/3".into());
        after.outside.push("prey".into());
        assert_eq!(before.faults(&after, Opens::Windows).len(), 2);
    }

    #[test]
    fn keys_and_unfilled_places_are_raw() {
        for text in ["Level {}", "slot/4", "oteryn:item/3595"] {
            assert!(raw_text(text), "{text}");
        }
        for text in ["Level 8", "You see a carrot.", "Dragging item: a rope"] {
            assert!(!raw_text(text), "{text}");
        }
    }
}

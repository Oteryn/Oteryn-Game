//! The result of an attempt: the two items with the running arrows, then the outcome and the
//! bonus, as OTClient's `resultSystemEvent`.
use super::{
    shell::{GOOD, SHORT, arrow, button, group, label, place},
    wording::{CORE, DUST, GOLD, Slot, action, bonus},
    *,
};
use crate::bevy_shell::ui::sheet;

/// When the picture changes; at `DONE` the outcome is told, and later a lost item vanishes.
const STEPS: [u64; 6] = [1500, 2250, 3000, 3750, 4500, 5500];
const DONE: usize = 5;
const GONE: usize = 6;

pub struct Show {
    pub serial: u64,
    started: Duration,
    receipt: Receipt,
    attempt: Option<Attempt>,
    step: usize,
    bonus: bool,
}
/// What the result window draws.
#[derive(Clone, PartialEq)]
pub struct Shown {
    pub title: String,
    left: Option<Slot>,
    right: Option<Slot>,
    arrows: [bool; 3],
    /// What was tried and whether it worked.
    outcome: Option<(&'static str, bool)>,
    bonus: Option<(Slot, String)>,
    /// The light on the item that was worked on, for a moment: whether it was a success.
    light: Option<bool>,
}

/// Follows the panel: a new result starts its pictures, and a dismissed one ends them.
pub(super) fn follow(state: &mut State, panel: &Panel, now: Duration) {
    let serial = panel.resource_dialog.serial;
    let Some(Content::Exaltation { receipt, .. }) = panel
        .resource_dialog
        .content
        .as_ref()
        .filter(|_| panel.forged())
    else {
        state.touched |= state.result.take().is_some();
        return;
    };
    if state
        .result
        .as_ref()
        .is_none_or(|show| show.serial != serial)
    {
        state.touched = true;
        state.result = Some(Show {
            serial,
            started: now,
            receipt: receipt.clone(),
            attempt: state
                .attempt
                .clone()
                .filter(|attempt| attempt.operation == receipt.operation),
            step: 0,
            bonus: false,
        });
    }
    if let Some(show) = &mut state.result {
        let elapsed = now.saturating_sub(show.started);
        let step = STEPS
            .iter()
            .filter(|at| elapsed >= Duration::from_millis(**at))
            .count();
        if step > show.step {
            show.step = step;
            state.touched = true;
        }
    }
}

impl Show {
    /// From the outcome to the bonus; `false` when the window closes.
    pub fn next(&mut self) -> bool {
        let more = self.receipt.bonus > 0 && !self.bonus;
        self.bonus |= more;
        more
    }
    /// Nothing is left to show.
    pub fn finish(&mut self) {
        self.bonus = true;
    }
    fn slot(&self, item: impl Fn(&Attempt) -> Option<&wire::Item>, tier: u8) -> Slot {
        self.attempt
            .as_ref()
            .and_then(item)
            .map_or_else(|| Slot::unknown(tier), |item| Slot::of(item, tier))
    }
    /// The button below the pictures. It is drawn apart from them, so that a picture that
    /// changes between the press and the release does not take the button away.
    pub fn button(&self) -> Option<&'static str> {
        if self.bonus {
            Some(tr!("Close"))
        } else {
            (self.step >= DONE).then_some(if self.receipt.bonus > 0 {
                tr!("Next")
            } else {
                tr!("Close")
            })
        }
    }
    pub fn shown(&self) -> Shown {
        let title = lfmt!("{} Result", action(self.receipt.operation));
        let done = self.step >= DONE;
        let good = self.receipt.succeeded;
        let tiers = self
            .receipt
            .resources
            .as_ref()
            .map(|r| (r.first_tier, r.second_tier));
        let donor_tier = self
            .attempt
            .as_ref()
            .and_then(|attempt| attempt.donor.as_ref())
            .map_or(0, |item| item.tier);
        let aimed = self.attempt.as_ref().map_or(0, |attempt| attempt.tier);
        if self.bonus {
            let kept = tiers.and_then(|(_, second)| second);
            let gained = tiers.and_then(|(first, _)| first);
            let slot = match self.receipt.bonus {
                1 => Slot::resource(DUST),
                2 => Slot::resource(CORE),
                3 => Slot::resource(GOLD),
                7 => self.slot(|attempt| attempt.target.as_ref(), gained.unwrap_or(aimed)),
                _ => self.slot(|attempt| attempt.donor.as_ref(), kept.unwrap_or(donor_tier)),
            };
            let cost = self.attempt.as_ref().map(|attempt| attempt.cost);
            return Shown {
                title,
                left: None,
                right: None,
                arrows: [false; 3],
                outcome: None,
                bonus: Some((slot, bonus(self.receipt.bonus, cost))),
                light: None,
            };
        }
        // The tiers are told with the outcome.
        let told = |tier: u8| if done { tier } else { 0 };
        let gained = if good {
            tiers.and_then(|(first, _)| first).unwrap_or(aimed)
        } else {
            aimed
        };
        Shown {
            title,
            // The item that is given up flickers, and what comes of the other one is dark until
            // the outcome is told.
            left: (!(done && good)).then(|| {
                let slot = self.slot(|attempt| attempt.donor.as_ref(), told(donor_tier));
                if done || self.step.is_multiple_of(2) {
                    slot
                } else {
                    slot.shadow()
                }
            }),
            right: (good || self.step < GONE).then(|| {
                let slot = self.slot(|attempt| attempt.target.as_ref(), told(gained));
                if done { slot } else { slot.shadow() }
            }),
            arrows: match self.step {
                0 => [true, false, false],
                1 => [true, true, false],
                2 => [true, true, true],
                3 => [false, true, true],
                4 => [false, false, true],
                _ => [false; 3],
            },
            outcome: done.then(|| {
                let what = match self.receipt.operation {
                    Operation::Transfer | Operation::ConvergenceTransfer => "transfer",
                    _ => "fusion",
                };
                (what, good)
            }),
            bonus: None,
            light: (done && self.step < GONE).then_some(good),
        }
    }
}

pub(super) fn draw(commands: &mut Commands, skins: &Skins, body: Entity, shown: &Shown) {
    let items = row(commands, body, 100.);
    if let Some((slot, _)) = &shown.bonus {
        place(commands, skins, items, Some(slot), 64., None);
    } else {
        let side = |commands: &mut Commands, slot: Option<&Slot>, light: Option<bool>| {
            // An item that is gone leaves its place empty.
            let holder = group(
                commands,
                items,
                sheet::styled("forge.result.picture", Node::default()),
            );
            if slot.is_some() {
                place(commands, skins, holder, slot, 64., None);
            }
            if let Some(good) = light {
                let rule = if good {
                    "forge.result.success"
                } else {
                    "forge.result.failure"
                };
                commands.spawn((
                    sheet::named(rule),
                    sheet::background(rule),
                    Pickable::IGNORE,
                    ZIndex(4),
                    ChildOf(holder),
                ));
            }
        };
        side(commands, shown.left.as_ref(), None);
        for filled in shown.arrows {
            arrow(commands, items, filled);
        }
        side(commands, shown.right.as_ref(), shown.light);
    }
    let text = row(commands, body, 50.);
    if let Some((_, sentence)) = &shown.bonus {
        label(commands, skins, text, sentence.clone(), None);
    } else if let Some((what, good)) = shown.outcome {
        label(
            commands,
            skins,
            text,
            lfmt!("Your {what} attempt was", what = what),
            None,
        );
        let (word, color) = if good {
            (tr!("successful."), GOOD)
        } else {
            (tr!("failed."), SHORT)
        };
        label(commands, skins, text, word, Some(color));
    }
}

pub(super) fn draw_button(
    commands: &mut Commands,
    skins: &Skins,
    footer: Entity,
    caption: Option<&'static str>,
) {
    if let Some(caption) = caption {
        button(
            commands,
            skins,
            footer,
            Kind::ResultNext,
            caption,
            60.,
            true,
        );
    }
}

pub(super) fn row(commands: &mut Commands, body: Entity, height: f32) -> Entity {
    group(
        commands,
        body,
        sheet::styled(
            "forge.result.row",
            Node {
                height: px(height),
                ..default()
            },
        ),
    )
}

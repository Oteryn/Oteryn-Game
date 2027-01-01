//! The shaping of the two slots of a weapon, which OTClient does not have: a slot changes the
//! perk of one level, rises in rank and can be reshaped or cleared.
use super::{
    art,
    parts::LocalPicture,
    shell::{RIGHT, boxed, button, group, label, press},
    wording::perk,
    *,
};
use crate::bevy_shell::ui::sheet;
use oteryn_client_runtime::weapon_proficiency_state::{
    COMMAND_TYPE_WEAPON_PROFICIENCY_STATE, Slot, State as Shaped,
};

/// The slot the player is asked about and the dust it costs to clear.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clearing {
    weapon: u32,
    slot: u8,
    revision: u64,
    dust: u32,
}
impl Clearing {
    pub fn message(&self) -> String {
        lfmt!(
            "Do you want to clear slot {}? This costs {} dust.",
            self.slot,
            self.dust
        )
    }
}

#[derive(PartialEq)]
struct Shown {
    /// The slots of the chosen weapon, once the server sent them.
    shaped: Option<Shaped>,
    waiting: Option<&'static str>,
    slot: u8,
    offer: u8,
    /// The saved perk of each level.
    perks: Vec<Option<String>>,
    enabled: bool,
}
pub(super) struct View(Region<Shown>);

fn shaped(panel: &WeaponProficiencyPanel) -> Option<&Shaped> {
    panel
        .shaping
        .as_ref()
        .filter(|shaped| shaped.definition == panel.weapon)
}
fn current(shaped: &Shaped, slot: u8) -> Option<&Slot> {
    shaped
        .slots
        .get(usize::from(slot).checked_sub(1)?)?
        .as_ref()
}
/// Whether a slot shapes this level: the server changes its perk only after the slot is cleared.
pub(super) fn shapes(panel: &WeaponProficiencyPanel, level: usize) -> bool {
    shaped(panel).is_some_and(|shaped| holds(shaped, level))
}
fn holds(shaped: &Shaped, level: usize) -> bool {
    shaped
        .slots
        .iter()
        .flatten()
        .any(|slot| usize::from(slot.level) == level)
}
/// What clearing the chosen slot means now, if it holds anything.
pub(super) fn clearing(panel: &WeaponProficiencyPanel) -> Option<Clearing> {
    let shaped = shaped(panel).filter(|shaped| shaped.revision != 0)?;
    current(shaped, panel.slot)?;
    Some(Clearing {
        weapon: panel.weapon,
        slot: panel.slot,
        revision: shaped.revision,
        dust: shaped.clear_dust,
    })
}

pub(super) fn build(commands: &mut Commands, skins: &Skins, parent: Entity) -> View {
    let page = boxed(
        commands,
        skins,
        parent,
        sheet::styled(
            "proficiency.shaping",
            Node {
                width: px(RIGHT),
                flex_grow: 1.,
                flex_basis: px(0.),
                min_height: px(0.),
                flex_direction: FlexDirection::Column,
                overflow: Overflow::scroll_y(),
                ..default()
            },
        ),
    );
    commands
        .entity(page)
        .try_insert(bevy::ui_widgets::ScrollArea);
    View(Region::new(page))
}

impl View {
    pub fn show(&mut self, commands: &mut Commands, draw: &Draw) {
        let (skins, panel) = (draw.skins, draw.saved);
        let next = Shown {
            shaped: shaped(panel).cloned(),
            waiting: (panel.state_selected && panel.weapon != 0).then(|| {
                let coming = panel.state_refresh_needed
                    || draw.state.wanted.is_some()
                    || (panel.pending
                        && panel.command_kind == COMMAND_TYPE_WEAPON_PROFICIENCY_STATE);
                if coming {
                    tr!("Shaping: waiting for the committed slot state")
                } else {
                    tr!("The server sent no shaping for this weapon. Refresh asks again.")
                }
            }),
            slot: panel.slot,
            offer: panel.shaping_choice,
            perks: panel.weapon_entry().map_or_else(Vec::new, |entry| {
                entry
                    .levels
                    .iter()
                    .map(|level| level.perks.get(usize::from(level.selected?)).cloned())
                    .collect()
            }),
            enabled: panel.selected
                && !draft::busy(panel)
                && !panel.mutation_uncertain
                && !draw.state.draft.applying,
        };
        let page = self.0.entity;
        self.0.show(commands, next, |commands, shown| {
            if let Some(shaped) = &shown.shaped {
                slots(commands, skins, page, shown, shaped);
                work(commands, skins, page, shown, shaped);
            } else if let Some(text) = shown.waiting {
                label(commands, skins, page, text, None);
            }
        });
    }
}

fn row(commands: &mut Commands, parent: Entity) -> Entity {
    group(
        commands,
        parent,
        sheet::styled(
            "proficiency.shaping.row",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                flex_wrap: FlexWrap::Wrap,
                align_items: AlignItems::Center,
                ..default()
            },
        ),
    )
}

/// The two slots side by side; the button of the chosen one is pressed in.
fn slots(commands: &mut Commands, skins: &Skins, page: Entity, shown: &Shown, shaped: &Shaped) {
    let line = row(commands, page);
    for (number, slot) in (1u8..).zip(&shaped.slots) {
        let card = boxed(
            commands,
            skins,
            line,
            sheet::styled(
                "proficiency.shaping.slot",
                Node {
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        );
        let choice = button(
            commands,
            skins,
            card,
            Kind::Slot(number),
            &lfmt!("Slot {number}", number = number),
            80.,
            shown.enabled,
        );
        press(commands, choice, shown.slot == number);
        let Some(slot) = slot else {
            label(commands, skins, card, tr!("Empty"), None);
            continue;
        };
        for text in [
            lfmt!("Shapes level {}", slot.level + 1),
            lfmt!("Rank {} of {}", slot.rank, shaped.rank_dust.len()),
            lfmt!("Now: {}", perk(&slot.current).text),
            lfmt!("Next rank: {}", perk(&slot.next).text),
            lfmt!("Highest rank: {}", perk(&slot.maximum).text),
        ] {
            label(commands, skins, card, text, None);
        }
    }
}

/// What the player can do with the chosen slot, with its price.
fn work(commands: &mut Commands, skins: &Skins, page: Entity, shown: &Shown, shaped: &Shaped) {
    let orbs = match shaped.orbs {
        1 => tr!("You carry 1 orb.").to_owned(),
        orbs => lfmt!("You carry {orbs} orbs.", orbs = orbs),
    };
    label(commands, skins, page, orbs, None);
    let Some(slot) = current(shaped, shown.slot) else {
        let prices = shaped.modify_dust;
        label(
            commands,
            skins,
            page,
            lfmt!(
                "Choose the level this slot shapes. The first slot costs {} dust, the second {}.",
                prices[0],
                prices[1]
            ),
            None,
        );
        modify(commands, skins, page, shown, shaped);
        return;
    };
    let enabled = shown.enabled;
    let line = |commands: &mut Commands,
                intent,
                caption: &str,
                (price, unit): (String, Option<LocalPicture>),
                allowed: bool| {
        let line = row(commands, page);
        button(
            commands,
            skins,
            line,
            Kind::Shape(intent),
            caption,
            110.,
            enabled && allowed,
        );
        if let Some(unit) = unit {
            parts::icon(commands, skins, line, unit, 12.);
        }
        label(commands, skins, line, price, None);
    };
    // The server sends the price of each step from rank zero.
    let step = shaped.rank_dust.get(usize::from(slot.rank)).copied();
    let price = step.map_or(tr!("This slot has the highest rank.").into(), |dust| {
        lfmt!("{dust} dust", dust = dust)
    });
    // An open offer is answered first; the server refuses the other steps until then.
    let offered = !slot.offers.is_empty();
    line(
        commands,
        Intent::RankUp,
        tr!("Rank up"),
        (price, step.map(|_| art::DUST)),
        step.is_some() && !offered,
    );
    line(
        commands,
        Intent::OrbRank,
        tr!("Rank up with orb"),
        (tr!("1 orb").into(), Some(art::ORB)),
        step.is_some() && !offered,
    );
    line(
        commands,
        Intent::ReshapeOffer,
        tr!("Reshape"),
        (
            lfmt!(
                "{} dust for three perks to choose from",
                shaped.reshape_dust
            ),
            Some(art::DUST),
        ),
        !offered,
    );
    line(
        commands,
        Intent::Clear,
        tr!("Clear slot"),
        (lfmt!("{} dust", shaped.clear_dust), Some(art::DUST)),
        true,
    );
    if offered {
        label(commands, skins, page, tr!("The offered perks:"), None);
        for (choice, offer) in (0u8..).zip(&slot.offers) {
            let entry = button(
                commands,
                skins,
                page,
                Kind::Offer(choice),
                &perk(offer).text,
                420.,
                enabled,
            );
            press(commands, entry, shown.offer == choice);
        }
        let line = row(commands, page);
        for (intent, caption) in [
            (Intent::ReshapeChoose, tr!("Take the perk")),
            (Intent::DeclineOffer, tr!("Decline all")),
        ] {
            let kind = Kind::Shape(intent);
            button(commands, skins, line, kind, caption, 110., enabled);
        }
    }
    // A slot shapes one level, so another level needs the slot that is still empty.
    if shaped.slots.iter().any(Option::is_none) {
        let text = tr!("Choose the empty slot to shape another level.");
        label(commands, skins, page, text, None);
    }
}

/// A button for each level with a saved perk; a level the other slot shapes is taken.
fn modify(commands: &mut Commands, skins: &Skins, page: Entity, shown: &Shown, shaped: &Shaped) {
    let mut any = false;
    for (level, text) in shown.perks.iter().enumerate() {
        let Some(text) = text else { continue };
        any = true;
        let caption = lfmt!("Level {}: {}", level + 1, perk(text).text);
        button(
            commands,
            skins,
            page,
            Kind::Modify(level),
            &caption,
            420.,
            shown.enabled && !holds(shaped, level),
        );
    }
    if !any {
        let text = tr!("Choose and apply a perk first.");
        label(commands, skins, page, text, None);
    }
}

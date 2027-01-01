//! What the window says beside its slots: the tab bar, the fields under the pictured actions, the
//! wildcard field of the footer and the box that explains what the pointer is on.
use super::*;
use crate::bevy_shell::ui::sheet;
use crate::bevy_shell::{game_ui::parts::HoverText, gameplay_dialogs::popup::context_caption};
use oteryn_client_ui::{lfmt, prey::prey::Slot, tr};

/// What the box says while the pointer is on this node.
#[derive(Component)]
#[require(bevy::picking::hover::Hovered)]
pub(super) struct Describes(pub String);
#[derive(Component)]
pub(super) struct Description;

/// The only tab of the window; there is nothing to switch to.
pub(super) fn tab_bar(commands: &mut Commands, skin: &Skins, parent: Entity) {
    let bar = commands
        .spawn((
            source::frame(skin.inset.clone(), [1.; 4]),
            sheet::named("prey.tab"),
            ChildOf(parent),
        ))
        .id();
    let sign = LocalPicture::whole("images/icon-prey-preycreature.png", 29, 29);
    let sign = parts::exact(commands, skin, bar, sign);
    commands
        .entity(sign)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.position_type = PositionType::Absolute;
            node.left = px(7.);
        });
    label(
        commands,
        skin,
        bar,
        context_caption("Prey Creatures", "Stworzenia zdobyczy"),
    );
}

/// The empty line of the description box; it takes no room while it says nothing.
pub(super) fn line(commands: &mut Commands, skin: &Skins, parent: Entity) {
    let line = label(commands, skin, parent, "");
    commands
        .entity(line)
        .try_insert(Description)
        .entry::<Node>()
        .and_modify(|mut node| node.display = Display::None);
}

pub(super) fn follow_pointer(
    described: Query<(&Describes, &bevy::picking::hover::Hovered)>,
    mut lines: Query<(&mut Text, &mut Node), With<Description>>,
) {
    let next = described
        .iter()
        .find(|(_, hovered)| hovered.get())
        .map_or("", |(text, _)| text.0.as_str());
    for (mut text, mut node) in &mut lines {
        if text.0 != next {
            text.0 = next.to_owned();
            node.display = if next.is_empty() {
                Display::None
            } else {
                Display::Flex
            };
        }
    }
}

/// The bonus of the slot in words, when it has one.
fn bonus(slot: &Slot) -> Option<String> {
    (slot.bonus > 0).then(|| format!("{} +{}%", bonus_name(slot.bonus), slot.percent))
}

/// The caption of an action and below it what the action does.
pub fn action(kind: &Kind, panel: &PreyPanel, caption: &str) -> Option<String> {
    let kept = |slot: u8| {
        let bonus = panel.slot(slot).and_then(bonus)?;
        Some(if polish() {
            format!("Premia {bonus} pozostaje bez zmian.")
        } else {
            format!("The bonus {bonus} stays as it is.")
        })
    };
    let hunt = context_caption(
        "The next creature is hunted for 2 hours again.",
        "Następne stworzenie jest znów zdobyczą przez 2 godziny.",
    );
    let (does, slot) = match kind {
        Kind::Reroll(slot) => (
            context_caption(
                "Brings a new list of creatures to choose from.",
                "Losuje nową listę stworzeń do wyboru.",
            ),
            Some(*slot),
        ),
        Kind::ChooseAny(slot) => (
            context_caption(
                "Lets you choose from all creatures.",
                "Pozwala wybrać spośród wszystkich stworzeń.",
            ),
            Some(*slot),
        ),
        Kind::Choose(_, 0) => (
            context_caption(
                "Click a creature first, then confirm the choice here.",
                "Najpierw kliknij stworzenie, potem zatwierdź tutaj wybór.",
            ),
            None,
        ),
        Kind::Choose(..) | Kind::Pick(_) => (
            context_caption(
                "Confirms the chosen creature for 2 hours of hunting.",
                "Zatwierdza wybrane stworzenie na 2 godziny polowania.",
            ),
            None,
        ),
        Kind::Send(Intent::BonusReroll { .. }) => (
            context_caption(
                "Draws another bonus for the hunted creature.",
                "Losuje inną premię dla stworzenia.",
            ),
            None,
        ),
        _ => return None,
    };
    let mut lines = vec![caption.to_owned(), does.to_owned()];
    if let Some(slot) = slot {
        let rest = kept(slot).map_or_else(|| hunt.to_owned(), |kept| format!("{hunt} {kept}"));
        lines.push(rest);
    }
    if !affordable(panel, kind) {
        lines.push(
            context_caption(
                "You do not have enough Prey Wildcards.",
                "Masz za mało kart zdobyczy.",
            )
            .to_owned(),
        );
    }
    Some(lines.join("\n"))
}

/// What an active slot gives: the creature, the time left and the bonus in words.
pub fn hunt(slot: &Slot) -> String {
    let (kind, does) = match slot.bonus {
        1 => (
            tr!("Damage Boost"),
            lfmt!(
                "You deal +{}% extra damage against your prey creature.",
                slot.percent
            ),
        ),
        2 => (
            tr!("Damage Reduction"),
            lfmt!(
                "You take {}% less damage from your prey creature.",
                slot.percent
            ),
        ),
        3 => (
            tr!("XP Bonus"),
            lfmt!(
                "Killing your prey creature rewards +{}% extra XP.",
                slot.percent
            ),
        ),
        4 => (
            tr!("Improved Loot"),
            lfmt!(
                "Your creature has a +{}% chance to drop additional loot.",
                slot.percent
            ),
        ),
        _ => (bonus_name(slot.bonus), String::new()),
    };
    lfmt!(
        "Creature: {}\nDuration: {}\nValue: {}/10\nType: {}\n{}",
        race_name(&slot.selected),
        hunted::time_left(slot.hunting_seconds),
        slot.grade,
        kind,
        does
    )
}

/// The hover text of a row of the prey tracker.
pub fn tracked(slot: &Slot) -> String {
    let open = tr!("Click in this window to open the prey dialog.");
    let prey = if slot.state == 2 {
        hunt(slot)
    } else {
        tr!("Inactive Prey.").to_owned()
    };
    format!("{}\n\n{open}", prey.trim_end())
}

/// Says under the explanation of a button that the gold is too little for it.
pub(super) fn poor(commands: &mut Commands, button: Entity, explained: Option<String>) {
    let short = tr!("You do not have enough gold.");
    let text = explained.map_or_else(|| short.to_owned(), |text| format!("{text}\n{short}"));
    commands
        .entity(button)
        .try_insert((InteractionDisabled, Describes(text)));
}

/// What a click on an offered creature leads to.
pub fn creature(slot: &Slot, name: &str) -> String {
    let select = local("Select", "Wybierz");
    let hunt = context_caption("2 hours of hunting", "2 godziny polowania");
    match bonus(slot) {
        Some(bonus) => format!("{select} · {name}\n{hunt} · {bonus}"),
        None => format!("{select} · {name}\n{hunt}"),
    }
}

/// What the small field under a pictured action says.
pub(super) enum Price {
    /// The time until a free reroll of the list.
    Time(u64),
    Wildcards(u8),
}
/// The field under this button; it shows once the button is a picture without words.
#[derive(Component)]
pub struct Below(pub Entity);
#[derive(Component)]
pub(super) struct Countdown(u64);

/// Puts the action and its field into a column of the row.
pub(super) fn priced(
    commands: &mut Commands,
    skin: &Skins,
    row: Entity,
    button: Entity,
    price: Price,
) {
    let column = commands
        .spawn((sheet::named("prey.priced"), ChildOf(row)))
        .id();
    commands.entity(column).add_child(button);
    let place = field(commands, skin, column, 66.);
    commands
        .entity(place)
        .try_insert(Below(button))
        .entry::<Node>()
        .and_modify(|mut node| node.display = Display::None);
    match price {
        Price::Time(free) => {
            let text = label(commands, skin, place, "");
            commands.entity(text).try_insert(Countdown(free));
        }
        Price::Wildcards(cost) => cards(commands, skin, place, cost),
    }
}

/// A dark field with its contents at the right end.
fn field(commands: &mut Commands, skin: &Skins, parent: Entity, width: f32) -> Entity {
    commands
        .spawn((
            source::frame(skin.inset.clone(), [1.; 4]),
            sheet::styled(
                "prey.field",
                Node {
                    width: px(width),
                    ..default()
                },
            ),
            ChildOf(parent),
        ))
        .id()
}

fn cards(commands: &mut Commands, skin: &Skins, place: Entity, count: u8) {
    label(commands, skin, place, &count.to_string());
    let card = LocalPicture::whole("images/prey-wildcards-icon.png", 12, 12);
    parts::exact(commands, skin, place, card);
}

/// The wildcards the player owns, at the left end of the footer.
pub fn balance(commands: &mut Commands, skin: &Skins, footer: Entity, count: u8) {
    let place = field(commands, skin, footer, 52.);
    commands.entity(place).try_insert((
        Name::new("prey.wildcards"),
        HoverText(local("Prey Wildcards", "Karty zdobyczy").to_owned()),
    ));
    cards(commands, skin, place, count);
}

/// Shows the fields whose buttons got their pictures; those buttons carry a hover text then.
pub(super) fn show_prices(
    pictured: Query<(), With<HoverText>>,
    mut fields: Query<(&Below, &mut Node)>,
) {
    for (Below(button), mut node) in &mut fields {
        if node.display == Display::None && pictured.contains(*button) {
            node.display = Display::Flex;
        }
    }
}

/// `Free`, or the hours and minutes until the list can be drawn for free again.
pub(super) fn short_time(free_at: u64, server_time: Option<Duration>) -> String {
    match reroll_remaining(free_at, server_time) {
        None => "?".to_owned(),
        Some(left) if left.is_zero() => context_caption("Free", "Gratis").to_owned(),
        Some(left) => {
            let minutes = left.as_secs().div_ceil(60);
            format!("{}:{:02}", minutes / 60, minutes % 60)
        }
    }
}

pub(super) fn count_down(
    clock: Res<RerollClock>,
    owner: NonSend<HostOwner>,
    mut texts: Query<(&Countdown, &mut Text)>,
) {
    let server_time = owner
        .play
        .as_ref()
        .and_then(|play| clock.server_time(&play.link));
    for (Countdown(free_at), mut text) in &mut texts {
        let next = short_time(*free_at, server_time);
        if text.0 != next {
            text.0 = next;
        }
    }
}

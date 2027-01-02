//! What an active slot shows: the hunted creature, its bonus beside it and the time left below.
use super::*;
use crate::bevy_shell::ui::sheet;
use oteryn_client_ui::{prey::prey::Slot, tr};

/// A hunt lasts two hours.
pub(super) const HUNT: u64 = 7200;

/// The hours and minutes of this time.
pub(super) fn time_left(seconds: u32) -> String {
    format!("{:02}:{:02}", seconds / 3600, (seconds / 60) % 60)
}

/// Ten stars, of which as many shine as the bonus has grades.
fn stars(commands: &mut Commands, skin: &Skins, bonus: Entity, slot: &Slot) {
    let row = commands
        .spawn((
            Name::new(format!("prey.grade.{}", slot.slot)),
            Grade(slot.grade),
            ChildOf(bonus),
        ))
        .try_insert(sheet::styled_as("prey.stars", Node::default()))
        .id();
    for star in 1..=10 {
        let file = if star <= slot.grade {
            "images/icon-star-active.png"
        } else {
            "images/icon-star-inactive.png"
        };
        parts::exact(commands, skin, row, LocalPicture::whole(file, 9, 10));
    }
}
/// How many stars of a slot shine.
#[derive(Component)]
pub struct Grade(pub u8);

/// A frame of this width that centres what it holds.
fn framed(commands: &mut Commands, row: Entity, name: String, width: f32) -> Entity {
    commands
        .spawn((
            sheet::background(&name),
            sheet::border_color(&name),
            sheet::styled(
                name,
                Node {
                    width: px(width),
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
            ),
            ChildOf(row),
        ))
        .id()
}

/// The empty card, the unknown bonus and the empty time bar of a locked slot.
pub(super) fn locked(commands: &mut Commands, skin: &Skins, face: Entity) {
    let row = pair(commands, face);
    let creature = framed(commands, row, "prey.nobody".to_owned(), 134.);
    let card = LocalPicture::whole("images/prey-noprey.png", 57, 91);
    let card = Picture::Local(card, Box::new(Picture::Unknown));
    picture(commands, skin, creature, &card, 91.);
    let bonus = framed(commands, row, "prey.nobonus".to_owned(), 66.);
    parts::exact(commands, skin, bonus, bonus_banner(0));
    let why = tr!(
        "This prey is not available for your character yet.\nCheck the large blue button(s) to learn how to unlock this prey slot."
    );
    commands
        .entity(bonus)
        .try_insert(describe::Describes(why.to_owned()));
    let grey = Color::srgb_u8(59, 59, 59);
    let bar = parts::progress(commands, skin, face, (0, HUNT), "", grey);
    commands
        .entity(bar)
        .entry::<Node>()
        .and_modify(|mut node| node.height = px(20.));
}

/// The row of the creature and its bonus.
fn pair(commands: &mut Commands, face: Entity) -> Entity {
    commands
        .spawn((sheet::styled("prey.pair", Node::default()), ChildOf(face)))
        .id()
}

pub(super) fn show(commands: &mut Commands, skin: &Skins, face: Entity, slot: &Slot) {
    let row = pair(commands, face);
    let creature = framed(commands, row, format!("prey.creature.{}", slot.slot), 134.);
    portraits::attach_sized(commands, creature, &slot.selected, 128.);
    let bonus = framed(commands, row, format!("prey.bonus.{}", slot.slot), 66.);
    parts::exact(commands, skin, bonus, bonus_banner(slot.bonus));
    label(commands, skin, bonus, &format!("+{}%", slot.percent));
    stars(commands, skin, bonus, slot);
    commands
        .entity(bonus)
        .try_insert(describe::Describes(describe::hunt(slot)));
    let seconds = u64::from(slot.hunting_seconds);
    let time = time_left(slot.hunting_seconds);
    let gold = Color::srgb_u8(212, 164, 58);
    let bar = parts::progress(commands, skin, face, (seconds, HUNT), &time, gold);
    commands
        .entity(bar)
        .try_insert(Name::new(format!("prey.time.{}", slot.slot)))
        .entry::<Node>()
        .and_modify(|mut node| node.height = px(20.));
    let summary = label(
        commands,
        skin,
        face,
        &format!(
            "{} · {} +{}% · {}/10 · {time}",
            race_name(&slot.selected),
            bonus_name(slot.bonus),
            slot.percent,
            slot.grade,
        ),
    );
    commands
        .entity(summary)
        .try_insert(TextLayout::justify(Justify::Center));
}

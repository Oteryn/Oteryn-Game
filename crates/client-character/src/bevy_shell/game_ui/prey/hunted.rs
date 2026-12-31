//! What an active slot shows: the hunted creature, its bonus beside it and the time left below.
use super::*;
use oteryn_client_ui::prey::prey::Slot;

/// A hunt lasts two hours.
const HUNT: u64 = 7200;

/// A frame of this width that centres what it holds.
fn framed(commands: &mut Commands, row: Entity, name: String, width: f32) -> Entity {
    commands
        .spawn((
            Name::new(name),
            BackgroundColor(Color::srgb_u8(59, 59, 59)),
            BorderColor::all(Color::srgb_u8(29, 29, 29)),
            Node {
                width: px(width),
                height: px(134.),
                border: px(1.).all(),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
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
        .spawn((
            Node {
                column_gap: px(4.),
                ..default()
            },
            ChildOf(face),
        ))
        .id()
}

pub(super) fn show(commands: &mut Commands, skin: &Skins, face: Entity, slot: &Slot) {
    let row = pair(commands, face);
    let creature = framed(commands, row, format!("prey.creature.{}", slot.slot), 134.);
    portraits::attach_sized(commands, creature, &slot.selected, 128.);
    let bonus = framed(commands, row, format!("prey.bonus.{}", slot.slot), 66.);
    parts::exact(commands, skin, bonus, bonus_banner(slot.bonus));
    for text in [
        format!("+{}%", slot.percent),
        format!("{} / 10", slot.grade),
    ] {
        label(commands, skin, bonus, &text);
    }
    let seconds = u64::from(slot.hunting_seconds);
    let time = format!("{:02}:{:02}", seconds / 3600, (seconds / 60) % 60);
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
            creature_label(&slot.selected),
            bonus_name(slot.bonus),
            slot.percent,
            slot.grade,
        ),
    );
    commands
        .entity(summary)
        .try_insert(TextLayout::justify(Justify::Center));
}

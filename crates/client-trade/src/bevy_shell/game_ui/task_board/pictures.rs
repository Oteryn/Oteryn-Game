//! The player's own pictures on the Task Board.
use super::*;
use crate::bevy_shell::game_ui::parts;
use crate::bevy_shell::ui::sheet;

const fn board(file: &'static str, width: u32, height: u32) -> LocalPicture {
    LocalPicture::whole(file, width, height)
}
pub const CHECK: LocalPicture = board("images/icon-yes.png", 12, 9);
pub const BOUNTY_POINTS: LocalPicture =
    board("images/taskboard/icon-currency-bountypoints.png", 9, 9);
pub(super) const SOULSEALS: LocalPicture =
    board("images/taskboard/icon-currency-soulseals.png", 9, 9);
pub(super) const REROLLS: LocalPicture =
    board("images/taskboard/icon-currency-taskreroll.png", 12, 12);
pub(super) const TASK_POINTS: LocalPicture = board("images/preyhuntingtask-tokens.png", 11, 11);
pub(super) const DUST: LocalPicture = board("images/icon-currency-dust.png", 9, 6);
pub(super) const ELITE: LocalPicture = board("images/taskboard/icon-difficulty.png", 28, 30);
pub(super) const ANY_CREATURE: LocalPicture =
    board("images/taskboard/icon-arbitrarymonster64x64.png", 64, 64);
pub(super) const PROMOTION: LocalPicture = board(
    "images/taskboard/icon_tasksystem_promotionpoint.png",
    64,
    64,
);
/// In the order of the talisman's paths: damage, life leech, loot and Bestiary.
pub(super) const TALISMAN: [LocalPicture; 4] = [
    board(
        "images/taskboard/icon-bountyring-damageagainstmonster.png",
        32,
        32,
    ),
    board("images/taskboard/icon-bountyring-lifeleech.png", 32, 32),
    board("images/taskboard/icon-bountyring-moreloot.png", 32, 32),
    board(
        "images/taskboard/icon-bountyring-doublebestiarychance.png",
        32,
        32,
    ),
];
pub const RESULTS: LocalPicture = board("images/taskboard/backdrop_weeklyresults.png", 175, 66);
pub const BOUNTY: LocalPicture = board("images/taskboard/backdrop-bounty-tasks.png", 279, 38);
pub const RAISED: LocalPicture =
    board("images/taskboard/icon-bounty-task-bonus-chance.png", 33, 43);
pub const KNOWN: LocalPicture = board("images/taskboard/icon-bestiary-finished.png", 20, 16);

/// A small picture beside a text, before it or after it.
#[derive(Clone, Copy)]
pub(super) struct Mark {
    picture: LocalPicture,
    first: bool,
}
impl Mark {
    pub const fn before(picture: LocalPicture) -> Self {
        Self {
            picture,
            first: true,
        }
    }
    pub const fn after(picture: LocalPicture) -> Self {
        Self {
            picture,
            first: false,
        }
    }
}

/// Draws what `content` puts under its parent with the mark beside it.
pub(super) fn beside(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    mark: Option<Mark>,
    content: impl FnOnce(&mut Commands, Entity) -> Entity,
) -> Entity {
    let Some(mark) = mark else {
        return content(commands, parent);
    };
    let line = commands
        .spawn((
            sheet::styled(
                "task_board.beside",
                Node {
                    max_width: percent(100.),
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            ChildOf(parent),
        ))
        .id();
    if mark.first {
        parts::exact(commands, skins, line, mark.picture);
    }
    let entity = content(commands, line);
    if !mark.first {
        parts::exact(commands, skins, line, mark.picture);
    }
    entity
}

/// Lays a picture over or behind the parts of its parent without moving them.
fn pin(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    picture: LocalPicture,
    place: UiRect,
) {
    let entity = parts::exact(commands, skins, parent, picture);
    commands
        .entity(entity)
        .entry::<Node>()
        .and_modify(move |mut node| {
            node.position_type = PositionType::Absolute;
            node.left = place.left;
            node.right = place.right;
            node.top = place.top;
            node.bottom = place.bottom;
        });
}

/// The plate behind the name of a bounty with the sign of its rarity, on a card this wide.
/// `raised` is a rarity that the bonus chance has lifted.
pub(super) fn plate(
    commands: &mut Commands,
    skins: &Skins,
    card: Entity,
    width: f32,
    (grade, raised): (u8, bool),
) {
    let left = ((width - 279.) / 2.).floor();
    let at = |left: f32, top: f32| UiRect {
        left: px(left),
        top: px(top),
        ..UiRect::AUTO
    };
    pin(commands, skins, card, BOUNTY, at(left, -6.));
    let sign = match grade {
        0 => return,
        1 => "images/taskboard/icon-bounty-task-silver.png",
        2 => "images/taskboard/icon-bounty-task-gold.png",
        _ => "images/taskboard/icon-bounty-task-platinum.png",
    };
    for picture in std::iter::once(board(sign, 33, 43)).chain(raised.then_some(RAISED)) {
        pin(commands, skins, card, picture, at(left + 24., -5.));
    }
}

/// The picture of a creature, with the mark of a finished Bestiary entry at its right side.
pub(super) fn creature(
    commands: &mut Commands,
    skins: &Skins,
    card: Entity,
    (shown, known): (&Picture, bool),
    edge: f32,
) -> Entity {
    if !known {
        return picture(commands, skins, card, shown, edge);
    }
    let place = commands
        .spawn((
            sheet::styled(
                "task_board.picture.known",
                Node {
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            ChildOf(card),
        ))
        .id();
    picture(commands, skins, place, shown, edge);
    let right = UiRect {
        left: px(edge + 2.),
        top: px(0.),
        ..UiRect::AUTO
    };
    pin(commands, skins, place, KNOWN, right);
    place
}

/// The kind of a shop reward in the lower right corner of its card.
pub(super) fn corner(commands: &mut Commands, skins: &Skins, card: Entity, kind: u8) {
    let file = match kind {
        0 | 3 => "images/taskboard/backdrop_huntingtaskpoint_shop_decoration.png",
        1 => "images/taskboard/backdrop_huntingtaskpoint_shop_Mount.png",
        2 => "images/taskboard/backdrop_huntingtaskpoint_shop_outfit.png",
        4 => "images/taskboard/backdrop_huntingtaskpoint_shop_boost.png",
        _ => return,
    };
    let place = UiRect {
        right: px(-3.),
        bottom: px(5.),
        ..UiRect::AUTO
    };
    pin(commands, skins, card, board(file, 44, 29), place);
}

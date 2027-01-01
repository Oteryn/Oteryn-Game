//! The Oteryn coins in the bottom row, and the way to buy more of them.
use super::{
    super::{
        parts::{HoverText, LocalPicture, icon},
        shared::grouped,
    },
    widgets::{button, button_node, enable},
    *,
};
use crate::bevy_shell::ui::sheet;
use oteryn_client_ui::lfmt;

/// The coins of the Store page read last, and whether the shop for more can be opened.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Purse {
    /// Every coin, and the transferable ones where the server tells them.
    coins: Option<(u64, Option<u64>)>,
    shop: bool,
}

/// Reads the coins once for each opening of the window and draws it again when they change.
pub(super) fn follow(play: &ActivePlay, state: &mut State) {
    if std::mem::take(&mut state.coins_due) {
        play.link.store_reload_page();
    }
    let purse = Purse {
        coins: play.link.store_coins(),
        shop: play.link.coin_checkout_available(),
    };
    if state.purse != purse {
        state.purse = purse;
        state.dirty = true;
    }
}

pub(super) fn draw(
    commands: &mut Commands,
    skin: &Skins,
    footer: Entity,
    key: Key,
    purse: Purse,
    drafts: &mut Drafts,
) {
    let known = purse.coins.map(|(all, moving)| moving.unwrap_or(all));
    let field = commands
        .spawn((
            sheet::styled(
                "market.coins",
                Node {
                    justify_content: JustifyContent::FlexEnd,
                    ..button_node(110.)
                },
            ),
            sheet::background("market.coins"),
            sheet::border_color("market.coins"),
            ChildOf(footer),
        ))
        .id();
    let sum = known.map_or_else(|| "?".to_owned(), grouped);
    tables::text(commands, skin, field, &sum, None);
    let coin = LocalPicture::whole("images/icon-tibiacointransferable.png", 12, 12);
    icon(commands, skin, field, coin, 12.);
    if let Some((all, moving)) = purse.coins {
        let mut hint = lfmt!("Coin balance: {}", grouped(all));
        if let Some(moving) = moving {
            hint.push('\n');
            hint.push_str(&lfmt!("Transferable coins: {}", grouped(moving)));
        }
        commands.entity(field).try_insert(HoverText(hint));
    }
    let shop = button(
        commands,
        skin,
        footer,
        drafts,
        key,
        (Kind::GetCoins, "market.get_coins"),
        "Get Coins",
        80.,
    );
    enable(commands, shop, purse.shop);
}

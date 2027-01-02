//! The windows that OTClient opens over the Store: the purchase question, the new name, the gift
//! and the messages.
use super::super::{
    super::parts::{AmountSpec, amount, exact, picture},
    extensions::{GIFT, Gift, NameFeedback, click_gift},
    notices::Notice,
    offers,
};
use super::*;
use crate::bevy_shell::ui::sheet;
use bevy::ui_widgets::ValueChange;
use std::sync::Arc;

pub(super) fn render(
    commands: &mut Commands,
    skin: &Skins,
    root: Entity,
    key: Key,
    state: &State,
    panel: &StorePanel,
    notice: Option<Notice>,
) {
    if let Some(confirmation) = &state.confirmation {
        question(commands, skin, root, key, panel, confirmation);
    } else if state.dialog == Dialog::Rename {
        rename(commands, skin, root, key, state, panel);
    } else if state.dialog == Dialog::Transfer {
        transfer(commands, skin, root, key, state, panel);
    } else if let Some(notice) = notice {
        message(commands, skin, root, key, panel, notice);
    }
}
/// A window over the shaded Store. Returns its content and its row of buttons.
fn window(
    commands: &mut Commands,
    skin: &Skins,
    root: Entity,
    title: &str,
    width: f32,
) -> (Entity, Entity) {
    // The shade covers the frame of the Store too, whose padding holds `root`.
    let shade = commands
        .spawn((
            sheet::named("store.box.shade"),
            sheet::background("store.box.shade"),
            ZIndex(20),
            ChildOf(root),
        ))
        .id();
    let frame = commands
        .spawn((
            crate::bevy_shell::game_ui::dialog::dialog_frame(skin.frame.clone()),
            sheet::styled(
                "store.box",
                Node {
                    width: px(width),
                    ..default()
                },
            ),
            ChildOf(shade),
        ))
        .id();
    source::dialog_caption(commands, frame, title, skin.font.clone());
    let body = commands
        .spawn((sheet::named("store.box.body"), ChildOf(frame)))
        .id();
    let buttons = row(commands, frame);
    commands
        .entity(buttons)
        .entry::<Node>()
        .and_modify(|mut node| node.justify_content = JustifyContent::End);
    (body, buttons)
}
fn question(
    commands: &mut Commands,
    skin: &Skins,
    root: Entity,
    key: Key,
    panel: &StorePanel,
    confirmation: &Confirmation,
) {
    let Some(offer) = confirmation.quote.offers.first() else {
        return;
    };
    let (body, buttons) = window(commands, skin, root, tr!("Confirmation of Purchase"), 380.);
    let (count, name) = offers::stack(&offer.title);
    let cost = format!(
        "{} {}",
        grouped(offer.price),
        offers::money(&offer.currency)
    );
    label(
        commands,
        skin,
        body,
        &lfmt!(
            "Do you want to buy the product \"{name}\" for {cost}?",
            name = name,
            cost = cost
        ),
    );
    let product = row(commands, body);
    let artwork = panel
        .browser
        .page
        .as_ref()
        .and_then(|page| {
            page.products
                .iter()
                .find(|product| product.offer.offer_key == offer.offer_key)
        })
        .map(|product| product.artwork)
        .unwrap_or_default();
    let art = offers::picture(offer, &artwork, count);
    picture(commands, skin, product, &art, 64.);
    label(
        commands,
        skin,
        product,
        &lfmt!(
            "{count}x {name}\nPrice: {cost}",
            count = count,
            name = name,
            cost = cost
        ),
    );
    if hiring(&confirmation.quote)
        && let Some(sex) = hireling_sex(&confirmation.fields)
    {
        let name = confirmation.fields[HIRELING].trim();
        let text = if name.is_empty() {
            lfmt!("Sex: {sex}", sex = sex)
        } else {
            lfmt!("Name: {name}\nSex: {sex}", name = name, sex = sex)
        };
        label(commands, skin, body, &text);
    }
    button(
        commands,
        skin,
        buttons,
        key,
        Kind::Confirm,
        tr!("Buy"),
        true,
    );
    button(
        commands,
        skin,
        buttons,
        key,
        Kind::Cancel,
        tr!("Cancel"),
        true,
    );
}
fn rename(
    commands: &mut Commands,
    skin: &Skins,
    root: Entity,
    key: Key,
    state: &State,
    panel: &StorePanel,
) {
    let (body, buttons) = window(commands, skin, root, tr!("Enter New Character Name"), 359.);
    label(
        commands,
        skin,
        body,
        tr!("Please enter the new name for your character:"),
    );
    field(commands, skin, body, NEW_NAME, &state.fields[NEW_NAME]);
    let feedback = label(commands, skin, body, "");
    commands.entity(feedback).try_insert(NameFeedback);
    let ready = idle(panel);
    button(
        commands,
        skin,
        buttons,
        key,
        Kind::ValidateName,
        tr!("Ok"),
        ready,
    );
    button(
        commands,
        skin,
        buttons,
        key,
        Kind::Cancel,
        tr!("Cancel"),
        true,
    );
}
fn transfer(
    commands: &mut Commands,
    skin: &Skins,
    root: Entity,
    key: Key,
    state: &State,
    panel: &StorePanel,
) {
    let (body, buttons) = window(commands, skin, root, tr!("Gift Tibia Coins"), 278.);
    label(
        commands,
        skin,
        body,
        tr!(
            "Please select the amount of Tibia Coins you like to gift and enter the name of the character that should receive the Tibia Coins."
        ),
    );
    let recipient = row(commands, body);
    label(commands, skin, recipient, tr!("Recipient:"));
    field(
        commands,
        skin,
        recipient,
        RECIPIENT,
        &state.fields[RECIPIENT],
    );
    let giftable = actions::giftable(panel);
    label(
        commands,
        skin,
        body,
        &lfmt!("Transferable Tibia Coins: {}", grouped(giftable)),
    );
    if giftable >= 25 {
        let slider = amount(
            commands,
            skin,
            body,
            AmountSpec {
                min: 25,
                max: u32::try_from(giftable / 25 * 25).unwrap_or(u32::MAX / 25 * 25),
                value: state.coins,
                step: 25,
                total: Arc::new(|coins: u32| {
                    // The server takes whole packs of 25.
                    let coins = (coins + 12) / 25 * 25;
                    lfmt!("Amount to gift: {}", grouped(u64::from(coins)))
                }),
            },
        );
        commands.entity(slider).observe(change_coins);
    } else {
        label(commands, skin, body, tr!("Amount to gift: 0"));
    }
    let ready = idle(panel) && giftable >= 25;
    let gift = Kind::GiftControl(0);
    button(commands, skin, buttons, key, gift, tr!("Gift"), ready);
    button(
        commands,
        skin,
        buttons,
        key,
        Kind::Cancel,
        tr!("Cancel"),
        true,
    );
}
/// `buttonAnimation`: the gift to click. It is not there while the folder has no picture of it.
fn gift(commands: &mut Commands, skin: &Skins, body: Entity) {
    let button = commands
        .spawn((source::button(skin.buttons.clone(), 0.), ChildOf(body)))
        .try_insert(sheet::styled(
            "store.gift",
            Node {
                display: Display::None,
                ..default()
            },
        ))
        .observe(click_gift)
        .id();
    let strip = LocalPicture {
        cell: Some([0, 0, GIFT, GIFT]),
        ..LocalPicture::whole("images/purchase_animation.png", 13 * GIFT, GIFT)
    };
    let picture = exact(commands, skin, button, strip);
    commands.entity(button).try_insert(Gift(picture));
}
fn change_coins(event: On<ValueChange<u32>>, mut state: ResMut<State>, guard: ModalGuard) {
    if guard.allows(event.source) {
        state.coins = event.value;
    }
}
fn message(
    commands: &mut Commands,
    skin: &Skins,
    root: Entity,
    key: Key,
    panel: &StorePanel,
    notice: Notice,
) {
    let ready = idle(panel);
    let accepted = panel.purchase.as_ref().is_some_and(|result| {
        result.code == oteryn_client_runtime::cui3::store::StorePurchaseCode::Accepted
    });
    let (title, text) = match &notice {
        Notice::Processing => (
            tr!("Processing purchase."),
            tr!("Your purchase is being processed").to_owned(),
        ),
        Notice::Unresolved(text) => (tr!("Store"), text.clone()),
        Notice::Purchase(text) => {
            let title = if accepted {
                tr!("Transaction successful")
            } else {
                tr!("Transaction failed")
            };
            (title, text.clone())
        }
        Notice::Gift(text, _) => (tr!("Gift Tibia Coins"), text.clone()),
    };
    let (body, buttons) = window(commands, skin, root, title, 340.);
    label(commands, skin, body, &text);
    if accepted && matches!(notice, Notice::Purchase(_)) {
        gift(commands, skin, body);
    }
    match notice {
        Notice::Unresolved(_) => {
            let retry = Kind::RetryPurchase;
            button(
                commands,
                skin,
                buttons,
                key,
                retry,
                tr!("Retry purchase"),
                ready,
            );
            button(
                commands,
                skin,
                buttons,
                key,
                Kind::Close,
                oteryn_client_ui::tr!("Close"),
                true,
            );
            return;
        }
        Notice::Gift(_, true) => {
            let retry = Kind::GiftControl(3);
            button(commands, skin, buttons, key, retry, tr!("Retry"), ready);
            let check = Kind::GiftControl(4);
            button(
                commands,
                skin,
                buttons,
                key,
                check,
                tr!("Check receipt"),
                ready,
            );
        }
        _ => {}
    }
    button(commands, skin, buttons, key, Kind::Dismiss, tr!("Ok"), true);
}

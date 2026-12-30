mod browse;
#[path = "widgets/extensions.rs"]
mod extensions;
use super::*;
use bevy::{
    input_focus::tab_navigation::{TabGroup, TabIndex},
    text::TextCursorStyle,
    ui_widgets::{ScrollArea, TextInput},
};
pub(super) fn build(commands: &mut Commands, skin: &Skins, parent: Entity) -> Entity {
    let root = commands
        .spawn((
            crate::bevy_shell::window_drag::DraggableDialog,
            TabGroup {
                order: 5,
                modal: true,
            },
            crate::bevy_shell::game_ui::install::dialog_frame(skin.frame.clone()),
            Node {
                width: px(super::super::otui::STORE[0]),
                height: px(super::super::otui::STORE[1]),
                max_width: percent(96.),
                max_height: percent(94.),
                padding: UiRect {
                    top: px(24.),
                    bottom: px(10.),
                    left: px(10.),
                    right: px(10.),
                },
                flex_direction: FlexDirection::Column,
                row_gap: px(8.),
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(root);
    source::dialog_caption(
        commands,
        root,
        oteryn_client_ui::tr!("Coin Store"),
        skin.font.clone(),
    );
    root
}
pub(super) fn render(
    commands: &mut Commands,
    skin: &Skins,
    frame: Entity,
    key: Key,
    state: &State,
    snapshot: &Snapshot,
) -> Entity {
    let root = column(commands, frame, Val::Auto, 0);
    let panel = &snapshot.store;
    if let Some(quote) = &state.confirmation {
        label(
            commands,
            skin,
            root,
            oteryn_client_ui::tr!("Confirm purchase"),
        );
        for offer in &quote.quote.offers {
            label(
                commands,
                skin,
                root,
                &format!(
                    "Buy {} for {} {}?\nOffer: {}\nCatalogue: {}",
                    offer.title,
                    offer.price,
                    offer.currency,
                    offer.offer_key,
                    quote.quote.catalog_revision
                ),
            );
        }
        if store::is_name_change(panel) {
            label(
                commands,
                skin,
                root,
                &format!("New character name: {}", quote.fields[4]),
            );
        }
        if !quote.fields[0].is_empty() {
            label(
                commands,
                skin,
                root,
                &if hiring(&quote.quote) {
                    oteryn_client_ui::lfmt!(
                        "Name: {}; sex: {}; owned hireling: {}",
                        quote.fields[0],
                        hireling_sex(&quote.fields).unwrap_or_default(),
                        quote.fields[2]
                    )
                } else {
                    oteryn_client_ui::lfmt!(
                        "Name: {}; owned hireling: {}",
                        quote.fields[0],
                        quote.fields[2]
                    )
                },
            );
        }
        let controls = row(commands, root);
        button(
            commands,
            skin,
            controls,
            key,
            Kind::Confirm,
            oteryn_client_ui::tr!("Confirm"),
            true,
        );
        button(
            commands,
            skin,
            controls,
            key,
            Kind::Cancel,
            oteryn_client_ui::tr!("Cancel"),
            true,
        );
        return root;
    }
    // The quote of a locked purchase stays frozen, so its balance can be older than the page's.
    let balance = panel
        .browser
        .page
        .as_ref()
        .map(|page| page.total)
        .or_else(|| panel.catalogue.as_ref().map(|quote| quote.total_coins));
    let wallet = row(commands, root);
    if let Some(balance) = balance {
        wallet_label(
            commands,
            skin,
            wallet,
            &oteryn_client_ui::lfmt!("Coin balance: {}", balance),
        );
    } else {
        wallet_label(
            commands,
            skin,
            wallet,
            oteryn_client_ui::tr!("Coin balance not received"),
        );
    }
    if let Some(page) = &panel.browser.page
        && page.transferable_known
    {
        wallet_label(
            commands,
            skin,
            wallet,
            &oteryn_client_ui::lfmt!("Transferable coins: {}", page.transferable),
        );
    }
    if let Some(tokens) = panel.cosmetic_tokens {
        wallet_label(
            commands,
            skin,
            wallet,
            &oteryn_client_ui::lfmt!("Cosmetic Tokens (this character): {}", tokens),
        );
    }
    let ready = idle(panel);
    if panel.confirmed_purchase.is_some() {
        button(
            commands,
            skin,
            root,
            key,
            Kind::RetryPurchase,
            oteryn_client_ui::tr!("Retry purchase"),
            ready && panel.gift.confirmed.is_none() && panel.hireling_modal_id.is_none(),
        );
    }
    button(
        commands,
        skin,
        wallet,
        key,
        Kind::CoinCheckout,
        oteryn_client_ui::tr!("Get Oteryn coins"),
        ready && snapshot.coin_checkout,
    );
    let tabs = row(commands, root);
    if panel.home_supported {
        button(
            commands,
            skin,
            tabs,
            key,
            Kind::Home,
            oteryn_client_ui::tr!("Home"),
            ready && panel.confirmed_purchase.is_none(),
        );
    }
    for (kind, title) in [
        (Kind::Products, oteryn_client_ui::tr!("Products")),
        (Kind::Gift, oteryn_client_ui::tr!("Gift coins")),
        (Kind::Transfer, oteryn_client_ui::tr!("Transfer coins")),
        (
            Kind::History(false),
            oteryn_client_ui::tr!("Purchase history"),
        ),
        (Kind::Ledger(false), oteryn_client_ui::tr!("Coin history")),
    ] {
        button(
            commands,
            skin,
            tabs,
            key,
            kind,
            title,
            ready
                && (!matches!(kind, Kind::History(_))
                    || snapshot.history.selected && !snapshot.history.pending),
        );
    }
    if panel.name_input_supported {
        button(
            commands,
            skin,
            tabs,
            key,
            Kind::NameChange,
            oteryn_client_ui::tr!("Character Name Change"),
            ready && panel.confirmed_purchase.is_none(),
        );
    }
    let body = column(commands, root, Val::Auto, 1);
    match state.page {
        Page::Products => browse::products(commands, skin, body, key, panel, &state.fields),
        Page::Gift | Page::Transfer => gift(commands, skin, body, key, state, panel),
        Page::NameChange => {
            extensions::name_change(
                commands,
                skin,
                body,
                key,
                &state.fields[4],
                ready && panel.confirmed_purchase.is_none(),
            );
            if store::is_name_change(panel) {
                browse::buy(commands, skin, body, key, panel, &state.fields);
            } else if ready {
                label(
                    commands,
                    skin,
                    body,
                    oteryn_client_ui::tr!("No products on this page"),
                );
            }
        }
        Page::History => {
            label(
                commands,
                skin,
                body,
                &purchase_history::panel_text(&snapshot.history),
            );
            let controls = row(commands, body);
            button(
                commands,
                skin,
                controls,
                key,
                Kind::History(false),
                oteryn_client_ui::tr!("Refresh"),
                ready && snapshot.history.selected && !snapshot.history.pending,
            );
            button(
                commands,
                skin,
                controls,
                key,
                Kind::History(true),
                oteryn_client_ui::tr!("Next page"),
                ready
                    && !snapshot.history.pending
                    && snapshot
                        .history
                        .page
                        .as_ref()
                        .is_some_and(|p| !p.next_page_cursor.is_empty()),
            );
        }
        Page::Ledger => {
            label(
                commands,
                skin,
                body,
                &store::coin_history_text(&panel.coin_history),
            );
            let controls = row(commands, body);
            button(
                commands,
                skin,
                controls,
                key,
                Kind::Ledger(false),
                oteryn_client_ui::tr!("Refresh"),
                ready,
            );
            button(
                commands,
                skin,
                controls,
                key,
                Kind::Ledger(true),
                oteryn_client_ui::tr!("Next page"),
                ready
                    && panel
                        .coin_history
                        .page
                        .as_ref()
                        .is_some_and(|p| !p.next_page_cursor.is_empty()),
            );
        }
    }
    if !panel.selected {
        label(
            commands,
            skin,
            root,
            oteryn_client_ui::tr!("Store unavailable in this session"),
        );
    }
    if panel.pending || panel.gift.pending.is_some() {
        label(
            commands,
            skin,
            root,
            oteryn_client_ui::tr!("Waiting for the server…"),
        );
    }
    if let Some(result) = &panel.purchase
        && !state.notice_ended
    {
        label(commands, skin, root, store::purchase_notice(result.code));
    }
    if let Some(feedback) = &panel.feedback {
        label(commands, skin, root, feedback);
    }
    button(
        commands,
        skin,
        root,
        key,
        Kind::Close,
        oteryn_client_ui::tr!("Close"),
        true,
    );
    root
}
fn gift(
    commands: &mut Commands,
    skin: &Skins,
    root: Entity,
    key: Key,
    state: &State,
    panel: &StorePanel,
) {
    label(
        commands,
        skin,
        root,
        if state.page == Page::Gift {
            oteryn_client_ui::tr!("Gift coins")
        } else {
            oteryn_client_ui::tr!("Transfer coins")
        },
    );
    label(
        commands,
        skin,
        root,
        "Review the exact recipient and amount before confirming. Gifts and transfers cannot be recalled. Amount must be a positive multiple of 25.",
    );
    field(
        commands,
        skin,
        root,
        0,
        oteryn_client_ui::tr!("Recipient name"),
        &state.fields[0],
    );
    field(
        commands,
        skin,
        root,
        1,
        oteryn_client_ui::tr!("Coins"),
        &state.fields[1],
    );
    if let Some(review) = &panel.gift_reviewed {
        label(
            commands,
            skin,
            root,
            &format!(
                "Reviewed recipient: {}; coins: {}",
                review.recipient, review.amount
            ),
        );
    }
    if !panel.gift.receipt.is_empty() {
        label(commands, skin, root, &panel.gift.receipt);
    }
    let ready = idle(panel);
    let controls = row(commands, root);
    for (control, title, enabled) in [
        (
            0,
            oteryn_client_ui::tr!("Review recipient and amount"),
            ready && panel.gift.confirmed.is_none(),
        ),
        (
            1,
            oteryn_client_ui::tr!("Confirm reviewed transfer"),
            ready && panel.gift.quote.is_some() && panel.gift.confirmed.is_none(),
        ),
        (
            3,
            oteryn_client_ui::tr!("Retry confirmation"),
            ready && panel.gift.confirmed.is_some(),
        ),
        (
            4,
            oteryn_client_ui::tr!("Refresh receipt"),
            ready && (panel.gift.confirmed.is_some() || panel.gift.last_operation.is_some()),
        ),
    ] {
        button(
            commands,
            skin,
            controls,
            key,
            Kind::GiftControl(control),
            title,
            enabled,
        );
    }
}
fn column(commands: &mut Commands, parent: Entity, width: Val, role: u32) -> Entity {
    let entity = commands
        .spawn((
            ScrollArea,
            crate::bevy_shell::game_ui::install::RememberScroll("store", role),
            Node {
                width,
                min_width: px(0.),
                min_height: px(0.),
                flex_grow: if width == Val::Auto { 1. } else { 0. },
                flex_direction: FlexDirection::Column,
                row_gap: px(6.),
                overflow: Overflow::scroll_y(),
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(entity);
    entity
}
fn row(commands: &mut Commands, parent: Entity) -> Entity {
    let entity = commands
        .spawn(Node {
            width: percent(100.),
            column_gap: px(6.),
            row_gap: px(6.),
            flex_wrap: FlexWrap::Wrap,
            flex_shrink: 0.,
            ..default()
        })
        .id();
    commands.entity(parent).add_child(entity);
    entity
}
fn wallet_label(commands: &mut Commands, skin: &Skins, parent: Entity, value: &str) {
    let entity = commands
        .spawn((
            source::text(value, source::font(skin.font.clone(), false)),
            Node {
                flex_grow: 1.,
                padding: UiRect::all(px(4.)),
                ..default()
            },
            BackgroundColor(Color::srgb_u8(46, 46, 46)),
        ))
        .id();
    commands.entity(parent).add_child(entity);
}
fn label(commands: &mut Commands, skin: &Skins, parent: Entity, value: &str) -> Entity {
    let entity = commands
        .spawn(source::text(value, source::font(skin.font.clone(), false)))
        .try_insert((
            TextLayout::default(),
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(entity);
    entity
}
fn field(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    index: usize,
    title: &str,
    value: &str,
) {
    label(commands, skin, parent, title);
    let mut text = EditableText::new(value);
    text.max_characters = Some(if index >= 3 { 128 } else { 64 });
    let entity = commands
        .spawn((
            Field(index),
            TextInput,
            text,
            source::font(skin.font.clone(), false),
            TextColor(source::TEXT_COLOR),
            TextLayout::no_wrap(),
            TextCursorStyle::default(),
            TabIndex(index as i32),
            source::frame(skin.inset.clone(), [1.; 4]),
            Node {
                width: percent(100.),
                height: px(25.),
                flex_shrink: 0.,
                padding: px(4.).all(),
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(entity);
}
fn button(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    key: Key,
    kind: Kind,
    title: &str,
    enabled: bool,
) {
    let entity = commands
        .spawn((
            source::button(skin.buttons.clone(), 160.),
            Action { key, kind },
        ))
        .try_insert(Node {
            min_width: px(80.),
            max_width: percent(100.),
            min_height: px(24.),
            height: Val::Auto,
            flex_shrink: 0.,
            padding: px(3.).all(),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        })
        .observe(activate)
        .id();
    if !enabled {
        commands.entity(entity).try_insert(InteractionDisabled);
    }
    let caption = commands
        .spawn(source::button_caption(title, skin.font.clone()))
        .try_insert((
            TextLayout::default(),
            Node {
                width: percent(100.),
                ..default()
            },
        ))
        .id();
    commands.entity(entity).add_child(caption);
    commands.entity(parent).add_child(entity);
}

use super::*;
use oteryn_client_runtime::cui3::store::cosmetic_tokens;

pub(super) fn controls(
    commands: &mut Commands,
    skin: &Skins,
    root: Entity,
    key: Key,
    panel: &StorePanel,
    fields: &[String; 5],
) {
    let ready = idle(panel) && panel.confirmed_purchase.is_none();
    field(
        commands,
        skin,
        root,
        3,
        "Search products (current category)",
        &fields[3],
    );
    let controls = row(commands, root);
    button(commands, skin, controls, key, Kind::Search, "Search", ready);
    button(
        commands,
        skin,
        controls,
        key,
        Kind::ClearSearch,
        "Clear",
        ready,
    );
    let sorts = [
        "Popularity",
        "Name A–Z",
        "Name Z–A",
        "Price low–high",
        "Price high–low",
    ];
    label(
        commands,
        skin,
        root,
        &format!(
            "Sort: {}",
            sorts
                .get(usize::from(panel.browser.sort))
                .copied()
                .unwrap_or("Popularity")
        ),
    );
    let controls = row(commands, root);
    for (sort, title) in sorts.iter().enumerate() {
        button(
            commands,
            skin,
            controls,
            key,
            Kind::Sort(sort as u8),
            title,
            ready,
        );
    }
}

pub(super) fn products(
    commands: &mut Commands,
    skin: &Skins,
    root: Entity,
    key: Key,
    panel: &StorePanel,
    fields: &[String; 5],
) {
    if panel.browser.recent {
        label(commands, skin, root, "Store Home");
        if let Some(banners) = &panel.home_banners {
            extensions::banner(commands, skin, root, banners);
        }
    }
    controls(commands, skin, root, key, panel, fields);
    let ready = idle(panel) && panel.confirmed_purchase.is_none();
    let content = row(commands, root);
    commands.entity(content).try_insert(Node {
        flex_grow: 1.,
        min_height: px(0.),
        column_gap: px(8.),
        ..default()
    });
    let categories = column(commands, content, px(170.), 2);
    label(commands, skin, categories, "Categories");
    let list = column(commands, content, px(270.), 3);
    label(
        commands,
        skin,
        list,
        if panel.browser.recent {
            "Recent offers"
        } else {
            "Products"
        },
    );
    let details = column(commands, content, Val::Auto, 4);
    label(commands, skin, details, "Description / offer details");
    if let Some(page) = &panel.browser.page {
        for (index, category) in page.categories.iter().enumerate() {
            let indent = if category.parent.is_empty() { "" } else { "  " };
            let selected = if category.key == panel.browser.category {
                "› "
            } else {
                ""
            };
            let title = format!("{indent}{selected}{}", category.title);
            button(
                commands,
                skin,
                categories,
                key,
                Kind::Category(index),
                &title,
                ready,
            );
        }
        for (index, product) in page.products.iter().enumerate() {
            let selected = index == panel.browser.selected;
            button(
                commands,
                skin,
                list,
                key,
                Kind::Product(index),
                &format!(
                    "{}{} — {} {}",
                    if selected { "› " } else { "" },
                    product.offer.title,
                    product.offer.price,
                    product.offer.currency
                ),
                ready,
            );
        }
        if page.products.is_empty() {
            label(
                commands,
                skin,
                list,
                if panel.browser.recent {
                    "No recent offers on this page"
                } else {
                    "No products on this page"
                },
            );
        }
        let pages = row(commands, root);
        button(
            commands,
            skin,
            pages,
            key,
            Kind::Page(-1),
            "Previous page",
            ready && panel.browser.cursors.len() > 1,
        );
        button(
            commands,
            skin,
            pages,
            key,
            Kind::Page(1),
            "Next page",
            ready && !page.next.is_empty(),
        );
    }
    if let Some(quote) = &panel.catalogue
        && let Some(offer) = quote.offers.first()
    {
        label(
            commands,
            skin,
            details,
            &format!(
                "{}\nOffer: {}\nPrice: {} {}\nCatalogue: {}",
                offer.title, offer.offer_key, offer.price, offer.currency, quote.catalog_revision
            ),
        );
        if let Some(product) = panel
            .browser
            .page
            .as_ref()
            .and_then(|page| page.products.get(panel.browser.selected))
            .filter(|product| {
                product.revision == quote.catalog_revision
                    && product.offer.offer_key == offer.offer_key
            })
            && let Some(info) = &product.details
        {
            label(commands, skin, details, &info.description);
            for tag in &info.restrictions {
                label(commands, skin, details, tag);
            }
            if offer.currency == product.offer.currency
                && info.coin_shortfall > 0
                && quote.total_coins == product.offer.price.saturating_sub(info.coin_shortfall)
            {
                label(
                    commands,
                    skin,
                    details,
                    &format!("You need {} more coins.", info.coin_shortfall),
                );
            }
        }
        if matches!(
            offer.offer_key.as_str(),
            "store:hireling:25440" | "store:hireling:25438" | "store:hireling:25437"
        ) {
            field(commands, skin, details, 0, "Hireling name", &fields[0]);
            // Only hiring sends a sex; renaming and the sex change keep or toggle the current one.
            if hiring(quote) {
                label(
                    commands,
                    skin,
                    details,
                    oteryn_client_ui::tr!("Hireling sex"),
                );
                let choices = row(commands, details);
                for (sex, name) in hireling_sexes() {
                    button(
                        commands,
                        skin,
                        choices,
                        key,
                        Kind::HirelingSex(sex),
                        &if hireling_sex(fields) == Some(name) {
                            format!("› {name}")
                        } else {
                            name.to_owned()
                        },
                        ready,
                    );
                }
            }
            field(
                commands,
                skin,
                details,
                2,
                "Owned hireling UUID (optional)",
                &fields[2],
            );
        }
        if store::is_name_change(panel) {
            extensions::name_change(commands, skin, details, key, &fields[4], ready);
        }
        if panel.token_supported {
            // Tokens pay for few products; coins can always be chosen again.
            let switchable = panel.cosmetic_tokens.is_none()
                || offer.currency == cosmetic_tokens::CURRENCY
                || panel
                    .browser
                    .page
                    .as_ref()
                    .and_then(|page| page.products.get(panel.browser.selected))
                    .is_some_and(|product| cosmetic_tokens::eligible(&product.category));
            button(
                commands,
                skin,
                details,
                key,
                Kind::TokenPayment,
                if panel.cosmetic_tokens.is_none() {
                    "Refresh token balance"
                } else {
                    "Switch coins / tokens"
                },
                ready && switchable,
            );
        }
        buy(commands, skin, details, key, panel, fields);
    }
}

/// The Buy button for the selected offer, with the reason when it cannot be used.
pub(super) fn buy(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    key: Key,
    panel: &StorePanel,
    fields: &[String; 5],
) {
    if panel.confirmed_purchase.is_some() {
        return;
    }
    let enabled = buy_enabled(panel, fields);
    button(commands, skin, parent, key, Kind::Buy, "Buy…", enabled);
    if enabled || panel.pending {
        return;
    }
    label(
        commands,
        skin,
        parent,
        if store::is_name_change(panel) {
            "Purchase unavailable: check the new name and coin balance"
        } else if panel.catalogue.as_ref().is_some_and(hiring) && hireling_sex(fields).is_none() {
            oteryn_client_ui::tr!("Choose Male or Female before buying the hireling")
        } else {
            "Purchase unavailable: check balance and payment currency"
        },
    );
}

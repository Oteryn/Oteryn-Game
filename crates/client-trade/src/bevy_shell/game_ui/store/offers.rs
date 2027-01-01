//! What the products page shows of an offer: its picture, its amounts, its price and why it
//! cannot be bought.
use super::{super::parts::Picture, *};
use oteryn_client_runtime::cui3::store::{
    CHARACTER_NAME_CHANGE_OFFER, StoreOffer,
    browse::{Artwork, Product},
};

/// The offers of one product that differ only in their amount, as OTClient's `subOffers`.
pub struct Group {
    pub title: String,
    /// Places on the page, in its order.
    pub members: Vec<usize>,
}
pub fn groups(products: &[Product]) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for (index, product) in products.iter().enumerate() {
        let title = stack(&product.offer.title).1;
        let same = groups.iter_mut().find(|group| {
            group.title == title
                && group
                    .members
                    .first()
                    .and_then(|first| products.get(*first))
                    .is_some_and(|first| {
                        first.category == product.category
                            && first.artwork == product.artwork
                            && stack(&first.offer.title).0 > 1
                            && stack(&product.offer.title).0 > 1
                    })
        });
        if let Some(group) = same {
            group.members.push(index);
        } else {
            groups.push(Group {
                title: title.to_owned(),
                members: vec![index],
            });
        }
    }
    groups
}
/// The amount in front of a title and the name behind it: `125x Health Potion`. The days of a
/// service are part of its name.
pub fn stack(title: &str) -> (u32, &str) {
    let digits = title.bytes().take_while(u8::is_ascii_digit).count();
    let (count, rest) = title.split_at(digits);
    let name = rest
        .strip_prefix("x ")
        .or_else(|| rest.strip_prefix(' '))
        .filter(|name| !name.starts_with("Day"));
    match (count.parse::<u32>(), name) {
        (Ok(count), Some(name)) if count > 0 && !name.is_empty() => (count, name),
        _ => (1, title),
    }
}
/// The server sends no picture for a service, but the player's own folder may have one.
pub fn picture(offer: &StoreOffer, artwork: &Artwork, count: u32) -> Picture {
    match (artwork.kind, artwork.looks[0]) {
        (_, 0) => art::product(&offer.offer_key),
        (1, look) => u16::try_from(look).map_or(Picture::Unknown, |appearance| Picture::Item {
            appearance,
            count: count.min(100),
        }),
        (2 | 3, look) => Picture::Look(look),
        _ => Picture::Unknown,
    }
}
/// Whether the purchase needs a name from the player.
pub fn configurable(offer: &StoreOffer) -> bool {
    matches!(
        offer.offer_key.as_str(),
        CHARACTER_NAME_CHANGE_OFFER | HIRE_OFFER | "store:hireling:25438"
    )
}
/// The name of a payment as OTClient's purchase question writes it.
pub(super) fn money(currency: &str) -> &'static str {
    if currency == cosmetic_tokens::CURRENCY {
        tr!("cosmetic tokens")
    } else {
        tr!("regular coins")
    }
}
/// A price as the lists show it.
pub fn price(offer: &StoreOffer) -> String {
    let unit = if offer.currency == cosmetic_tokens::CURRENCY {
        tr!("tokens")
    } else {
        tr!("coins")
    };
    format!("{} {unit}", super::super::shared::grouped(offer.price))
}
fn balance(panel: &StorePanel, currency: &str) -> Option<u64> {
    match currency {
        "TIBIA_COIN" => panel
            .browser
            .page
            .as_ref()
            .map(|page| page.total)
            .or_else(|| panel.catalogue.as_ref().map(|quote| quote.total_coins)),
        cosmetic_tokens::CURRENCY if panel.token_supported => panel.cosmetic_tokens,
        _ => None,
    }
}
pub(super) fn affordable(panel: &StorePanel, offer: &StoreOffer) -> bool {
    balance(panel, &offer.currency).is_some_and(|balance| balance >= offer.price)
}
/// Why the offer cannot be bought, for the tooltip of its button.
pub fn refusal(
    panel: &StorePanel,
    offer: &StoreOffer,
    fields: &[String; FIELDS],
) -> Option<&'static str> {
    if !affordable(panel, offer) {
        Some(tr!("You don't have enough coins"))
    } else if offer.offer_key == CHARACTER_NAME_CHANGE_OFFER && !panel.name_input_supported {
        Some(tr!("The product is not available for this character"))
    } else if offer.offer_key == HIRE_OFFER && hireling_sex(fields).is_none() {
        Some(oteryn_client_ui::tr!(
            "Choose Male or Female before buying the hireling"
        ))
    } else {
        None
    }
}
pub(super) fn buy_enabled(panel: &StorePanel, fields: &[String; FIELDS]) -> bool {
    idle(panel)
        && panel.confirmed_purchase.is_none()
        && store::confirmation_quote(panel).is_some_and(|quote| {
            quote
                .offers
                .first()
                .is_some_and(|offer| refusal(panel, offer, fields).is_none())
        })
}
/// The name of an offer in the history, which names it only by its key.
pub fn title(titles: &BTreeMap<String, String>, key: &str) -> String {
    if let Some(title) = titles.get(key) {
        return title.clone();
    }
    words(
        key.strip_prefix("store:")
            .unwrap_or(key)
            .split([':', '-'])
            .filter(|word| word.len() < 5 || !word.bytes().all(|byte| byte.is_ascii_digit())),
    )
}
/// Words with capitals: `COIN_PACKAGE_CREDIT` is `Coin Package Credit`.
pub fn words<'a>(parts: impl Iterator<Item = &'a str>) -> String {
    parts
        .filter_map(|word| {
            let word = word.to_lowercase();
            let mut letters = word.chars();
            let first = letters.next()?;
            Some(first.to_uppercase().collect::<String>() + letters.as_str())
        })
        .collect::<Vec<_>>()
        .join(" ")
}
/// `convert_timestamp`: seconds since 1970 as the time of the player's computer. The coin
/// ledger may count milliseconds, which are far above any date in seconds.
pub fn date(time: u64) -> String {
    date_in(&jiff::tz::TimeZone::system(), time)
}
pub(super) fn seconds(time: u64) -> u64 {
    if time > 100_000_000_000 {
        time / 1000
    } else {
        time
    }
}
fn date_in(zone: &jiff::tz::TimeZone, time: u64) -> String {
    let seconds = seconds(time);
    let shift = i64::try_from(seconds)
        .ok()
        .and_then(|seconds| jiff::Timestamp::from_second(seconds).ok())
        .map_or(0, |at| zone.to_offset(at).seconds());
    calendar(seconds.saturating_add_signed(shift.into()))
}
/// OTClient's `%Y-%m-%d, %H:%M:%S`.
fn calendar(seconds: u64) -> String {
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    // Howard Hinnant's civil_from_days for days since 1970.
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}, {:02}:{:02}:{:02}",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

#[test]
fn a_date_is_the_time_of_the_players_computer() {
    use jiff::tz::{TimeZone, offset};
    let utc = &TimeZone::UTC;
    assert_eq!(date_in(utc, 0), "1970-01-01, 00:00:00");
    assert_eq!(date_in(utc, 951_782_399), "2000-02-28, 23:59:59");
    assert_eq!(date_in(utc, 951_868_800), "2000-03-01, 00:00:00");
    assert_eq!(date_in(utc, 1_700_000_000_000), "2023-11-14, 22:13:20");
    let warsaw = &TimeZone::fixed(offset(2));
    assert_eq!(date_in(warsaw, 1_700_000_000), "2023-11-15, 00:13:20");
}

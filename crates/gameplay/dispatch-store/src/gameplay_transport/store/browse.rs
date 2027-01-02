//! Full-catalogue search/sort and server-resolved artwork; quotes stay with their owner.
use super::*;
use crate::content::native_gameplay::NativeGameplayState;
use std::collections::{BTreeMap, BTreeSet};
use wire::browse::{Artwork, Category, Page, Product, Query};

// Crystal 201189f8, gamestore.lua:12–15. These are opaque asset identifiers.
pub(super) fn banners() -> wire::browse::Banners {
    wire::browse::Banners {
        delay_seconds: STORE_ARTWORK.delay_seconds,
        images: vec![
            STORE_ARTWORK.first_banner.into(),
            STORE_ARTWORK.second_banner.into(),
        ],
    }
}

// Crystal 201189f8, gamestore.lua:1304–1313 and 1378–1387, marks these
// active mounts New. The commented Magma Skull row is excluded.
fn recently_added(preview: Option<&(u8, String)>) -> bool {
    preview.is_some_and(|(kind, key)| {
        *kind == 3
            && [STORE_ARTWORK.corpsefire_skull, STORE_ARTWORK.doom_skull].contains(&key.as_str())
    })
}

pub(super) async fn execute(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    admitted: AdmittedSession,
    q: &Query,
    recent: bool,
) -> Result<Page, RefusalDetail> {
    super::look_fence(owner, admitted).await?;
    {
        let runtime = owner.runtime.lock().await;
        runtime
            .player_control_facts(
                admitted
                    .runtime_actor
                    .ok_or(RefusalDetail::AuthorityChanged)?,
                admitted.game_session_id,
            )
            .map_err(|_| RefusalDetail::AuthorityChanged)?;
    }
    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay());
    if !recent && native.is_none() {
        return Err(RefusalDetail::CatalogueUnavailable);
    }
    let mut catalogues = vec![
        CATALOGUE
            .as_ref()
            .ok_or(RefusalDetail::CatalogueUnavailable)?,
        COSMETIC_CATALOGUE
            .as_ref()
            .ok_or(RefusalDetail::CatalogueUnavailable)?,
        BLESSING_CATALOGUE
            .as_ref()
            .ok_or(RefusalDetail::CatalogueUnavailable)?,
    ];
    if admitted.continuity.selected_capabilities.contains(250) {
        catalogues.push(
            HIRELING_CATALOGUE
                .as_ref()
                .ok_or(RefusalDetail::CatalogueUnavailable)?,
        );
    }
    let mut products = Vec::new();
    let mut offer_orders = BTreeMap::new();
    let prey_v2 = super::prey_v2::sells(owner, admitted).await;
    let reader = super::drinks::reader(owner, admitted).await;
    for catalogue in catalogues {
        let tier = services::visible_xp_tier(owner, admitted, catalogue).await;
        for offer in catalogue.entries() {
            if !catalogue.visible(&offer.key, tier)
                || !character_services::visible(&offer.key, admitted)
            {
                continue;
            }
            if prey_v2 && service_worker::prey_service(catalogue.rules.revision(), &offer.key) {
                continue;
            }
            if !super::drinks::offered(native, catalogue, offer, reader) {
                continue;
            }
            if let Some(order) = catalogue.offer_order(&offer.key) {
                offer_orders.insert(offer.key.clone(), order);
            }
            if recent && !recently_added(catalogue.preview(&offer.key)) {
                continue;
            }
            let Some(artwork) = native.and_then(|native| artwork(native, catalogue, offer)) else {
                if recent {
                    continue;
                }
                return Err(RefusalDetail::CatalogueUnavailable);
            };
            products.push(Product {
                details: None,
                category: offer.category.clone(),
                revision: catalogue.rules.revision().into(),
                offer: wire::StoreOffer {
                    offer_key: offer.key.clone(),
                    title: catalogue.title(&offer.key).into(),
                    price: offer.price_coins,
                    currency: currency_text(offer.currency).into(),
                },
                artwork,
            });
        }
    }
    let ranks = if products.is_empty() {
        BTreeMap::new()
    } else {
        owner
            .root
            .store_popularity(products.iter().map(|p| p.offer.offer_key.clone()).collect())
            .await
            .inspect_err(purchase_recovery::flag)
            .map_err(|_| RefusalDetail::Unavailable)?
    };
    let cursor_domain = if recent {
        b"store-recent-v1\0".as_slice()
    } else {
        b"store-browse-v1\0"
    };
    let mut page = project_in_view(products, q, &ranks, &offer_orders, cursor_domain)?;
    // Reuse the accepted Platform balance projection; never synthesize a commercial balance.
    let account = uuid_text(
        &admitted
            .controller
            .ok_or(RefusalDetail::AuthorityChanged)?
            .account_id,
    );
    let mut client = owner
        .host
        .store()
        .ok_or(RefusalDetail::Unavailable)?
        .lock()
        .await;
    let balances = client
        .balance(&account)
        .await
        .inspect_err(purchase_recovery::flag_protocol)
        .map_err(|_| RefusalDetail::Unavailable)?;
    let [balance] = balances.balances.as_slice() else {
        return Err(RefusalDetail::Unavailable);
    };
    if balance.currency != "COINS" {
        return Err(RefusalDetail::Unavailable);
    }
    page.total = balance
        .available
        .parse()
        .map_err(|_| RefusalDetail::Unavailable)?;
    page.transferable = 0;
    page.transferable_known = false;
    drop(client);
    super::look_fence(owner, admitted).await?;
    {
        let runtime = owner.runtime.lock().await;
        runtime
            .player_control_facts(
                admitted
                    .runtime_actor
                    .ok_or(RefusalDetail::AuthorityChanged)?,
                admitted.game_session_id,
            )
            .map_err(|_| RefusalDetail::AuthorityChanged)?;
    }
    Ok(page)
}
fn disabled_reason(
    mode: StorePurchaseMode,
    unlock: Option<&str>,
    key: &str,
    owned: &crate::durability::store::StoreBrowseUnlocks,
) -> Option<&'static str> {
    if mode != StorePurchaseMode::Enabled {
        return Some("Purchases disabled after a backup restore.");
    }
    let unlocked = match unlock? {
        catalogue::CHARM_EXPANSION_UNLOCK => owned.charm_expansion,
        catalogue::PREY_EXPANSION_UNLOCK => owned.prey_expansion,
        catalogue::PERMANENT_PREY_SLOT_UNLOCK => owned.permanent_prey_slot,
        _ => owned.cosmetics.iter().any(|offer| offer == key),
    };
    unlocked.then_some("Unavailable: already unlocked.")
}

pub(super) async fn annotate(
    owner: &Hosted<'_, '_, '_, '_, impl StoreHost>,
    admitted: AdmittedSession,
    page: &mut Page,
) -> Result<(), RefusalDetail> {
    let mode = owner.host.store_purchases();
    let mut keys = Vec::new();
    for product in &mut page.products {
        let key = &product.offer.offer_key;
        let catalogue = catalogue_for_key(key).ok_or(RefusalDetail::CatalogueUnavailable)?;
        let offer = catalogue
            .rules
            .offer(key)
            .ok_or(RefusalDetail::CatalogueUnavailable)?;
        product.details = Some(details(catalogue, offer, page.total));
        if offer.eligibility.reject_if_unlock_owned.is_some() {
            keys.push(key.clone());
        }
    }
    let owned = if mode == StorePurchaseMode::Enabled && !keys.is_empty() {
        owner
            .root
            .store_browse_unlocks(
                owner.character,
                owner.holder,
                admitted.item_fence.ok_or(RefusalDetail::AuthorityChanged)?,
                keys,
            )
            .await
            .inspect_err(purchase_recovery::flag)
            .map_err(|_| RefusalDetail::Unavailable)?
    } else {
        Default::default()
    };
    for product in &mut page.products {
        let key = &product.offer.offer_key;
        let offer = catalogue_for_key(key)
            .and_then(|catalogue| catalogue.rules.offer(key))
            .ok_or(RefusalDetail::CatalogueUnavailable)?;
        if let Some(reason) = disabled_reason(
            mode,
            offer.eligibility.reject_if_unlock_owned.as_deref(),
            key,
            &owned,
        ) && let Some(info) = &mut product.details
        {
            info.restrictions
                .retain(|tag| tag != "Unavailable if already unlocked");
            info.restrictions.insert(0, reason.into());
        }
    }
    Ok(())
}

/// Read-only presentation of the same admitted grant and eligibility used by checkout.
pub(super) fn details(
    catalogue: &RuntimeCatalogue,
    offer: &rules::AdmittedOffer,
    available: u64,
) -> wire::browse::ProductDetails {
    use crate::durability::store::{StorePreyPack, StoreService};
    let mut restrictions = Vec::new();
    let eligibility = &offer.eligibility;
    if eligibility.premium_required {
        restrictions.push("Premium required".to_owned());
    }
    if let Some(level) = eligibility.minimum_level {
        restrictions.push(format!("Minimum level: {level}"));
    }
    if let Some(limit) = eligibility.per_character_limit {
        restrictions.push(format!("Limit per character: {limit}"));
    }
    if eligibility.reject_if_unlock_owned.is_some() {
        restrictions.push("Unavailable if already unlocked".to_owned());
    }
    if !eligibility.vocations.is_empty() {
        restrictions.push(format!(
            "Vocations: {}",
            eligibility
                .vocations
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let key = offer.key.as_str();
    let description = if let Some(service) = catalogue.service(key) {
        match service {
            StoreService::PremiumTime { days } => format!("Adds {days} days of Premium Time."),
            StoreService::XpBoost { tier } => {
                format!("Activates an experience boost at price tier {tier}.")
            }
            StoreService::PreyWildcards { count } => {
                let quantity = match count {
                    StorePreyPack::Five => 5,
                    StorePreyPack::Twenty => 20,
                };
                format!("Adds {quantity} Prey Wildcards.")
            }
            StoreService::InstantRewardAccess { count } => {
                format!("Instant Reward Access uses: {count}.")
            }
            StoreService::Blessings { count, .. } => {
                format!("Grants the selected blessing package {count} time(s).")
            }
            StoreService::WeeklyTaskExpansion => "Expands the weekly task selection.".into(),
            StoreService::TempleTeleport => "Teleports this character to the temple.".into(),
            StoreService::MainCharacterChange => {
                "Changes the main character on this account.".into()
            }
            StoreService::DeathRedemption => "Redeems losses from an eligible death.".into(),
        }
    } else if let Some(hireling) = catalogue.hireling(key) {
        match hireling.effect.as_str() {
            "hire" => "Delivers a hireling lamp for the named hireling.",
            "rename" => "Changes the name of an owned hireling.",
            "sex_change" => "Changes the sex of an owned hireling.",
            _ => "Unlocks the selected hireling option.",
        }
        .into()
    } else if key == wire::CHARACTER_NAME_CHANGE_OFFER {
        "Changes this character's name after validation.".into()
    } else if key == crate::durability::store::CHARACTER_SEX_CHANGE_OFFER {
        "Changes this character's sex.".into()
    } else if key.starts_with(catalogue::BLESSING_OFFER_PREFIX) {
        "Grants this blessing to the character.".into()
    } else if matches!(offer.delivery, rules::DeliveryKind::Item { .. }) {
        let quantity: u32 = catalogue
            .item_units(key)
            .iter()
            .map(|unit| u32::from(unit.count))
            .sum();
        if key.starts_with(catalogue::HOUSE_OFFER_PREFIX) {
            format!("Decoration kits delivered to the Store Inbox: {quantity}.")
        } else {
            format!("Items delivered to the Store Inbox: {quantity}.")
        }
    } else {
        "Unlocks this option for the character.".into()
    };
    wire::browse::ProductDetails {
        description,
        restrictions,
        coin_shortfall: offer.price_coins.saturating_sub(available),
    }
}

fn artwork(
    native: &NativeGameplayState,
    catalogue: &RuntimeCatalogue,
    offer: &rules::AdmittedOffer,
) -> Option<Artwork> {
    if let Some((kind, key)) = catalogue.preview(&offer.key) {
        let looks = match kind {
            1 => {
                let p = native
                    .policies()
                    .policies()
                    .iter()
                    .find(|p| p.definition_key == *key)?;
                [p.object_look_type?; 2]
            }
            2 => {
                use crate::domain::appearance::Sex;
                let c = native.cosmetics()?;
                [c.look_type(key, Sex::Male)?, c.look_type(key, Sex::Female)?]
            }
            3 => [native.cosmetics()?.mount_metadata(key)?.0; 2],
            _ => return None,
        };
        return Some(Artwork { kind: *kind, looks });
    }
    if let rules::DeliveryKind::Item { item_key, .. } = &offer.delivery {
        // The admitted production binding supplies the public object identity; never
        // reinterpret the sorted wire definition reference as an appearance number.
        let profile = native.item_profiles().find(|p| {
            p.authoring.item.key == *item_key || p.production_definition.production_key == *item_key
        })?;
        let look = profile.production_binding.external_id.parse::<u32>().ok()?;
        if look == 0 {
            return None;
        }
        return Some(Artwork {
            kind: 1,
            looks: [look; 2],
        });
    }

    if let Some(h) = catalogue.hireling(&offer.key) {
        let looks = if h.effect == "hire" {
            Some(STORE_ARTWORK.hire)
        } else {
            STORE_ARTWORK
                .outfits
                .iter()
                .find(|r| r.0 == h.source_id)
                .map(|r| [r.1, r.2])
        };
        if let Some(looks) = looks {
            return Some(Artwork { kind: 2, looks });
        }
    }
    Some(Artwork::default())
}
fn title(key: &str) -> String {
    key.split('-')
        .map(|word| {
            let mut c = word.chars();
            c.next().map_or(String::new(), |first| {
                first.to_uppercase().collect::<String>() + c.as_str()
            })
        })
        .collect::<Vec<_>>()
        .join(" ")
}
#[cfg(test)]
fn project(products: Vec<Product>, q: &Query, ranks: &BTreeMap<String, u64>) -> Option<Page> {
    project_in_view(products, q, ranks, &BTreeMap::new(), b"store-browse-v1\0").ok()
}

fn project_in_view(
    mut products: Vec<Product>,
    q: &Query,
    ranks: &BTreeMap<String, u64>,
    offer_orders: &BTreeMap<String, u16>,
    cursor_domain: &[u8],
) -> Result<Page, RefusalDetail> {
    q.encode().map_err(|_| RefusalDetail::InvalidRequest)?;
    let mut categories = vec![Category {
        key: "featured".into(),
        parent: String::new(),
        title: "Home".into(),
    }];
    let mut keys = BTreeSet::from([
        "premium-time".to_owned(),
        "consumables".into(),
        "cosmetics".into(),
        "boosts".into(),
        "extras".into(),
    ]);
    for p in &products {
        let parts: Vec<_> = p.category.split('.').collect();
        for end in 1..=parts.len() {
            keys.insert(parts[..end].join("."));
        }
    }
    keys.remove("featured");
    for key in keys {
        let parent = key.rsplit_once('.').map_or("", |r| r.0).to_owned();
        let label = title(
            key.rsplit('.')
                .next()
                .ok_or(RefusalDetail::InvalidRequest)?,
        );
        categories.push(Category {
            key,
            parent,
            title: label,
        });
    }
    if !categories.iter().any(|c| c.key == q.category) {
        return Err(RefusalDetail::InvalidRequest);
    }
    let search = q.search.trim().to_lowercase();
    products.retain(|p| {
        (q.category == "featured"
            || p.category == q.category
            || p.category.starts_with(&(q.category.clone() + ".")))
            && (p.offer.title.to_lowercase().contains(&search)
                || p.offer.offer_key.to_lowercase().contains(&search))
    });
    products.sort_by(|a, c| {
        let order = match q.sort {
            0 => ranks
                .get(&c.offer.offer_key)
                .copied()
                .unwrap_or(0)
                .cmp(&ranks.get(&a.offer.offer_key).copied().unwrap_or(0)),
            1 => a
                .offer
                .title
                .to_lowercase()
                .cmp(&c.offer.title.to_lowercase()),
            2 => c
                .offer
                .title
                .to_lowercase()
                .cmp(&a.offer.title.to_lowercase()),
            3 => a.offer.price.cmp(&c.offer.price),
            4 => c.offer.price.cmp(&a.offer.price),
            _ => std::cmp::Ordering::Equal,
        };
        order
            .then_with(|| {
                if q.sort == 0 {
                    offer_orders
                        .get(&a.offer.offer_key)
                        .copied()
                        .unwrap_or(u16::MAX)
                        .cmp(
                            &offer_orders
                                .get(&c.offer.offer_key)
                                .copied()
                                .unwrap_or(u16::MAX),
                        )
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .then_with(|| a.offer.offer_key.cmp(&c.offer.offer_key))
    });
    let mut digest = Sha256::new();
    digest.update(cursor_domain);
    let mut bound = q.clone();
    bound.cursor.clear();
    digest.update(
        bound
            .encode_legacy()
            .map_err(|_| RefusalDetail::InvalidRequest)?,
    );
    for p in &products {
        digest.update((p.offer.offer_key.len() as u32).to_le_bytes());
        digest.update(p.offer.offer_key.as_bytes());
        digest.update((p.revision.len() as u32).to_le_bytes());
        digest.update(p.revision.as_bytes());
        digest.update(p.offer.price.to_le_bytes());
        digest.update((p.offer.title.len() as u32).to_le_bytes());
        digest.update(p.offer.title.as_bytes());
        digest.update([p.artwork.kind]);
        for look in p.artwork.looks {
            digest.update(look.to_le_bytes());
        }
        digest.update(
            ranks
                .get(&p.offer.offer_key)
                .copied()
                .unwrap_or(0)
                .to_le_bytes(),
        );
    }
    use std::fmt::Write;
    let mut signature = String::new();
    for byte in digest.finalize() {
        write!(&mut signature, "{byte:02x}").map_err(|_| RefusalDetail::Unavailable)?;
    }
    let offset = if q.cursor.is_empty() {
        0
    } else {
        let (hash, offset) = q
            .cursor
            .split_once(':')
            .ok_or(RefusalDetail::InvalidCursor)?;
        if hash != signature {
            return Err(RefusalDetail::InvalidCursor);
        }
        offset
            .parse::<usize>()
            .map_err(|_| RefusalDetail::InvalidCursor)?
    };
    if offset > products.len() || offset % 32 != 0 {
        return Err(RefusalDetail::InvalidCursor);
    }
    let next = if products.len() - offset > wire::MAX_STORE_PAGE_ENTRIES {
        format!("{signature}:{}", offset + 32)
    } else {
        String::new()
    };
    let page = Page {
        categories,
        products: products.into_iter().skip(offset).take(32).collect(),
        next,
        total: 0,
        transferable: 0,
        transferable_known: false,
    };
    page.encode().map_err(|_| RefusalDetail::Unavailable)?;
    Ok(page)
}
#[cfg(test)]
#[path = "browse/tests.rs"]
mod tests;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct StoreArtwork<'a> {
    corpsefire_skull: &'a str,
    doom_skull: &'a str,
    first_banner: &'a str,
    second_banner: &'a str,
    delay_seconds: u8,
    hire: [u32; 2],
    outfits: [(u16, u32, u32); 9],
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static STORE_ARTWORK: std::sync::LazyLock<StoreArtwork<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/services/hireling-artwork.json"
    ))
    .expect("invalid hireling-artwork content")
});

#[test]
fn loads_store_artwork() {
    assert!(
        STORE_ARTWORK
            .outfits
            .windows(2)
            .all(|rows| rows[0].0 < rows[1].0)
    );
}

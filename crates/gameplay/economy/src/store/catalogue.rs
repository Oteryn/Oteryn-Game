use std::collections::{BTreeMap, BTreeSet};

pub const MAX_OFFERS_PER_PAGE: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CurrencyKind {
    TibiaCoin,
    TransferableTibiaCoin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfferKind {
    Item,
    Mount,
    Outfit,
    Service,
    CoinPackage,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeliveryKind {
    Item { item_key: String, count: u32 },
    Unlock { unlock_key: String },
    Service,
    CoinPackage,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Eligibility {
    pub premium_required: bool,
    pub vocations: BTreeSet<String>,
    pub minimum_level: Option<u32>,
    pub reject_if_unlock_owned: Option<String>,
    pub per_character_limit: Option<u32>,
}

/// The runtime projection of one record in `store-offer.schema.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdmittedOffer {
    pub key: String,
    pub category: String,
    pub kind: OfferKind,
    pub price_coins: u64,
    pub currency: CurrencyKind,
    pub delivery: DeliveryKind,
    pub eligibility: Eligibility,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Catalogue {
    revision: String,
    offers: BTreeMap<String, AdmittedOffer>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogueError {
    EmptyRevision,
    EmptyOfferKey,
    DuplicateOfferKey,
    InvalidXpBoost,
    ZeroPageSize,
    PageTooLarge,
}

pub fn xp_tier(key: &str) -> Option<i16> {
    match key.strip_prefix("store:xp-boost:")?.as_bytes() {
        [n @ b'1'..=b'5'] => Some(i16::from(n - b'0')),
        _ => None,
    }
}

impl Catalogue {
    pub fn admit(
        catalog_revision: impl Into<String>,
        offers: impl IntoIterator<Item = AdmittedOffer>,
    ) -> Result<Self, CatalogueError> {
        let revision = catalog_revision.into();
        if revision.is_empty() {
            return Err(CatalogueError::EmptyRevision);
        }
        let mut admitted = BTreeMap::new();
        for offer in offers {
            if offer.key.is_empty() {
                return Err(CatalogueError::EmptyOfferKey);
            }
            if offer.key.starts_with("store:xp-boost:") {
                let tier = xp_tier(&offer.key).ok_or(CatalogueError::InvalidXpBoost)?;
                if offer.price_coins != [30, 45, 90, 180, 360][tier as usize - 1]
                    || offer.currency != CurrencyKind::TibiaCoin
                    || offer.kind != OfferKind::Service
                    || !matches!(&offer.delivery, DeliveryKind::Unlock { unlock_key } if unlock_key == &offer.key)
                {
                    return Err(CatalogueError::InvalidXpBoost);
                }
            }
            if admitted.insert(offer.key.clone(), offer).is_some() {
                return Err(CatalogueError::DuplicateOfferKey);
            }
        }
        Ok(Self {
            revision,
            offers: admitted,
        })
    }

    #[must_use]
    pub fn revision(&self) -> &str {
        &self.revision
    }

    #[must_use]
    pub fn offer(&self, key: &str) -> Option<&AdmittedOffer> {
        self.offers.get(key)
    }

    pub fn offers_in_category(
        &self,
        category: &str,
        after_key: Option<&str>,
        limit: usize,
    ) -> Result<Vec<&AdmittedOffer>, CatalogueError> {
        if limit == 0 {
            return Err(CatalogueError::ZeroPageSize);
        }
        if limit > MAX_OFFERS_PER_PAGE {
            return Err(CatalogueError::PageTooLarge);
        }
        Ok(self
            .offers
            .values()
            .filter(|offer| {
                offer.category == category && after_key.is_none_or(|key| offer.key.as_str() > key)
            })
            .take(limit)
            .collect())
    }
}

#[cfg(test)]
#[path = "tests/catalogue_tests.rs"]
mod tests;

#[test]
fn xp_boost_only_admits_the_five_server_save_prices_and_matching_grants() {
    for (index, price) in [30, 45, 90, 180, 360].into_iter().enumerate() {
        let key = format!("store:xp-boost:{}", index + 1);
        let mut offer = AdmittedOffer {
            key: key.clone(),
            category: "boosts".into(),
            price_coins: price,
            currency: CurrencyKind::TibiaCoin,
            kind: OfferKind::Service,
            delivery: DeliveryKind::Unlock { unlock_key: key },
            eligibility: Eligibility::default(),
        };
        assert!(Catalogue::admit("xp", [offer.clone()]).is_ok());
        offer.price_coins += 1;
        assert!(Catalogue::admit("xp", [offer.clone()]).is_err());
        offer.price_coins = price;
        offer.delivery = DeliveryKind::Service;
        assert!(Catalogue::admit("xp", [offer]).is_err());
    }
}

//! Admitted blessing data; the 2026-10-18 owner ruling supersedes source price conflicts.

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum PriceFamily {
    Regular,
    Enhanced,
    Twist,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Blessing {
    pub service: String,
    pub storage_key: String,
    pub name: String,
    pub npcs: Vec<String>,
    price_family: PriceFamily,
    pub premium: bool,
    pub store_tibia_coins: u32,
}

impl Blessing {
    /// Interprets the owner-selected price curve at the transaction's locked level.
    pub fn price(&self, level: u32) -> u64 {
        let level = u64::from(level);
        // Each price band starts at the listed level and grows by its per-level rate.
        let [first, second] = match self.price_family {
            PriceFamily::Regular => prices::REGULAR,
            PriceFamily::Enhanced => prices::ENHANCED,
            PriceFamily::Twist => prices::TWIST,
        };
        let (start, base, rate) = if level < second.0 { first } else { second };
        base + rate * level.saturating_sub(start)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct BlessingCatalogue {
    schema: String,
    classification: String,
    ruling_date: Option<String>,
    promotion_price_effect: String,
    pub blessings: Vec<Blessing>,
}

impl BlessingCatalogue {
    pub fn load() -> Result<Self, &'static str> {
        Self::parse(include_str!(
            "../../../../../rulesets/character/blessings/catalogue.json"
        ))
    }

    fn parse(input: &str) -> Result<Self, &'static str> {
        let catalogue: Self = serde_json::from_str(input).map_err(|_| "invalid blessing data")?;
        if catalogue.schema != "OTERYN_BLESSING_CATALOGUE/v1"
            || !matches!(
                catalogue.classification.as_str(),
                "PROVEN" | "DERIVED" | "PROVEN_BY_OWNER"
            )
            || (catalogue.classification == "PROVEN_BY_OWNER"
                && catalogue.ruling_date.as_deref() != Some("2026-10-18"))
            || catalogue.promotion_price_effect != "none"
            || catalogue.blessings.len() != 8
        {
            return Err("unadmitted blessing evidence");
        }
        let mut keys = std::collections::BTreeSet::new();
        for blessing in &catalogue.blessings {
            let Some(stem) = blessing.service.strip_prefix("oteryn:service.blessing.") else {
                return Err("invalid blessing service");
            };
            if blessing.storage_key != format!("oteryn:blessing.{stem}")
                || !keys.insert(&blessing.service)
                || blessing.npcs.is_empty()
                || blessing.npcs.len() > 2
            {
                return Err("invalid blessing binding");
            }
        }
        Ok(catalogue)
    }

    /// The five regular blessings; enhanced blessings and Twist remain separate.
    pub fn regular(&self) -> impl Iterator<Item = &Blessing> {
        self.blessings
            .iter()
            .filter(|blessing| blessing.price_family == PriceFamily::Regular)
    }

    /// The seven regular death-protection blessings; Twist is a separate PvP protection.
    pub fn regular_blessings(&self) -> impl Iterator<Item = &Blessing> {
        self.blessings
            .iter()
            .filter(|blessing| blessing.storage_key != prices::PVP_PROTECTION)
    }

    /// Price the five regular Pilgrimage blessings with Henricus' 10% surcharge.
    /// The durable owner also enforces eligibility and refuses partial regular ownership;
    /// this pure missing-set calculation alone does not authorize a purchase.
    pub fn henricus_quote(&self, level: u32, held: &[String]) -> Option<(u64, Vec<&Blessing>)> {
        let missing = self
            .regular()
            .filter(|blessing| !held.iter().any(|key| key == &blessing.storage_key))
            .collect::<Vec<_>>();
        if missing.is_empty() {
            return None;
        }
        let base: u64 = missing.iter().map(|blessing| blessing.price(level)).sum();
        // Integer gold units: apply the multiplier once to the complete quote.
        let price = base * prices::HENRICUS_MULTIPLIER.0 / prices::HENRICUS_MULTIPLIER.1;
        Some((price, missing))
    }
}

mod prices {
    oteryn_gameplay_domain::content_profile!(
        include_str!("../../../../../content/npcs/blessing-prices.json"),
        regular: [(u64, u64, u64); 2],
        enhanced: [(u64, u64, u64); 2],
        twist: [(u64, u64, u64); 2],
        henricus_multiplier: (u64, u64),
        pvp_protection: Key,
    );
    pub const REGULAR: [(u64, u64, u64); 2] = PROFILE.regular;
    pub const ENHANCED: [(u64, u64, u64); 2] = PROFILE.enhanced;
    pub const TWIST: [(u64, u64, u64); 2] = PROFILE.twist;
    pub const HENRICUS_MULTIPLIER: (u64, u64) = PROFILE.henricus_multiplier;
    pub const PVP_PROTECTION: &str = PROFILE.pvp_protection;
}
#[test]
fn prices_loads() {
    for [(start, base, rate), (threshold, price, _)] in
        [prices::REGULAR, prices::ENHANCED, prices::TWIST]
    {
        assert!(start < threshold);
        assert_eq!(base + (threshold - start) * rate, price);
    }
    assert_ne!(prices::HENRICUS_MULTIPLIER.1, 0);
}

#[cfg(test)]
#[path = "blessing_catalogue_tests.rs"]
mod tests;

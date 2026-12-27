//! Opening hours of the NPC shops that do not trade all week.
//!
//! A day is the World's Tibia day, which starts at the Server Save; an hour is the local clock
//! of the same zone. Sunday from 0 to 3 is therefore the night after the Sunday.
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::sync::OnceLock;

const SOURCE: &str = include_str!("../../../../../../content/npcs/shop-hours.json");
const MAX_SHOPS: usize = 64;
const MAX_LINE_BYTES: usize = 255;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
pub enum Weekday {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

/// From the first hour up to, not including, the second. A window may run over midnight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hours {
    pub from: u8,
    pub until: u8,
}

impl Hours {
    fn valid(self) -> bool {
        self.from < 24 && (1..=24).contains(&self.until) && self.from != self.until
    }

    fn contain(self, hour: u8) -> bool {
        if self.from < self.until {
            (self.from..self.until).contains(&hour)
        } else {
            hour >= self.from || hour < self.until
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShopHours {
    pub npc: String,
    pub days: Vec<Weekday>,
    /// The whole day when absent.
    #[serde(default)]
    pub hours: Option<Hours>,
    /// What the NPC answers to a customer while the shop is closed, if it says anything.
    #[serde(default)]
    pub closed: Option<String>,
    pub sources: Vec<String>,
}

impl ShopHours {
    /// `weekday` counts from Monday as zero.
    pub fn open(&self, weekday: usize, hour: u8) -> bool {
        self.days.iter().any(|day| *day as usize == weekday)
            && self.hours.is_none_or(|hours| hours.contain(hour))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema: u8,
    shops: Vec<ShopHours>,
}

fn parse(source: &str) -> Result<Vec<ShopHours>, &'static str> {
    let document: Document = serde_json::from_str(source).map_err(|_| "shop hours data")?;
    if document.schema != 1 || document.shops.len() > MAX_SHOPS {
        return Err("shop hours bound");
    }
    let mut npcs = BTreeSet::new();
    for shop in &document.shops {
        if !shop.npc.starts_with("oteryn:npc.")
            || shop.npc.len() > 128
            || !npcs.insert(&shop.npc)
            || shop.sources.is_empty()
            || shop.sources.iter().any(String::is_empty)
        {
            return Err("shop hours identity");
        }
        let days: BTreeSet<_> = shop.days.iter().collect();
        if days.is_empty()
            || days.len() != shop.days.len()
            || shop.hours.is_some_and(|hours| !hours.valid())
            // All week round the clock is an ordinary shop.
            || (days.len() == 7 && shop.hours.is_none())
        {
            return Err("shop hours window");
        }
        if shop.closed.as_ref().is_some_and(|line| {
            line.is_empty() || line.len() > MAX_LINE_BYTES || line.chars().any(char::is_control)
        }) {
            return Err("shop hours line");
        }
    }
    Ok(document.shops)
}

fn shops() -> Result<&'static [ShopHours], &'static str> {
    static SHOPS: OnceLock<Result<Vec<ShopHours>, &'static str>> = OnceLock::new();
    SHOPS
        .get_or_init(|| parse(SOURCE))
        .as_ref()
        .map(Vec::as_slice)
        .map_err(|error| *error)
}

pub fn check() -> Result<(), &'static str> {
    shops().map(|_| ())
}

/// The hours of this NPC's shop; `None` for one that always trades.
pub fn hours(npc: &str) -> Result<Option<&'static ShopHours>, &'static str> {
    Ok(shops()?.iter().find(|shop| shop.npc == npc))
}

pub fn book_digest(previous: &str) -> String {
    if shops().is_ok_and(<[_]>::is_empty) {
        return previous.into();
    }
    Sha256::new()
        .chain_update(b"oteryn:shop-hours:v1\0")
        .chain_update(previous.as_bytes())
        .chain_update(SOURCE.as_bytes())
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROW: &str = r#"{"schema":1,"shops":[{"npc":"oteryn:npc.cillia","days":["Sunday"],"hours":{"from":18,"until":20},"closed":"Come back on Sunday.","sources":["fixture"]}]}"#;

    #[test]
    fn shipped_hours_load() -> Result<(), &'static str> {
        check()
    }

    #[test]
    fn a_shop_opens_on_its_days_within_its_hours() -> Result<(), &'static str> {
        let shop = &parse(ROW)?[0];
        for (weekday, hour, open) in [
            (6, 17, false),
            (6, 18, true),
            (6, 19, true),
            (6, 20, false),
            (5, 18, false),
            (0, 18, false),
        ] {
            assert_eq!(shop.open(weekday, hour), open, "{weekday} {hour}");
        }
        let whole = ROW.replace(r#""hours":{"from":18,"until":20},"#, "");
        let shop = &parse(&whole)?[0];
        assert!((0..24).all(|hour| shop.open(6, hour)));
        assert!((0..24).all(|hour| !shop.open(5, hour)));
        let night = ROW.replace(r#""from":18,"until":20"#, r#""from":22,"until":2"#);
        let shop = &parse(&night)?[0];
        let open: Vec<_> = (0..24).filter(|hour| shop.open(6, *hour)).collect();
        assert_eq!(open, [0, 1, 22, 23]);
        Ok(())
    }

    #[test]
    fn malformed_hours_are_refused() {
        for (from, to) in [
            (r#"["Sunday"]"#, "[]"),
            (r#"["Sunday"]"#, r#"["Sunday","Sunday"]"#),
            (r#"["Sunday"]"#, r#"["Holiday"]"#),
            (r#""from":18"#, r#""from":24"#),
            (r#""until":20"#, r#""until":18"#),
            (r#""until":20"#, r#""until":25"#),
            (r#""until":20"#, r#""until":0"#),
            ("Come back on Sunday.", ""),
            (r#"["fixture"]"#, "[]"),
            ("oteryn:npc.cillia", "cillia"),
        ] {
            assert!(parse(ROW).is_ok());
            assert!(parse(&ROW.replace(from, to)).is_err(), "{to}");
        }
    }
}

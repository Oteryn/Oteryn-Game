#[cfg(test)]
use super::*;
#[cfg(test)]
#[allow(unused_imports)]
use wire::gallery::{Entry, Kind, PAGE_SIZE};

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::cyclopedia_character::gallery::page;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    #[test]
    fn gallery_dispatch_pages_confirmed_choices_in_stable_order() -> Result<(), ()> {
        let entries = (0..25)
            .rev()
            .map(|i| Entry {
                kind: Kind::Outfit,
                key: format!("outfit/{i:02}"),
                look_type: i + 1,
            })
            .collect();
        let first = page(
            entries,
            wire::gallery::decode_request(&wire::gallery::request(0)).map_err(|_| ())?,
        )?;
        assert_eq!(first.total, 25);
        assert_eq!(first.entries.len(), PAGE_SIZE);
        assert_eq!(first.entries[0].look_type, 1);
        assert!(page(Vec::new(), 1).is_err());
        Ok(())
    }
}

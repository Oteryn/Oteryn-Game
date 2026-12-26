//! Crystal 201189f8, data-global/npc/mordecai.lua:38-101. Category membership
//! filters the admitted shop offers in the existing trade window.

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::mordecai_shop::{
    SHOP_JSON, parse_shop, shop,
};

#[cfg(test)]
mod tests {
    use super::*;

    // SHA-256 of the ordered table at 55bc1012, encoded as compact schema 1 JSON.
    #[test]
    fn mordecai_shop_matches_original_table() -> Result<(), String> {
        use sha2::{Digest, Sha256};
        let data = shop().map_err(Clone::clone)?;
        assert_eq!(
            data.categories
                .iter()
                .map(|c| c.items.len())
                .collect::<Vec<_>>(),
            [33, 16, 6, 1]
        );
        let bytes = serde_json::to_vec(data).map_err(|e| e.to_string())?;
        assert_eq!(
            Sha256::digest(bytes)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>(),
            "5edd740980dccbbb141a7f9789b26167cf3e927902662c861d95958c28425535"
        );
        Ok(())
    }

    #[test]
    fn rejects_duplicate_names_items_and_unknown_fields() -> Result<(), serde_json::Error> {
        let original: serde_json::Value = serde_json::from_str(SHOP_JSON)?;
        let mut doc = original.clone();
        doc["categories"][1]["name"] = original["categories"][0]["name"]
            .as_str()
            .unwrap_or_default()
            .to_ascii_uppercase()
            .into();
        assert!(parse_shop(&doc.to_string()).is_err());
        let mut doc = original.clone();
        doc["categories"][1]["items"][0] = original["categories"][0]["items"][0].clone();
        assert!(parse_shop(&doc.to_string()).is_err());
        let mut doc = original;
        doc["categories"][0]["extra"] = true.into();
        assert!(parse_shop(&doc.to_string()).is_err());
        Ok(())
    }
}

//! Imbuement descriptions from `rulesets/items/imbuements/descriptions.json`, decoded at
//! compile time. tools/content-migration/imbuement_catalogue.py writes the document from the
//! pinned Canary XML and the qualified catalogue.

#[cfg(test)]
mod tests {
    use sha2::{Digest, Sha256};

    #[test]
    fn the_embedded_document_is_the_reviewed_table() {
        let document = include_bytes!("../../../../../rulesets/items/imbuements/descriptions.json");
        assert_eq!(
            Sha256::digest(document)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>(),
            "e839ae8ee92f865b55e5c79564beef369799c87b4181b94a17cf639eae435ca2"
        );
    }
}

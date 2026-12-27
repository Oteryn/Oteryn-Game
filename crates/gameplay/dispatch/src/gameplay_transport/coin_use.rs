//! Native USE of a carried coin. The retained source distinguishes this from NPC exchange.
use super::connection::{UseCommand, UseOutcome};
use super::{ComposedFreshAdmission, item_view::ItemKey};
#[cfg(test)]
use crate::durability::DurabilityError;
#[cfg(test)]
use crate::durability::coin_exchange::{
    CoinExchangeFailure, MAGIC_CONVERTER_ACTIVE, MAGIC_CONVERTER_INACTIVE,
};
#[cfg(test)]
use crate::durability::item_mint::TypedDefinitionRef;
#[cfg(test)]
use crate::foundation::GameSessionId;
use crate::foundation::{CommandRef, ExactActorRef};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::coin_use::CONVERTER_COMMIT_LANE_BARRIER;
#[cfg(test)]
use oteryn_gameplay_dispatch_items::gameplay_transport::coin_use::{
    CONVERTERS, GOLD_COIN, converter_facts, exchange_refusal,
};
use oteryn_protocol_oteryn::world_object::UseDisposition;

/// Canary items.xml gives every coin converter form the same charges. The content definitions
/// and the admitted native profiles record the same count. The converters carry no temporal
/// or transform semantics, so their charge-only facts are formed here and the durable owner
/// pins them in the timed definitions on first write.

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn use_converter_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
    ) -> Option<Option<UseOutcome>> {
        self.items().use_converter_item(actor, command, item).await
    }

    #[cfg(test)]
    pub(super) async fn tick_magic_converter(&self, session: GameSessionId) -> bool {
        self.items().tick_magic_converter(session).await
    }

    pub(super) async fn use_gold_converter(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        converter: ItemKey,
        coin_item: ItemKey,
    ) -> Option<Result<UseOutcome, ()>> {
        self.items()
            .use_gold_converter(actor, command, converter, coin_item)
            .await
    }

    pub(super) async fn recover_coin_use(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        reference: CommandRef,
    ) -> Option<UseDisposition> {
        self.items()
            .recover_coin_use(permit, fence, reference)
            .await
    }

    pub(super) async fn use_coin(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
        replay_only: bool,
    ) -> Option<Option<UseOutcome>> {
        self.items()
            .use_coin(actor, command, item, replay_only)
            .await
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn keys() -> [&'static str; 4] {
        [
            CONVERTERS.gold_converter,
            CONVERTERS.temporary_gold_converter,
            MAGIC_CONVERTER_INACTIVE,
            MAGIC_CONVERTER_ACTIVE,
        ]
    }

    fn charges(semantics: &serde_json::Value) -> Option<u64> {
        semantics["charges"]["value"]["count"]["value"].as_u64()
    }

    #[test]
    fn definitive_rollback_keeps_a_retained_coin_use_recoverable() {
        for (issued, retained_item_use, expected) in [
            (true, false, Some(UseDisposition::Rejected)),
            (true, true, None),
            (false, true, None),
        ] {
            for error in [
                DurabilityError::CommitRejected,
                DurabilityError::CommitTransactionTimeout,
            ] {
                assert_eq!(
                    exchange_refusal(CoinExchangeFailure {
                        error,
                        issued,
                        retained_item_use,
                    })
                    .map(|outcome| outcome.disposition),
                    expected,
                );
            }
        }
    }

    #[test]
    fn converter_facts_match_content_charges() -> TestResult {
        let root = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../content/items/definitions"
        );
        let mut seen = 0;
        for path in std::fs::read_dir(root)? {
            let path = path?.path();
            let name = path.file_name().ok_or("name")?.to_string_lossy();
            if !name.starts_with("items-") {
                continue;
            }
            let document: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
            for record in document["records"].as_array().ok_or("records")? {
                let definition = &record["definition"];
                let key = definition["identity"]["key"].as_str().ok_or("key")?;
                if !keys().contains(&key) {
                    continue;
                }
                seen += 1;
                assert_eq!(
                    charges(&definition["semantics"]),
                    Some(u64::from(CONVERTERS.converter_charges)),
                    "{key}"
                );
                let typed = TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: key.into(),
                    revision_ref: definition["identity"]["revision"]
                        .as_str()
                        .ok_or("revision")?
                        .into(),
                };
                let facts = converter_facts(&typed).ok_or("facts")?;
                assert_eq!(facts.full.charges(), Some(CONVERTERS.converter_charges));
                assert_eq!(facts.full.remaining_ms(), None);
            }
        }
        assert_eq!(seen, keys().len());
        // The admitted native profiles carry the same budget the carried planner reads.
        let native: serde_json::Value = serde_json::from_slice(&std::fs::read(format!(
            "{root}/spell-native-profiles.json"
        ))?)?;
        let mut profiled = 0;
        for record in native["records"].as_array().ok_or("records")? {
            let key = record["production_definition"]["production_key"]
                .as_str()
                .ok_or("key")?;
            if keys().contains(&key) {
                profiled += 1;
                assert_eq!(
                    charges(&record["semantics"]),
                    Some(u64::from(CONVERTERS.converter_charges)),
                    "{key}"
                );
            }
        }
        assert_eq!(profiled, keys().len());
        let coin = TypedDefinitionRef {
            family: "Item".into(),
            production_key: GOLD_COIN.into(),
            revision_ref: "definition-r1".into(),
        };
        assert!(converter_facts(&coin).is_none());
        Ok(())
    }
}

//! A claim can require more free space than its actual contents weigh.
use super::DurabilityError;
use std::{collections::BTreeMap, num::NonZeroU64, sync::OnceLock};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Requirement {
    minimum_free_centi_oz: NonZeroU64,
    #[serde(rename = "source")]
    _source: String,
}

fn limits() -> Result<&'static BTreeMap<String, Requirement>, DurabilityError> {
    static LIMITS: OnceLock<Option<BTreeMap<String, Requirement>>> = OnceLock::new();
    LIMITS
        .get_or_init(|| {
            serde_json::from_str(include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/quests/reward-claim-capacity.json"
            )))
            .ok()
        })
        .as_ref()
        .ok_or(DurabilityError::InvalidStoredState)
}

pub(super) fn required(claim: &str, incoming: u64) -> Result<u64, DurabilityError> {
    Ok(limits()?.get(claim).map_or(incoming, |rule| {
        incoming.max(rule.minimum_free_centi_oz.get())
    }))
}

#[test]
fn minimum_cannot_discount_a_heavier_plan() -> Result<(), DurabilityError> {
    let limits = limits()?;
    assert!(!limits.is_empty());
    for (claim, rule) in limits {
        let minimum = rule.minimum_free_centi_oz.get();
        assert_eq!(required(claim, minimum - 1)?, minimum);
        assert_eq!(required(claim, minimum + 1)?, minimum + 1);
    }
    assert_eq!(required("unlisted", 1)?, 1);
    Ok(())
}

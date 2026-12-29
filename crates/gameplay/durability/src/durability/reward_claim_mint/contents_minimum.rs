//! An explicit source minimum can raise the free capacity required for a claim.
//! It never changes the carried weight of the minted items.
use std::{collections::BTreeMap, num::NonZeroU64, sync::LazyLock};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Requirements {
    #[serde(rename = "source")]
    _source: String,
    minimum_free_centi_oz: BTreeMap<String, NonZeroU64>,
}

#[allow(clippy::expect_used)]
static REQUIREMENTS: LazyLock<Requirements> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/interactions/reward-capacity.json"
    ))
    .expect("invalid reward capacity requirements")
});

pub(super) fn required(claim: &str, weight: u64) -> u64 {
    REQUIREMENTS
        .minimum_free_centi_oz
        .get(claim)
        .map_or(weight, |minimum| weight.max(minimum.get()))
}

#[test]
fn minimum_never_discounts_actual_weight() {
    for (claim, minimum) in &REQUIREMENTS.minimum_free_centi_oz {
        let minimum = minimum.get();
        assert_eq!(required(claim, minimum - 1), minimum);
        assert_eq!(required(claim, minimum + 1), minimum + 1);
    }
    assert_eq!(required("", 1), 1);
}

//! Crystal 201189f data/scripts/systems/item_tiers.lua:1-90 prices and
//! config.lua.dist:193-204 resource costs. Standard transfer gold uses the
//! donor tier, matching TibiaWiki Equipment Upgrade (revision 1205481).

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../content/items/forge-prices.json"),
    forge_class_caps: [u8; 5],
    forge_sliver_key: Key,
    exalted_core_key: Key,
    normal_fusion_dust: u32,
    convergence_fusion_dust: u32,
    normal_transfer_dust: u32,
    convergence_transfer_dust: u32,
    normal_fusion_success_percent: u8,
    boosted_success_percent: u8,
    protection_percent: u8,
    action_delay_ms: i64,
    prices: [(u8,u8,u64,u8,u64,u64);16],
);

#[test]
fn loads_forge_prices() -> Result<(), serde_json::Error> {
    let json: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../content/items/forge-prices.json"
    ))?;
    assert_eq!(
        json,
        serde_json::json!({
            "forge_class_caps": PROFILE.forge_class_caps,
            "forge_sliver_key": PROFILE.forge_sliver_key,
            "exalted_core_key": PROFILE.exalted_core_key,
            "normal_fusion_dust": PROFILE.normal_fusion_dust,
            "convergence_fusion_dust": PROFILE.convergence_fusion_dust,
            "normal_transfer_dust": PROFILE.normal_transfer_dust,
            "convergence_transfer_dust": PROFILE.convergence_transfer_dust,
            "normal_fusion_success_percent": PROFILE.normal_fusion_success_percent,
            "boosted_success_percent": PROFILE.boosted_success_percent,
            "protection_percent": PROFILE.protection_percent,
            "action_delay_ms": PROFILE.action_delay_ms,
            "prices": PROFILE.prices,
        })
    );
    Ok(())
}

pub(super) const BOOSTED_SUCCESS_PERCENT: u8 = PROFILE.boosted_success_percent;
pub(super) const PROTECTION_PERCENT: u8 = PROFILE.protection_percent;
pub const ACTION_DELAY_MS: i64 = PROFILE.action_delay_ms;
pub const FORGE_CLASS_CAPS: [u8; 5] = PROFILE.forge_class_caps;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ForgeReferencePrice {
    pub classification: u8,
    /// Result tier for fusion gold, donor tier for standard transfer gold.
    pub tier: u8,
    pub gold: u64,
    /// Indexed by receiver result tier for standard transfer.
    pub transfer_cores: u8,
    /// Guaranteed class-four fusion price; zero for classes without convergence.
    pub convergence_fusion_gold: u64,
    /// Guaranteed class-four transfer price; zero for classes without convergence.
    pub convergence_transfer_gold: u64,
}

const fn price(index: usize) -> ForgeReferencePrice {
    let (
        classification,
        tier,
        gold,
        transfer_cores,
        convergence_fusion_gold,
        convergence_transfer_gold,
    ) = PROFILE.prices[index];
    ForgeReferencePrice {
        classification,
        tier,
        gold,
        transfer_cores,
        convergence_fusion_gold,
        convergence_transfer_gold,
    }
}

pub const FORGE_REFERENCE_PRICES: [ForgeReferencePrice; 16] = {
    let mut rows = [price(0); 16];
    let mut i = 1;
    while i < rows.len() {
        rows[i] = price(i);
        i += 1;
    }
    rows
};

/// Native resource identities shared with the P19 influenced-creature supply path.
pub const FORGE_SLIVER_KEY: &str = PROFILE.forge_sliver_key;
pub const EXALTED_CORE_KEY: &str = PROFILE.exalted_core_key;
pub const NORMAL_FUSION_DUST: u32 = PROFILE.normal_fusion_dust;
pub const CONVERGENCE_FUSION_DUST: u32 = PROFILE.convergence_fusion_dust;
pub const NORMAL_TRANSFER_DUST: u32 = PROFILE.normal_transfer_dust;
pub const CONVERGENCE_TRANSFER_DUST: u32 = PROFILE.convergence_transfer_dust;
pub const NORMAL_FUSION_SUCCESS_PERCENT: u8 = PROFILE.normal_fusion_success_percent;

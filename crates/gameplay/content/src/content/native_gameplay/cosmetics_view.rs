//! The immutable cosmetics view of an admitted native artifact.
use super::{Arc, cosmetics_loader};
use crate::domain::appearance::{
    AppearanceContent, AppearanceSelection, EarnedCosmetic, Sex, UnlockFact,
};

/// Immutable decoded definitions and sorted identities from this exact native artifact.
/// This is borrowed data; ActiveGeneration remains the current admission authority.
#[derive(Debug, Clone)]
pub struct NativeCosmeticsView {
    pub(super) source_digest: [u8; 32],
    pub(super) content: Arc<cosmetics_loader::CosmeticsCandidate>,
    pub(super) outfit_keys: Arc<[String]>,
    pub(super) mount_keys: Arc<[String]>,
}
impl NativeCosmeticsView {
    pub fn source_digest(&self) -> [u8; 32] {
        self.source_digest
    }
    pub fn outfit_keys(&self) -> impl Iterator<Item = &str> {
        self.outfit_keys.iter().map(String::as_str)
    }
    pub fn mount_keys(&self) -> impl Iterator<Item = &str> {
        self.mount_keys.iter().map(String::as_str)
    }
}
impl std::ops::Deref for NativeCosmeticsView {
    type Target = cosmetics_loader::CosmeticsCandidate;
    fn deref(&self) -> &Self::Target {
        &self.content
    }
}
impl AppearanceContent<String> for NativeCosmeticsView {
    fn projection_fallback(&self, sex: Sex) -> Option<AppearanceSelection<String>> {
        Some(self.content.fallback(sex))
    }
    fn earned_grant_keys(&self) -> Vec<String> {
        let mut keys = self.content.earned_grant_keys();
        for selector in [17, 18] {
            if let Some(key) = self.drome_grant(selector) {
                keys.push(key.into());
            }
        }
        if let Some(offers) = crate::content::store_cosmetics::offers() {
            keys.extend(
                offers
                    .iter()
                    .filter(|offer| crate::content::store_cosmetics::compatible(self, offer))
                    .map(|offer| offer.key.clone()),
            );
        }
        keys.push(MARRIAGE_GRANT_KEY.into());
        keys.extend(
            DATA.grants
                .iter()
                .filter(|source| self.source_mount_admitted(source))
                .map(|source| source.grant.into()),
        );
        keys.sort();
        keys.dedup();
        keys
    }
    fn earned_unlock(
        &self,
        grant_key: &str,
        provenance: &str,
        target: EarnedCosmetic<'_>,
    ) -> UnlockFact {
        if let Some(fact) =
            crate::content::store_cosmetics::unlock(self, grant_key, provenance, target)
        {
            return fact;
        }
        if let Some(source) = DATA.grants.iter().find(|source| source.grant == grant_key) {
            let compatible = provenance == "crystal-9f5a72c-quest-rewards-v1"
                && target == EarnedCosmetic::Mount(source.mount)
                && self.source_mount_admitted(source);
            return if compatible {
                UnlockFact::Compatible
            } else {
                UnlockFact::Incompatible
            };
        }
        if grant_key == MARRIAGE_GRANT_KEY {
            let Ok(grants) = SPECIAL_GRANTS.as_ref() else {
                return UnlockFact::Incompatible;
            };
            let compatible = provenance == MARRIAGE_PROVENANCE
                && match target {
                    EarnedCosmetic::Outfit(key) => {
                        self.look_type(key, crate::domain::appearance::Sex::Male)
                            == Some(grants.marriage_male)
                            && self.look_type(key, crate::domain::appearance::Sex::Female)
                                == Some(grants.marriage_female)
                    }
                    _ => false,
                };
            return if compatible {
                UnlockFact::Compatible
            } else {
                UnlockFact::Incompatible
            };
        }
        if provenance == DROME_PROVENANCE {
            let Ok(grants) = SPECIAL_GRANTS.as_ref() else {
                return UnlockFact::Incompatible;
            };
            let compatible = match (grant_key, target) {
                (grant, EarnedCosmetic::Mount(key)) if grant == grants.mount_grant => self
                    .mount_metadata(key)
                    .is_some_and(|(look, _, _)| look == grants.mount_look),
                (grant, EarnedCosmetic::Outfit(key)) if grant == grants.outfit_grant => {
                    self.look_type(key, crate::domain::appearance::Sex::Female)
                        == Some(grants.outfit_female)
                        && self.look_type(key, crate::domain::appearance::Sex::Male)
                            == Some(grants.outfit_male)
                }
                _ => false,
            };
            return if compatible {
                UnlockFact::Compatible
            } else {
                UnlockFact::Incompatible
            };
        }
        self.content.earned_unlock(grant_key, provenance, target)
    }
    fn earned_unlock_for_sex(
        &self,
        grant_key: &str,
        provenance: &str,
        target: EarnedCosmetic<'_>,
        sex: crate::domain::appearance::Sex,
    ) -> UnlockFact {
        if grant_key == MARRIAGE_GRANT_KEY
            || DATA.grants.iter().any(|source| source.grant == grant_key)
            || provenance == DROME_PROVENANCE
            || provenance == crate::content::store_cosmetics::PROVENANCE
        {
            self.earned_unlock(grant_key, provenance, target)
        } else {
            self.content
                .earned_unlock_for_sex(grant_key, provenance, target, sex)
        }
    }
    fn palette_size(&self) -> u16 {
        self.content.palette_size()
    }
    fn outfit_addon_count(&self, key: &String) -> Option<u8> {
        self.content.outfit_addon_count(key)
    }
    fn outfit_is_starter(&self, key: &String, sex: crate::domain::appearance::Sex) -> bool {
        self.content.outfit_is_starter(key, sex)
    }
    fn addon_is_starter(
        &self,
        key: &String,
        sex: crate::domain::appearance::Sex,
        addon: u8,
    ) -> bool {
        self.content.addon_is_starter(key, sex, addon)
    }
    fn mount_exists(&self, key: &String) -> bool {
        self.content.mount_exists(key)
    }
}

// Crystal 201189f data/XML/mounts.xml:211,231; data/XML/outfits.xml:112,244.
// These are explicit grant mappings against already admitted native definitions.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceMountGrant<'a> {
    mount: &'a str,
    grant: &'a str,
    look: u32,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalogue<'a> {
    #[serde(rename = "source")]
    _source: String,
    #[serde(borrow)]
    grants: [SourceMountGrant<'a>; 13],
}

// Malformed embedded data is a build defect.
#[allow(clippy::expect_used)]
static DATA: std::sync::LazyLock<Catalogue<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/cosmetics/source-mount-grants.json"
    ))
    .expect("invalid embedded source-mount-grants")
});

#[test]
fn embedded_rows_preserve_source_invariants() {
    assert_eq!(DATA.grants.len(), 13);
    assert!(DATA.grants.iter().enumerate().all(|(i, row)| {
        !DATA.grants[..i]
            .iter()
            .any(|other| other.grant == row.grant)
    }));
}

impl NativeCosmeticsView {
    fn source_mount_admitted(&self, source: &SourceMountGrant<'_>) -> bool {
        self.mount_metadata(source.mount)
            .is_some_and(|(look, _, _)| look == source.look)
    }
}

pub const DROME_PROVENANCE: &str = "crystal-201189f-tibiadrome-v1";
impl NativeCosmeticsView {
    pub fn drome_grant(&self, selector: u8) -> Option<&'static str> {
        let grants = SPECIAL_GRANTS.as_ref().ok()?;
        match selector {
            value
                if value == grants.mount_selector
                    && self.mount_keys().any(|key| {
                        self.mount_metadata(key)
                            .is_some_and(|(look, _, _)| look == grants.mount_look)
                    }) =>
            {
                Some(&grants.mount_grant)
            }
            value
                if value == grants.outfit_selector
                    && self.outfit_keys().any(|key| {
                        self.look_type(key, crate::domain::appearance::Sex::Female)
                            == Some(grants.outfit_female)
                            && self.look_type(key, crate::domain::appearance::Sex::Male)
                                == Some(grants.outfit_male)
                    }) =>
            {
                Some(&grants.outfit_grant)
            }
            _ => None,
        }
    }
}

// Crystal201189f outfits.xml:52,184; Lynda grants both base looks at engagement.
pub const MARRIAGE_GRANT_KEY: &str = "oteryn:appearance-grant/npc/lynda/newly-wed-base";
pub const MARRIAGE_PROVENANCE: &str = "crystal-201189f-lynda-marriage-v1";

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SpecialGrants {
    marriage_male: u32,
    marriage_female: u32,
    mount_look: u32,
    outfit_female: u32,
    outfit_male: u32,
    mount_selector: u8,
    outfit_selector: u8,
    mount_grant: String,
    outfit_grant: String,
}

static SPECIAL_GRANTS: std::sync::LazyLock<Result<SpecialGrants, serde_json::Error>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/cosmetics/special-grants.json"
        ))
    });

#[test]
fn special_grants_loads() -> Result<(), &'static serde_json::Error> {
    let data = SPECIAL_GRANTS.as_ref()?;
    assert_ne!(data.mount_selector, data.outfit_selector);
    assert_ne!(data.mount_grant, data.outfit_grant);
    Ok(())
}

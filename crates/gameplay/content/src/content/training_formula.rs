//! Immutable source-qualified build training profile.
use crate::domain::character_build::{BuildFormula, MAX_BUILD_LEVEL, skill_tries_required};
use serde::Deserialize;
use sha2::{Digest, Sha256};

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../rulesets/training/published-overrides.json"),
    monk_mana_multiplier: Key,
    none_mana_multiplier: Key,
    monk_skill_multipliers: [Key; 7],
    knight_first_level: u16,
    knight_magic_thresholds: [u64; 5],
    paladin_first_level: u16,
    paladin_magic_thresholds: [u64; 24],
);

#[test]
fn loads_published_overrides() -> Result<(), serde_json::Error> {
    let json: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../rulesets/training/published-overrides.json"
    ))?;
    assert_eq!(
        json,
        serde_json::json!({
            "monk_mana_multiplier": PROFILE.monk_mana_multiplier,
            "none_mana_multiplier": PROFILE.none_mana_multiplier,
            "monk_skill_multipliers": PROFILE.monk_skill_multipliers,
            "knight_first_level": PROFILE.knight_first_level,
            "knight_magic_thresholds": PROFILE.knight_magic_thresholds,
            "paladin_first_level": PROFILE.paladin_first_level,
            "paladin_magic_thresholds": PROFILE.paladin_magic_thresholds,
        })
    );
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrainingError {
    InvalidProfile,
    UnknownVocation,
    InvalidBuild,
    StaleTime,
    StaleReceipt,
}
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceFile {
    path: String,
    sha256: String,
}
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    repository: String,
    revision: String,
    files: Vec<SourceFile>,
}
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VocationProfile {
    pub key: String,
    pub mana_multiplier: String,
    pub skill_multipliers: [String; 7],
}
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    schema: String,
    source: Source,
    pub magic_base: u16,
    pub skill_bases: [u16; 7],
    multiplier_storage: String,
    pub vocations: Vec<VocationProfile>,
}
#[derive(Debug, Clone)]
pub struct CompiledTrainingFormula {
    pub profile: Profile,
    pub content_revision: String,
    pub digest: [u8; 32],
}
impl CompiledTrainingFormula {
    pub fn from_profile(bytes: &[u8], content_revision: &str) -> Result<Self, TrainingError> {
        if bytes.len() > 32768
            || content_revision.is_empty()
            || content_revision.len() > 128
            || !content_revision.bytes().all(|b| b.is_ascii_graphic())
        {
            return Err(TrainingError::InvalidProfile);
        }
        let profile: Profile =
            serde_json::from_slice(bytes).map_err(|_| TrainingError::InvalidProfile)?;
        // This independently qualified extraction is evidence, never the active
        // runtime artifact. The Content caller still owns bytes/pin/revision.
        let evidence: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../tools/content-schema/native-gameplay/build-training.json"
        ))
        .map_err(|_| TrainingError::InvalidProfile)?;
        let supplied: serde_json::Value =
            serde_json::from_slice(bytes).map_err(|_| TrainingError::InvalidProfile)?;
        if supplied != evidence
            || profile.schema != "OTERYN_BUILD_TRAINING_PROFILE/v1"
            || profile.multiplier_storage != "ieee754_binary32"
            || profile.magic_base != 1600
            || profile.vocations.len() != 11
            || profile.source.files.len() != 3
            || profile.source.repository != "opentibiabr/canary"
            || profile.source.revision.len() != 40
            || profile
                .source
                .files
                .iter()
                .any(|f| f.path.is_empty() || f.sha256.len() != 64)
        {
            return Err(TrainingError::InvalidProfile);
        }
        for v in &profile.vocations {
            for value in std::iter::once(&v.mana_multiplier).chain(v.skill_multipliers.iter()) {
                let value = value
                    .parse::<f32>()
                    .map_err(|_| TrainingError::InvalidProfile)?;
                if !value.is_finite() || value <= 0.0 {
                    return Err(TrainingError::InvalidProfile);
                }
            }
        }
        let digest = Sha256::new()
            .chain_update(b"oteryn:build-training:v1\0")
            .chain_update(b"global-monk-formulae-1205374\0")
            .chain_update(b"tibiawiki-magic-level-table-209576\0")
            .chain_update(bytes)
            .chain_update(content_revision.as_bytes())
            .finalize()
            .into();
        Ok(Self {
            profile,
            content_revision: content_revision.to_owned(),
            digest,
        })
    }
    pub fn content_revision(&self) -> &str {
        &self.content_revision
    }
}

impl BuildFormula for CompiledTrainingFormula {
    fn required(&self, vocation: &str, family: usize, level: u16) -> Option<u64> {
        let v = self.profile.vocations.iter().find(|v| v.key == vocation)?;
        let base = base_vocation(vocation);
        if family == 0 {
            if !(1..=MAX_BUILD_LEVEL).contains(&level) {
                return None;
            }
            if let Some(required) = published_magic_threshold(base, level) {
                return Some(required);
            }
            // TibiaWiki Formulae r1205374 uses decimal vocation factors.
            let multiplier = match base {
                "monk" => PROFILE.monk_mana_multiplier,
                "none" => PROFILE.none_mana_multiplier,
                _ => v.mana_multiplier.as_str(),
            }
            .parse::<f64>()
            .ok()?;
            let value = (f64::from(self.profile.magic_base)
                * multiplier.powf(f64::from(level - 1)))
            .round();
            (value.is_finite() && value < 9_223_372_036_854_775_808.0).then_some(value as u64)
        } else {
            // SKILLS-0 §2: a promoted vocation trains skills with its base vocation's row (the
            // pinned elite_knight row swaps fist and distance, a Canary data error).
            let v = self.profile.vocations.iter().find(|row| row.key == base)?;
            let index = family.checked_sub(1)?;
            // C11PKG owner decision 2026-10-30, TibiaWiki Formulae r1205374.
            // Preserve the pinned Canary extraction and its binary32 storage semantics;
            // Global supersedes only the monk skill row, for both promotions.
            let multiplier = if base == "monk" {
                *PROFILE.monk_skill_multipliers.get(index)?
            } else {
                v.skill_multipliers.get(index)?.as_str()
            }
            .parse::<f32>()
            .ok()?;
            skill_tries_required(
                *self.profile.skill_bases.get(index)?,
                f64::from(multiplier),
                level,
            )
        }
    }
    fn legacy_mana_required(&self, vocation: &str, level: u16) -> Option<u64> {
        if !(1..=MAX_BUILD_LEVEL).contains(&level) {
            return None;
        }
        let v = self
            .profile
            .vocations
            .iter()
            .find(|row| row.key == vocation)?;
        // Match the original binary32 promotion and truncation exactly.
        let multiplier = f64::from(v.mana_multiplier.parse::<f32>().ok()?);
        let value = f64::from(self.profile.magic_base) * multiplier.powf(f64::from(level - 1));
        (value.is_finite() && value < 9_223_372_036_854_775_808.0).then_some(value.floor() as u64)
    }

    fn digest(&self) -> [u8; 32] {
        self.digest
    }
    fn content_revision(&self) -> &str {
        &self.content_revision
    }
}

/// High-level entries in TibiaWiki BR Magic Level Table r209576 differ from
/// rounding the formula to the nearest integer. None shares the Knight factor.
fn published_magic_threshold(vocation: &str, level: u16) -> Option<u64> {
    const KNIGHT: [u64; 5] = PROFILE.knight_magic_thresholds;
    const PALADIN: [u64; 24] = PROFILE.paladin_magic_thresholds;
    let (first, thresholds): (u16, &[u64]) = match vocation {
        "knight" | "none" => (PROFILE.knight_first_level, &KNIGHT),
        "paladin" => (PROFILE.paladin_first_level, &PALADIN),
        _ => return None,
    };
    thresholds
        .get(usize::from(level.checked_sub(first)?))
        .copied()
}

/// The base vocation used to look up shared training rules for promotions.
fn base_vocation(vocation: &str) -> &str {
    match vocation {
        "elder_druid" => "druid",
        "elite_knight" => "knight",
        "exalted_monk" => "monk",
        "master_sorcerer" => "sorcerer",
        "royal_paladin" => "paladin",
        other => other,
    }
}

#[cfg(test)]
mod monk_training_tests {
    use super::*;
    #[test]
    fn magic_level_thresholds_match_tibiawiki_table() -> Result<(), Box<dyn std::error::Error>> {
        let formula = CompiledTrainingFormula::from_profile(
            include_bytes!(
                "../../../../../tools/content-schema/native-gameplay/build-training.json"
            ),
            "content-1",
        )
        .map_err(|error| format!("{error:?}"))?;
        // TibiaWiki BR Magic Level Table, revision 209576, in target level order.
        // The Knight column exceeds the signed progress bound from level 35 onward.
        for (vocations, column) in [
            (
                ["druid", "elder_druid", "sorcerer", "master_sorcerer"].as_slice(),
                "
                1600 1760 1936 2130 2343 2577 2834 3118 3430 3773 4150 4565 5021 5524 6076 6684 7352
                8087 8896 9785 10764 11840 13024 14327 15760 17336 19069 20976 23074 25381 27919
                30711 33782 37160 40876 44964 49460 54406 59847 65832 72415 79656 87622 96384 106023
                116625 128287 141116 155228 170750 187825 206608 227269 249996 274995 302495 332744
                366018 402620 442882 487171 535888 589476 648424 713267 784593 863052 949358 1044293
                1148723 1263595 1389955 1528950 1681845 1850030 2035033 2238536 2462389 2708628
                2979491 3277440 3605184 3965703 4362273 4798500 5278350 5806185 6386804 7025484
                7728033 8500836 9350920 10286012 11314613 12446074 13690682 15059750 16565725
                18222297 20044527
            ",
            ),
            (
                &["knight", "elite_knight"],
                "
                1600 4800 14400 43200 129600 388800 1166400 3499200 10497600 31492800 94478400
                283435200 850305600 2550916800 7652750400 22958251200 68874753600 206624260800
                619872782400 1859618347200 5578855041600 16736565124800 50209695374400
                150629086123200 451887258369600 1355661775108800 4066985325326400 12200955975979200
                36602867927937600 109808603783813000 329425811351438000 988277434054315000
                2964832302162950000 8894496906488840000
            ",
            ),
            (
                &["paladin", "royal_paladin"],
                "
                1600 2240 3136 4390 6147 8605 12047 16866 23613 33058 46281 64793 90710 126994
                177792 248909 348473 487862 683006 956209 1338692 1874169 2623836 3673371 5142720
                7199807 10079730 14111622 19756271 27658780 38722292 54211208 75895692 106253969
                148755556 208257778 291560890 408185246 571459344 800043082 1120060315 1568084440
                2195318217 3073445503 4302823704 6023953186 8433534461 11806948245 16529727543
                23141618560 32398265984 45357572377 63500601328 88900841859 124461178603
                174245650044 243943910061 341521474086 478130063720 669382089208 937134924891
                1311988894848 1836784452787 2571498233902 3600097527463 5040136538448 7056191153827
                9878667615357 13830134661500 19362188526101 27107063936541 37949889511157
                53129845315620 74381783441868 104134496818615 145788295546061 204103613764485
                285745059270279 400043082978390 560060316169746 784084442637645 1097718219692700
                1536805507569780 2151527710597700 3012138794836780 4216994312771490 5903792037880080
                8265308853032110 11571432394245000 16200005351942900 22680007492720100
                31752010489808200 44452814685731400 62233940560024000 87127516784033500
                121978523497647000 170769932896706000 239077906055388000 334709068477543000
                468592695868560000
            ",
            ),
        ] {
            let mut values = column.split_whitespace();
            for level in 1..=100 {
                let expected = values.next().map(str::parse::<u64>).transpose()?;
                for vocation in vocations {
                    assert_eq!(
                        formula.required(vocation, 0, level),
                        expected,
                        "{vocation} magic level {level}",
                    );
                }
            }
            assert_eq!(values.next(), None);
        }
        Ok(())
    }

    #[test]
    fn global_monk_skill_tries_use_formulae_1205374_for_both_promotions()
    -> Result<(), TrainingError> {
        let formula = CompiledTrainingFormula::from_profile(
            include_bytes!(
                "../../../../../tools/content-schema/native-gameplay/build-training.json"
            ),
            "content-1",
        )?;
        for vocation in ["monk", "exalted_monk"] {
            for (index, expected) in [129, 1446, 1446, 1446, 1729, 404, 51]
                .into_iter()
                .enumerate()
            {
                assert_eq!(
                    formula.required(vocation, index + 1, 21),
                    Some(expected),
                    "{vocation} family {index}"
                );
            }
        }
        Ok(())
    }
}

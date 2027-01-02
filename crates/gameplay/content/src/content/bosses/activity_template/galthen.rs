//! Exact Crystal Galthen BossLever closure; no generic unknown-hook admission.
use super::*;

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../../../content/encounters/bosses/galthen-roles.json"),
    yselda: Key,
    sapling_profile: Key,
);

pub const YSELDA: &str = PROFILE.yselda;
pub const SAPLING_PROFILE: &str = PROFILE.sapling_profile;

// Crystal 201189f item_unmovable.lua:103–106. The map objects occupy the
// original cells. The live targets use the nearest admitted cell to each.

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalogue {
    #[serde(rename = "source")]
    _source: String,
    saplings: [[i32; 3]; 4],
    placement_offsets: [(i32, i32); 9],
}

// Malformed embedded data is a build defect.
#[allow(clippy::expect_used)]
static DATA: std::sync::LazyLock<Catalogue> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../../content/encounters/bosses/galthen.json"
    ))
    .expect("invalid embedded galthen")
});

#[test]
fn embedded_rows_preserve_source_invariants() {
    assert_eq!(DATA.saplings.len(), 4);
    assert_eq!(
        DATA.placement_offsets
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        9
    );
    assert!(
        DATA.saplings
            .iter()
            .enumerate()
            .all(|(i, row)| !DATA.saplings[..i].iter().any(|other| other == row))
    );
}

pub(super) fn yselda(candidate: &BossLeverCandidate) -> bool {
    candidate.creature_key.as_deref() == Some(YSELDA)
        && candidate.path
            == "data-global/scripts/quests/adventures_of_galthen/actions_megasylvan_yselda.lua"
        && candidate.sha256 == "05364bbfda9d9a6cb980de237face8c576286c82ff8523eac9705a5d79b6958b"
        && candidate.required_callbacks.is_empty()
        && candidate.blockers.is_empty()
}

pub(super) fn saplings(
    project: impl Fn([i32; 3]) -> Result<LogicalCell, ActivityTemplateRefusal>,
    admits: impl Fn(LogicalCell) -> bool,
) -> Result<Vec<LogicalCell>, ActivityTemplateRefusal> {
    let mut positions = Vec::with_capacity(DATA.saplings.len());
    for source in DATA.saplings {
        let origin = project(source)?;
        let position = DATA
            .placement_offsets
            .into_iter()
            .map(|(dx, dy)| LogicalCell {
                x: origin.x + dx,
                y: origin.y + dy,
                z: origin.z,
            })
            .find(|cell| admits(*cell) && !positions.contains(cell))
            .ok_or(ActivityTemplateRefusal::UnknownPlacement)?;
        positions.push(position);
    }
    Ok(positions)
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BossCallbackSourceClosure {
    pub monster_path: String,
    pub monster_sha256: String,
}

/// Crystal boss_lever.lua:337-338 installs SimpleTeleport with no condition.
/// teleport.lua:5-27 accepts only Players and emits effect 11 at the landing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QualifiedBossExitTeleporter {
    pub(super) trigger: LogicalCell,
    pub(super) destination: LogicalCell,
    pub(super) death_portal: Option<u16>,
}
impl QualifiedBossExitTeleporter {
    pub fn trigger(self) -> LogicalCell {
        self.trigger
    }
    pub fn death_portal(self) -> Option<u16> {
        self.death_portal
    }
    pub fn destination(self) -> LogicalCell {
        self.destination
    }
}

pub(super) fn exact_closure(candidate: &BossLeverCandidate) -> bool {
    let Some(proof) = &candidate.source_callback_closure else {
        return false;
    };
    let (suffix, lever, monster, profile, trigger) = match candidate.creature_key.as_deref() {
        Some(galthen_activity::AHAU) => (
            "ahau",
            "637e8b3bac91884d5fc64be387847de05c5ad5fdaa2283134fd6f5777777911d",
            "7cadc3ac4adc02a216df390e566704317470fc359c895de735041c296368e8c6",
            "bcbcb86ca93364c98266cadf211cc5db18492ead42df59a04b57fe412e24f2c2",
            Some(galthen_activity::AHAU_EXIT),
        ),
        Some(galthen_activity::MITMAH) => (
            "mitmah_vanguard",
            "47896b61cb0b2d1a4f04c72c9330cce5a4e3a885a1069117eeab5cf5150c170a",
            "bb631589f2d316ad907ed3a2fa0bdfacbae29d0fe9ab1909805e39e6c0e8855e",
            "3d929403724200e6852bf8013f3bfc4aa6c73fb7b940f872fc260aa12143e6fa",
            None,
        ),
        _ => return false,
    };
    candidate.path
        == format!("data-global/scripts/quests/adventures_of_galthen/actions_{suffix}.lua")
        && candidate.sha256 == lever
        && proof.monster_path == format!("data-global/monster/bosses/{suffix}.lua")
        && proof.monster_sha256 == monster
        && candidate.native_profile_sha256.as_deref() == Some(profile)
        && candidate.source_exit_teleporter == trigger
        && candidate.required_callbacks == ["BossLeverOnDeath"]
        && candidate.callbacks_known
        && candidate.blockers.is_empty()
}

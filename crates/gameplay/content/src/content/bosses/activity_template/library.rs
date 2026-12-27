//! Room-specific facts from the pinned Crystal levers and creature scripts.
use super::{
    ActivityTemplateRefusal, BossLeverCandidate, LogicalCell, QualifiedActivityRoomTemplate,
};
use crate::content::{
    CollisionClass, QualifiedNativeEntryRoom,
    native_cell_lookup::NativeMovementCollisionIndex,
    native_gameplay::{CreatureProfileRecord, NativeGameplayState},
    project::ProjectV2AuthoringProfileData,
};

mod source {
    oteryn_gameplay_domain::content_profile!(
        include_str!("../../../../../../../content/encounters/bosses/library.json"),
        brainstealer: Key,
        ghulosh: Key,
        ghulosh_template: Key,
        deathgaze: Key,
        death_beam: Key,
        bone_jaw: Key,
        book: Key,
        concentrated_death: Key,
        death_callback: Key,
        book_position: [i32; 3],
        brain_parasite: Key,
        brain_parasite_limit: u32,
        bone_jaw_position: [i32; 3],
        ghulosh_position: [i32; 3],
    );
    pub const BRAINSTEALER: &str = PROFILE.brainstealer;
    pub const GHULOSH: &str = PROFILE.ghulosh;
    pub const GHULOSH_TEMPLATE: &str = PROFILE.ghulosh_template;
    pub const DEATHGAZE: &str = PROFILE.deathgaze;
    pub const DEATH_BEAM: &str = PROFILE.death_beam;
    pub const BONE_JAW: &str = PROFILE.bone_jaw;
    pub const BOOK: &str = PROFILE.book;
    pub const CONCENTRATED_DEATH: &str = PROFILE.concentrated_death;
    pub const DEATH_CALLBACK: &str = PROFILE.death_callback;
    pub const BOOK_POSITION: [i32; 3] = PROFILE.book_position;
    pub const BRAIN_PARASITE: &str = PROFILE.brain_parasite;
    pub const BRAIN_PARASITE_LIMIT: u32 = PROFILE.brain_parasite_limit;
    pub const BONE_JAW_POSITION: [i32; 3] = PROFILE.bone_jaw_position;
    pub const GHULOSH_POSITION: [i32; 3] = PROFILE.ghulosh_position;
}
pub use source::*;

#[test]
fn library_bosses_loads() {
    const { assert!(BRAIN_PARASITE_LIMIT > 0) };
    assert_ne!(BOOK_POSITION, BONE_JAW_POSITION);
}
pub const INITIAL_CREATURES: [(&str, [i32; 3]); 2] =
    [(BONE_JAW, BONE_JAW_POSITION), (BOOK, BOOK_POSITION)];

const BRAIN_LEVER: &str = "data-global/scripts/actions/bosses_levers/the_brainstealer.lua";
const GHULOSH_LEVER: &str = "data-global/scripts/actions/bosses_levers/ghulosh.lua";
const BRAIN_LEVER_HASH: &str = "f1b75c267fc976cdc528d577a32ec766a6a9dab47f3a6040e56cdd38ea0d7c1f";
const GHULOSH_LEVER_HASH: &str = "d534e0a5f5b24fb91e8cfaeed311c1faeb8b9fa4baf52de6ab5a7f3867e25fa9";

pub(super) fn resolve_capture(candidate: &mut BossLeverCandidate) {
    match (
        candidate.creature_key.as_deref(),
        candidate.path.as_str(),
        candidate.sha256.as_str(),
    ) {
        // Crystal and Canary 47dfd51f are byte-identical. The generic
        // BossLeverOnDeath is installed by the source helper.
        (Some(BRAINSTEALER), BRAIN_LEVER, BRAIN_LEVER_HASH) => {
            candidate.callbacks_known = true;
            candidate.required_callbacks = vec!["BossLeverOnDeath".into()];
        }
        // Crystal ghulosh.lua:1,6,9-19,29-32. Record the resolved literal
        // while retaining the custom setup and callbacks in qualification.
        (Some(GHULOSH), GHULOSH_LEVER, GHULOSH_LEVER_HASH) => {
            candidate.boss_position = Some(GHULOSH_POSITION);
            candidate.complete_literal_layout = true;
            candidate.callbacks_known = true;
            candidate.required_callbacks = ["BossLeverOnDeath", DEATH_CALLBACK, "ghuloshThink"]
                .map(str::to_owned)
                .into();
        }
        _ => (),
    }
}

pub(super) fn implements_ghulosh(candidate: &BossLeverCandidate, hook: &str) -> bool {
    candidate.creature_key.as_deref() == Some(GHULOSH)
        && candidate.path == GHULOSH_LEVER
        && candidate.sha256 == GHULOSH_LEVER_HASH
        && matches!(
            hook,
            "config.createFunction" | "extra_monster_closure" | DEATH_CALLBACK | "ghuloshThink"
        )
}

pub(super) fn brainstealer_abilities_closed(
    native: &NativeGameplayState,
    record: &CreatureProfileRecord,
) -> bool {
    // Crystal the_brainstealer.lua:27-32. One native summon entry; its
    // admitted child must have a complete profile of its own.
    let Some(ProjectV2AuthoringProfileData::Behavior(behavior)) =
        record.behavior.as_ref().map(|profile| &profile.data)
    else {
        return false;
    };
    let Some(summons) = &behavior.summons else {
        return false;
    };
    let [summon] = summons.entries.as_slice() else {
        return false;
    };
    summons.max_summons == BRAIN_PARASITE_LIMIT
        && summon.creature.key == BRAIN_PARASITE
        && super::super::primal_closure::abilities_closed_with_summons(record)
        && native.creature_profiles().records.iter().any(|child| {
            child.profile.target == summon.creature
                && super::super::primal_closure::abilities_closed(child)
        })
}

pub(super) fn qualify_ghulosh(
    room: &QualifiedNativeEntryRoom,
    native: &NativeGameplayState,
) -> Result<(), ActivityTemplateRefusal> {
    use ActivityTemplateRefusal as R;
    // These authored anchors are for the retained World bundle's source frame.
    if !matches!(
        room.movement_cells().index(),
        NativeMovementCollisionIndex::Bundle(_)
    ) || room.source_world().is_some()
    {
        return Err(R::SourceMapUnavailable);
    }
    for (_, [x, y, z]) in INITIAL_CREATURES {
        let movement = room.movement_cells();
        if movement
            .index()
            .lookup(movement.scope(), LogicalCell { x, y, z })
            .ok()
            != Some(CollisionClass::Walkable)
        {
            return Err(R::UnknownPlacement);
        }
    }
    for creature in [BONE_JAW, BOOK, CONCENTRATED_DEATH, DEATHGAZE] {
        let profile = native
            .creature_profiles()
            .records
            .iter()
            .find(|record| record.profile.target.key == creature)
            .ok_or(R::CreatureClosureUnavailable)?;
        if !super::super::primal_closure::abilities_closed(profile) {
            return Err(R::CreatureClosureUnavailable);
        }
    }
    Ok(())
}

impl QualifiedActivityRoomTemplate {
    pub fn is_ghulosh(&self) -> bool {
        self.creature_key() == GHULOSH
            && self.source_path() == GHULOSH_LEVER
            && self.source_sha256() == GHULOSH_LEVER_HASH
    }

    pub fn library_creature_slots(&self) -> usize {
        if self.is_ghulosh() {
            // Boss, initial helpers, and one birth while its predecessor's
            // committed death still owns its carrier slot.
            INITIAL_CREATURES.len() + 2
        } else if self.creature_key() == BRAINSTEALER && self.source_sha256() == BRAIN_LEVER_HASH {
            // Crystal the_brainstealer.lua:27-32. Boss and up to two Brain Parasites.
            1 + BRAIN_PARASITE_LIMIT as usize
        } else {
            0
        }
    }
}

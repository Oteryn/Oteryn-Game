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

pub const BRAINSTEALER: &str = "oteryn:creature.the_brainstealer";
pub const GHULOSH: &str = "oteryn:creature.ghulosh";
pub const GHULOSH_TEMPLATE: &str = "oteryn:room.boss.ghulosh";
pub const DEATHGAZE: &str = "oteryn:creature.ghulosh_deathgaze";
pub const DEATH_BEAM: &str = "oteryn:ability.creature.ghulosh_deathgaze.attack-2";
pub const BONE_JAW: &str = "oteryn:creature.bone_jaw";
pub const BOOK: &str = "oteryn:creature.the_book_of_death";
pub const CONCENTRATED_DEATH: &str = "oteryn:creature.concentrated_death";
pub const DEATH_CALLBACK: &str = "ghuloshDeath";
pub const BOOK_POSITION: [i32; 3] = [32755, 32716, 10];
pub const INITIAL_CREATURES: [(&str, [i32; 3]); 2] =
    [(BONE_JAW, [32755, 32721, 10]), (BOOK, BOOK_POSITION)];

const BRAIN_PARASITE: &str = "oteryn:creature.brain_parasite";
const BRAIN_PARASITE_LIMIT: u32 = 2;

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
            candidate.boss_position = Some([32756, 32720, 10]);
            candidate.complete_literal_layout = true;
            candidate.callbacks_known = true;
            candidate.required_callbacks = ["BossLeverOnDeath", DEATH_CALLBACK, "ghuloshThink"]
                .map(str::to_owned)
                .into();
        }
        _ => return,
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

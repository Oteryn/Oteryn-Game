//! Core part of `gameplay_transport::skill_progress`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::connection::AdmittedSession;
use crate::foundation::CommandId;
use crate::foundation::CommandRef;
use crate::gameplay_transport::AdmissionOwners;
use oteryn_protocol_oteryn::skill_progress::CAPABILITY_SKILL_PROGRESS_V1;
use oteryn_protocol_oteryn::skill_progress::SkillProgress;
use oteryn_protocol_oteryn::skill_progress::SkillProgressSnapshot;

impl AdmissionOwners<'_, '_, '_> {
    pub async fn skill_progress_page(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
    ) -> Option<Vec<u8>> {
        if !admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_SKILL_PROGRESS_V1)
        {
            return None;
        }
        let fence = admitted.item_fence?;
        if fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
        {
            return None;
        }
        let native = self.active_generation?.native_gameplay()?;
        let formula = native.training_formula()?;
        let command = CommandRef::new(admitted.game_session_id, CommandId::new(command_id).ok()?);
        // Extend the existing session/content-fenced Character build owner. Its one transaction
        // resolves the account from the Character, reads the Platform projection and
        // returns the trained build; this query never awards points or trains a skill.
        let (build, _) = self
            .root
            .read_loyalty_build_state(
                self.character,
                self.holder,
                &fence,
                command,
                native.source_digest(),
            )
            .await
            .ok()?;
        let skills = std::array::from_fn(|family| {
            let (level, progress) = if family == 0 {
                build.magic()
            } else {
                build.skills()[family - 1]
            };
            project_skill(
                formula,
                build.vocation(),
                family,
                level,
                progress,
                build.legacy_mana(),
            )
        });
        SkillProgressSnapshot { skills }.encode()
    }
}

/// Crystal player.cpp:3799-3809 rounds to the nearest hundredth of a percent.
/// The integer numerator also handles every bounded durable progress value without overflow.
pub fn project_skill(
    formula: &impl oteryn_gameplay_domain::domain::character_build::BuildFormula,
    vocation: &str,
    family: usize,
    level: u16,
    progress: u64,
    legacy_mana: bool,
) -> SkillProgress {
    let required = level
        .checked_add(1)
        .and_then(|next| formula.stored_required(legacy_mana, vocation, family, next))
        .unwrap_or(0);
    SkillProgress {
        level,
        progress,
        required,
        percent: percent(progress, required),
    }
}

pub fn percent(progress: u64, required: u64) -> u16 {
    let rounded = if required == 0 {
        0
    } else {
        (u128::from(progress) * 10_000 + u128::from(required) / 2) / u128::from(required)
    };
    u16::try_from(rounded)
        .ok()
        .filter(|value| *value <= 10_000)
        .unwrap_or(0)
}

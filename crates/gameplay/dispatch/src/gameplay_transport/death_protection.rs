//! C20c: current-session read of the latest death's immutable protection consumption.
use super::{ComposedFreshAdmission, capabilities::OfferedCapability, connection::AdmittedSession};
use crate::domain::character_build::BuildFormula;
use crate::durability::character_death::{CommittedDeathBuildLoss, LatestCharacterDeath};
use oteryn_protocol_oteryn::death_protection::{
    CAPABILITY_COMBAT_OCCURRENCES_V1, CAPABILITY_DEATH_AND_BLESSINGS_V1,
    CAPABILITY_DEATH_OUTCOME_V1, CAPABILITY_DEATH_PROTECTION_V1, DeathOutcome, DeathProtection,
    DeathProtectionReply, DeathReport, DeathReportReply, DeathSkillLoss, DeathType,
};
pub(super) fn offered(base: &[OfferedCapability], available: bool) -> Vec<OfferedCapability> {
    base.iter()
        .copied()
        .filter(|entry| {
            available
                || !matches!(
                    entry.id,
                    CAPABILITY_DEATH_PROTECTION_V1
                        | CAPABILITY_DEATH_AND_BLESSINGS_V1
                        | CAPABILITY_COMBAT_OCCURRENCES_V1
                        | CAPABILITY_DEATH_OUTCOME_V1
                )
        })
        .collect()
}
pub(super) fn query_fence(
    admitted: AdmittedSession,
) -> Option<crate::durability::item_transfer::CurrentCharacterItemFence> {
    let fence = admitted.item_fence?;
    (fence.game_session_id == admitted.game_session_id
        && fence.connection_generation.get() == admitted.continuity.connection_generation)
        .then_some(fence)
}

macro_rules! authority_methods {
    () => {
        fn death_protection_available(&self) -> bool {
            false
        }
        fn death_protection_query(
            &self,
            _admitted: $crate::gameplay_transport::AdmittedSession,
            _report: bool,
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
    };
}
pub(super) use authority_methods;
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn death_protection_page(
        &self,
        admitted: AdmittedSession,
        report: bool,
    ) -> Option<Vec<u8>> {
        if !admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_DEATH_PROTECTION_V1)
            || (report
                && !admitted
                    .continuity
                    .selected_capabilities
                    .contains(CAPABILITY_DEATH_AND_BLESSINGS_V1))
        {
            return None;
        }
        let fence = query_fence(admitted)?;
        let with_outcome = report
            && admitted
                .continuity
                .selected_capabilities
                .contains(CAPABILITY_DEATH_OUTCOME_V1);
        let death = super::AdmissionRetryBudget::for_command(self.root)
            .retry_unavailable(async || {
                self.root
                    .read_latest_character_death(self.character, self.holder, fence, with_outcome)
                    .await
                    .map_err(|error| match error {
                        crate::durability::character_progression::CharacterProgressionError::Unavailable(error)
                            if error.is_holder_unavailable() =>
                        {
                            super::AdmissionRefusal::Unavailable
                        }
                        _ => super::AdmissionRefusal::Rejected,
                    })
            })
            .await
            .ok()?;
        let Some(LatestCharacterDeath {
            receipt: death,
            pvp,
            lost_items,
            ..
        }) = death
        else {
            return Some(vec![0]);
        };
        let protection = DeathProtection {
            occurrence: *death.occurrence.as_bytes(),
            consumed: death
                .blessings_before
                .into_iter()
                .filter(|key| !death.blessings_after.contains(key))
                .collect(),
        };
        if report {
            let reply = DeathReportReply(Some(DeathReport {
                protection,
                death_type: match pvp {
                    Some(true) => DeathType::Pvp,
                    Some(false) => DeathType::Pve,
                    None => DeathType::Unknown,
                },
                experience_lost: u64::try_from(death.experience_lost.get()).ok()?,
            }));
            if with_outcome {
                let formula = self
                    .active_generation
                    .and_then(|active| active.native_gameplay())
                    .and_then(|native| native.training_formula());
                let skills = death
                    .build_loss
                    .as_ref()
                    .map_or_else(Vec::new, |loss| committed_skill_losses(loss, formula));
                reply.encode_with_outcome(&DeathOutcome {
                    skills,
                    items: lost_items,
                })
            } else {
                reply.encode()
            }
        } else {
            DeathProtectionReply(Some(protection)).encode()
        }
    }
}
fn committed_skill_losses(
    loss: &CommittedDeathBuildLoss,
    formula: Option<&impl BuildFormula>,
) -> Vec<DeathSkillLoss> {
    let formula = formula.filter(|formula| formula.digest() == loss.formula_digest);
    let vocation = loss.before.vocation();
    std::iter::once(loss.before.magic())
        .chain(loss.before.skills())
        .zip(std::iter::once(loss.after.magic()).chain(loss.after.skills()))
        .enumerate()
        .filter(|(_, (before, after))| before != after)
        .map(|(family, ((level_before, before), (level_after, after)))| {
            let progress_bps_lost = formula.map(|formula| {
                let before = super::skill_progress::project_skill(
                    formula,
                    vocation,
                    family,
                    level_before,
                    before,
                    loss.before.legacy_mana(),
                );
                let after = super::skill_progress::project_skill(
                    formula,
                    vocation,
                    family,
                    level_after,
                    after,
                    loss.after.legacy_mana(),
                );
                // Both projected percentages are bounded to 0..=10_000.
                before.percent as i16 - after.percent as i16
            });
            DeathSkillLoss {
                family: family as u8,
                levels_lost: level_before - level_after,
                progress_bps_lost,
            }
        })
        .collect()
}

macro_rules! composed_methods {
    () => {
        fn death_protection_available(&self) -> bool {
            true
        }
        async fn death_protection_query(
            &self,
            admitted: connection::AdmittedSession,
            report: bool,
        ) -> Option<Vec<u8>> {
            self.death_protection_page(admitted, report).await
        }
    };
}
pub(super) use composed_methods;

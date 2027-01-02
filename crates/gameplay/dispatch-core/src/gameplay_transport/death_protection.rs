//! Core part of `gameplay_transport::death_protection`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::connection::AdmittedSession;
use crate::domain::character_build::BuildFormula;
use crate::durability::character_death::CommittedDeathBuildLoss;
use crate::durability::character_death::LatestCharacterDeath;
use crate::gameplay_transport::AdmissionOwners;
use oteryn_protocol_oteryn::death_protection::CAPABILITY_DEATH_AND_BLESSINGS_V1;
use oteryn_protocol_oteryn::death_protection::CAPABILITY_DEATH_OUTCOME_V1;
use oteryn_protocol_oteryn::death_protection::CAPABILITY_DEATH_PROTECTION_V1;
use oteryn_protocol_oteryn::death_protection::DeathOutcome;
use oteryn_protocol_oteryn::death_protection::DeathProtection;
use oteryn_protocol_oteryn::death_protection::DeathProtectionReply;
use oteryn_protocol_oteryn::death_protection::DeathReport;
use oteryn_protocol_oteryn::death_protection::DeathReportReply;
use oteryn_protocol_oteryn::death_protection::DeathSkillLoss;
use oteryn_protocol_oteryn::death_protection::DeathType;

pub fn query_fence(
    admitted: AdmittedSession,
) -> Option<crate::durability::item_transfer::CurrentCharacterItemFence> {
    let fence = admitted.item_fence?;
    (fence.game_session_id == admitted.game_session_id
        && fence.connection_generation.get() == admitted.continuity.connection_generation)
        .then_some(fence)
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn death_protection_page(
        &self,
        admitted: AdmittedSession,
        report: bool,
    ) -> Option<Vec<u8>> {
        self.death_details_page(admitted, report, false).await
    }

    pub async fn death_details_page(
        &self,
        admitted: AdmittedSession,
        report: bool,
        details: bool,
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
            reduction,
            ..
        }) = death
        else {
            return Some(vec![0]);
        };
        let blessed = !death.blessings_before.is_empty();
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
                let bytes = reply.encode_with_outcome(&DeathOutcome {
                    skills,
                    items: lost_items,
                })?;
                if details {
                    let reduction = reduction.map_or(255, |value| value as u8);
                    let mut extended = vec![2, u8::from(blessed), reduction];
                    extended.extend(bytes);
                    Some(extended)
                } else {
                    Some(bytes)
                }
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

use crate::play::feature_0115_mail::protocol::accepted;
use oteryn_client_runtime::{
    charm_progression as wire,
    raw_feature::{FeatureCommand, GatedCommandResult},
};
use oteryn_client_ui::charm_progression::{Intent, Panel};
use std::num::NonZeroU32;
fn index(text: &str) -> Result<NonZeroU32, String> {
    text.trim()
        .parse::<u32>()
        .ok()
        .and_then(NonZeroU32::new)
        .ok_or_else(|| "Choose a confirmed charm or creature".into())
}
pub(in crate::play) fn command(panel: &Panel, intent: Intent) -> Result<FeatureCommand, String> {
    use wire::CharmProgressionAction as A;
    let action = match intent {
        Intent::Query => A::Query,
        Intent::ResetAll => A::ResetAll,
        Intent::Unlock => {
            let charm = index(&panel.fields[0])?;
            let expected_stage = panel
                .reply
                .as_ref()
                .and_then(|r| r.charms.charms.iter().find(|c| c.charm == charm))
                .ok_or(tr!("Query the charm before unlocking"))?
                .unlocked_stage;
            A::Unlock {
                charm,
                expected_stage,
            }
        }
        Intent::Assign => A::Assign {
            charm: index(&panel.fields[0])?,
            race: index(&panel.fields[1])?,
        },
        Intent::Remove => A::Remove {
            charm: index(&panel.fields[0])?,
        },
    };
    Ok(FeatureCommand {
        capability: wire::CAPABILITY_BESTIARY_CHARM_PROGRESSION_V1,
        kind: wire::COMMAND_TYPE_CHARM_PROGRESSION,
        payload: wire::encode_charm_progression_with_totals(&action)
            .map_err(|_| tr!("Invalid charm request"))?,
    })
}
pub(in crate::play) fn apply(
    panel: &mut Panel,
    command: &FeatureCommand,
    result: &GatedCommandResult,
) {
    // Requests run in send order. A capture query is enqueued only when the panel
    // has no outstanding request. Its response leaves subsequent player input alone.
    if panel.capture_pending
        && command.kind == wire::COMMAND_TYPE_CHARM_PROGRESSION
        && matches!(
            wire::decode_charm_progression_request(&command.payload),
            Ok(wire::CharmProgressionAction::Query)
        )
    {
        panel.capture_pending = false;
        if std::mem::take(&mut panel.discard_capture) {
            return;
        }
        panel.capture_feedback = if !accepted(result) {
            Some(tr!("The server refused the Bestiary capture refresh."))
        } else if let Ok(reply) = wire::decode_charm_progression_reply(&result.payload)
            && reply.outcome == wire::CharmProgressionOutcome::Query
        {
            panel.capture_stages = Some(
                reply
                    .bestiary
                    .iter()
                    .map(|race| (race.race, race.unlocked_stage()))
                    .collect(),
            );
            None
        } else {
            Some(tr!(
                "The server returned invalid progress for the Bestiary capture refresh."
            ))
        };
        return;
    }
    if super::input::catalogue::apply_index(panel, command, result)
        || super::input::catalogue::key_ended(panel, command, Some(result))
        || super::input::selector::apply(panel, command, result)
    {
        return;
    }
    if super::input::charm_browser::apply(panel, command, result) {
        return;
    }
    if super::input::catalogue::apply(panel, command, result) {
        return;
    }
    if !panel.pending || panel.pending_kind != command.kind {
        return;
    }
    panel.pending = false;
    if !accepted(result) {
        panel.feedback = tr!("The server refused the charm request").into();
        return;
    }
    let Ok(reply) = wire::decode_charm_progression_reply(&result.payload) else {
        panel.feedback = tr!("Invalid charm reply").into();
        return;
    };
    let feedback = outcome_text(reply.outcome);
    panel.feedback = if reply.fee_gold == 0
        && matches!(
            reply.outcome,
            wire::CharmProgressionOutcome::ResetAll(wire::CharmRemoveDisposition::Removed)
        ) {
        tr!("All charms reset for free.").into()
    } else if reply.fee_gold == 0 {
        feedback.into()
    } else {
        lfmt!("{} Paid {} gold.", feedback, reply.fee_gold)
    };
    panel.summary = lfmt!(
        "Charm points: {}; minor echoes: {}; assignment slots: {}\r\n",
        reply.charms.charm_points_available,
        reply.charms.minor_charm_echoes_available,
        reply
            .charms
            .assignment_slot_limit
            .map_or_else(|| tr!("unlimited").into(), |limit| limit.to_string())
    );
    for race in &reply.bestiary {
        let [first, second, third] = race.kill_thresholds;
        panel.summary.push_str(&lfmt!(
            "Race {}: {} kills, stage {}, thresholds {}/{}/{}, next {}\r\n",
            race.race,
            race.kill_count,
            race.unlocked_stage(),
            first,
            second,
            third,
            race.next_threshold()
                .map_or_else(|| tr!("complete").into(), |next| next.to_string())
        ));
    }
    for charm in &reply.charms.charms {
        panel.summary.push_str(&lfmt!(
            "Charm {}: {}, stage {}, next cost {}, race {}, {}\r\n",
            charm.charm,
            match charm.kind {
                wire::charm::CharmKind::Major => tr!("Major"),
                wire::charm::CharmKind::Minor => tr!("Minor"),
            },
            charm.unlocked_stage,
            charm.next_stage_cost,
            charm
                .assigned_race
                .map_or_else(|| tr!("unassigned").into(), |race| race.to_string()),
            if charm.effect_active {
                tr!("active")
            } else {
                tr!("inactive")
            }
        ));
    }
    panel.reply_revision = panel.reply_revision.wrapping_add(1);
    panel.reply = Some(reply);
}
fn outcome_text(outcome: wire::CharmProgressionOutcome) -> &'static str {
    use wire::charm::{CharmAssignDisposition as A, CharmUnlockDisposition as U};
    use wire::{CharmProgressionOutcome as O, CharmRemoveDisposition as R};

    match outcome {
        O::Query => tr!("Bestiary progress refreshed."),
        O::Unlock(U::Unlocked) => tr!("Charm unlocked."),
        O::Unlock(U::NotEnoughCharmPoints) => {
            tr!("You need more charm points to unlock this stage.")
        }
        O::Unlock(U::NotEnoughMinorCharmEchoes) => {
            tr!("You need more minor charm echoes to unlock this stage.")
        }
        O::Unlock(U::StageMismatch) => {
            tr!("The charm is at a different stage. Refresh before unlocking.")
        }
        O::Unlock(U::Rejected) => tr!("The server refused to unlock this charm."),
        O::Assign(A::Assigned) => tr!("Charm assigned."),
        O::Assign(A::CharmLocked) => tr!("Unlock this charm before assigning it."),
        O::Assign(A::AlreadyAssigned) => {
            tr!("Remove the charm's current assignment before assigning it again.")
        }
        O::Assign(A::RaceStageTooLow) => {
            tr!("Unlock more Bestiary stages for this creature before assigning the charm.")
        }
        O::Assign(A::RaceCharmLimit) => {
            tr!("This creature already has the maximum number of charms.")
        }
        O::Assign(A::UnknownRace) => tr!("The server does not recognize this creature."),
        O::Assign(A::Rejected) => tr!("The server refused to assign this charm."),
        O::Assign(A::AssignmentSlotsFull) => tr!("All charm assignment slots are in use."),
        O::Remove(R::Removed) => tr!("Charm assignment removed."),
        O::Remove(R::NotAssigned) => tr!("This charm has no assignment to remove."),
        O::Remove(R::Rejected) => tr!("The server refused to remove this charm assignment."),
        O::ResetAll(R::Removed) => tr!("All charm assignments reset."),
        O::ResetAll(R::NotAssigned) => tr!("There are no charm assignments to reset."),
        O::ResetAll(R::Rejected) => tr!("The server refused to reset your charm assignments."),
        O::Remove(R::NotEnoughGold) | O::ResetAll(R::NotEnoughGold) => {
            tr!("You do not have enough gold to pay the charm assignment fee.")
        }
        O::Remove(R::ChangeDoesNotFit) | O::ResetAll(R::ChangeDoesNotFit) => {
            tr!("You cannot carry the change from paying the charm assignment fee.")
        }
        O::Unlock(U::UnknownCharm)
        | O::Assign(A::UnknownCharm)
        | O::Remove(R::UnknownCharm)
        | O::ResetAll(R::UnknownCharm) => tr!("The server does not recognize this charm."),
    }
}

#[cfg(any(test, feature = "test-support"))]
#[path = "tests/e2e_p01.rs"]
mod e2e_p01;

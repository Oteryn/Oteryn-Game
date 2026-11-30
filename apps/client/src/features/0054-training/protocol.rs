use crate::play::{
    Outbox, feature_0115_mail::protocol::handle,
    mailbox::{Mailbox, lock},
};
use oteryn_client_runtime::raw_feature::{FeatureCommand, GatedCommandResult};
use oteryn_client_ui::training::{self, Intent, Panel};

#[cfg(test)]
use training::apply;
use oteryn_session::property_services::{self as adapter, loop_training as wire};

pub(in crate::play) fn command(panel: &Panel, intent: Intent) -> Result<FeatureCommand, String> {
    let exercise = match intent {
        Intent::Offline => {
            let payload = adapter::offline_payload(handle(&panel.fields[0])?);
            wire::decode_offline_training(&payload)
                .map_err(|_| tr!("Invalid offline training target"))?;
            return Ok(FeatureCommand {
                capability: wire::CAPABILITY_TRAINING_V1,
                kind: wire::COMMAND_TYPE_OFFLINE_TRAINING,
                payload,
            });
        }
        Intent::CompareSkills => return Ok(training::compare()),
        Intent::ChooseSkill(skill) => return Ok(training::choose(skill)),
        Intent::Start => wire::ExerciseIntent::Start {
            weapon: handle(&panel.fields[1])?,
            dummy: handle(&panel.fields[2])?,
        },
        Intent::Status => wire::ExerciseIntent::Status,
        Intent::Stop => wire::ExerciseIntent::Stop,
    };
    let payload = adapter::exercise_payload(exercise);
    wire::decode_exercise_training(&payload).map_err(|_| tr!("Invalid exercise request"))?;
    Ok(FeatureCommand {
        capability: wire::CAPABILITY_TRAINING_V1,
        kind: wire::COMMAND_TYPE_EXERCISE_TRAINING,
        payload,
    })
}

pub(in crate::play) fn apply_to_mailbox(
    mailbox: &mut Mailbox,
    command: &FeatureCommand,
    result: &GatedCommandResult,
) -> bool {
    let panel = &mut mailbox.properties.training;
    #[cfg(bevy_shell)]
    let was_confirmed = panel.offline_confirmed;
    let confirmed = training::apply(panel, command, result);
    #[cfg(bevy_shell)]
    if confirmed && !was_confirmed {
        let feedback = panel.feedback.clone();
        mailbox.window_notice(
            crate::play::feature_local_text_messages::view::NoticeKind::OfflineTraining,
            feedback,
        );
    }
    confirmed
}

impl Outbox {
    pub(in crate::play) fn training_choice_result(
        &self,
        command: &FeatureCommand,
        result: &GatedCommandResult,
    ) -> bool {
        apply_to_mailbox(&mut lock(&self.0), command, result)
    }
}

#[cfg(test)]
#[path = "tests/e2e_p14.rs"]
mod e2e_p14;
#[cfg(test)]
#[path = "tests/e2e_p15.rs"]
mod e2e_p15;

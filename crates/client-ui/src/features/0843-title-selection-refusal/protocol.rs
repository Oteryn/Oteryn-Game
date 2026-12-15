use oteryn_client_runtime::{character_info_panel as wire, raw_feature::CommandStatus};

pub fn refusal_feedback(
    request: &[u8],
    status: CommandStatus,
    payload: &[u8],
) -> Option<&'static str> {
    let [3, title_id] = request else { return None };
    let title = wire::decode_ineligible_title(payload)?;
    (matches!(
        status,
        CommandStatus::Rejected | CommandStatus::DuplicateReplay
    ) && title.id() == *title_id)
        .then(|| tr!("Locked or ineligible"))
}

#[cfg(test)]
#[test]
fn title_refusal_feedback_requires_a_matching_select_reply() {
    let title = wire::CharacterTitle::Globetrotter;
    let request = [3, title.id()];
    let typed = wire::encode_ineligible_title(title);
    let feedback = Some(tr!("Locked or ineligible"));
    assert_eq!(
        refusal_feedback(&request, CommandStatus::Rejected, &typed),
        feedback
    );
    assert_eq!(
        refusal_feedback(&request, CommandStatus::DuplicateReplay, &typed),
        feedback
    );
    assert_eq!(
        refusal_feedback(&request, CommandStatus::Rejected, &[]),
        None
    );
    assert_eq!(
        refusal_feedback(&request, CommandStatus::Accepted, &typed),
        None
    );
    let wrong_title = [3, wire::CharacterTitle::AdeptEnhancer.id()];
    assert_eq!(
        refusal_feedback(&wrong_title, CommandStatus::Rejected, &typed),
        None
    );
}

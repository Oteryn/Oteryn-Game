use super::ContainerPanel;
use oteryn_client_runtime::container_tree::{ContainerViewIntent, ContainerViewOutcome, feedback};
pub fn request(panel: &mut ContainerPanel) -> Option<ContainerViewIntent> {
    panel.open_selected()
}
pub fn apply_result(panel: &mut ContainerPanel, outcome: Option<ContainerViewOutcome>) {
    panel.answered(
        outcome == Some(ContainerViewOutcome::Opened),
        Some(crate::localization::tr(feedback(outcome))),
    );
}

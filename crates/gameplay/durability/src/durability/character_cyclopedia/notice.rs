//! Emit a milestone only on the Find that completes a roster area.
use super::storage::DiscoveryCompletion;

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../../content/cyclopedia/discovery-notice.json"),
    completed: usize,
    message: Key,
);

pub(super) fn for_area(completion: &DiscoveryCompletion, area: u32) -> Option<&'static str> {
    (completion.area(area).is_complete() && completion.mains().completed == PROFILE.completed)
        .then_some(PROFILE.message)
}

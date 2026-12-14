use super::*;
/// Registered command-22 adapter used by list, line and tracking controls.
pub fn request(panel: &mut QuestPanel, query: &QuestLogQuery) -> Result<Vec<u8>, QuestRefusal> {
    let result = panel.state.command(query);
    panel.state.refusal = result.as_ref().err().copied();
    if result.is_ok() {
        panel.pending_query = Some(query.clone());
        if matches!(query, QuestLogQuery::Quest { .. }) {
            // Let foreground navigation settle before sharing the command rate budget.
            panel.tracker.defer_list_poll(std::time::Instant::now());
        }
    }
    result
}

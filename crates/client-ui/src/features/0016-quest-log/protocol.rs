use super::*;
/// Registered command-22 adapter used by list, line and tracking controls.
pub fn request(panel: &mut QuestPanel, query: &QuestLogQuery) -> Result<Vec<u8>, QuestRefusal> {
    let result = panel.state.command(query);
    if !query.is_read_only()
        || !matches!(
            panel.state.refusal,
            Some(QuestRefusal::TrackingCapReached { .. })
        )
    {
        panel.state.refusal = result.as_ref().err().copied();
    }
    if result.is_ok() {
        panel.pending_query = Some(query.clone());
    }
    result
}

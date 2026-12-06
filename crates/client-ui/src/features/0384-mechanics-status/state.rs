use super::MechanicsStatus;
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MechanicsStatusPanel {
    pub selected: bool,
    pub open: bool,
    pub pending: bool,
    /// Request time shared by the native HUD and detail window.
    pub last_query: Option<std::time::Instant>,
    pub snapshot: Option<MechanicsStatus>,
    /// Monotonic receipt time for the server's Unix observation.
    pub received_at: Option<std::time::Instant>,
    pub error: Option<&'static str>,
}
impl MechanicsStatusPanel {
    pub fn finish(&mut self, accepted: bool, payload: &[u8]) -> bool {
        self.pending = false;
        if accepted && let Some(snapshot) = MechanicsStatus::decode(payload) {
            self.snapshot = Some(snapshot);
            self.received_at = Some(std::time::Instant::now());
            self.error = None;
            return true;
        }
        self.error = Some(tr!(
            "Character effects could not be refreshed. Try Refresh."
        ));
        false
    }
}

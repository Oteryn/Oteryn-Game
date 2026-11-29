#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Query,
    PvpStatus,
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Panel {
    pub selected: bool,
    pub open: bool,
    pub pending: bool,
    pub pending_kind: u32,
    pub pending_requested_at: Option<std::time::Instant>,
    pub fields: [String; 0],
    pub feedback: String,
    pub summary: String,
    pub situation_identity: bool,
    pub situation_attacker: bool,
    pub incoming_ids: Option<Vec<u64>>,
    /// Incoming situation ID, attacker placement, and remaining milliseconds.
    pub incoming_attackers: Vec<(u64, [u8; 16], u64)>,
    /// Longest outgoing situation timer on an attributed PvP snapshot.
    pub outgoing_remaining_ms: Option<u64>,
    pub incoming_situations: Option<Vec<u64>>,
    pub unjustified: Option<UnjustifiedSnapshot>,
    pub skull_timer: Option<SkullTimer>,
    pub status_received_at: Option<std::time::Instant>,
    /// When the request for the current attributed PvP snapshot was sent.
    pub status_requested_at: Option<std::time::Instant>,
    /// The latest failed attributed PvP status reply, retained across successful replies.
    pub status_failed_at: Option<std::time::Instant>,
    pub status_non_busy_failed_at: Option<std::time::Instant>,
    pub black_limits_milli: Option<[u64; 3]>,
    pub icons: Vec<oteryn_client_runtime::party_skull::PartyIcon>,
}
impl Panel {
    pub fn begin(&mut self, kind: u32) -> bool {
        if !self.selected {
            self.feedback = tr!("Unavailable in this session").into();
            return false;
        }
        if self.pending {
            self.feedback = tr!("Waiting for the server").into();
            return false;
        }
        self.pending = true;
        self.pending_kind = kind;
        self.pending_requested_at = self.situation_attacker.then(std::time::Instant::now);
        self.feedback.clear();
        true
    }
    pub fn failed(&mut self, message: &str) {
        self.pending = false;
        self.pending_requested_at = None;
        self.feedback = message.into();
    }
}

/// Remaining duration is supplied by the server; a skull icon alone has no implied expiry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkullTimer {
    pub skull: u8,
    pub remaining_ms: Option<u64>,
}
impl SkullTimer {
    pub fn remaining_seconds(self, elapsed_ms: u64) -> Option<u64> {
        self.remaining_ms
            .map(|remaining| remaining.saturating_sub(elapsed_ms).div_ceil(1000))
    }
    pub fn text(self) -> String {
        self.text_at(0)
    }
    pub fn text_at(self, elapsed_ms: u64) -> String {
        let name = match self.skull {
            0 => tr!("No"),
            1 => tr!("Yellow"),
            2 => tr!("Green"),
            3 => tr!("White"),
            4 => tr!("Red"),
            5 => tr!("Black"),
            6 => tr!("Orange"),
            _ => tr!("Unknown"),
        };
        match self.remaining_seconds(elapsed_ms) {
            Some(seconds) => lfmt!(
                "{name} skull: {seconds}s at observation",
                name = name,
                seconds = seconds
            ),
            None => lfmt!("{name} skull: expiry unavailable", name = name),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FragWindow {
    pub points_milli: u64,
    pub limit_milli: u64,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnjustifiedSnapshot {
    /// Daily, weekly and monthly values from the same server observation.
    pub windows: [FragWindow; 3],
    /// Unknown is distinct from an observed empty list.
    pub open_situations: Option<Vec<String>>,
}
impl UnjustifiedSnapshot {
    pub fn text(&self) -> String {
        let mut text = String::from(tr!("Unjustified Points\r\n"));
        for (label, window) in [tr!("Daily"), tr!("Weekly"), tr!("Monthly")]
            .into_iter()
            .zip(self.windows)
        {
            text.push_str(&format!(
                "{label}: {}.{:03} / {}.{:03}\r\n",
                window.points_milli / 1000,
                window.points_milli % 1000,
                window.limit_milli / 1000,
                window.limit_milli % 1000
            ));
        }
        match &self.open_situations {
            None => text.push_str(tr!("Open PvP situations unavailable")),
            Some(situations) if situations.is_empty() => {
                text.push_str(tr!("No open PvP situations"))
            }
            Some(situations) => {
                text.push_str(tr!("Open PvP situations:\r\n"));
                for situation in situations {
                    text.push_str(situation);
                    text.push_str("\r\n");
                }
            }
        }
        text
    }
}

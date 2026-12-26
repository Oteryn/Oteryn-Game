//! Core part of `gameplay_transport::quest_log_source`, moved unchanged from `oteryn-gameplay-dispatch`.

use std::collections::BTreeMap;
use std::time::Instant;

#[derive(Debug, Default)]
pub struct SeasonalJournal {
    pub recovered_notice: bool,
    pub checked_at: Option<Instant>,
    pub stages: BTreeMap<String, i64>,
    pub completed: Vec<String>,
}

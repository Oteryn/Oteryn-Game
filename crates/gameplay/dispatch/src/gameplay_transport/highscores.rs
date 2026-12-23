//! RANK-1 (HS-WIRE-1): the gameplay transport's command type 14 handler is
//! [`crate::durability::highscore_snapshot::reply`]; this module binds the category 10 point
//! owner to the activated Achievement catalogue.

pub use crate::durability::highscore_snapshot::reply::{
    HighscoresReply, answer_session_highscores,
};

/// The replies a busy holder can leave: the typed reason, and V1's bare rejection. No park
/// explains them, so a refused read is repeated.
pub(super) fn may_be_busy(reply: &HighscoresReply) -> bool {
    use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;
    matches!(
        reply,
        HighscoresReply::Rejected | HighscoresReply::Refused(RefusalDetail::Busy)
    )
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "highscores_tests.rs"]
mod tests;

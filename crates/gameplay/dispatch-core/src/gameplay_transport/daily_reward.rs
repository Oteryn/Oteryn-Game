//! Core part of `gameplay_transport::daily_reward`, moved unchanged from
//! `oteryn-gameplay-dispatch-progression`.

use crate::foundation::{ExactActorRef, GameSessionId};
use std::collections::BTreeMap;

#[derive(Default)]
pub struct DailyRewardSessions(pub std::sync::Mutex<BTreeMap<GameSessionId, (ExactActorRef, u64)>>);

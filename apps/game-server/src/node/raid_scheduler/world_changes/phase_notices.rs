//! Notify only after relocation or a committed transition. Boot and cached
//! projections do not replay yesterday's messages.
use super::*;
use oteryn_gameplay_world_change::counter::feedback;
use oteryn_protocol_oteryn::zones_nologout::ServerMessage;

pub(super) fn refuse(
    messages: &ChannelMessages,
    gate: PersonalPhaseGate,
    sessions: Vec<GameSessionId>,
) {
    if let Some(text) = feedback::refusal(gate.kind) {
        for session in sessions {
            messages
                .0
                .send_current(session, ServerMessage::Advance(text.into()));
        }
    }
}

impl Shown {
    pub(super) fn notice(
        &mut self,
        messages: &ChannelMessages,
        projection: Option<&(DailyWorldChanges, Projection)>,
    ) {
        let Some((day, _)) = projection else { return };
        let Some(before) = self.last_day.replace(*day) else {
            return;
        };
        if before.reset_epoch != day.reset_epoch {
            return;
        }
        for gate in PERSONAL_PHASE_GATES {
            let i = gate.kind.index();
            if let Some(text) =
                feedback::announcement(gate.kind, before.counter_stages[i], day.counter_stages[i])
            {
                let _ = messages.0.advance_everyone(text.to_owned());
            }
        }
    }
}

#[test]
fn gate_refusal_only_reaches_the_ejected_session() -> Result<(), &'static str> {
    let messages = ChannelMessages::default();
    let id = |seed| {
        [
            seed, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, seed,
        ]
    };
    let blocked = GameSessionId::decode(&id(1)).map_err(|_| "blocked session")?;
    let qualified = GameSessionId::decode(&id(2)).map_err(|_| "qualified session")?;
    for session in [blocked, qualified] {
        assert!(messages.0.join(session, 1));
    }
    refuse(&messages, PERSONAL_PHASE_GATES[0], vec![blocked]);
    assert!(matches!(messages.0.take(blocked, 1),
        Some(ServerMessage::Advance(text)) if text == "You have not proven worthy in the dimensional struggle against the yielothax."));
    assert!(messages.0.take(qualified, 1).is_none());
    assert!(messages.0.take(blocked, 1).is_none());
    Ok(())
}

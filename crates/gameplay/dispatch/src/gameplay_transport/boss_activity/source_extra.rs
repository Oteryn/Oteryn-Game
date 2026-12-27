//! The shared native owner reads the source onUseExtra prefix from a fenced
//! roster and revalidates it before applying effects.
use super::*;
use crate::durability::activity_handoff::boss_room::BossRoomDefinition;
use crate::foundation::ChannelRuntimeV1;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Repeat the whole pad census after qualification. A player joining an
    /// empty pad (or overlapping an occupied pad) changes the authorized roster.
    pub(in crate::gameplay_transport) fn source_pad_roster_current(
        runtime: &ChannelRuntimeV1,
        definition: &BossRoomDefinition,
        participants: &[crate::durability::activity_handoff::ActivityParticipant],
    ) -> bool {
        let Ok(census) = runtime.positioned_actor_census() else {
            return false;
        };
        let mut count = 0;
        for (_, position, session) in census {
            let Some(session) = session else { continue };
            let position = position.position();
            let cell = (position.x, position.y, position.floor);
            if !definition
                .lever_positions
                .iter()
                .any(|pad| (pad.x, pad.y, pad.floor) == cell)
            {
                continue;
            }
            if !participants.iter().any(|p| {
                let expected = p.source_position.cell;
                p.source.game_session_id == session
                    && (expected.x, expected.y, expected.floor) == cell
            }) {
                return false;
            }
            count += 1;
        }
        count == participants.len()
    }
}

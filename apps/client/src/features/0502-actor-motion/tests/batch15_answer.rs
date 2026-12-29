//! Test-only: the server's answer to a ride request, for the tests of the whole input path.
use super::*;

impl crate::play::Outbox {
    /// The request was sent and accepted, and the world view shows the player as `own`.
    pub(crate) fn bevy_mount_answered(&self, own: WorldSpatialEntity) {
        self.feature_sent(502);
        self.mount_result(
            &GatedCommandResult {
                command_id: 1,
                status: CommandStatus::Accepted,
                server_sequence: 1,
                payload: Vec::new(),
            },
            false,
        );
        self.hotkey_own_actor(Some(own));
        self.push(vec![SessionEvent::WorldSpatialEntities(AppliedDelta {
            server_sequence: 1,
            base_revision: 0,
            new_revision: 1,
            value: WorldSpatialEntitiesDelta {
                content_generation: [1; 32],
                actor_position: own.position,
                enter: Vec::new(),
                update: vec![own],
                leave: Vec::new(),
            },
        })]);
    }
}

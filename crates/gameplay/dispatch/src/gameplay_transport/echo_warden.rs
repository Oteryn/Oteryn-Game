//! Echo callbacks composed with the existing Channel actor, map and kill owners.
use super::ComposedFreshAdmission;
#[cfg(test)]
use crate::foundation::MovementLocalPosition;
use crate::foundation::{ExactActorRef, GameSessionId};
#[cfg(test)]
use crate::map::overlay::TilePos;
#[cfg(test)]
use crate::monster_owner_cycle::respawn_job::RespawnExit;
#[cfg(test)]
use oteryn_foundation::CancellationToken;

#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::echo_warden::tile;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::echo_warden::draw;

pub(super) async fn step_in(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
    now_ms: u64,
) {
    oteryn_gameplay_dispatch_quests::gameplay_transport::echo_warden::step_in(
        &admission.quests(),
        actor,
        session,
        now_ms,
    )
    .await;
}

#[cfg(test)]
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn run_echo_wardens(&self, shutdown: &CancellationToken) -> RespawnExit {
        self.quests().run_echo_wardens(shutdown).await
    }
}

pub(super) mod drops;
pub(super) mod rewards;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn echo_warden_bestiary_page(
        &self,
        admitted: super::connection::AdmittedSession,
        page: oteryn_protocol_oteryn::charm_progression::catalogue::Page,
    ) -> super::guild_intent::GuildReply {
        self.quests()
            .echo_warden_bestiary_page(admitted, page)
            .await
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    #[test]
    fn portal_uses_the_existing_runtime_to_bundle_floor_conversion() {
        assert_eq!(
            tile(MovementLocalPosition {
                x: 123,
                y: 456,
                floor: 7
            }),
            Some(TilePos {
                x: 123,
                y: 456,
                floor: -7
            })
        );
        assert_eq!(
            tile(MovementLocalPosition {
                x: -1,
                y: 456,
                floor: 7
            }),
            None
        );
        assert_eq!(
            tile(MovementLocalPosition {
                x: 123,
                y: 456,
                floor: i16::MIN
            }),
            None
        );
    }
}

//! Read the current shared Map/Item owners before borrowing the physical kernel.
use super::super::ComposedFreshAdmission;
#[cfg(test)]
use super::runtime::ActivityHandoffScene;
use crate::foundation::GameSessionId;
#[cfg(test)]
use crate::foundation::MovementLocalPosition;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_activities::gameplay_transport::soulpit::scene::NativeScene;
#[cfg(test)]
use std::collections::BTreeMap;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn emit_soulpit_entry_effects(
        &self,
        connections: &[(
            super::super::connection::AdmittedSession,
            super::super::connection::AdmittedSession,
        )],
    ) -> Result<Vec<(GameSessionId, u64)>, ()> {
        self.activities()
            .emit_soulpit_entry_effects(connections)
            .await
    }

    pub(in crate::gameplay_transport) async fn activate_soulpit_obelisk(&self) -> Result<(), ()> {
        self.activities().activate_soulpit_obelisk().await
    }

    pub(super) async fn reset_soulpit_obelisk(&self) -> Result<(), ()> {
        self.activities().reset_soulpit_obelisk().await
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

    #[test]
    fn srx3_soulpit_source_zone_rejects_projectile_blocking_ground() {
        // Crystal zones.lua:22 and tile.lua:46: randomPosition excludes a
        // projectile-blocked tile even when ordinary movement can enter it.
        let at = MovementLocalPosition {
            x: 32374,
            y: 31145,
            floor: 8,
        };
        let scene = NativeScene {
            room: None,
            tiles: BTreeMap::from([((at.x, at.y, at.floor), (true, true))]),
            targets: Vec::new(),
            attributes: Vec::new(),
        };
        assert!(!scene.permits_spawn(at));
    }
}

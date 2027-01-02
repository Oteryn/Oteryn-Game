//! The Herald's source attack runs on the private Instance AI clock.

use super::ComposedFreshAdmission;
use crate::content::bosses::activity_template::herald::HeraldRedFloors;
use crate::durability::spell_owner_commit::SpellLanePermit;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn herald_activity_room(
        &self,
    ) -> Option<&crate::content::bosses::activity_template::QualifiedActivityRoomTemplate> {
        let scope = self.bundle_map()?.overlay.runtime_scope();
        if !matches!(scope, crate::foundation::RuntimeScopeRefV1::Instance { .. }) {
            return None;
        }
        let generation = self.runtime.lock().await.binding().scope_generation().get();
        let room = self.activity_runtimes.get(scope, generation)?;
        let key = room.template.as_ref()?;
        self.activity_runtimes
            .template(&key.key, &key.revision)
            .filter(|template| template.has_herald_callbacks())
    }

    pub(super) async fn drain_herald_fire_field_attack(
        &self,
        permit: &SpellLanePermit,
        room: &crate::content::QualifiedNativeEntryRoom,
        now_us: u64,
    ) -> bool {
        self.quests()
            .drain_herald_fire_field_attack(permit, room, now_us)
            .await
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn stage_herald_red_floor_step(
        &self,
        runtime: &crate::foundation::ChannelRuntimeV1,
        states: &mut super::actor_spell::ChannelSpellStates,
        source: HeraldRedFloors,
        actor: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
        step: crate::foundation::MovementPositionSnapshot,
    ) -> bool {
        self.combat()
            .stage_herald_red_floor_step(runtime, states, source, actor, session, step)
    }

    pub(super) async fn drain_herald_floor_reset(&self, permit: &SpellLanePermit) -> bool {
        self.quests().drain_herald_floor_reset(permit).await
    }
}

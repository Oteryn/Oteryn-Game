use super::*;

// Existing injected and composed owners retain their dispatch interface while the connection
// calls these operations through the shared core contracts.
pub(in super::super) struct CoreAuthority<'a, A>(pub &'a A);

impl<A: FreshAdmissionAuthority> oteryn_gameplay_dispatch_core::authority::AdmissionAuthority
    for CoreAuthority<'_, A>
{
    fn admit(
        &self,
        attempt: FreshAdmissionAttempt<'_>,
    ) -> impl Future<Output = Result<AdmittedSession, AdmissionRefusal>> {
        FreshAdmissionAuthority::admit(self.0, attempt)
    }

    fn resume(
        &self,
        attempt: ResumeAttempt<'_>,
    ) -> impl Future<Output = Result<AdmittedSession, AdmissionRefusal>> {
        FreshAdmissionAuthority::resume(self.0, attempt)
    }

    fn enter_input(&self, session: GameSessionId) -> impl Future<Output = Option<InputPermit<'_>>> {
        FreshAdmissionAuthority::enter_input(self.0, session)
    }
}

impl<A: FreshAdmissionAuthority> oteryn_gameplay_dispatch_core::authority::MovementAuthority
    for CoreAuthority<'_, A>
{
    fn paced_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        direction: StepDirection,
    ) -> impl Future<Output = (StepOutcome, Option<std::time::Duration>)> {
        FreshAdmissionAuthority::paced_step(self.0, actor, session, direction)
    }
}

impl<A: FreshAdmissionAuthority> oteryn_gameplay_dispatch_core::authority::WorldUseAuthority
    for CoreAuthority<'_, A>
{
    fn use_object(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        target: oteryn_protocol_oteryn::world_object::WorldObjectTarget,
    ) -> impl Future<Output = UseOutcome> {
        FreshAdmissionAuthority::use_object(self.0, actor, command, target)
    }

    fn use_event_world_object(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        target: oteryn_protocol_oteryn::world_object::WorldObjectTarget,
    ) -> impl Future<Output = Result<Option<UseOutcome>, ()>> {
        FreshAdmissionAuthority::use_event_world_object(self.0, actor, command, target)
    }
}

impl<A: FreshAdmissionAuthority> oteryn_gameplay_dispatch_core::authority::NpcAuthority
    for CoreAuthority<'_, A>
{
    fn npc_talk(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: NpcTalkIntent,
    ) -> impl Future<Output = NpcTalkOutcome> {
        FreshAdmissionAuthority::npc_talk(self.0, actor, command, intent)
    }
}

impl<A: FreshAdmissionAuthority> oteryn_gameplay_dispatch_core::authority::CombatAuthority
    for CoreAuthority<'_, A>
{
    fn attack_target(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        target: Option<WireEntityRef>,
    ) -> impl Future<Output = AttackIntentDisposition> {
        FreshAdmissionAuthority::attack_target(self.0, actor, session, command_id, target)
    }

    fn fight_modes(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        modes: FightModes,
    ) -> impl Future<Output = AttackIntentDisposition> {
        FreshAdmissionAuthority::fight_modes(self.0, actor, session, modes)
    }
}

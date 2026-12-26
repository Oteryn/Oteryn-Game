//! DAILY-1: the command routing of the daily reward. The reward is in
//! `oteryn-gameplay-dispatch-progression`.
use super::task_board::host::{
    ComposedFreshAdmission, FreshAdmissionAuthority, UseCommand, UseOutcome,
};
use crate::content::daily_reward::DailyRewardContent;
use crate::content::native_gameplay::NativeGameplayState;
use crate::foundation::ExactActorRef;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::daily_reward::DailyRewardSessions;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::daily_reward::DAILY_CLAIM_WRITE_GENERATION;
use oteryn_gameplay_dispatch_progression::gameplay_transport::daily_reward::{
    daily_content, refusal,
};
pub(super) use oteryn_gameplay_dispatch_progression::gameplay_transport::daily_reward::{
    offered, result,
};
use oteryn_protocol_oteryn::daily_reward as wire;
use oteryn_protocol_oteryn::world_object::WorldObjectTarget;

/// No-capability clients retain the existing empty rejection payload.
pub(super) async fn dispatch(
    authority: &impl FreshAdmissionAuthority,
    actor: ExactActorRef,
    command: UseCommand,
    command_type: u32,
    payload: &[u8],
    selected_capabilities: &[u32],
) -> Option<Vec<u8>> {
    if matches!(command_type, wire::returner::QUERY | wire::returner::CLAIM) {
        if command_type == wire::returner::QUERY && !payload.is_empty() {
            return None;
        }
        if command_type == wire::returner::CLAIM && wire::returner::decode_claim(payload).is_err() {
            return refusal(3);
        }
        return authority
            .daily_reward_returner(actor, command, command_type, payload)
            .await;
    }
    if matches!(
        command_type,
        wire::details::COMMAND_TYPE | wire::details::COMMAND_TYPE_WITH_RESET
    ) {
        if !payload.is_empty() {
            return None;
        }
        return authority
            .daily_reward_details(actor, command, command_type)
            .await;
    }
    let is_claim = matches!(
        command_type,
        wire::COMMAND_TYPE_DAILY_REWARD_CLAIM | wire::COMMAND_TYPE_DAILY_REWARD_REMOTE_CLAIM
    );
    if wire::decode_daily_reward_query(payload).is_err() {
        return if is_claim { refusal(3) } else { None };
    }
    authority
        .daily_reward(actor, command, command_type, selected_capabilities)
        .await
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn daily_content(
        &self,
    ) -> Option<(&NativeGameplayState, &'static DailyRewardContent)> {
        daily_content(self)
    }

    pub(super) async fn open_daily_shrine(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        target: &WorldObjectTarget,
    ) -> Option<UseOutcome> {
        self.progression()
            .open_daily_shrine(actor, command, target)
            .await
    }

    pub(super) async fn daily_command(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        kind: u32,
        selected_capabilities: &[u32],
    ) -> Option<Vec<u8>> {
        self.progression()
            .daily_command(actor, command, kind, selected_capabilities)
            .await
    }

    pub(in crate::gameplay_transport) async fn daily_details(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        kind: u32,
    ) -> Option<Vec<u8>> {
        self.progression().daily_details(actor, command, kind).await
    }

    pub(in crate::gameplay_transport) async fn daily_returner(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        kind: u32,
        payload: &[u8],
    ) -> Option<Vec<u8>> {
        self.progression()
            .daily_returner(actor, command, kind, payload)
            .await
    }
}

macro_rules! authority_methods {
    () => {
        fn daily_reward_returner(
            &self,
            _actor: crate::foundation::ExactActorRef,
            _command: $crate::gameplay_transport::connection::UseCommand,
            _kind: u32,
            _payload: &[u8],
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
        fn daily_reward_details(
            &self,
            _actor: crate::foundation::ExactActorRef,
            _command: $crate::gameplay_transport::connection::UseCommand,
            _kind: u32,
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
        fn daily_reward_available(&self) -> bool {
            false
        }
        fn daily_reward(
            &self,
            _actor: crate::foundation::ExactActorRef,
            _command: $crate::gameplay_transport::connection::UseCommand,
            _kind: u32,
            _selected_capabilities: &[u32],
        ) -> impl std::future::Future<Output = Option<Vec<u8>>> {
            async { None }
        }
    };
}
pub(super) use authority_methods;

macro_rules! composed_methods {
    () => {
        async fn daily_reward_returner(
            &self,
            actor: ExactActorRef,
            command: connection::UseCommand,
            kind: u32,
            payload: &[u8],
        ) -> Option<Vec<u8>> {
            self.daily_returner(actor, command, kind, payload).await
        }
        async fn daily_reward_details(
            &self,
            actor: ExactActorRef,
            command: connection::UseCommand,
            kind: u32,
        ) -> Option<Vec<u8>> {
            self.daily_details(actor, command, kind).await
        }
        fn daily_reward_available(&self) -> bool {
            self.daily_content().is_some()
        }
        async fn daily_reward(
            &self,
            actor: ExactActorRef,
            command: connection::UseCommand,
            kind: u32,
            selected_capabilities: &[u32],
        ) -> Option<Vec<u8>> {
            self.daily_command(actor, command, kind, selected_capabilities)
                .await
        }
    };
}
pub(super) use composed_methods;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod picker_retired_tests {
    use super::*;

    /// WU26-05: the retired item picker commands are routed nowhere. Dispatch routes exactly
    /// the commands capability 182 owns, and neither picker command is among them, so the
    /// connection refuses both as unregistered without reaching the daily owner.
    #[test]
    fn daily_picker_commands_are_not_routed_after_rework() -> Result<(), Box<dyn std::error::Error>>
    {
        let mechanic = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/mechanics/0464-daily_reward_v2.mechanic"
        ));
        let routed = mechanic
            .lines()
            .find_map(|line| line.strip_prefix("commands="))
            .ok_or("daily mechanic commands")?
            .split(',')
            .map(str::parse::<u32>)
            .collect::<Result<Vec<_>, _>>()?;
        let owned: Vec<_> = oteryn_protocol_oteryn::capability_tables::GATED
            .iter()
            .filter(|(capability, _, _)| {
                matches!(
                    *capability,
                    wire::CAPABILITY_DAILY_REWARD_V2 | wire::CAPABILITY_DAILY_REWARD_ACCESS_V1
                )
            })
            .flat_map(|(_, commands, _)| commands.iter().copied())
            .collect();
        assert_eq!(routed, owned);
        assert_eq!(
            routed,
            [
                wire::COMMAND_TYPE_DAILY_REWARD_CLAIM,
                wire::COMMAND_TYPE_DAILY_REWARD_QUERY,
                wire::details::COMMAND_TYPE,
                wire::returner::QUERY,
                wire::returner::CLAIM,
                wire::COMMAND_TYPE_DAILY_REWARD_REMOTE_CLAIM,
                wire::COMMAND_TYPE_DAILY_REWARD_REMOTE_QUERY,
                wire::details::COMMAND_TYPE_WITH_RESET,
            ]
        );
        for retired in [wire::picker::QUERY, wire::picker::CLAIM] {
            assert!(
                !routed.contains(&retired),
                "picker command {retired} is not routed"
            );
        }
        Ok(())
    }
}

//! Ghulosh's Crystal phase callbacks, bound to the boss born in one activity Instance.
use super::*;
use crate::content::bosses::activity_template::library;
pub(super) use oteryn_gameplay_dispatch_monsterprof::ghulosh::GhuloshActivity;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_monsterprof::ghulosh::spawn_initial;
use oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathSeal;

impl NativeCallbacks {
    // Called at registry publication while the prepared room remains private.
    pub(in crate::gameplay_transport) fn register_ghulosh(
        &self,
        template: &str,
        runtime: &ChannelRuntimeV1,
        room: &QualifiedNativeEntryRoom,
        active: &crate::content::ActiveGeneration,
    ) -> Result<(), ()> {
        if template != library::GHULOSH_TEMPLATE {
            return Ok(());
        }
        let native = active.native_gameplay().ok_or(())?;
        let mut owner = self.owner.try_lock().map_err(|_| ())?;
        owner.bind_current(runtime, room, native)?;
        owner.ghulosh = Some(GhuloshActivity::register(runtime)?);
        Ok(())
    }

    pub(in crate::gameplay_transport) fn ghulosh_death(
        &self,
        runtime: &mut ChannelRuntimeV1,
        room: &QualifiedNativeEntryRoom,
        begin: &SourceCreatureDeathSeal,
        death_us: u64,
    ) -> Result<bool, ()> {
        let mut owner = self.owner.try_lock().map_err(|_| ())?;
        let Some(activity) = &mut owner.ghulosh else {
            return Ok(false);
        };
        activity.on_death(runtime, room, begin, death_us)
    }

    pub(in crate::gameplay_transport) fn qualify_ghulosh_beam(
        &self,
        issuer: ExactActorRef,
        spell: &mut crate::creature_damage_spell::SpellSource,
    ) -> Result<bool, ()> {
        if spell.ability.key != library::DEATH_BEAM {
            return Ok(false);
        }
        let owner = self.owner.try_lock().map_err(|_| ())?;
        let Some(activity) = &owner.ghulosh else {
            return Ok(false);
        };
        activity.qualify_beam(issuer, spell)
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "the physical cast supplies its occurrence, exact issuer, admitted tiles and damage draw"
    )]
    pub(in crate::gameplay_transport) fn commit_ghulosh_beam(
        &self,
        runtime: &mut ChannelRuntimeV1,
        room: &QualifiedNativeEntryRoom,
        issuer: ExactActorRef,
        occurrence: &str,
        tiles: &[MovementLocalPosition],
        damage: u32,
        now: u64,
        settle: impl FnOnce(
            &mut ChannelRuntimeV1,
            ExactActorRef,
            crate::combat::CapturedRewardPrincipal,
        ),
    ) -> Result<(), ()> {
        let mut owner = self.owner.try_lock().map_err(|_| ())?;
        let activity = owner
            .ghulosh
            .as_mut()
            .filter(|activity| activity.boss() == issuer)
            .ok_or(())?;
        activity.commit_beam(runtime, room, occurrence, tiles, damage, now, settle)
    }
}

impl crate::gameplay_transport::channel_states::ChannelSessionStates {
    pub(in crate::gameplay_transport) fn register_ghulosh(
        &mut self,
        template: &str,
        runtime: &ChannelRuntimeV1,
        room: &QualifiedNativeEntryRoom,
        active: &crate::content::ActiveGeneration,
    ) -> Result<(), crate::gameplay_transport::activity_runtime::ActivityRuntimeRegistrationError>
    {
        self.spell_states
            .get_mut()
            .native_callbacks
            .register_ghulosh(template, runtime, room, active)
            .map_err(|_| {
                crate::gameplay_transport::activity_runtime::ActivityRuntimeRegistrationError
            })
    }
}

#[cfg(test)]
impl NativeCallbacks {
    pub(in crate::gameplay_transport) fn ghulosh_return_for_test(
        &self,
        runtime: &mut ChannelRuntimeV1,
        room: &QualifiedNativeEntryRoom,
        now: u64,
    ) -> Result<(), ()> {
        let mut owner = self.owner.try_lock().map_err(|_| ())?;
        let activity = owner.ghulosh.as_mut().ok_or(())?;
        if activity.next_due().is_some_and(|due| due <= now) {
            activity.advance_book_return(runtime, room);
        }
        Ok(())
    }

    pub(in crate::gameplay_transport) fn ghulosh_think_for_test(
        &self,
        runtime: &mut ChannelRuntimeV1,
        room: &QualifiedNativeEntryRoom,
        actor: ExactActorRef,
        sequence: u64,
    ) -> Result<(), ()> {
        self.owner
            .try_lock()
            .map_err(|_| ())?
            .ghulosh
            .as_mut()
            .ok_or(())?
            .think(
                runtime,
                room,
                &[crate::foundation::ThinkOccurrence { actor, sequence }],
            )
    }
}

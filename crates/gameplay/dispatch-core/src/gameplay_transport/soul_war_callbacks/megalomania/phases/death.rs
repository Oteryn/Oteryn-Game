//! Core part of `gameplay_transport::soul_war_callbacks::megalomania::phases::death`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::gameplay_transport::source_death::PreparedSourceDeathAction;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Aspect,
    Focus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopiedDeath {
    pub kind: Kind,
    pub unmastered: bool,
    pub source_room: bool,
}

impl CopiedDeath {
    pub fn capture(
        runtime: &ChannelRuntimeV1,
        room: &QualifiedNativeEntryRoom,
        begin: &SourceCreatureDeathSeal,
        event: &crate::content::QualifiedNativeDeathEvent,
    ) -> Result<Option<Self>, ()> {
        let (kind, expected) = match event.name() {
            "SoulWarAspectOfPowerDeath" => (Kind::Aspect, ASPECT),
            "NecromanticFocusDeath" => (Kind::Focus, "oteryn:creature.necromantic_focus"),
            _ => return Ok(None),
        };
        if begin.definition_key() != expected
            || !begin.current_for(runtime)
            || !begin.events().contains(event)
        {
            return Err(());
        }
        let current = runtime
            .companion_snapshot_including_dead(begin.actor())
            .map_err(|_| ())?;
        Ok(Some(Self {
            kind,
            source_room: room.pinned_activity_source_room()
                == Some(crate::content::bosses::activity_template::PinnedActivitySourceRoom::GoshnarsMegalomania),
            unmastered: current.state.master.is_none()
                && runtime.native_summon_master(begin.actor()).is_none(),
        }))
    }

    pub fn completed(
        &self,
        states: &ChannelSpellStates,
        runtime: &ChannelRuntimeV1,
        action: &PreparedSourceDeathAction,
    ) -> bool {
        action.current_for(runtime)
            && (!self.source_room
                || !self.unmastered
                || self.kind == Kind::Focus
                || states
                    .soul_war_callbacks
                    .megalomania
                    .as_ref()
                    .is_some_and(|owner| {
                        owner.phases.completed_aspect.as_ref() == Some(action.begin())
                    }))
    }
}

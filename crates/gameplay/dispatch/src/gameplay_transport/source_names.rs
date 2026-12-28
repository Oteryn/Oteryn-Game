//! Current all-role names for source callbacks, separate from client interest.
#[cfg(test)]
use super::*;

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::source_names::NativeHealthNamesData;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::source_names::NativeHealthNamesFrame;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::source_names::SourceNameRole;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::source_names::creature_named;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod native_health_unknown_tests {
    use super::*;

    #[test]
    fn unknown_names_allow_unrelated_targets_but_never_bypass_retired_frame() -> Result<(), String>
    {
        let id = |tag| [tag, 0, 0, 0, 0, tag, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, tag];
        let world =
            crate::foundation::WorldId::decode(&id(1)).map_err(|error| format!("{error:?}"))?;
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            crate::foundation::ChannelId::decode(&id(2)).map_err(|error| format!("{error:?}"))?,
            crate::foundation::NodeId::decode(&id(3)).map_err(|error| format!("{error:?}"))?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            3,
            crate::foundation::ChannelContentPin::test(world),
        )
        .map_err(|error| format!("{error:?}"))?;
        let session = GameSessionId::decode(&id(4)).map_err(|error| format!("{error:?}"))?;
        let reserved = runtime
            .reserve_fresh_session(session)
            .map_err(|error| format!("{error:?}"))?;
        let player = runtime
            .commit_fresh_session(reserved)
            .map_err(|error| format!("{error:?}"))?;
        runtime
            .initialize_first_entry_position(player)
            .map_err(|error| format!("{error:?}"))?;
        let creature = runtime
            .admit_test_creature(crate::foundation::MovementLocalPosition {
                x: 1,
                y: 1,
                floor: 7,
            })
            .map_err(|error| format!("{error:?}"))?;
        let data = NativeHealthNamesData {
            frame: NativeHealthNamesFrame::capture(&runtime).map_err(|_| "current frame")?,
            players: None,
            player_cohort: Vec::new(),
            npcs: Vec::new(),
            names: Vec::new(),
        };
        assert!(matches!(data.observe(&runtime, player), Ok(None)));
        assert!(matches!(data.observe(&runtime, creature), Ok(None)));
        assert!(
            data.observations(&runtime)
                .is_ok_and(|proofs| proofs.is_empty()),
            "unknown names produce no proof, not a global unavailable gate"
        );
        runtime.retire_owner_cycle();
        assert!(
            data.observe(&runtime, player).is_err(),
            "an unrelated target never bypasses scope/frame retirement"
        );
        assert!(data.observations(&runtime).is_err());
        Ok(())
    }
}

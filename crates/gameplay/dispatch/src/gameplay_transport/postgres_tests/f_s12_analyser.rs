use super::death_ml_loss_composed_fixtures::production_generation_with_pin;
use super::fixture::{Harness, debug, id, run};
use super::store_fixtures::serve;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, CharacterId, CharacterLease, CommandStatus, WorldId};
use crate::gameplay_transport::{
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
};
use oteryn_protocol_oteryn::{
    analyser::CAPABILITY_ANALYSER_V1,
    analyser_catalogue::{self as wire, ItemInfo},
};

#[test]
fn analyser_lookup_preserves_item_order_and_refuses_an_unavailable_reference() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "analyser lookup scenario panicked")??;
    println!(
        "POSTGRES_CASE_COMPLETED analyser_lookup_preserves_item_order_and_refuses_an_unavailable_reference"
    );
    Ok(())
}

fn scenario() -> TestResult {
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "f_s12_analyser", true, false).await?;
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = production_generation_with_pin(world, "content-1")?;
        let active = controller.active().ok_or("active generation")?;
        let native = active.native_gameplay().ok_or("native content")?;
        let room = pin.qualified_room();
        let start = room.entry_start();
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            room.map_revision_digest(),
            (start.x, start.y, start.floor),
        );
        let deps =
            Dependencies::with_content(channel_pin, room.clone(), native.spell_book().clone())?;
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = Some(active);
        deps.initialize(&owner).await;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|_| "analyser actor fence")?
            .ok_or("missing analyser actor fence")?
            .item_fence();
        admitted.item_fence = Some(fence);
        {
            let mut runtime = owner.runtime.lock().await;
            runtime
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(
                    deps.actor,
                    admitted.game_session_id,
                    CharacterLease::new(
                        CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
                        fence.character_lease_generation,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
        }
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[6, CAPABILITY_ANALYSER_V1],
        )
        .ok_or("analyser selection")?;
        let index = native.item_index().ok_or("item index")?;
        let gold = index
            .definition_ref("Item", "oteryn:item.tibia.i3031", "definition-r1")
            .ok_or("gold coin")?
            .get();
        let platinum = index
            .definition_ref("Item", "oteryn:item.tibia.i3035", "definition-r1")
            .ok_or("platinum coin")?
            .get();
        let command = wire::COMMAND_TYPE_ANALYSER_ITEM_QUERY;
        let replies = serve(
            &owner,
            &mut admitted,
            &[
                (command, wire::encode_request(&[platinum, gold])?),
                (command, wire::encode_request(&[gold, u32::MAX])?),
            ],
        )
        .await?;
        let [(accepted, bytes), (rejected, empty)] = replies.as_slice() else {
            return Err(format!("expected two analyser replies, got {replies:?}").into());
        };
        assert_eq!(*accepted, CommandStatus::Accepted);
        // TibiaWiki, "Platinum Coin" and "Gold Coin", pin the readable names
        // and exchange rate in gold. The item references come from the active pin.
        assert_eq!(
            wire::decode_reply(bytes)?,
            [
                ItemInfo {
                    item_type: platinum,
                    name: "platinum coin".into(),
                    coin_worth: 100
                },
                ItemInfo {
                    item_type: gold,
                    name: "gold coin".into(),
                    coin_worth: 1
                },
            ]
        );
        assert_eq!(
            (*rejected, empty.as_slice()),
            (CommandStatus::Rejected, &[][..])
        );
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

//! The pinned Galuna dialogue must open through the live NPC command owner.
use super::full_world_support::*;

#[test]
fn galuna_opens_a_conversation_on_the_first_greeting() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("galuna-greeting", scenario)
}

fn scenario() -> TestResult {
    world_scenario!(
        "galuna_greeting",
        |_h,
         _request,
         _seal,
         _authority,
         world_id,
         _native,
         _world,
         _cells,
         _room,
         _pin,
         deps,
         actor,
         session,
         owner,
         fence,
         admitted| {
            let key = "oteryn:npc.galuna";
            let model = NpcDataCatalogue::load(
                std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
                std::ffi::OsStr::new("world"),
                npc_catalogue_preproduction_limits(),
            )
            .map_err(debug)?
            .service_model_for_project()
            .map_err(debug)?;
            owner
                .states
                .chat
                .install_npc_talk(Arc::new(NpcTalkBook::from_model(&model)));
            let name = "Fixture Hero";
            owner.states.chat.admit(session, name, owner.owner_now());
            owner.states.chat.set_npc_service(session);
            let at = position(&owner, actor).await?;
            let npc = {
                let mut runtime = deps.runtime.lock().await;
                runtime
                    .place_npcs(
                        &NpcPlacementTable {
                            npcs: vec![NpcPlacements {
                                key: key.into(),
                                placements: vec![NpcPlacement {
                                    floor: -i8::try_from(at.floor)?,
                                    x: u16::try_from(at.x + 1)?,
                                    y: u16::try_from(at.y)?,
                                    direction: MovementFacing::South,
                                }],
                            }],
                        },
                        |_| true,
                        true,
                    )
                    .map_err(debug)?;
                let placed = runtime.visible_entities().npcs[0];
                EntityRef {
                    identity: placed.actor.placement_identity(),
                    generation: placed.generation,
                }
            };
            let outcome = owner
                .npc_talk(
                    actor,
                    UseCommand {
                        game_session_id: session,
                        command_id: 1,
                        item_fence: Some(fence),
                    },
                    NpcTalkIntent {
                        npc_actor: npc,
                        text: "hi".into(),
                    },
                )
                .await;
            assert_eq!(outcome.disposition, NpcIntentDisposition::Ok);
            let conversation = outcome.conversation.ok_or("Galuna's greeting")?;
            assert_eq!(
                conversation.open,
                Some((
                    npc,
                    oteryn_protocol_oteryn::npc_service::NpcConversationState::Open
                )),
            );
            let (_, definition) = model
                .npcs()
                .iter()
                .find(|(reference, _)| reference.key == key)
                .ok_or("Galuna definition")?;
            let greeting = definition
                .bank_dialogue
                .as_ref()
                .and_then(|dialogue| dialogue.greet.first())
                .ok_or("pinned greeting")?;
            assert_eq!(conversation.lines, [greeting.replace("|PLAYERNAME|", name)]);
            Ok(())
        }
    )
}

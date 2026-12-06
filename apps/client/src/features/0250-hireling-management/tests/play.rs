#[test]
fn hireling_management_crosses_the_real_session_loop()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            use crate::play::{Stepper, play_channel, run_session};
            use oteryn_client_runtime::raw_feature::FeatureCommand;
            use oteryn_session::{GatedCommandResult, SessionError};
            fn identity() -> [u8; 16] {
                let mut id = [1; 16];
                id[6] = 0x70;
                id[8] = 0x80;
                id
            }
            struct Features;
            fn result(capability: u32) -> Result<GatedCommandResult, SessionError> {
                Ok(GatedCommandResult {
                    command_id: 1,
                    status: oteryn_session::CommandStatus::Accepted,
                    server_sequence: 1,
                    payload: if capability == 250 {
                        oteryn_client_ui::hireling_management::wire::Reply::State(vec![
                            oteryn_client_ui::hireling_management::wire::Entry {
                                hireling: identity(),
                                name: "Alice".into(),
                                sex: 2,
                                look_type: 1107,
                                colors: [1, 2, 3, 4],
                                skills: 15,
                                outfits: 1,
                                position: Some((7, 9, 1)),
                            },
                        ])
                        .encode_wire()
                        .ok_or(SessionError::SessionUnusable)?
                    } else {
                        vec![255]
                    },
                })
            }
            impl Stepper for Features {
                async fn step(
                    &mut self,
                    _: oteryn_session::StepDirection,
                ) -> Result<oteryn_session::StepOutcome, SessionError> {
                    Err(SessionError::SessionUnusable)
                }
                async fn serve(
                    &mut self,
                    duration: std::time::Duration,
                ) -> Result<(), SessionError> {
                    tokio::time::sleep(duration).await;
                    Ok(())
                }
                fn drain(&mut self) -> Vec<oteryn_session::SessionEvent> {
                    Vec::new()
                }
                async fn combat(
                    &mut self,
                    _: crate::combat_input::CombatCommand,
                ) -> Result<crate::combat_input::CombatReport, SessionError> {
                    Err(SessionError::SessionUnusable)
                }
                async fn logout(
                    &mut self,
                ) -> Result<Option<oteryn_session::LogoutResult>, SessionError> {
                    Err(SessionError::SessionUnusable)
                }
                fn feature_selected(&self, capability: u32) -> bool {
                    capability == 250
                }
                async fn feature(
                    &mut self,
                    command: &FeatureCommand,
                ) -> Result<GatedCommandResult, SessionError> {
                    use oteryn_client_ui::hireling_management::wire;
                    if let Some(wire::Request::Outfit {
                        hireling,
                        look_type,
                        colors,
                    }) = wire::Request::decode(&command.payload)
                    {
                        assert_eq!(hireling, identity());
                        assert_eq!(look_type, 1109);
                        assert_eq!(colors, [5, 6, 7, 8]);
                        let mut reply = result(command.capability)?;
                        reply.payload = vec![1];
                        return Ok(reply);
                    }
                    assert_eq!(
                        wire::Request::decode(&command.payload),
                        Some(wire::Request::List)
                    );
                    result(command.capability)
                }
            }
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    use oteryn_client_ui::hireling_management::{Intent, select};
                    let (link, commands, outbox) = play_channel();
                    outbox.hireling_management_initialize(true);
                    // The ordinary Ctrl+Shift+H entry point must choose owned identity
                    // management when capability 250 is admitted, before outfit submission.
                    use oteryn_input_actions::{
                        ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent,
                    };
                    assert!(link.hireling_input(&[NormalizedInputEvent::Key {
                        code: KeyCode::new(11)?,
                        state: ButtonState::Pressed,
                        modifiers: Modifiers::one(Modifier::Control).with(Modifier::Shift),
                        repeat: false,
                    }]));
                    assert!(link.hireling_management_panel().open);
                    assert!(!link.hireling_panel().open);
                    assert_eq!(
                        link.hireling_management_panel().pending,
                        Some(oteryn_client_ui::hireling_management::wire::Request::List),
                    );
                    let task = tokio::spawn(run_session(Features, commands, outbox));
                    async fn ready(
                        link: &crate::play::PlayLink,
                    ) -> Result<(), tokio::time::error::Elapsed> {
                        tokio::time::timeout(std::time::Duration::from_secs(3), async {
                            while link.hireling_management_panel().pending.is_some() {
                                tokio::task::yield_now().await;
                            }
                        })
                        .await
                    }
                    ready(&link).await?;
                    let panel = link.hireling_management_panel();
                    assert_eq!(panel.entries.len(), 1);
                    assert_eq!(panel.entries[0].name, "Alice");
                    assert_eq!(panel.entries[0].colors, [1, 2, 3, 4]);
                    let text = oteryn_client_ui::hireling_management::panel_text(&panel);
                    assert!(
                        text.contains("Alice") && text.contains("Hireling identity and outfits")
                    );
                    assert!(select(
                        &mut crate::play::mailbox::lock(&link.mailbox).hireling_management,
                        0
                    ));
                    link.hireling_management_request(Intent::Outfit {
                        look_type: 1109,
                        colors: [5, 6, 7, 8],
                    });
                    ready(&link).await?;
                    let panel = link.hireling_management_panel();
                    assert_eq!(panel.entries[0].look_type, 1109);
                    assert_eq!(panel.entries[0].colors, [5, 6, 7, 8]);
                    assert_eq!(
                        panel.feedback,
                        Some("Outfit saved; refresh to read current server state")
                    );
                    drop(link);
                    task.await?;
                    Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
                })?;
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
        })?
        .join()
        .map_err(|_| "E12 session-loop test thread panicked")?
}

#[test]
fn unified_hireling_configuration_binds_identity_and_quote_before_sending()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::{
        feature_0250_hireling_management::input::configuration, mailbox::lock, play_channel,
    };
    use oteryn_client_runtime::cui3::store;
    use oteryn_client_ui::hireling_management::wire;
    let (link, mut receiver, _) = play_channel();
    let mut id = [1; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    let mut m = lock(&link.mailbox);
    m.hireling_management.selected = true;
    m.hireling_management.identity = Some(id);
    m.hireling_management.entries.push(wire::Entry {
        hireling: id,
        name: "Alice".into(),
        sex: 2,
        look_type: 1107,
        colors: [1, 2, 3, 4],
        skills: 0,
        outfits: 0,
        position: None,
    });
    m.store.selected = true;
    m.store.catalogue_category = "houses.hirelings".into();
    m.store.catalogue = Some(store::StoreCataloguePage {
        catalog_revision: "r1".into(),
        total_coins: 100,
        transferable_coins: 100,
        next_page_cursor: String::new(),
        offers: vec![store::StoreOffer {
            offer_key: "store:hireling:25438".into(),
            title: "Rename".into(),
            price: 73,
            currency: "coins".into(),
        }],
    });
    let review = configuration::review(&m, 131, "Bella")?;
    assert!(review.text().contains("73 coins"));
    assert!(!configuration::submit(
        &mut m,
        &link.commands,
        &review,
        false
    ));
    assert!(receiver.try_recv().is_err());
    assert!(configuration::submit(&mut m, &link.commands, &review, true));
    let crate::combat_input::PlayCommand::ServerMechanic(command) = receiver.try_recv()? else {
        return Err("purchase missing".into());
    };
    let (quote, custom) = store::decode_purchase_request_with_hireling(&command.payload)
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(quote.price, 73);
    assert_eq!(quote.catalog_revision, "r1");
    assert_eq!(custom.as_ref().and_then(|c| c.hireling_id), Some(id));
    assert_eq!(custom.and_then(|c| c.name), Some("Bella".into()));
    assert!(!configuration::submit(
        &mut m,
        &link.commands,
        &review,
        true
    ));
    for action in 132..=136 {
        m.store.pending = false;
        m.store.confirmed_purchase = None;
        let key = if action == 132 {
            "store:hireling:25437".to_owned()
        } else {
            format!("store:hireling:{}", 1001 + action - 133)
        };
        m.store.catalogue.as_mut().ok_or("catalogue")?.offers = vec![store::StoreOffer {
            offer_key: key.clone(),
            title: key.clone(),
            price: 5,
            currency: "coins".into(),
        }];
        let review = configuration::review(&m, action, "")?;
        assert!(configuration::submit(&mut m, &link.commands, &review, true));
        let crate::combat_input::PlayCommand::ServerMechanic(command) = receiver.try_recv()? else {
            return Err("configuration missing".into());
        };
        let (quote, custom) = store::decode_purchase_request_with_hireling(&command.payload)
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(quote.offer_key, key);
        if action == 132 {
            assert_eq!(custom.and_then(|c| c.hireling_id), Some(id));
        } else {
            assert!(custom.is_none());
        }
    }
    Ok(())
}

#[test]
fn management_banker_and_dismiss_target_selected_hireling()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
                use super::feature_0165_hireling::{native_form, wire_session};
                use oteryn_client_ui::hireling_management::wire::{Entry, Refusal, Reply, Request};
                use oteryn_session::CommandStatus::Accepted;

                let mut placed = [1; 16];
                placed[6] = 0x70;
                placed[8] = 0x80;
                let mut unplaced = placed;
                unplaced[15] = 2;
                let alice = Entry {
                    hireling: placed,
                    name: "Alice".into(),
                    sex: 2,
                    look_type: 1107,
                    colors: [1, 2, 3, 4],
                    skills: 1,
                    outfits: 1,
                    position: Some((7, 9, 1)),
                };
                let entries = Reply::State(vec![
                    alice.clone(),
                    Entry {
                        hireling: unplaced,
                        name: "Bella".into(),
                        position: None,
                        ..alice
                    },
                ])
                .encode_wire()
                .ok_or("owned hirelings")?;
                let (link, task, peer) = wire_session(
                    &[3, 51, 165, 250],
                    vec![
                        (470, Request::List.encode(), Accepted, entries.clone()),
                        (470, Request::List.encode(), Accepted, entries.clone()),
                        (
                            470,
                            Request::ReturnToLamp { hireling: unplaced }.encode(),
                            Accepted,
                            Reply::Refused(Refusal::NotActive)
                                .encode_wire()
                                .ok_or("refusal")?,
                        ),
                        (470, Request::List.encode(), Accepted, entries),
                        (
                            470,
                            Request::ReturnToLamp { hireling: placed }.encode(),
                            Accepted,
                            Reply::Committed.encode_wire().ok_or("return receipt")?,
                        ),
                    ],
                )
                .await?;
                let management = native_form(&link, "Hireling management")?;
                let banker = native_form(&link, "Banker Hireling")?;
                let ready = async |form| {
                    tokio::time::timeout(std::time::Duration::from_secs(3), async {
                        while link.feature_form_view(form).pending {
                            tokio::task::yield_now().await;
                        }
                    })
                    .await
                };
                link.hireling_management_open();
                ready(management).await?;
                link.feature_form_submit(management, 0, vec!["2".into()]);
                link.feature_form_submit(management, 12, Vec::new());
                ready(banker).await?;
                let shown = link.feature_form_view(banker);
                assert!(shown.open && shown.text.contains("Bella"), "{}", shown.text);
                let dismiss = shown
                    .buttons
                    .iter()
                    .position(|button| *button == "Dismiss")
                    .ok_or("Dismiss control")?;

                // The open Banker window retains Bella even if management changes to Alice.
                link.feature_form_submit(management, 0, vec!["1".into()]);
                link.feature_form_submit(banker, dismiss, Vec::new());
                ready(banker).await?;
                assert!(
                    link.feature_form_view(banker)
                        .text
                        .contains("Hireling is not placed")
                );
                let panel = link.hireling_management_panel();
                assert_eq!(panel.identity, Some(placed));
                assert_eq!(panel.entries[0].position, Some((7, 9, 1)));

                link.feature_form_submit(management, 12, Vec::new());
                ready(banker).await?;
                assert!(link.feature_form_view(banker).text.contains("Alice"));
                link.feature_form_submit(banker, dismiss, Vec::new());
                ready(banker).await?;
                assert_eq!(link.hireling_management_panel().entries[0].position, None);
                assert!(
                    link.feature_form_view(banker)
                        .text
                        .contains("Returned to lamp")
                );
                drop(link);
                task.await?;
                peer.await??;
                Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
            })?
        })?
        .join()
        .map_err(|_| "management banker test thread panicked")?
}

#[test]
fn hireling_form_selects_the_npc_generation_from_server_projection()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use super::feature_0165_hireling::native_form;
    use crate::{
        combat_input::PlayCommand,
        play::{mailbox::lock, play_channel},
    };
    use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
    use oteryn_client_ui::hireling_management::wire;

    let (link, mut commands, outbox) = play_channel();
    let npc = oteryn_session::EntityRef {
        identity: [7; 16],
        generation: 2,
    };
    let hireling_id = |tag| {
        let mut id = [tag; 16];
        id[6] = 0x70;
        id[8] = 0x80;
        id
    };
    let alice = hireling_id(1);
    let bella = hireling_id(2);
    {
        let mut mailbox = lock(&link.mailbox);
        let panel = &mut mailbox.hireling_management;
        panel.selected = true;
        panel.open = true;
        panel.entries = [(alice, "Alice"), (bella, "Bella")]
            .into_iter()
            .map(|(hireling, name)| wire::Entry {
                hireling,
                name: name.into(),
                sex: 2,
                look_type: 1107,
                colors: [1, 2, 3, 4],
                skills: 1,
                outfits: 0,
                position: Some((7, 9, 1)),
            })
            .collect();
        mailbox.dialogue.open = true;
        mailbox.dialogue.target = Some(npc);
    }
    let form = native_form(&link, "Hireling management")?;
    let action = link
        .feature_form_view(form)
        .buttons
        .iter()
        .position(|label| *label == "Select talking hireling")
        .ok_or("missing hireling NPC selection control")?;
    link.feature_form_submit(form, action, Vec::new());
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("missing hireling projection command".into());
    };
    assert_eq!(
        wire::Request::decode(&command.payload),
        Some(wire::Request::Projection)
    );
    outbox.hireling_management_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: wire::Reply::Projection(vec![wire::HirelingActorBinding {
            hireling: bella,
            entity: npc,
        }])
        .encode_wire()
        .ok_or("projection payload")?,
    });
    assert_eq!(link.hireling_management_panel().identity, Some(bella));
    assert_eq!(link.feature_form_view(form).fields[0], "2");

    let stale_npc = oteryn_session::EntityRef {
        generation: 1,
        ..npc
    };
    link.feature_form_submit(form, action, Vec::new());
    let _ = commands.try_recv()?;
    outbox.hireling_management_result(&GatedCommandResult {
        command_id: 2,
        server_sequence: 2,
        status: CommandStatus::Accepted,
        payload: wire::Reply::Projection(vec![wire::HirelingActorBinding {
            hireling: alice,
            entity: stale_npc,
        }])
        .encode_wire()
        .ok_or("stale projection payload")?,
    });
    assert_eq!(link.hireling_management_panel().identity, None);
    assert!(
        link.feature_form_view(form)
            .text
            .contains("You do not own this hireling")
    );
    Ok(())
}

#[test]
fn hireling_projection_refreshes_missing_or_unplaced_selection()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use super::feature_0165_hireling::{native_form, wire_session};
    use crate::play::mailbox::lock;
    use oteryn_client_ui::hireling_management::wire::{self, Reply, Request};
    use oteryn_session::CommandStatus::{Accepted, Rejected};
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
                for initial_list_succeeds in [false, true] {
                    let mut entry = test_hireling();
                    let npc = oteryn_session::EntityRef {
                        identity: [7; 16],
                        generation: 2,
                    };
                    let (status, payload) = if initial_list_succeeds {
                        (
                            Accepted,
                            Reply::State(vec![entry.clone()])
                                .encode_wire()
                                .ok_or("initial list")?,
                        )
                    } else {
                        (Rejected, Vec::new())
                    };
                    entry.position = Some((7, 9, 1));
                    let (link, task, peer) = wire_session(
                        &[3, 51, 165, 250],
                        vec![
                            (470, Request::List.encode(), status, payload),
                            (
                                470,
                                Request::Projection.encode(),
                                Accepted,
                                Reply::Projection(vec![wire::HirelingActorBinding {
                                    hireling: entry.hireling,
                                    entity: npc,
                                }])
                                .encode_wire()
                                .ok_or("live binding")?,
                            ),
                            (
                                470,
                                Request::List.encode(),
                                Accepted,
                                Reply::State(vec![entry.clone()])
                                    .encode_wire()
                                    .ok_or("refreshed list")?,
                            ),
                        ],
                    )
                    .await?;
                    link.hireling_management_open();
                    wait_for_management(&link, |p| p.pending.is_none()).await?;
                    {
                        let mut mailbox = lock(&link.mailbox);
                        mailbox.dialogue.open = true;
                        mailbox.dialogue.target = Some(npc);
                    }
                    let form = native_form(&link, "Hireling management")?;
                    link.feature_form_submit(form, 13, Vec::new());
                    wait_for_management(&link, |p| p.pending != Some(Request::Projection)).await?;
                    assert_eq!(
                        link.hireling_management_panel().identity,
                        Some(entry.hireling)
                    );
                    wait_for_management(&link, |p| p.entries.first() == Some(&entry)).await?;
                    assert_eq!(
                        link.hireling_management_panel().identity,
                        Some(entry.hireling)
                    );
                    assert_eq!(link.feature_form_view(form).fields[0], "1");
                    drop(link);
                    task.await?;
                    peer.await??;
                }
                Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
            })?
        })?
        .join()
        .map_err(|_| "hireling projection test thread panicked")?
}

#[cfg(bevy_shell)]
#[test]
fn hireling_committed_lamp_placement_refreshes_list_before_save_outfit()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use super::feature_0165_hireling::{native_form, wire_session};
    use crate::play::mailbox::lock;
    use oteryn_client_runtime::world_interaction::world_object as use_wire;
    use oteryn_client_ui::hireling_management::wire::{Reply, Request};
    use oteryn_session::CommandStatus::Accepted;
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
                let unplaced = test_hireling();
                let placed = oteryn_client_ui::hireling_management::wire::Entry {
                    position: Some((7, 9, 1)),
                    ..unplaced.clone()
                };
                let lamp = std::num::NonZeroU32::new(33).ok_or("lamp definition")?;
                let (link, task, peer) = wire_session(
                    &[3, 4, 6, 15, 51, 154, 165, 250],
                    vec![
                        (
                            470,
                            Request::List.encode(),
                            Accepted,
                            Reply::State(vec![unplaced.clone()])
                                .encode_wire()
                                .ok_or("initial list")?,
                        ),
                        (
                            use_wire::COMMAND_TYPE_USE_INTENT,
                            use_wire::encode_item_use_intent(&use_wire::UseIntent {
                                target: use_wire::UseTarget::ItemByDefinition(lamp),
                                use_with: None,
                                use_with_map_item: None,
                                use_with_position: None,
                            })
                            .map_err(|err| format!("{err:?}"))?,
                            Accepted,
                            use_wire::encode_use_result(use_wire::UseDisposition::Committed)
                                .map_err(|err| format!("{err:?}"))?,
                        ),
                        (
                            470,
                            Request::List.encode(),
                            Accepted,
                            Reply::State(vec![placed.clone()])
                                .encode_wire()
                                .ok_or("placed list")?,
                        ),
                        (
                            470,
                            Request::Outfit {
                                hireling: placed.hireling,
                                look_type: placed.look_type,
                                colors: [5, 6, 7, 8],
                            }
                            .encode(),
                            Accepted,
                            Reply::Committed.encode_wire().ok_or("outfit receipt")?,
                        ),
                    ],
                )
                .await?;
                let form = native_form(&link, "Hireling management")?;
                link.hireling_management_open();
                wait_for_management(&link, |p| p.entries.first() == Some(&unplaced)).await?;
                link.feature_form_submit(form, 0, vec!["1".into()]);
                lock(&link.mailbox).store.inbox.lamp_definition = Some(lamp);
                link.store_inbox_place_lamp();
                assert!(link.store_panel().pending);
                tokio::time::timeout(std::time::Duration::from_secs(3), async {
                    while link.store_panel().pending {
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                assert_eq!(
                    link.store_panel().inbox.lamp_definition,
                    None,
                    "lamp placement must commit"
                );
                wait_for_management(&link, |p| p.entries.first() == Some(&placed))
                    .await
                    .map_err(|_| "committed lamp placement did not refresh the management list")?;
                assert_eq!(
                    link.hireling_management_panel().identity,
                    Some(placed.hireling)
                );
                let mut fields = link.feature_form_view(form).fields;
                for (field, color) in fields[2..6].iter_mut().zip(5..=8) {
                    *field = color.to_string();
                }
                link.feature_form_submit(form, 1, fields);
                wait_for_management(&link, |p| p.entries[0].colors == [5, 6, 7, 8]).await?;
                drop(link);
                task.await?;
                peer.await??;
                Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
            })?
        })?
        .join()
        .map_err(|_| "hireling placement test thread panicked")?
}

fn test_hireling() -> oteryn_client_ui::hireling_management::wire::Entry {
    oteryn_client_ui::hireling_management::wire::Entry {
        hireling: [1, 2, 3, 4, 5, 6, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 9],
        name: "Alice".into(),
        sex: 2,
        look_type: 1107,
        colors: [1, 2, 3, 4],
        skills: 0,
        outfits: 0,
        position: None,
    }
}

async fn wait_for_management(
    link: &crate::play::PlayLink,
    condition: impl Fn(&oteryn_client_ui::hireling_management::Panel) -> bool,
) -> Result<(), tokio::time::error::Elapsed> {
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        while !condition(&link.hireling_management_panel()) {
            tokio::task::yield_now().await;
        }
    })
    .await
}

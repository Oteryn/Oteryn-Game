use super::*;
use crate::gameplay_transport::connection::serve::run_connection_test;

/// WORLDINT-WIRE-1: a `SEALED` authority outcome carries its gate message id through the
/// server to the result under capability 11, and is refused as plain `Rejected` without it.
#[test]
fn a_sealed_use_carries_its_gate_message_id_only_under_capability_11() -> Result<(), Box<dyn Error>>
{
    run_connection_test(|| async {
        let authority = UseAuthority {
            uses: RefCell::new(Vec::new()),
            commands: RefCell::new(Vec::new()),
            overlay: None,
            watermark: None,
            outcome: UseOutcome {
                disposition: UseDisposition::Sealed,
                committed: None,
                earned: EarnedNotice::NoneEarned,
                reward_granted: None,
                gate_message_id: Some(42),
                potion_utterance: None,
                refusal_detail: None,
            },
        };
        let use_type = u64::from(COMMAND_TYPE_USE_INTENT);
        let frames_with = |capabilities: &'static [u32]| {
            let offered = [
                OfferedCapability {
                    id: CAPABILITY_ITEM_USE_V1,
                    requires: &[],
                },
                OfferedCapability {
                    id: 18,
                    requires: &[],
                },
                OfferedCapability {
                    id: CAPABILITY_WORLD_INTERACTION_V1,
                    requires: &[
                        CAPABILITY_ITEM_USE_V1, // ITEM_USE_V1
                        18,                     // WORLD_MAP_VIEW_V1
                    ],
                },
            ];
            let selected = SelectedCapabilities::select(&offered, capabilities).expect("selection");
            let admitted = AdmittedSession {
                continuity: SessionContinuity {
                    selected_capabilities: selected,
                    ..SessionContinuity::FRESH
                },
                ..positioned().expect("session")
            };
            (
                admitted,
                use_command(1, 1, use_type, b"oteryn:cell/entry-door", 0),
            )
        };
        let result_present = |frames: &[Vec<u8>], status, payload: &[u8]| {
            (0..64u64).any(|sequence| {
                encode_command_result(1, 1, sequence, status, payload)
                    .is_ok_and(|expected| frames.contains(&expected))
            })
        };
        let (admitted, command) = frames_with(&[
            CAPABILITY_ITEM_USE_V1,          // ITEM_USE_V1
            18,                              // WORLD_MAP_VIEW_V1
            CAPABILITY_WORLD_INTERACTION_V1, // WORLD_INTERACTION_V1
        ]);
        let (_end, frames) = drive_session(&authority, admitted, &[command]).await?;
        let sealed = encode_use_result_with_gate(UseDisposition::Sealed, Some(42)).expect("sealed");
        assert!(result_present(&frames, CommandStatus::Accepted, &sealed));

        let (admitted, command) = frames_with(&[CAPABILITY_ITEM_USE_V1]);
        let (_end, frames) = drive_session(&authority, admitted, &[command]).await?;
        assert!(result_present(
            &frames,
            CommandStatus::Rejected,
            &encode_use_result(UseDisposition::Rejected).unwrap_or_default()
        ));
        Ok(())
    })
}

#[test]
fn prey_unoffered_command_is_refused_by_real_dispatch() -> Result<(), Box<dyn Error>> {
    use oteryn_protocol_oteryn::prey::{self, CAPABILITY_PREY_V1, COMMAND_TYPE_PREY};
    run_connection_test(|| async {
        for offered in [
            super::super::super::capabilities::PRODUCTION_OFFERED_CAPABILITIES,
            super::super::super::capabilities::ITEM_VIEW_OFFERED_CAPABILITIES,
            super::super::super::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
        ] {
            let selected =
                SelectedCapabilities::select(offered, &[CAPABILITY_PREY_V1]).ok_or("selection")?;
            assert!(!selected.as_slice().contains(&CAPABILITY_PREY_V1));
            assert!(!selected.command_selected(COMMAND_TYPE_PREY));
            let authority = UseAuthority {
                uses: RefCell::new(Vec::new()),
                commands: RefCell::new(Vec::new()),
                overlay: None,
                watermark: None,
                outcome: UseOutcome {
                    disposition: UseDisposition::NothingToUse,
                    committed: None,
                    earned: EarnedNotice::NoneEarned,
                    reward_granted: None,
                    gate_message_id: None,
                    potion_utterance: None,
                    refusal_detail: None,
                },
            };
            let admitted = AdmittedSession {
                continuity: SessionContinuity {
                    selected_capabilities: selected,
                    ..SessionContinuity::FRESH
                },
                ..positioned()?
            };
            for payload in [
                prey::encode_request(&prey::Request::Query).map_err(|e| format!("{e:?}"))?,
                vec![255],
            ] {
                let mut command = Vec::new();
                scalar(&mut command, 1, 1);
                scalar(&mut command, 2, u64::from(COMMAND_TYPE_PREY));
                bytes(&mut command, 4, &payload);
                let command = envelope(7, ADMITTED_GENERATION, &command);
                let (_, frames) = drive_session(&authority, admitted, &[command]).await?;
                assert!(frames.contains(&encode_command_result(
                    1,
                    1,
                    1,
                    CommandStatus::Rejected,
                    &[]
                )?));
                assert!(authority.uses.borrow().is_empty());
                assert!(authority.commands.borrow().is_empty());
            }
        }
        Ok(())
    })
}

#[test]
fn depot_search_without_negotiated_capability_is_refused_by_real_dispatch()
-> Result<(), Box<dyn Error>> {
    use oteryn_protocol_oteryn::depot_search::{
        self, CAPABILITY_DEPOT_SEARCH_V1, COMMAND_TYPE_DEPOT_SEARCH,
    };
    run_connection_test(|| async {
        use super::super::super::capabilities::{
            BUNDLE_WORLD_OFFERED_CAPABILITIES, ITEM_VIEW_OFFERED_CAPABILITIES,
            PRODUCTION_OFFERED_CAPABILITIES,
        };
        for (offered, supported) in [
            (PRODUCTION_OFFERED_CAPABILITIES, &[153][..]),
            (ITEM_VIEW_OFFERED_CAPABILITIES, &[153][..]),
            (BUNDLE_WORLD_OFFERED_CAPABILITIES, &[][..]),
            (BUNDLE_WORLD_OFFERED_CAPABILITIES, &[153][..]),
        ] {
            let selected = SelectedCapabilities::select(offered, supported).ok_or("selection")?;
            assert!(!selected.as_slice().contains(&CAPABILITY_DEPOT_SEARCH_V1));
            assert!(!selected.command_selected(COMMAND_TYPE_DEPOT_SEARCH));
            let authority = UseAuthority {
                uses: RefCell::new(Vec::new()),
                commands: RefCell::new(Vec::new()),
                overlay: None,
                watermark: None,
                outcome: UseOutcome {
                    disposition: UseDisposition::NothingToUse,
                    committed: None,
                    earned: EarnedNotice::NoneEarned,
                    reward_granted: None,
                    gate_message_id: None,
                    potion_utterance: None,
                    refusal_detail: None,
                },
            };
            let admitted = AdmittedSession {
                continuity: SessionContinuity {
                    selected_capabilities: selected,
                    ..SessionContinuity::FRESH
                },
                ..positioned()?
            };
            for payload in [
                depot_search::encode_request(depot_search::Request::Search { client_id: 3031 })
                    .map_err(|e| format!("{e:?}"))?,
                vec![255],
            ] {
                let mut command = Vec::new();
                scalar(&mut command, 1, 1);
                scalar(&mut command, 2, u64::from(COMMAND_TYPE_DEPOT_SEARCH));
                bytes(&mut command, 4, &payload);
                let command = envelope(7, ADMITTED_GENERATION, &command);
                let (_, frames) = drive_session(&authority, admitted, &[command]).await?;
                let mut results = 0;
                for frame in &frames {
                    let envelope = oteryn_protocol_oteryn::decode_wire_envelope(frame)?;
                    if envelope.message_type() == oteryn_protocol_oteryn::MessageType::CommandResult
                    {
                        let result =
                            oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
                        assert_eq!(result.command_id, 1);
                        assert_eq!(result.status, CommandStatus::Rejected);
                        assert!(result.payload.is_empty());
                        results += 1;
                    }
                }
                assert_eq!(results, 1);
                assert!(authority.uses.borrow().is_empty());
                assert!(authority.commands.borrow().is_empty());
            }
        }
        Ok(())
    })
}

#[test]
fn command_refusal_detail_fits_the_fully_composed_bundle_selection() -> Result<(), Box<dyn Error>> {
    struct FullBundle;
    macro_rules! available {
        ($($name:ident),* $(,)?) => {
            $(fn $name(&self) -> bool { true })*
        };
    }
    impl FreshAdmissionAuthority for FullBundle {
        async fn admit(
            &self,
            _: FreshAdmissionAttempt<'_>,
        ) -> Result<AdmittedSession, AdmissionRefusal> {
            Err(AdmissionRefusal::Rejected)
        }

        fn offered_capabilities(&self) -> &'static [OfferedCapability] {
            crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES
        }

        fn world_weather(&self) -> Option<&crate::world_weather::WorldWeatherSource> {
            crate::world_weather::shipped()
        }

        async fn native_world_presentation_available(&self) -> bool {
            true
        }

        fn charm_progression_offers_available(&self) -> (bool, bool) {
            (true, true)
        }

        available!(
            action_bar_cooldowns_available,
            animus_mastery_available,
            appearance_available,
            battle_instinct_status_available,
            character_info_available,
            condition_status_available,
            cyclopedia_available,
            daily_boost_available,
            daily_reward_available,
            death_protection_available,
            hireling_available,
            hireling_management_available,
            house_guild_acl_available,
            house_podium_available,
            house_rotation_available,
            house_wrap_available,
            imbuement_details_available,
            item_forge_available,
            loyalty_skills_available,
            mechanics_status_available,
            party_effects_available,
            personal_map_marks_available,
            potion_durations_available,
            prey_available,
            rest_status_available,
            server_info_available,
            server_modal_available,
            skill_display_available,
            skill_progress_available,
            spellbook_details_available,
            subarea_available,
            task_board_available,
            weapon_proficiency_state_available,
        );
    }

    run_connection_test(|| async {
        use crate::gameplay_transport::capabilities::{
            BUNDLE_WORLD_OFFERED_CAPABILITIES, SELECTED_CAPACITY,
        };
        use oteryn_protocol_oteryn::house_podium::CAPABILITY_HOUSE_PODIUM_V1;
        use oteryn_protocol_oteryn::refusal_detail::CAPABILITY_COMMAND_REFUSAL_DETAIL_V1;
        let registry: serde_json::Value =
            serde_json::from_str(oteryn_protocol_oteryn::PROTOCOL_OTERYN_V1_REGISTRY_JSON)?;
        let every_id: Vec<u32> = serde_json::from_value(serde_json::Value::Array(
            registry["capabilities"]
                .as_array()
                .ok_or("capability registry")?
                .iter()
                .map(|entry| entry["id"].clone())
                .collect(),
        ))?;
        let selected = fresh_capability_selection(&FullBundle, &every_id)
            .await
            .ok_or("fully composed bundle selection exceeded capacity")?;
        assert!(selected.contains(CAPABILITY_HOUSE_PODIUM_V1));
        // The shipped client must be able to log in to the fully composed bundle.
        let shipped =
            fresh_capability_selection(&FullBundle, oteryn_session::CLIENT_SUPPORTED_CAPABILITIES)
                .await
                .ok_or("the shipped client's selection exceeded capacity")?;
        assert!(shipped.contains(CAPABILITY_HOUSE_PODIUM_V1));
        let boot_subset =
            SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, selected.as_slice())
                .ok_or("boot selection exceeded capacity")?;
        // Fresh admission composes live optional producers outside the boot offer.
        assert!(
            selected
                .as_slice()
                .iter()
                .any(|capability| !boot_subset.contains(*capability)),
            "the fully composed selection has no producer outside the boot offer"
        );
        assert_eq!(
            retained_fresh_capability_selection(&FullBundle, selected.as_slice()).await,
            Some(selected),
        );
        let without_live_producers = Authority::new(Err(AdmissionRefusal::Rejected));
        assert_eq!(
            retained_fresh_capability_selection(&without_live_producers, selected.as_slice()).await,
            None,
        );
        assert!(
            selected.contains(CAPABILITY_COMMAND_REFUSAL_DETAIL_V1),
            "fully composed bundle omitted capability 744"
        );
        assert!(
            selected.contains(oteryn_protocol_oteryn::npc_shop::CAPABILITY_NPC_SHOP_RECEIPT_V1)
        );
        assert!(selected.contains(oteryn_protocol_oteryn::server_modal::CAPABILITY_BED_RECEIPT_V1));
        eprintln!(
            "fully composed bundle selected {} of {SELECTED_CAPACITY} capabilities",
            selected.as_slice().len()
        );
        // A selection over the bound refuses every login, so the bound is raised while new
        // capabilities still fit.
        const HEADROOM: usize = 16;
        for (name, selection) in [("registry", selected), ("shipped client", shipped)] {
            let count = selection.as_slice().len();
            assert!(
                count + HEADROOM <= SELECTED_CAPACITY,
                "the {name} selects {count} of {SELECTED_CAPACITY} capabilities; raise \
                 SELECTED_CAPACITY and the PostgreSQL bound together"
            );
        }
        Ok(())
    })
}

#[test]
fn command_refusal_detail_egress_keeps_legacy_payload_bytes() -> Result<(), Box<dyn Error>> {
    use crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES;
    use oteryn_protocol_oteryn::refusal_detail::{
        CAPABILITY_COMMAND_REFUSAL_DETAIL_V1, CAPABILITY_REFUSAL_DETAIL_V1, RefusalDetail,
    };
    use oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES;

    run_connection_test(|| async {
        let authority = UseAuthority {
            uses: RefCell::new(Vec::new()),
            commands: RefCell::new(Vec::new()),
            overlay: None,
            watermark: None,
            outcome: UseOutcome {
                refusal_detail: Some(RefusalDetail::Busy),
                ..UseOutcome::rejected()
            },
        };
        let supported = [
            CAPABILITY_WORLD_SPATIAL_ENTITIES,
            CAPABILITY_REFUSAL_DETAIL_V1,
            CAPABILITY_COMMAND_REFUSAL_DETAIL_V1,
        ];
        let cases = [
            (&supported[..1], &[0x08, 0x06][..]),
            (&supported[..2], &[0x08, 0x06, 0x78, 0x01][..]),
            (&supported[..], &[0x08, 0x06, 0x78, 0x0a][..]),
        ];
        for (supported, expected) in cases {
            let mut admitted = positioned()?;
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, supported)
                    .ok_or("bundle selection")?;
            let command = use_command(
                1,
                1,
                u64::from(COMMAND_TYPE_USE_INTENT),
                b"oteryn:cell/entry-door",
                0,
            );
            let (end, frames) = drive_session(&authority, admitted, &[command]).await?;
            let mut replies = 0;
            for frame in frames {
                let envelope = decode_wire_envelope(&frame)?;
                if envelope.message_type() == MessageType::CommandResult {
                    let result = oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
                    assert_eq!(result.status, CommandStatus::Rejected);
                    assert_eq!(result.payload, expected, "selection {supported:?}");
                    replies += 1;
                }
            }
            assert_eq!(replies, 1, "selection {supported:?}: {end:?}");
        }
        assert_eq!(authority.uses.borrow().len(), cases.len());
        Ok(())
    })
}

#[test]
fn entry_room_dev_client_selects_guild_and_party_without_bundle_mechanics()
-> Result<(), Box<dyn Error>> {
    // qualification::seam_flow has no bundle, active native gameplay or NPC book.
    // The real node's default entry-room generation also has no native gameplay.
    let authority = Authority::new(Err(AdmissionRefusal::Rejected));
    let base =
        crate::gameplay_transport::world_required_capabilities::offered_for_scope(false, None);
    let offered = mechanic_offers(&authority, base.to_vec());
    let selected =
        SelectedCapabilities::select(&offered, oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES)
            .ok_or("selection capacity")?;
    assert!(
        selected.contains(40),
        "guild has no prerequisite and is offered on the entry room"
    );
    assert!(
        selected.contains(42),
        "party requires only spatial entities (6)"
    );
    for id in [4, 37, 43, 60, 62, 63, 68, 72, 81, 140, 165, 286] {
        assert!(
            !selected.contains(id),
            "unexpected entry-room mechanic {id}"
        );
    }
    Ok(())
}

#[test]
fn potion_utterance_only_reaches_the_negotiated_use_receipt() -> Result<(), Box<dyn Error>> {
    use oteryn_protocol_oteryn::world_object::{
        CAPABILITY_POTION_UTTERANCE_V1, PotionUtterance, decode_use_result_with_utterance,
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async {
                let authority = UseAuthority {
                    uses: RefCell::new(Vec::new()),
                    commands: RefCell::new(Vec::new()),
                    overlay: None,
                    watermark: None,
                    outcome: UseOutcome {
                        disposition: UseDisposition::Committed,
                        potion_utterance: Some(PotionUtterance::Restore),
                        ..UseOutcome::rejected()
                    },
                };
                let offered = [
                    OfferedCapability {
                        id: CAPABILITY_ITEM_USE_V1,
                        requires: &[],
                    },
                    OfferedCapability {
                        id: CAPABILITY_POTION_UTTERANCE_V1,
                        requires: &[CAPABILITY_ITEM_USE_V1],
                    },
                ];
                for (supported, expected) in [
                    (&[CAPABILITY_ITEM_USE_V1][..], None),
                    (
                        &[CAPABILITY_ITEM_USE_V1, CAPABILITY_POTION_UTTERANCE_V1][..],
                        Some(PotionUtterance::Restore),
                    ),
                ] {
                    let mut admitted = positioned()?;
                    admitted.continuity.selected_capabilities =
                        SelectedCapabilities::select(&offered, supported)
                            .ok_or("potion capability selection")?;
                    let command = use_command(
                        1,
                        1,
                        u64::from(COMMAND_TYPE_USE_INTENT),
                        b"oteryn:cell/entry-door",
                        0,
                    );
                    let (_, frames) = drive_session(&authority, admitted, &[command]).await?;
                    let mut replies = 0;
                    for frame in frames {
                        let envelope = decode_wire_envelope(&frame)?;
                        if envelope.message_type() == MessageType::CommandResult {
                            let result =
                                oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
                            assert_eq!(result.status, CommandStatus::Accepted);
                            if expected.is_none() {
                                assert_eq!(result.payload, [0x08, 1]);
                            }
                            assert_eq!(
                                decode_use_result_with_utterance(result.payload)
                                    .map_err(|error| format!("{error:?}"))?,
                                (UseDisposition::Committed, None, expected),
                            );
                            replies += 1;
                        }
                    }
                    assert_eq!(replies, 1);
                }
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "potion receipt connection panicked")??;
    Ok(())
}

#[test]
fn unreadable_stash_sequences_refusal_and_quick_loot_leaves_ordinal_available()
-> Result<(), Box<dyn Error>> {
    use oteryn_protocol_oteryn::quick_loot::{
        COMMAND_TYPE_QUICK_LOOT, QuickLootAction, QuickLootRequest, QuickLootResult,
        encode_quick_loot_request,
    };
    use oteryn_protocol_oteryn::stash::{
        CAPABILITY_STASH_ACTIONS_V1, COMMAND_TYPE_STASH_ROW_ACTION, StashRowAction, StashRowIntent,
        encode_stash_row_intent,
    };
    #[derive(Default)]
    struct UnavailableEdit {
        commands: crate::gameplay_transport::session_ingress::SessionCommands,
        readable: Cell<bool>,
    }
    impl FreshAdmissionAuthority for UnavailableEdit {
        async fn admit(
            &self,
            _: FreshAdmissionAttempt<'_>,
        ) -> Result<AdmittedSession, AdmissionRefusal> {
            Err(AdmissionRefusal::Rejected)
        }

        fn session_commands(
            &self,
        ) -> Option<&crate::gameplay_transport::session_ingress::SessionCommands> {
            Some(&self.commands)
        }

        async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
            Some(at(0))
        }

        async fn observe_character_inventory(
            &self,
            _: ExactActorRef,
            _: GameSessionId,
        ) -> Option<InventoryItems> {
            Some(InventoryItems::default())
        }

        async fn replay_or_fence(
            &self,
            _: AdmittedSession,
            command: oteryn_protocol_oteryn::ClientCommandView<'_>,
        ) -> Result<
            Option<crate::durability::command_replay::CommandReceipt>,
            crate::durability::DurabilityError,
        > {
            if self.readable.get() {
                return Ok(None);
            }
            if command.command_type == COMMAND_TYPE_QUICK_LOOT {
                return std::future::pending().await;
            }
            Err(crate::durability::DurabilityError::Unavailable)
        }

        async fn quick_loot(
            &self,
            _: AdmittedSession,
            _: UseCommand,
            _: QuickLootRequest,
        ) -> Option<(CommandStatus, QuickLootResult)> {
            assert!(self.readable.get());
            Some((
                CommandStatus::Accepted,
                QuickLootResult {
                    items: Vec::new(),
                    committed_corpse_count: None,
                },
            ))
        }

        async fn stash_row_action(
            &self,
            _: ExactActorRef,
            _: UseCommand,
            intent: StashRowIntent,
            _: bool,
        ) -> Result<Option<std::num::NonZeroU32>, crate::durability::DurabilityError> {
            assert!(self.readable.get());
            assert_eq!(intent.action, StashRowAction::LootAdd);
            Ok(Some(std::num::NonZeroU32::MIN))
        }
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async {
                let mut admitted = positioned()?;
                let offered = super::super::super::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES;
                admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                    offered,
                    &[4, 6, 37, 62, 98, CAPABILITY_STASH_ACTIONS_V1],
                )
                .ok_or("stash actions selection")?;
                let payload = encode_stash_row_intent(StashRowIntent {
                    row: uuid_v7(23),
                    action: StashRowAction::LootAdd,
                })
                .map_err(|error| format!("{error:?}"))?;
                let quick_payload = encode_quick_loot_request(&QuickLootRequest {
                    action: QuickLootAction::LootAll,
                    corpse: None,
                    category: None,
                    recipient: None,
                    recipient_id: None,
                    fallback_to_main: false,
                    filter_mode: None,
                    filter_definition_ref: None,
                })
                .map_err(|error| format!("{error:?}"))?;
                for (command_type, payload) in [
                    (COMMAND_TYPE_STASH_ROW_ACTION, payload.as_slice()),
                    (COMMAND_TYPE_QUICK_LOOT, quick_payload.as_slice()),
                ] {
                    let authority = UnavailableEdit::default();
                    let encode = |generation, command_id| {
                        oteryn_protocol_oteryn::encode_client_command(
                            generation,
                            &oteryn_protocol_oteryn::ClientCommandValue {
                                command_id,
                                command_type,
                                payload,
                            },
                        )
                    };
                    let (end, frames) =
                        drive_session(&authority, admitted, &[encode(ADMITTED_GENERATION, 1)?])
                            .await?;
                    let ConnectionEnd::AdmittedThenDisconnected(mut lost) = end else {
                        return Err("the failed receipt read must close the connection".into());
                    };
                    let initial = frames
                        .iter()
                        .map(|frame| decode_wire_envelope(frame))
                        .collect::<Result<Vec<_>, _>>()?;
                    let initial = initial
                        .iter()
                        .filter(|envelope| envelope.message_type() == MessageType::CommandResult)
                        .map(|envelope| {
                            oteryn_protocol_oteryn::decode_command_result(envelope.payload())
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    let stash = command_type == COMMAND_TYPE_STASH_ROW_ACTION;
                    if stash {
                        let [refusal] = initial.as_slice() else {
                            return Err("one sequenced stash refusal".into());
                        };
                        assert_eq!(
                            (refusal.command_id, refusal.status, refusal.payload),
                            (1, CommandStatus::Rejected, &[][..])
                        );
                    } else {
                        assert!(initial.is_empty());
                    }
                    let next = if stash { 2 } else { 1 };
                    assert_eq!(lost.continuity.next_command_id, next);
                    assert!(authority.commands.resumable(&lost));

                    authority.readable.set(true);
                    lost.continuity.connection_generation = RESUMED_GENERATION;
                    let commands = if stash {
                        vec![
                            encode(RESUMED_GENERATION, 1)?,
                            encode(RESUMED_GENERATION, next)?,
                        ]
                    } else {
                        vec![encode(RESUMED_GENERATION, next)?]
                    };
                    let (_, replies) = drive_session(&authority, lost, &commands).await?;
                    let replies = replies
                        .iter()
                        .map(|frame| decode_wire_envelope(frame))
                        .collect::<Result<Vec<_>, _>>()?;
                    let replies = replies
                        .iter()
                        .filter(|frame| frame.message_type() == MessageType::CommandResult)
                        .map(|frame| oteryn_protocol_oteryn::decode_command_result(frame.payload()))
                        .collect::<Result<Vec<_>, _>>()?;
                    let result = match (stash, replies.as_slice()) {
                        (true, [replay, result]) => {
                            assert_eq!(
                                (replay.command_id, replay.status, replay.payload),
                                (1, CommandStatus::DuplicateReplay, &[][..])
                            );
                            result
                        }
                        (false, [result]) => result,
                        _ => return Err("unexpected post-reconnect results".into()),
                    };
                    assert_eq!(
                        (result.command_id, result.status),
                        (next, CommandStatus::Accepted)
                    );
                    if command_type == COMMAND_TYPE_STASH_ROW_ACTION {
                        assert_eq!(
                            result.payload,
                            &oteryn_protocol_oteryn::stash::encode_stash_row_result(
                                std::num::NonZeroU32::MIN
                            ),
                        );
                    }
                }
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "stash and quick loot probe connection panicked")??;
    Ok(())
}

#[test]
fn stash_unknown_write_keeps_original_pending() -> Result<(), Box<dyn Error>> {
    use crate::durability::{
        DurabilityError, character_stash::StashReceipt, command_replay::CommandReceipt,
        item_transfer::CurrentCharacterItemFence,
    };
    use crate::foundation::{ConnectionGeneration, RuntimeScopeRefV1, ScopeOwnershipGeneration};
    use crate::gameplay_transport::session_ingress::SessionCommands;
    use oteryn_protocol_oteryn::stash::*;
    use oteryn_protocol_oteryn::{ClientCommandView, depot_search};
    use std::cell::Cell;

    struct LostCommit {
        commands: SessionCommands,
        fence: CurrentCharacterItemFence,
        command_type: u32,
        payload: Vec<u8>,
        probes: Cell<u8>,
        writes: Cell<u8>,
        inline_probe: Cell<bool>,
    }

    impl FreshAdmissionAuthority for LostCommit {
        async fn admit(
            &self,
            _: FreshAdmissionAttempt<'_>,
        ) -> Result<AdmittedSession, AdmissionRefusal> {
            Err(AdmissionRefusal::Rejected)
        }

        fn session_commands(&self) -> Option<&SessionCommands> {
            Some(&self.commands)
        }

        async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
            Some(at(0))
        }

        async fn replay_or_fence(
            &self,
            admitted: AdmittedSession,
            command: ClientCommandView<'_>,
        ) -> Result<Option<CommandReceipt>, DurabilityError> {
            assert_eq!(admitted.item_fence, Some(self.fence));
            assert_eq!(
                (command.command_id, command.command_type, command.payload),
                (1, self.command_type, self.payload.as_slice()),
            );
            if admitted.runtime_actor.is_some() {
                if self.writes.get() == 0 {
                    return Ok(None);
                }
                self.inline_probe.set(true);
                return Err(DurabilityError::Unavailable);
            }
            let probe = self.probes.get();
            self.probes.set(probe + 1);
            match probe {
                0 => Err(DurabilityError::Unavailable),
                1 => Ok(None),
                _ => match command.command_type {
                    COMMAND_TYPE_STASH_INTENT => Ok(Some(CommandReceipt::Stash(StashReceipt {
                        outcome: StashOutcome::Committed,
                        stowed_quantity: 0,
                        transaction: uuid_v7(90),
                    }))),
                    COMMAND_TYPE_STASH_ROW_ACTION => Ok(Some(CommandReceipt::Payload(
                        encode_stash_row_result(std::num::NonZeroU32::MIN),
                    ))),
                    depot_search::COMMAND_TYPE_DEPOT_SEARCH => Ok(Some(CommandReceipt::Payload(
                        depot_search::encode_reply(&depot_search::Reply {
                            outcome: depot_search::Outcome::Retrieved,
                            retrieved: 1,
                            results: Vec::new(),
                        })
                        .map_err(|_| DurabilityError::InvalidStoredState)?,
                    ))),
                    _ => Err(DurabilityError::InvalidStoredState),
                },
            }
        }

        async fn stash_row_action(
            &self,
            _: ExactActorRef,
            _: UseCommand,
            _: StashRowIntent,
            _: bool,
        ) -> Result<Option<std::num::NonZeroU32>, DurabilityError> {
            self.writes.set(self.writes.get() + 1);
            Err(DurabilityError::CommitOutcomeUnknown)
        }

        async fn depot_search_on_wire(
            &self,
            _: ExactActorRef,
            _: AdmittedSession,
            _: u64,
            _: depot_search::Request,
            _: &[u8],
        ) -> Result<depot_search::Reply, DurabilityError> {
            self.writes.set(self.writes.get() + 1);
            Err(DurabilityError::CommitOutcomeUnknown)
        }

        async fn observe_character_inventory(
            &self,
            _: ExactActorRef,
            _: GameSessionId,
        ) -> Option<InventoryItems> {
            Some(InventoryItems::default())
        }

        async fn stash_filtered(
            &self,
            _: ExactActorRef,
            _: UseCommand,
            _: StashIntent,
            _: Option<StashFilter>,
            _: Option<crate::gameplay_transport::item_view::ItemKey>,
            _: bool,
        ) -> Result<StashReply, DurabilityError> {
            self.writes.set(self.writes.get() + 1);
            Err(DurabilityError::CommitOutcomeUnknown)
        }
    }

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async {
                let cases = [
                    (
                        COMMAND_TYPE_STASH_INTENT,
                        encode_stash_intent(StashIntent {
                            action: StashAction::Withdraw {
                                row: uuid_v7(23),
                                amount: 1,
                            },
                            page: 0,
                        })
                        .map_err(|error| format!("{error:?}"))?,
                    ),
                    (
                        COMMAND_TYPE_STASH_ROW_ACTION,
                        encode_stash_row_intent(StashRowIntent {
                            action: StashRowAction::LootAdd,
                            row: uuid_v7(23),
                        })
                        .map_err(|error| format!("{error:?}"))?,
                    ),
                    (
                        depot_search::COMMAND_TYPE_DEPOT_SEARCH,
                        depot_search::encode_request(depot_search::Request::Retrieve {
                            client_id: 3031,
                            all: false,
                        })
                        .map_err(|error| format!("{error:?}"))?,
                    ),
                ];
                for (command_type, payload) in cases {
                    let mut admitted = positioned()?;
                    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                        super::super::super::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
                        &[
                            4,
                            6,
                            37,
                            62,
                            98,
                            depot_search::CAPABILITY_DEPOT_SEARCH_V1,
                            CAPABILITY_STASH_ACTIONS_V1,
                        ],
                    )
                    .ok_or("stash capability")?;
                    let fence = CurrentCharacterItemFence {
                        character_id: crate::domain::CharacterId::from_bytes(CHARACTER)
                            .map_err(|error| format!("{error:?}"))?,
                        game_session_id: admitted.game_session_id,
                        connection_generation: ConnectionGeneration::new(1)
                            .map_err(|error| format!("{error:?}"))?,
                        character_lease_generation: 1,
                        runtime_scope: RuntimeScopeRefV1::channel(
                            admitted.world_id,
                            admitted.channel_id,
                        ),
                        scope_ownership_generation: ScopeOwnershipGeneration::new(1)
                            .map_err(|error| format!("{error:?}"))?,
                    };
                    admitted.item_fence = Some(fence);
                    let authority = LostCommit {
                        commands: SessionCommands::default(),
                        fence,
                        command_type,
                        payload,
                        probes: Cell::new(0),
                        writes: Cell::new(0),
                        inline_probe: Cell::new(false),
                    };
                    let command = oteryn_protocol_oteryn::encode_client_command(
                        1,
                        &oteryn_protocol_oteryn::ClientCommandValue {
                            command_id: 1,
                            command_type,
                            payload: &authority.payload,
                        },
                    )?;
                    let (end, frames) = drive_session(&authority, admitted, &[command]).await?;
                    assert_eq!(
                        authority.writes.get(),
                        1,
                        "command {command_type} must reach its writer"
                    );
                    let mut lost = match end {
                        ConnectionEnd::AdmittedThenDisconnected(admitted) => admitted,
                        _ => return Err("unknown write did not disconnect".into()),
                    };
                    let original = crate::foundation::CommandRef::new(
                        admitted.game_session_id,
                        crate::foundation::CommandId::new(1)
                            .map_err(|error| format!("{error:?}"))?,
                    );
                    assert!(authority.inline_probe.get());
                    assert!(authority.commands.pending_reconciliation(original));
                    assert!(frames.iter().all(|frame| {
                        decode_wire_envelope(frame).is_ok_and(|envelope| {
                            envelope.message_type() != MessageType::CommandResult
                        })
                    }));

                    // The replacement has no live fence or placement. Its first
                    // read fails, its next misses, and only the original receipt
                    // supplies terminal proof.
                    lost.item_fence = None;
                    lost.runtime_actor = None;
                    authority.probes.set(0);
                    let reconcile = || {
                        super::super::serve::stash_recovery::reconcile(
                            &authority,
                            lost,
                            &authority.commands,
                        )
                    };
                    assert!(matches!(
                        reconcile().await,
                        Err(DurabilityError::Unavailable)
                    ));
                    assert!(matches!(reconcile().await, Ok(false)));
                    assert!(authority.commands.pending_reconciliation(original));
                    assert!(matches!(reconcile().await, Ok(true)));
                    assert!(authority.commands.original_terminalized(original));
                    assert_eq!(authority.writes.get(), 1);
                    authority
                        .commands
                        .recover_trade_continuity(&mut lost)
                        .ok_or("recovered continuity")?;
                    assert!(authority.commands.resumable(&lost));
                    let mut resumed =
                        crate::gameplay_transport::session_ingress::SessionCommandStream::open(
                            Some(&authority.commands),
                            &lost,
                        )
                        .ok_or("resumed stream")?;
                    use crate::gameplay_transport::session_ingress::CommandAction;
                    let replay = resumed
                        .begin(1, 2, lost.continuity.server_sequence, false)
                        .map_err(|error| format!("{error:?}"))?;
                    let CommandAction::Replay(frame, _) = replay else {
                        return Err("recovery failed to retain the command result".into());
                    };
                    let envelope = decode_wire_envelope(&frame)?;
                    let result = oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
                    assert_eq!(result.command_id, 1);
                    assert_eq!(result.status, CommandStatus::DuplicateReplay);
                    if command_type == COMMAND_TYPE_STASH_INTENT {
                        let reply = decode_stash_reply(result.payload)
                            .map_err(|error| format!("{error:?}"))?;
                        assert_eq!(reply.transaction, Some(uuid_v7(90)));
                        assert!(reply.rows.is_empty());
                    }
                }
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "stash connection panicked")??;
    Ok(())
}

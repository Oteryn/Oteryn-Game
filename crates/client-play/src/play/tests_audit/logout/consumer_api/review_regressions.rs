use super::*;
use crate::combat_input::CombatCommand;
use std::num::{NonZeroU32, NonZeroU64};

fn item(handle: NonZeroU64, definition: NonZeroU32) -> oteryn_session::ItemEntry {
    oteryn_session::ItemEntry {
        appearance_id: 0,
        handle,
        item_definition_ref: definition,
        count: NonZeroU32::MIN,
        sub_type: 0,
    }
}

#[test]
fn running_bulk_keeps_both_moves_ahead_of_later_cast() -> Result<(), WireError> {
    use oteryn_session::container_tree::{ContainerView, ContainerViews};
    use wire::item_view::{self, ItemMoveOutcome};
    wire_test(async {
        let (link, mut peer) = fixture(&[4, 12, 14]).await?;
        let outbox = Outbox(link.mailbox.clone());
        outbox.container_initialize(Some(ContainerViews {
            views: vec![
                ContainerView {
                    view_id: 0,
                    container_handle: 10.try_into()?,
                    parent_handle: None,
                    capacity: 20,
                    entries: vec![
                        item(11.try_into()?, 1.try_into()?),
                        item(12.try_into()?, 2.try_into()?),
                    ],
                    browse: None,
                },
                ContainerView {
                    view_id: 1,
                    container_handle: 20.try_into()?,
                    parent_handle: None,
                    capacity: 20,
                    entries: vec![],
                    browse: None,
                },
            ],
        }));
        assert!(link.container_activate(0));
        assert!(link.container_move_all(1));

        for (index, source) in [11, 12].into_iter().enumerate() {
            let (id, payload) = peer
                .request(item_view::COMMAND_TYPE_ITEM_MOVE_INTENT)
                .await?;
            let expected = item_view::encode_item_move_intent_for(
                &item_view::ItemMoveIntent {
                    source: source.try_into()?,
                    destination: item_view::ItemMoveDestination::Container(20.try_into()?, None),
                },
                item_view::ItemMoveSelection {
                    container_tree: true,
                    equip_drop: true,
                    ..Default::default()
                },
            )
            .map_err(SessionError::ItemView)?;
            assert_eq!(payload, expected, "source stack order");
            if index == 0 {
                link.commands
                    .send(PlayCommand::Combat(CombatCommand::Cast(NonZeroU32::MIN)))?;
            }
            peer.reply(
                id,
                CommandStatus::Accepted,
                &item_view::encode_item_move_result(ItemMoveOutcome::Moved)
                    .map_err(SessionError::ItemView)?,
            )
            .await?;
        }
        let (id, _) = peer
            .request(wire::actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT)
            .await?;
        assert_eq!(link.container_panel().bulk.completed, 2);
        peer.reply(id, CommandStatus::Rejected, &[]).await?;
        Ok(())
    })
}

#[test]
fn initially_ready_step_puts_too_early_retry_behind_cast() -> Result<(), WireError> {
    wire_test(async {
        let (link, mut peer) = fixture(&[13]).await?;
        let mut view = crate::play::tests::view().map_err(|error| format!("{error:?}"))?;
        view.arrow(StepDir::East);
        view.tick(&link).map_err(|error| format!("{error:?}"))?;
        let (id, payload) = peer.request(1).await?;
        link.commands
            .send(PlayCommand::Combat(CombatCommand::Cast(NonZeroU32::MIN)))?;
        peer.reply(
            id,
            CommandStatus::Rejected,
            &wire::world_spatial::encode_step_outcome(&[13], StepDisposition::TooEarly, 0),
        )
        .await?;
        let (cast, _) = peer
            .request(wire::actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT)
            .await?;
        peer.reply(cast, CommandStatus::Rejected, &[]).await?;
        let (retry, retry_payload) = peer.request(1).await?;
        assert_eq!(retry, cast + 1);
        assert_eq!(retry_payload, payload);
        peer.reply(
            retry,
            CommandStatus::Accepted,
            &wire::world_spatial::encode_step_result(StepDisposition::Blocked),
        )
        .await?;
        Ok(())
    })
}

async fn malformed_accepted(
    capabilities: &[u32],
    kind: u32,
    slot: ExchangeSlot,
    submit: impl FnOnce(&PlayLink),
) -> Result<(), WireError> {
    let (link, mut peer) = fixture(capabilities).await?;
    submit(&link);
    let (id, _) = peer.request(kind).await?;
    let outbox = Outbox(link.mailbox.clone());
    assert!(outbox.owns_exchange_slot(slot));
    peer.reply(id, CommandStatus::Accepted, &[0xff]).await?;
    while outbox.owns_exchange_slot(slot) {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert!(
        std::iter::from_fn(|| link.poll()).any(|event| matches!(event, PlayEvent::Ended(_))),
        "malformed accepted payload settled without poisoning the session",
    );
    Ok(())
}

#[test]
fn malformed_accepted_party_roster_is_fatal() -> Result<(), WireError> {
    wire_test(malformed_accepted(
        &[party::CAPABILITY_PARTY_V1],
        party::COMMAND_TYPE_PARTY_QUERY,
        ExchangeSlot::Party,
        |link| link.party_request(oteryn_client_ui::party::Intent::Refresh),
    ))
}

#[test]
fn malformed_accepted_offline_training_is_fatal() -> Result<(), WireError> {
    use oteryn_session::property_services::loop_training as training;
    wire_test(malformed_accepted(
        &[4, 18, training::CAPABILITY_TRAINING_V1],
        training::COMMAND_TYPE_OFFLINE_TRAINING,
        ExchangeSlot::Training,
        |link| {
            link.training_edit(0, "123".into());
            link.training_request(oteryn_client_ui::training::Intent::Offline);
        },
    ))
}

#[test]
fn malformed_accepted_proficiency_catalogue_is_fatal() -> Result<(), WireError> {
    wire_test(malformed_accepted(
        &[4, 195],
        660,
        ExchangeSlot::Proficiency,
        |link| {
            link.weapon_proficiency_request(
                oteryn_client_ui::weapon_proficiency::Intent::Catalogue,
            );
        },
    ))
}

#[test]
#[cfg(bevy_shell)]
fn retired_house_bid_refresh_does_not_consume_respawn_catalogue() -> Result<(), WireError> {
    use wire::actor_spell::ActorVitals;
    use wire::house::{self, HouseDisposition, HouseKind, HouseSummary};
    const TOWN: &str = "oteryn:content.area.city.thais";
    wire_test(async {
        let (link, mut peer) = fixture(&[49]).await?;
        link.house_world("02020202020270028002020202020202");
        link.house_edit(1, TOWN.into());
        let first = HouseSummary {
            house: "oteryn:house.thais.a".into(),
            kind: HouseKind::PrivateHouse,
            state: 1,
            rent: 1000,
            revision: 1,
            acl_revision: 1,
            owned: false,
            move_out_ms: None,
            price: 1000,
            ends_ms: Some(9999),
            own_maximum: None,
            details: None,
        };
        let second = HouseSummary {
            house: "oteryn:house.thais.b".into(),
            ..first.clone()
        };
        link.house_request(0);
        let (id, query) = peer.request(house::COMMAND_TYPE_HOUSE_QUERY).await?;
        let page = house::encode_house_page(&[first.clone(), second.clone()], None, true)
            .map_err(|error| format!("{error:?}"))?;
        peer.reply(id, CommandStatus::Accepted, &page).await?;
        while link.house_panel().model.pending.is_some() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        assert_eq!(link.house_panel().model.page.rows.len(), 2);
        link.house_edit(2, "1".into());
        link.house_edit(3, "2000".into());
        link.house_edit(6, "CONFIRM".into());
        link.house_request(2);
        let (id, _) = peer.request(house::COMMAND_TYPE_HOUSE_INTENT).await?;
        peer.reply(
            id,
            CommandStatus::Accepted,
            &house::encode_house_result(HouseDisposition::Ok, 2),
        )
        .await?;
        while link.house_panel().model.pending.is_some() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        link.refresh_house_auction_after_bid();
        assert!(link.house_panel().model.pending.is_some());
        lock(&link.mailbox).apply_death_vitals(ActorVitals {
            max_health: 100,
            ..Default::default()
        });
        while link.house_panel().model.pending.is_some() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        lock(&link.mailbox).apply_death_vitals(ActorVitals {
            health: 100,
            max_health: 100,
            ..Default::default()
        });
        tokio::time::sleep(Duration::from_millis(500)).await;
        link.house_request(0);
        let (id, later_query) = peer.request(house::COMMAND_TYPE_HOUSE_QUERY).await?;
        assert_eq!(
            later_query, query,
            "normal query shares the retired refresh's wire identity"
        );
        let changed = [
            HouseSummary {
                price: 2000,
                ..first
            },
            HouseSummary {
                price: 3000,
                ..second
            },
        ];
        let page =
            house::encode_house_page(&changed, None, true).map_err(|error| format!("{error:?}"))?;
        peer.reply(id, CommandStatus::Accepted, &page).await?;
        while link.house_panel().model.pending.is_some() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        assert_eq!(
            link.house_panel()
                .model
                .page
                .rows
                .iter()
                .map(|row| row.price)
                .collect::<Vec<_>>(),
            [2000, 3000],
            "the ordinary query refreshes every row"
        );
        Ok(())
    })
}

#[test]
#[cfg(bevy_shell)]
fn equipped_selection_during_catalogue_walk_keeps_the_current_page() -> Result<(), WireError> {
    use oteryn_client_runtime::weapon_proficiency::{
        ProficiencyCatalogueEntry, ProficiencyCatalogueLevel, ProficiencyCataloguePage,
    };
    use oteryn_client_runtime::weapon_proficiency_state::State;
    use oteryn_session::CharacterInventory;
    use wire::item_view::{EquipmentSlot, EquippedItem};
    wire_test(async {
        let (link, mut peer) = fixture(&[4, 195, 448]).await?;
        let outbox = Outbox(link.mailbox.clone());
        outbox.equipment_initialize(true);
        outbox.inventory_initialize(
            Some(CharacterInventory {
                equipment: vec![EquippedItem {
                    slot: EquipmentSlot::LeftHand,
                    item: item(11.try_into()?, 2.try_into()?),
                }],
                ..Default::default()
            }),
            false,
        );
        let entries: Vec<_> = (1..=3)
            .map(|definition| ProficiencyCatalogueEntry {
                definition,
                weapon: format!("oteryn:item.weapon_{definition}"),
                name: format!("Weapon {definition}"),
                experience: 0,
                thresholds: [1; 9],
                levels: vec![ProficiencyCatalogueLevel {
                    selected: None,
                    perks: vec!["Attack +1".into()],
                }],
            })
            .collect();
        link.weapon_proficiency_request(oteryn_client_ui::weapon_proficiency::Intent::Catalogue);
        let (id, _) = peer.request(660).await?;
        let first = ProficiencyCataloguePage {
            offset: 0,
            total: 3,
            entries: entries[..2].to_vec(),
        };
        peer.reply(
            id,
            CommandStatus::Accepted,
            &first.encode().ok_or("first catalogue page")?,
        )
        .await?;
        while link.weapon_proficiency_panel().pending {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        link.weapon_proficiency_tick(std::time::Instant::now());
        let (id, _) = peer.request(660).await?;
        link.open_equipped_proficiency(2);
        assert_eq!(link.weapon_proficiency_panel().weapon, 2);
        let last = ProficiencyCataloguePage {
            offset: 2,
            total: 3,
            entries: entries[2..].to_vec(),
        };
        peer.reply(
            id,
            CommandStatus::Accepted,
            &last.encode().ok_or("last catalogue page")?,
        )
        .await?;
        while link.weapon_proficiency_panel().pending {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        let catalogue = link
            .weapon_proficiency_panel()
            .catalogue
            .ok_or("catalogue")?;
        assert_eq!(
            catalogue.entries, entries,
            "changing selection must not drop the rest of the walk"
        );
        link.weapon_proficiency_tick(std::time::Instant::now());
        let (id, payload) = peer.request(732).await?;
        assert_eq!(payload, 2u32.to_be_bytes());
        let state = State {
            definition: 2,
            revision: 10,
            slots: [None, None],
            modify_dust: [250, 1000],
            rank_dust: [25; 10],
            reshape_dust: 100,
            clear_dust: 10,
            orbs: 1,
        };
        peer.reply(
            id,
            CommandStatus::Accepted,
            &state.encode().ok_or("shaping reply")?,
        )
        .await?;
        while link.weapon_proficiency_panel().pending {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        assert_eq!(link.weapon_proficiency_panel().shaping, Some(state));
        Ok(())
    })
}

#[test]
fn malformed_stash_reverse_probe_leaves_session_serviceable() -> Result<(), WireError> {
    use oteryn_session::stash;
    wire_test(async {
        let (link, mut peer) = fixture(&[stash::CAPABILITY_STASH_V1]).await?;
        let row = stash::StashRow {
            handle: [2; 16],
            definition_key: "item.apple".into(),
            definition_revision: "r1".into(),
            quantity: 1,
            migration_required: false,
            marketable: None,
            stack_maximum: None,
        };
        {
            let mut mailbox = lock(&link.mailbox);
            mailbox.stash.open = true;
            mailbox.stash.reverse = true;
            mailbox.stash.rows = vec![row.clone()];
        }
        link.stash_request(oteryn_client_ui::stash::Intent::Withdraw { row: 0, amount: 1 });
        let (id, _) = peer.request(stash::COMMAND_TYPE_STASH_INTENT).await?;
        let page = stash::encode_stash_reply(&stash::StashReply {
            outcome: stash::StashOutcome::Opened,
            page: 0,
            has_more: true,
            rows: vec![row],
            stowed_quantity: 0,
            transaction: None,
        })
        .map_err(|error| format!("{error:?}"))?;
        peer.reply(id, CommandStatus::Accepted, &page).await?;
        let (id, payload) = peer.request(stash::COMMAND_TYPE_STASH_INTENT).await?;
        let (mutation, _) =
            stash::decode_stash_query(&payload).map_err(|error| format!("{error:?}"))?;
        assert!(matches!(
            mutation.action,
            stash::StashAction::Withdraw { amount: 1, .. }
        ));
        let receipt = stash::encode_stash_reply(&stash::StashReply {
            outcome: stash::StashOutcome::Committed,
            page: 0,
            has_more: true,
            rows: vec![],
            stowed_quantity: 0,
            transaction: Some([9; 16]),
        })
        .map_err(|error| format!("{error:?}"))?;
        peer.reply(id, CommandStatus::Accepted, &receipt).await?;
        let (id, payload) = peer.request(stash::COMMAND_TYPE_STASH_INTENT).await?;
        let (probe, _) =
            stash::decode_stash_query(&payload).map_err(|error| format!("{error:?}"))?;
        assert_eq!(probe.page, 1);
        peer.reply(id, CommandStatus::Accepted, &[0xff]).await?;
        while link.stash_panel().pending {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        assert!(!Outbox(link.mailbox.clone()).owns_exchange_slot(ExchangeSlot::Stash));
        link.request_logout();
        peer.refuse_logout().await?;
        refusal(&link).await;
        Ok(())
    })
}

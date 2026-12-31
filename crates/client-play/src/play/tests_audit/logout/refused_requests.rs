//! A refused logout keeps the player in the world, so every request it dropped can be made again.
use super::*;
use crate::combat_input::PlayCommand;
use crate::play::Outbox;
use std::time::Instant;

#[path = "refused_requests/confirmed_data.rs"]
mod confirmed_data;
#[path = "refused_requests/driver.rs"]
pub(in crate::play) mod driver;
#[cfg(bevy_shell)]
#[path = "refused_requests/dropped_reads.rs"]
mod dropped_reads;
#[path = "refused_requests/routes.rs"]
mod routes;
use driver::{Fixture, WINDOWS, Window, with_driver};

struct Row {
    name: &'static str,
    prepare: fn(&PlayLink, &Outbox),
    /// The attempt number moves the request past its own client-side rate gate.
    issue: fn(&PlayLink, &Outbox, u32),
}

fn later(attempt: u32) -> Instant {
    Instant::now() + Duration::from_secs(2) * attempt
}

/// The statistics read numbers its replies, so a repeated read has a newer number.
fn same_request(command: &PlayCommand, expected: &PlayCommand) -> bool {
    match (command, expected) {
        (PlayCommand::HudStamina(_), PlayCommand::HudStamina(_)) => true,
        _ => command == expected,
    }
}

fn check(row: &Row, window: Window) -> Result<(), String> {
    let control = Fixture::new();
    (row.prepare)(&control.link, &control.outbox);
    (row.issue)(&control.link, &control.outbox, 0);
    let expected = control
        .next()
        .map_err(|e| format!("the fixture sends nothing: {e:?}"))?;

    let fixture = Fixture::new();
    (row.prepare)(&fixture.link, &fixture.outbox);
    fixture.refuse_around(window, |f| (row.issue)(&f.link, &f.outbox, 0))?;
    (row.issue)(&fixture.link, &fixture.outbox, 1);
    match fixture.next() {
        Ok(command) if same_request(&command, &expected) => Ok(()),
        Ok(command) => Err(format!("sent {command:?}, expected {expected:?}")),
        Err(error) => Err(format!("cannot be requested again: {error:?}")),
    }
}

const SEEN: EntityRef = EntityRef {
    identity: [0x73; 16],
    generation: 1,
};

fn item_info(item_type: u32) -> oteryn_client_runtime::analyser::ItemInfo {
    oteryn_client_runtime::analyser::ItemInfo {
        item_type,
        name: "item".into(),
        coin_worth: 0,
    }
}

fn analyser(link: &PlayLink, outbox: &Outbox) {
    outbox.analyser_initialize(true);
    let mut mailbox = lock(&link.mailbox);
    mailbox.party.selected = true;
    mailbox.analyser.open = true;
    mailbox.analyser.capabilities.npc_prices = true;
}

fn rows() -> Vec<Row> {
    vec![
        Row {
            name: "1 analyser party",
            prepare: analyser,
            issue: |link, _, _| link.analyser_party_refresh(),
        },
        Row {
            name: "1 analyser item names",
            prepare: |link, outbox| {
                analyser(link, outbox);
                lock(&link.mailbox).analyser.loot_tracked.insert(3031);
            },
            issue: |link, _, _| link.analyser_resolve_items(),
        },
        Row {
            name: "1 analyser supply quotes",
            prepare: |link, outbox| {
                analyser(link, outbox);
                let mut mailbox = lock(&link.mailbox);
                mailbox.analyser.supply.insert(268, Default::default());
                mailbox.analyser.item_info.insert(268, item_info(268));
            },
            issue: |link, _, _| link.analyser_resolve_items(),
        },
        Row {
            name: "2 boss difficulty",
            prepare: |link, outbox| {
                outbox.boss_difficulty_initialize(true, false);
                lock(&link.mailbox).boss_difficulty.boss_key = "oteryn:dragon".into();
            },
            issue: |link, _, _| {
                link.boss_difficulty_request(oteryn_client_ui::boss_difficulty::Intent::Open);
            },
        },
        Row {
            name: "3 cast control",
            prepare: |_, outbox| outbox.cast_control_initialize(true),
            issue: |link, _, _| link.cast_control_request(5),
        },
        Row {
            name: "4 cast chat",
            prepare: |link, outbox| {
                outbox.cast_chat_initialize(true);
                lock(&link.mailbox).cast_control.active = true;
            },
            issue: |link, _, _| link.cast_chat_request("hi", "", 0),
        },
        Row {
            name: "5 party chat",
            prepare: |link, _| lock(&link.mailbox).chat_party_room.selected = true,
            issue: |link, _, _| {
                link.chat_party_room_text("hi".into());
                link.chat_party_room_send();
            },
        },
        Row {
            name: "6 furniture rotation",
            prepare: |link, _| {
                lock(&link.mailbox)
                    .properties
                    .house_furniture_rotation
                    .selected = true;
            },
            issue: |link, _, _| {
                link.house_rotation_request(
                    oteryn_client_ui::house_furniture_rotation::Intent::Refresh,
                );
            },
        },
        Row {
            name: "8 premium overview",
            prepare: |_, outbox| outbox.premium_game_initialize(true),
            issue: |link, _, _| link.premium_overview_refresh(),
        },
        Row {
            name: "9 typing announced by hand",
            prepare: |_, outbox| outbox.player_typing_initialize(true),
            issue: |link, _, _| link.player_typing_request(true),
        },
        Row {
            name: "9 typing announced by the composer",
            prepare: |_, outbox| outbox.player_typing_initialize(true),
            issue: |link, _, attempt| {
                let command = oteryn_client_ui::player_typing::composer(
                    &mut lock(&link.mailbox).player_typing,
                    true,
                    "hello",
                    later(attempt),
                );
                if let Some(command) = command {
                    let _ = link.commands.send(PlayCommand::PlayerTyping(command));
                }
            },
        },
        Row {
            name: "9 typing ended by the composer",
            prepare: |link, outbox| {
                use oteryn_client_runtime::player_typing as wire;
                outbox.player_typing_initialize(true);
                let started = oteryn_client_ui::player_typing::composer(
                    &mut lock(&link.mailbox).player_typing,
                    true,
                    "hello",
                    Instant::now(),
                );
                if let Some(started) = started {
                    outbox.player_typing_result(
                        started,
                        wire::PlayerTypingResponse {
                            status: CommandStatus::Accepted,
                        },
                    );
                }
            },
            issue: |link, _, _| link.chat_composer(false, String::new()),
        },
        Row {
            name: "12 capture bestiary",
            prepare: |link, _| {
                lock(&link.mailbox).properties.charm_progression.selected = true;
            },
            issue: |link, _, _| {
                let _ = link.refresh_capture_bestiary();
            },
        },
        Row {
            name: "15 tracked quest",
            prepare: |link, _| {
                let entry = |quest_index| oteryn_session::quest_log::QuestListEntry {
                    quest_index,
                    completed: false,
                };
                let mut mailbox = lock(&link.mailbox);
                mailbox.quest.state.selected = true;
                mailbox.quest.state.list = vec![entry(1), entry(2)];
                mailbox.quest.tracker.auto_add = true;
                mailbox.quest.tracker.observe(&[entry(1)]);
                mailbox.quest.tracker.observe(&[entry(1), entry(2)]);
            },
            issue: |link, _, attempt| link.quest_tracker_tick(later(attempt)),
        },
        Row {
            name: "17 coin history",
            prepare: |link, _| lock(&link.mailbox).store.selected = true,
            issue: |link, _, _| {
                let _ = link.coin_history(false);
            },
        },
        Row {
            name: "18 battle player details",
            prepare: |_, outbox| outbox.battle_metadata_initialize(true),
            issue: |link, _, attempt| {
                let command = oteryn_client_ui::battle::metadata_request(
                    &mut lock(&link.mailbox).battle.metadata,
                    &[SEEN],
                    later(attempt),
                );
                if let Some(command) = command {
                    let _ = link.commands.send(PlayCommand::ServerMechanic(command));
                }
            },
        },
        Row {
            name: "20 weekly results",
            prepare: |link, _| {
                let mut mailbox = lock(&link.mailbox);
                mailbox.task_board.selected = true;
                mailbox.task_board.weekly_results_selected = true;
            },
            issue: |link, _, _| link.poll_weekly_results(),
        },
    ]
}

#[cfg(bevy_shell)]
fn bevy_rows() -> Vec<Row> {
    vec![
        Row {
            name: "1 analyser loot prices",
            prepare: |link, outbox| {
                analyser(link, outbox);
                let mut mailbox = lock(&link.mailbox);
                mailbox.analyser.loot.insert(3031, Default::default());
                mailbox.analyser.item_info.insert(3031, item_info(3031));
            },
            issue: |link, _, _| link.analyser_npc_prices(),
        },
        Row {
            name: "7 familiar",
            prepare: |link, _| {
                let mut mailbox = lock(&link.mailbox);
                mailbox.properties.appearance.open = true;
                mailbox.familiar_appearance.selected = true;
            },
            issue: |link, _, _| {
                let _ = link.familiar_request(None);
            },
        },
        Row {
            name: "11 equipment details",
            prepare: |link, _| {
                lock(&link.mailbox).discovery.inspection.selected = true;
            },
            issue: |link, _, _| {
                {
                    // A browse fills the catalogue again after every refusal.
                    let mut mailbox = lock(&link.mailbox);
                    let panel = &mut mailbox.discovery.inspection;
                    panel.catalogue_open = true;
                    panel.catalogue.insert(
                        3031,
                        oteryn_session::inspection::InspectedItem {
                            slot: 0,
                            definition_ref: 3031,
                            count: 1,
                            tier: 0,
                            name: "item".into(),
                            attributes: Vec::new(),
                        },
                    );
                }
                link.request_equipment_details();
            },
        },
        Row {
            name: "605 actor live state",
            prepare: |link, _| {
                lock(&link.mailbox).actor_live_state.selected = true;
            },
            issue: |link, _, _| {
                let _ = link.refresh_actor_live_state();
            },
        },
    ]
}

fn check_rows(rows: Vec<Row>) -> Result<(), String> {
    let mut failures = Vec::new();
    for row in rows {
        for window in WINDOWS {
            if let Err(error) = check(&row, window) {
                failures.push(format!("{} / {window:?}: {error}", row.name));
            }
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(format!("\n{}", failures.join("\n")))
    }
}

#[test]
fn every_dropped_request_can_be_made_again_after_a_refused_logout() -> Result<(), String> {
    with_driver(|| {
        let rows = rows();
        #[cfg(bevy_shell)]
        let rows = rows.into_iter().chain(bevy_rows()).collect();
        check_rows(rows)
    })
}

/// Reads are sent again after the refusal; a dropped mutation is not, and must leave the list usable.
#[test]
fn a_dropped_house_transfer_leaves_the_house_list_usable() -> Result<(), String> {
    with_driver(|| {
        use oteryn_client_runtime::house::house_sale as wire;
        let now = 1_800_000_000_000;
        let fixture = Fixture::new();
        lock(&fixture.link.mailbox)
            .properties
            .house
            .initialize(true);
        let query = |context: &str| {
            fixture.link.house_ownership_open();
            let marker = fixture.next().map_err(|e| format!("{context}: {e:?}"))?;
            fixture
                .outbox
                .fixture_feature_command(marker)
                .ok_or(format!("{context}: no exchange"))
        };
        let first = query("house list")?;
        let reply = wire::HouseSaleReply {
            now_unix_ms: now,
            has_more: false,
            rows: vec![wire::HouseSaleRow {
                house: "oteryn:content.house.admiral_s_avenue_1".into(),
                name: "Harbour Home".into(),
                revision: 7,
                owner: "Elara Vale".into(),
                recipient: String::new(),
                transfer_state: 0,
                due_at_unix_ms: 0,
                price: 0,
                rent: 50,
                allowed: (1 << 1) | (1 << 3),
                move_out_state: 0,
            }],
        };
        fixture.outbox.properties_result(
            &first,
            &oteryn_client_runtime::raw_feature::GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload: wire::encode_reply(&reply).map_err(|e| format!("{e:?}"))?,
            },
        );
        let review = fixture.link.house_ownership_review(
            3,
            [
                "Mira Vale".into(),
                oteryn_client_ui::house::format_ownership_date(now + 172_800_000),
                "200".into(),
            ],
        )?;
        fixture.refuse_around(Window::Queued, |f| {
            f.link.house_ownership_confirm(review, true);
            assert!(
                f.link.house_ownership_panel().model.pending(),
                "transfer not issued"
            );
        })?;
        assert!(
            fixture.link.house_ownership_panel().model.available(),
            "a refused logout took the house list away"
        );
        assert_eq!(query("house list after the refusal")?, first);
        Ok(())
    })
}

#[test]
fn a_dropped_coin_order_keeps_its_operation_for_the_retry() -> Result<(), String> {
    with_driver(|| {
        let fields = || ["25".to_owned(), "100".to_owned(), String::new()];
        let mut failures = Vec::new();
        for window in WINDOWS {
            let fixture = Fixture::new();
            fixture.outbox.market_initialize(true);
            let _ = fixture.link.coin_market_control(2, fields());
            let sent = fixture.refuse_around(window, |f| {
                assert!(f.link.coin_market_control(6, fields()), "order not issued");
            })?;
            let confirmed = lock(&fixture.link.mailbox).market.coins.confirmed.clone();
            if confirmed.is_none() {
                failures.push(format!(
                    "{window:?}: the order that may have committed was forgotten"
                ));
                continue;
            }
            if !fixture.link.coin_market_control(7, fields()) {
                failures.push(format!("{window:?}: the order cannot be retried"));
                continue;
            }
            let retried = fixture.next().map_err(|e| format!("retry: {e:?}"))?;
            if sent.is_some_and(|sent| sent != retried) {
                failures.push(format!("{window:?}: the retry is a different order"));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
        Ok(())
    })
}

#[test]
fn a_dropped_permission_change_does_not_claim_the_next_inspection() -> Result<(), String> {
    with_driver(|| {
        use oteryn_client_runtime::server_mechanic::ServerMechanicResponse;
        let mut failures = Vec::new();
        for window in WINDOWS {
            let fixture = Fixture::new();
            lock(&fixture.link.mailbox).discovery.inspection.selected = true;
            fixture.refuse_around(window, |f| {
                let mut mailbox = lock(&f.link.mailbox);
                let mut panel = std::mem::take(&mut mailbox.discovery.inspection);
                let allow = !panel.allow_inspection;
                drop(mailbox);
                f.link.sync_inspection_permission(&mut panel, allow);
                assert_eq!(panel.permission_pending, Some(allow));
                lock(&f.link.mailbox).discovery.inspection = panel;
            })?;
            if !fixture
                .link
                .inspect(oteryn_client_ui::inspection::Request::Item(
                    oteryn_session::ItemHandle::MIN,
                ))
            {
                failures.push(format!("{window:?}: nothing can be inspected"));
                continue;
            }
            fixture.outbox.discovery_result(
                132,
                &ServerMechanicResponse {
                    command_id: 9,
                    server_sequence: 9,
                    status: CommandStatus::Rejected,
                    payload: Vec::new(),
                },
            );
            let feedback = lock(&fixture.link.mailbox)
                .discovery
                .inspection
                .feedback
                .clone();
            if feedback == tr!("Permission denied") {
                failures.push(format!(
                    "{window:?}: the inspection was read as a permission reply"
                ));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
        Ok(())
    })
}

#[test]
fn a_dropped_coin_history_does_not_claim_the_next_purchase_history() -> Result<(), String> {
    with_driver(|| {
        use oteryn_client_runtime::cui3::store;
        use oteryn_client_runtime::server_mechanic::ServerMechanicResponse;
        let mut failures = Vec::new();
        for window in WINDOWS {
            let fixture = Fixture::new();
            lock(&fixture.link.mailbox).store.selected = true;
            fixture.refuse_around(window, |f| {
                assert!(f.link.coin_history(false), "coin history not issued");
            })?;
            let payload = store::encode_history_request(&store::StoreHistoryRequest {
                page_cursor: String::new(),
            })
            .map_err(|e| format!("{e:?}"))?;
            fixture
                .link
                .store_request(store::COMMAND_TYPE_STORE_HISTORY_PAGE, payload);
            fixture
                .next()
                .map_err(|e| format!("purchase history: {e:?}"))?;
            fixture.outbox.store_result(&ServerMechanicResponse {
                command_id: 9,
                server_sequence: 9,
                status: CommandStatus::Rejected,
                payload: Vec::new(),
            });
            let feedback = lock(&fixture.link.mailbox).store.feedback.clone();
            if feedback
                .as_deref()
                .is_none_or(|text| text.contains("coin history"))
            {
                failures.push(format!("{window:?}: {feedback:?}"));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
        Ok(())
    })
}

/// The wall reads its details by itself; their loss must not lock Refresh and Claim.
#[test]
fn a_dropped_read_of_the_reward_details_leaves_the_wall_usable() -> Result<(), String> {
    with_driver(|| {
        for window in WINDOWS {
            let fixture = Fixture::new();
            lock(&fixture.link.mailbox).daily_reward.selected = true;
            fixture.refuse_around(window, |f| f.link.daily_reward_details_request())?;
            fixture
                .link
                .daily_reward_request(oteryn_client_ui::daily_reward::Intent::Refresh);
            match fixture.next() {
                Ok(PlayCommand::DailyReward(_)) => {}
                other => return Err(format!("{window:?}: the wall is locked: {other:?}")),
            }
        }
        Ok(())
    })
}

/// The map exchange owns the panel, so its general reset leaves the warning read alone.
#[cfg(bevy_shell)]
#[test]
fn a_dropped_raid_warning_read_can_be_made_again() -> Result<(), String> {
    with_driver(|| {
        use oteryn_client_ui::cyclopedia_map::Intent;
        let mut failures = Vec::new();
        for window in WINDOWS {
            let fixture = Fixture::new();
            {
                let mut mailbox = lock(&fixture.link.mailbox);
                let panel = &mut mailbox.properties.cyclopedia_map;
                panel.selected = true;
                panel.geometry.open = true;
                panel.raid_warnings.selected = true;
            }
            fixture.refuse_around(window, |f| {
                f.link.cyclopedia_raid_warnings_refresh(true);
                f.link.cyclopedia_map_request(Intent::Query);
            })?;
            if lock(&fixture.link.mailbox)
                .properties
                .cyclopedia_map
                .raid_warnings
                .pending
            {
                failures.push(format!("{window:?}: still waiting for the dropped read"));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
        Ok(())
    })
}

/// The worker answers the line it took itself; a line it never took needs an answer here.
#[cfg(bevy_shell)]
#[test]
fn a_dropped_chat_line_is_returned_to_the_editor() -> Result<(), String> {
    with_driver(|| {
        use crate::combat_input::ChatCompletion;
        let mut failures = Vec::new();
        for window in WINDOWS {
            let fixture = Fixture::new();
            lock(&fixture.link.mailbox).chat.selected = true;
            let guest = ChatCompletion::default();
            let mut line = None;
            fixture.refuse_around(window, |f| {
                line = f
                    .link
                    .submit_chat_composer(oteryn_client_ui::chat::Mode::Say, "hello", 0);
                let _ = f.link.commands.send(PlayCommand::ChatGuildGuest {
                    guild: [7; 16],
                    text: "hello".into(),
                    completion: Some(guest.clone()),
                });
            })?;
            let line = line.ok_or("chat line not issued")?.completion;
            for (name, completion) in [("main", line), ("guest guild", guest)] {
                if completion.accepted() != Some(false) {
                    failures.push(format!("{name} {window:?}: the editor still waits"));
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
        Ok(())
    })
}

/// Leaving an activity drops the source commands on two routes; both answer the editor.
#[cfg(bevy_shell)]
#[test]
fn a_chat_line_dropped_at_an_activity_change_is_returned_to_the_editor() -> Result<(), String> {
    with_driver(|| {
        use crate::combat_input::ChatCompletion;
        let line = ChatCompletion::default();
        let command = |completion: &ChatCompletion| PlayCommand::ChatGuildGuest {
            guild: [7; 16],
            text: "hello".into(),
            completion: Some(completion.clone()),
        };
        let fixture = Fixture::new();
        let _ = fixture.link.commands.send(command(&line));
        lock(&fixture.link.mailbox).activity_reset_commands = true;
        let _ = fixture.next();
        assert_eq!(line.accepted(), Some(false), "scope drain");

        let (link, mut commands, outbox) = play_channel();
        let line = ChatCompletion::default();
        let _ = link.commands.send(command(&line));
        lock(&link.mailbox).activity_reset_commands = true;
        let _ = outbox.death_command(&mut commands);
        assert_eq!(line.accepted(), Some(false), "command drain");
        Ok(())
    })
}

/// The destination's gate is not the pending marker of the request that was left behind.
#[test]
fn a_context_action_left_in_the_old_scope_does_not_open_the_new_one() -> Result<(), String> {
    with_driver(|| {
        use oteryn_client_runtime::world_interaction::{Action, Command, Target};
        let fixture = Fixture::new();
        let _ = fixture
            .link
            .commands
            .send(PlayCommand::WorldContext(Command {
                target: Target::Item(oteryn_session::ItemHandle::MIN),
                action: Action::Use,
                selection: None,
            }));
        {
            let mut mailbox = lock(&fixture.link.mailbox);
            mailbox.scope_pending = true;
            mailbox.world_context.pending = true;
        }
        assert!(fixture.next().is_err());
        let mailbox = lock(&fixture.link.mailbox);
        assert!(
            mailbox.world_context.pending,
            "the gate of the new scope opened"
        );
        assert_eq!(mailbox.world_context.feedback, None);
        Ok(())
    })
}

/// The shown message belongs to an earlier action, for example a purchase.
#[cfg(bevy_shell)]
#[test]
fn a_dropped_background_store_read_keeps_the_message_and_is_due_again() -> Result<(), String> {
    with_driver(|| {
        let mut failures = Vec::new();
        for tokens in [false, true] {
            for window in WINDOWS {
                let fixture = Fixture::new();
                {
                    let mut mailbox = lock(&fixture.link.mailbox);
                    mailbox.store.selected = true;
                    mailbox.store.token_supported = tokens;
                    mailbox.store.feedback = Some("Purchased".into());
                }
                fixture.refuse_around(window, |f| {
                    if tokens {
                        f.link.store_refresh_tokens();
                    } else {
                        f.link.store_reload_page();
                    }
                    assert!(lock(&f.link.mailbox).store.pending, "read not issued");
                })?;
                let mailbox = lock(&fixture.link.mailbox);
                let store = &mailbox.store;
                let due = if tokens {
                    store.token_balance_refresh
                } else {
                    store.balance_refresh
                };
                if store.pending || !due || store.feedback.as_deref() != Some("Purchased") {
                    failures.push(format!(
                        "tokens {tokens} {window:?}: pending {}, due {due}, {:?}",
                        store.pending, store.feedback
                    ));
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
        Ok(())
    })
}

/// Combat modes and expert PvP wait for each other; a dropped request ends both.
#[test]
fn a_dropped_combat_request_ends_the_wait_of_the_other_panel() -> Result<(), String> {
    with_driver(|| {
        use oteryn_client_ui::{battle::Action, pvp_expert::Intent};
        let waiting = tr!("Waiting for the server");
        let mut failures = Vec::new();
        for expert_first in [false, true] {
            for window in WINDOWS {
                let fixture = Fixture::new();
                {
                    let mut mailbox = lock(&fixture.link.mailbox);
                    let expert = &mut mailbox.properties.pvp_expert;
                    expert.selected = true;
                    expert.fields = ["1", "1", "0", "0"].map(str::to_owned);
                    mailbox.battle.combat = Some(oteryn_session::ActorCombatState {
                        target: None,
                        modes: oteryn_session::FightModes::DEFAULT,
                        in_fight: false,
                    });
                }
                fixture.refuse_around(window, |f| {
                    let modes = Action::Fight(oteryn_client_runtime::attack::FightMode::Defensive);
                    if expert_first {
                        f.link.pvp_expert_request(Intent::Apply);
                        f.link.battle_request(modes);
                        assert_eq!(lock(&f.link.mailbox).battle.feedback, Some(waiting));
                    } else {
                        f.link.battle_request(modes);
                        f.link.pvp_expert_request(Intent::Apply);
                        assert_eq!(
                            lock(&f.link.mailbox).properties.pvp_expert.feedback,
                            waiting
                        );
                    }
                })?;
                let mailbox = lock(&fixture.link.mailbox);
                if mailbox.battle.feedback == Some(waiting)
                    || mailbox.properties.pvp_expert.feedback == waiting
                {
                    failures.push(format!("expert first {expert_first} {window:?}"));
                }
            }
        }
        assert!(
            failures.is_empty(),
            "still waiting:\n{}",
            failures.join("\n")
        );
        Ok(())
    })
}

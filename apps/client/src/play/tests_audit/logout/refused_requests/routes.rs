//! One row for every command route outside the exchange registry that owns a waiting state.
use super::*;
use oteryn_client_runtime as runtime;
use oteryn_client_ui as ui;

/// `$m` is the mailbox the panel state is prepared in; `$link` sends the request.
macro_rules! row {
    ($name:literal, |$m:ident| $prepare:expr, |$link:ident| $issue:expr) => {
        Row {
            name: $name,
            prepare: |link, _| {
                let mut mailbox = lock(&link.mailbox);
                let $m = &mut *mailbox;
                $prepare;
            },
            issue: |$link, _, _| {
                let _ = $issue;
            },
        }
    };
}

const UUID: &str = "01890000-0000-7000-8000-000000000001";

fn status_rows() -> Vec<Row> {
    vec![
        row!(
            "276 condition status",
            |m| m.condition_status.selected = true,
            |link| link.condition_status_request()
        ),
        row!(
            "384 mechanics status",
            |m| m.mechanics_status.selected = true,
            |link| link.mechanics_status_request()
        ),
        row!(
            "277 rest status",
            |m| m.rest_status.selected = true,
            |link| link.rest_status_request()
        ),
        row!(
            "278 battle instinct",
            |m| m.battle_instinct_status.selected = true,
            |link| link.battle_instinct_status_request()
        ),
        row!(
            "279 skill progress",
            |m| m.skill_progress.selected = true,
            |link| link.skill_progress_request()
        ),
        row!(
            "280 party effects",
            |m| m.party_effects.selected = true,
            |link| link.party_effects_request()
        ),
        row!(
            "381 potion durations",
            |m| m.potion_durations.selected = true,
            |link| link.potion_durations_request()
        ),
        row!(
            "151 daily boost",
            |m| m.daily_boost.selected = true,
            |link| link.daily_boost_request(ui::daily_boost::Intent {
                command: runtime::cui3::daily_boost::COMMAND_TYPE_DAILY_BOOST_QUERY,
                payload: Vec::new(),
            })
        ),
        row!("170 arena", |m| m.arena.selected = true, |link| link
            .arena_request(ui::arena::Intent::Catalogue)),
        row!(
            "53 world event",
            |m| m.world_event.selected = true,
            |link| link.world_event_request()
        ),
        row!(
            "274 loyalty skills",
            |m| m.loyalty_skills.selected = true,
            |link| link.loyalty_skills_request()
        ),
        row!(
            "605 actor live state",
            |m| m.actor_live_state.selected = true,
            |link| link.refresh_actor_live_state()
        ),
        row!(
            "199 HUD statistics",
            |m| m.hud_resource = crate::play::resource_hud::MailboxState::new(true),
            |link| link.request_hud_stamina()
        ),
        row!(
            "497 account status",
            |m| m.sanctions.selected = true,
            |link| link.sanctions_request()
        ),
        row!(
            "504 tutorial vocation",
            |m| m.tutorial_vocation.selected = true,
            |link| link.tutorial_vocation_request(None)
        ),
    ]
}

fn panel_rows() -> Vec<Row> {
    vec![
        row!("147 exiva list", |m| m.exiva.selected = true, |link| link
            .exiva_request(vec![5])),
        row!("43 VIP list", |m| m.vip.selected = true, |link| link
            .vip_request(ui::vip::Intent::Query(0))),
        row!("40 guild", |m| m.guild.selected = true, |link| link
            .guild_request(ui::guild::Intent::RefreshOwn)),
        row!("37 depot box", |m| m.depot.selected = true, |link| link
            .depot_request(ui::depot::Intent::Browse {
                box_number: 1,
                page: 0,
            })),
        row!(
            "60 player trade",
            |m| m.player_trade.selected = true,
            |link| link.player_trade_request(ui::player_trade::Intent::Cancel)
        ),
        row!("140 prey", |m| m.prey.selected = true, |link| link
            .prey_request(ui::prey::Intent::Refresh)),
        row!(
            "224 boss rewards",
            |m| {
                m.boss_rewards.selected = true;
                m.boss_rewards.death = [1; 16];
            },
            |link| link.boss_rewards_request(ui::boss_rewards::Intent::Browse)
        ),
        row!(
            "182 daily reward",
            |m| m.daily_reward.selected = true,
            |link| link.daily_reward_request(ui::daily_reward::Intent::Refresh)
        ),
        row!("165 hireling", |m| m.hireling.selected = true, |link| link
            .hireling_request(ui::hireling::Intent::Refresh)),
        row!("72 task board", |m| m.task_board.selected = true, |link| {
            link.task_board_request(ui::task_board::Intent::Refresh)
        }),
        row!(
            "72 full task board",
            |m| m.task_board.selected = true,
            |link| link.task_board_full_request(ui::task_board::FullIntent::Refresh)
        ),
        row!("168 animus mastery", |m| m.animus.selected = true, |link| {
            link.animus_request(ui::animus_mastery::Intent::Refresh)
        }),
        row!("148 wheel", |m| m.wheel.selected = true, |link| link
            .wheel_request(ui::wheel_allocation::Intent::Refresh)),
        row!(
            "117 boss encounter",
            |m| m.boss_encounter.selected = true,
            |link| link.boss_encounter_request(ui::boss_encounter::Intent::Refresh)
        ),
        row!(
            "197 bestiary tracker",
            |m| m.cyclopedia_tracker.selected = true,
            |link| link.cyclopedia_tracker_request(ui::cyclopedia_tracker::Intent::Read)
        ),
        row!(
            "250 hireling management",
            |m| m.hireling_management.selected = true,
            |link| link.hireling_management_request(ui::hireling_management::Intent::List)
        ),
        row!(
            "63 market",
            |m| {
                m.market.selected = true;
                m.market.definition = 3031;
            },
            |link| link.market_request(ui::market::Intent::Browse)
        ),
        row!("3 NPC talk", |m| m.dialogue.selected = true, |link| link
            .npc_dialogue_submit(SEEN, "hi")),
        row!(
            "64 target walk",
            |m| m.target_walk.selected = true,
            |link| link.request_target_walk(ActorPosition {
                x: 102,
                y: 200,
                floor: 7,
            })
        ),
        row!(
            "259 public channel",
            |m| m.chat_public.selected = true,
            |link| link.chat_public_request(ui::chat_public_channels::Intent::Open(
                oteryn_session::ChatRoom::World
            ))
        ),
    ]
}

fn property_rows() -> Vec<Row> {
    vec![
        row!(
            "149 raid schedule",
            |m| m.properties.raid_schedule.selected = true,
            |link| link.raid_schedule_request(ui::raid_schedule::Intent::Query)
        ),
        row!(
            "134 party skull",
            |m| m.properties.party_skull.selected = true,
            |link| link.party_skull_request(ui::party_skull::Intent::Query)
        ),
        row!(
            "67 charms",
            |m| m.properties.charm_progression.selected = true,
            |link| link.charm_progression_request(ui::charm_progression::Intent::Query)
        ),
        row!(
            "97 character info",
            |m| m.properties.character_info.selected = true,
            |link| link.character_info_request(ui::character_info::Intent::Query)
        ),
        row!(
            "59 house move out",
            |m| {
                let panel = &mut m.properties.house_move_out;
                panel.selected = true;
                panel.fields[0] = "oteryn:content.house.admiral_s_avenue_1".into();
            },
            |link| link.house_move_out_request(ui::house_move_out::Intent::Query)
        ),
        row!(
            "55 guild bank",
            |m| {
                m.properties.guild_bank.selected = true;
                m.properties.guild_bank.fields[0] = UUID.into();
            },
            |link| link.guild_bank_request(ui::guild_bank::Intent::Refresh)
        ),
        row!(
            "150 house podium",
            |m| {
                m.properties.house_podium.selected = true;
                m.properties.house_podium.fields[0] = UUID.into();
            },
            |link| link.house_podium_request(ui::house_podium::Intent::Refresh)
        ),
        row!(
            "146 container sort",
            |m| {
                let panel = &mut m.properties.container_sort;
                panel.selected = true;
                panel.fields = ["0", "1", "0", "0"].map(str::to_owned);
            },
            |link| link.container_sort_request(ui::container_sort::Intent::Sort)
        ),
    ]
}

fn mechanic_rows() -> Vec<Row> {
    vec![
        row!(
            "230 browse field",
            |m| m.browse_field.selected = true,
            |link| link.browse_field_request(vec![1])
        ),
        row!(
            "153 depot search",
            |m| m.depot_search.selected = true,
            |link| link.depot_search_request(vec![1])
        ),
        row!(
            "179 hotkey equip",
            |m| m.hotkey_equip.selected = true,
            |link| link.hotkey_equip_request(vec![1])
        ),
        row!("152 item forge", |m| m.item_forge.selected = true, |link| {
            link.item_forge_request(vec![1])
        }),
        row!(
            "232 team finder",
            |m| m.discovery.teams.selected = true,
            |link| link.team_finder_browse(false, false)
        ),
        row!(
            "200 team leader",
            |m| m.discovery.leader.selected = true,
            |link| link.team_finder_advertise(None)
        ),
        row!(
            "285 purchase history",
            |m| m.discovery.history.selected = true,
            |link| link.purchase_history(false)
        ),
    ]
}

#[test]
fn every_status_read_can_be_made_again() -> Result<(), String> {
    with_driver(|| check_rows(status_rows()))
}

#[test]
fn every_panel_request_can_be_made_again() -> Result<(), String> {
    with_driver(|| check_rows(panel_rows()))
}

#[test]
fn every_property_request_can_be_made_again() -> Result<(), String> {
    with_driver(|| check_rows(property_rows()))
}

#[test]
fn every_server_mechanic_can_be_requested_again() -> Result<(), String> {
    with_driver(|| check_rows(mechanic_rows()))
}

/// A request that was never written says so; one that may have reached the server does not
/// claim a failure.
#[test]
fn a_dropped_request_says_what_became_of_it() -> Result<(), String> {
    fn feedback(link: &PlayLink, index: usize) -> Option<String> {
        let mailbox = lock(&link.mailbox);
        match index {
            0 => mailbox.prey.feedback.map(str::to_owned),
            1 => mailbox.guild.feedback.clone(),
            _ => mailbox.vip.feedback.clone(),
        }
    }
    with_driver(|| {
        let mut failures = Vec::new();
        for (window, text) in [
            (Window::Queued, "Not sent. Try again."),
            (Window::EnqueuedWhilePending, "Not sent. Try again."),
            (Window::NotWritten, "Not sent. Try again."),
            (Window::PartlyAnswered, "Outcome unknown. Refresh to check."),
        ] {
            for index in 0..3 {
                let fixture = Fixture::new();
                {
                    let mut mailbox = lock(&fixture.link.mailbox);
                    mailbox.prey.selected = true;
                    mailbox.guild.selected = true;
                    mailbox.vip.selected = true;
                }
                fixture.refuse_around(window, |f| match index {
                    0 => f.link.prey_request(ui::prey::Intent::Refresh),
                    1 => f.link.guild_request(ui::guild::Intent::RefreshOwn),
                    _ => f.link.vip_request(ui::vip::Intent::Query(0)),
                })?;
                let shown = feedback(&fixture.link, index);
                if shown.as_deref() != Some(text) {
                    failures.push(format!("{window:?} {index}: {shown:?}, expected {text:?}"));
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
        Ok(())
    })
}

/// The worker sends these refreshes itself, so nobody presses a button to repeat them.
#[test]
fn a_dropped_automatic_refresh_is_sent_again() -> Result<(), String> {
    with_driver(|| {
        let mut failures = Vec::new();
        for window in [Window::NotWritten, Window::PartlyAnswered] {
            let fixture = Fixture::new();
            {
                let mut mailbox = lock(&fixture.link.mailbox);
                mailbox.hireling_management.selected = true;
                mailbox.hireling_management.open = true;
                mailbox.hireling_management_refresh_queued = true;
            }
            fixture.refuse_around(window, |_| {})?;
            match fixture.next() {
                Ok(PlayCommand::Feature(command)) if command.capability == 250 => {}
                other => failures.push(format!("{window:?}: {other:?}")),
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
        Ok(())
    })
}

/// A panel opened while the server decides on the logout reads its data after the refusal.
#[test]
fn a_panel_opened_during_the_logout_is_read_after_the_refusal() -> Result<(), String> {
    with_driver(|| {
        let fixture = Fixture::new();
        lock(&fixture.link.mailbox).prey.selected = true;
        fixture.refuse_around(Window::EnqueuedWhilePending, |f| f.link.open_prey())?;
        // The first poll drains the held reads into the command queue.
        let first = fixture.next();
        let read = first.or_else(|_| fixture.next());
        assert!(
            matches!(read, Ok(PlayCommand::Prey(_))),
            "the panel stays empty: {read:?}"
        );
        Ok(())
    })
}

/// The worker sends the read behind an answered change itself, so the change's own command no
/// longer owns the panel when the fence stops that read.
#[test]
fn a_market_refresh_the_logout_stopped_frees_the_market() -> Result<(), String> {
    with_driver(|| {
        for book in [false, true] {
            let fixture = Fixture::new();
            {
                let mut mailbox = lock(&fixture.link.mailbox);
                let market = &mut mailbox.market;
                market.selected = true;
                market.definition = 3031;
                market.sell = false;
                market.details.statistics = book.then(|| ui::market::details::Statistics {
                    definition: 3031,
                    ..Default::default()
                });
            }
            fixture.refuse_around(Window::ChangeAnswered, |f| {
                f.link.market_request(ui::market::Intent::CreateOffer);
            })?;
            {
                let mailbox = lock(&fixture.link.mailbox);
                let market = &mailbox.market;
                assert_eq!(market.pending, None, "book {book}: the market stays locked");
                assert_eq!(market.details.pending, None, "book {book}");
                assert_eq!(
                    market.feedback,
                    Some("The server confirmed the market request"),
                    "book {book}: the answered change lost its result"
                );
                assert_eq!(market.details.feedback, book.then_some("Refresh needed"));
            }
            fixture.link.market_request(ui::market::Intent::Browse);
            let next = fixture.next();
            assert!(
                matches!(&next, Ok(PlayCommand::Market(command)) if command.0.action == 2),
                "book {book}: {next:?}"
            );
        }
        Ok(())
    })
}

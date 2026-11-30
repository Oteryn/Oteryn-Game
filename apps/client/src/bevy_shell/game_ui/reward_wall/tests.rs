use super::*;
use crate::{
    combat_input::PlayCommand,
    play::{Outbox, PlayView, play_channel},
};
use bevy::{asset::AssetPlugin, input_focus::InputFocus};
use oteryn_client_ui::daily_reward::{DailyRewardPanel, daily_reward};
type TestResult = Result<(), Box<dyn std::error::Error>>;
type Fixture = (
    App,
    tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    Outbox,
);
fn fixture() -> Result<Fixture, Box<dyn std::error::Error>> {
    fixture_with_store(false)
}
fn fixture_with_store(store: bool) -> Result<Fixture, Box<dyn std::error::Error>> {
    let (link, commands, outbox) = play_channel();
    link.use_shared_frontend();
    let mut owner = HostOwner::new(None)?;
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    owner.phase = crate::bevy_shell::owner::Phase::Playing;
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Font>()
        .init_asset::<Image>()
        .init_resource::<InputFocus>()
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    super::super::modal::install(&mut app);
    install(&mut app);
    if store {
        super::super::store::install(&mut app);
    }
    app.update();
    Ok((app, commands, outbox))
}
fn panel() -> DailyRewardPanel {
    let mut details = daily_reward::details::Details::empty(42);
    details.days[0].free.cosmetic_tokens = 3;
    details.days[0].premium = daily_reward::details::Tier {
        prey_wildcards: 2,
        xp_percent: 25,
        xp_minutes: 45,
        temple_scrolls: 1,
        ..Default::default()
    };
    details.history[0] = Some(daily_reward::details::Receipt {
        epoch: 42,
        reset_day: 0,
        lane_day: 1,
        streak: 9,
        jokers_spent: 1,
        own_character: false,
    });
    DailyRewardPanel {
        selected: true,
        open: true,
        details_attempted: true,
        details: Some(details),
        wall: Some(daily_reward::DailyRewardWall {
            lane_day: 8,
            streak: 9,
            jokers: 2,
            claimed: false,
            claim_enabled: true,
        }),
        ..Default::default()
    }
}
fn texts(app: &mut App) -> String {
    app.world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|text| text.0.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}
fn click(app: &mut App, kind: Kind) -> TestResult {
    let entity = app
        .world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .find_map(|(entity, control)| (control.kind == kind).then_some(entity))
        .ok_or("control missing")?;
    app.world_mut()
        .trigger(bevy::ui_widgets::Activate { entity });
    app.update();
    Ok(())
}
#[test]
fn reward_wall_grid() -> TestResult {
    let (mut app, _, outbox) = fixture()?;
    outbox.bevy_reward_wall(panel());
    app.update();
    let text = texts(&mut app);
    for day in 1..=7 {
        assert!(text.contains(&format!("Day {day}")));
    }
    assert!(text.contains("Free"));
    assert!(text.contains("Premium"));
    assert!(text.contains("Streak: 9"));
    assert!(text.contains("today"));
    assert_eq!(
        app.world_mut()
            .query::<&DayCell>()
            .iter(app.world())
            .count(),
        7
    );
    Ok(())
}
#[test]
fn reward_wall_kinds() -> TestResult {
    let (mut app, _, outbox) = fixture()?;
    outbox.bevy_reward_wall(panel());
    app.update();
    let text = texts(&mut app);
    assert!(text.contains("3 Cosmetic Tokens"));
    assert!(text.contains("2 Prey Wildcards"));
    assert!(text.contains("45 minutes XP Boost 25%"));
    assert!(text.contains("1 Temple Teleport Scroll"));
    Ok(())
}
#[test]
fn reward_wall_collect_guard() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    for (selected, pending, claimed, enabled) in [
        (false, false, false, true),
        (true, true, false, true),
        (true, false, true, true),
        (true, false, false, false),
    ] {
        let mut panel = panel();
        panel.selected = selected;
        panel.pending = pending;
        if let Some(wall) = &mut panel.wall {
            wall.claimed = claimed;
            wall.claim_enabled = enabled;
        }
        outbox.bevy_reward_wall(panel);
        app.update();
        click(&mut app, Kind::Collect)?;
        assert!(commands.try_recv().is_err());
    }
    outbox.bevy_reward_wall(panel());
    app.update();
    click(&mut app, Kind::Collect)?;
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::DailyReward(oteryn_client_runtime::daily_reward::DailyRewardCommand::Claim)
    ));
    click(&mut app, Kind::Collect)?;
    assert!(commands.try_recv().is_err());
    Ok(())
}
#[test]
fn reward_wall_history() -> TestResult {
    let (mut app, _, outbox) = fixture()?;
    outbox.bevy_reward_wall(panel());
    app.update();
    assert!(!texts(&mut app).contains("1970-01-01"));
    click(&mut app, Kind::History)?;
    let text = texts(&mut app);
    assert!(text.contains("1970-01-01"));
    assert!(text.contains("another account character"));
    click(&mut app, Kind::Wall)?;
    assert!(texts(&mut app).contains("Day 7"));
    Ok(())
}
#[test]
fn reward_wall_shortcut() -> TestResult {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let (mut app, mut commands, outbox) = fixture()?;
    let mut panel = panel();
    panel.open = false;
    outbox.bevy_reward_wall(panel);
    let key = NormalizedInputEvent::Key {
        code: KeyCode::new(7)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Control),
        repeat: false,
    };
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .route_input(std::slice::from_ref(&key), true);
    assert!(commands.try_recv().is_err());
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .route_input(&[key], false);
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::DailyReward(oteryn_client_runtime::daily_reward::DailyRewardCommand::Query)
    ));
    app.update();
    assert!(texts(&mut app).contains("Daily Reward"));
    click(&mut app, Kind::Close)?;
    assert_eq!(
        app.world_mut()
            .query::<&DayCell>()
            .iter(app.world())
            .count(),
        0
    );
    Ok(())
}
#[test]
fn reward_wall_stale_and_modal_controls() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    outbox.bevy_reward_wall(panel());
    app.update();
    let mut changed = panel();
    if let Some(wall) = &mut changed.wall {
        wall.claim_enabled = false;
    }
    outbox.bevy_reward_wall(changed);
    click(&mut app, Kind::Collect)?;
    assert!(commands.try_recv().is_err());
    outbox.bevy_reward_wall(panel());
    app.update();
    app.world_mut().non_send_mut::<HostOwner>().open_graphics();
    click(&mut app, Kind::Collect)?;
    assert!(commands.try_recv().is_err());
    Ok(())
}
#[test]
fn reward_wall_loads_catalogue_and_refreshes() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    let mut loading = panel();
    loading.details = None;
    loading.details_attempted = false;
    outbox.bevy_reward_wall(loading);
    app.update();
    assert!(
        matches!(commands.try_recv()?, PlayCommand::Feature(command) if command.capability == 182 && command.kind == 738 && command.payload.is_empty())
    );
    app.update();
    assert!(commands.try_recv().is_err());
    outbox.bevy_reward_wall(panel());
    app.update();
    click(&mut app, Kind::Refresh)?;
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::DailyReward(oteryn_client_runtime::daily_reward::DailyRewardCommand::Query)
    ));
    let snapshot = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .daily_reward_panel();
    assert!(snapshot.pending);
    assert!(!snapshot.details_attempted);
    Ok(())
}

#[test]
fn reward_wall_rules_controls_explain_server_owned_rewards() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    outbox.bevy_reward_wall(panel());
    app.update();
    click_caption(&mut app, "Reward rules")?;
    let text = texts(&mut app);
    assert!(text.contains("Rewards are fixed"));
    assert!(text.contains("Free: 3 Cosmetic Tokens"));
    assert!(text.contains("Premium: 2 Prey Wildcards"));
    click_caption(&mut app, "Jokers")?;
    let text = texts(&mut app);
    assert!(text.contains("Available jokers: 2"));
    assert!(text.contains("automatically"));
    assert!(text.contains("Day 1: 1 joker(s) spent"));
    assert!(text.contains("another account character"));
    click_caption(&mut app, "Access")?;
    let text = texts(&mut app);
    assert!(text.contains("within reach of a reward shrine"));
    assert!(text.contains("Shrine access is ready"));
    assert!(commands.try_recv().is_err());
    click(&mut app, Kind::Refresh)?;
    assert!(matches!(
        commands.try_recv()?,
        PlayCommand::DailyReward(oteryn_client_runtime::daily_reward::DailyRewardCommand::Query)
    ));
    Ok(())
}

#[test]
fn reward_wall_help_tracks_snapshot_and_closes_with_wall() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    outbox.bevy_reward_wall(panel());
    app.update();
    click_caption(&mut app, "Jokers")?;
    assert!(texts(&mut app).contains("Available jokers: 2"));
    let mut changed = panel();
    if let Some(wall) = &mut changed.wall {
        wall.jokers = 0;
    }
    outbox.bevy_reward_wall(changed);
    app.update();
    assert!(texts(&mut app).contains("Available jokers: 0"));
    assert!(!texts(&mut app).contains("Available jokers: 2"));
    click_caption(&mut app, "Jokers")?;
    assert!(texts(&mut app).contains("Day 7"));
    click(&mut app, Kind::History)?;
    assert!(!texts(&mut app).contains("Available jokers:"));
    click_caption(&mut app, "Access")?;
    assert!(texts(&mut app).contains("within reach of a reward shrine"));
    click(&mut app, Kind::Close)?;
    assert!(!texts(&mut app).contains("within reach of a reward shrine"));
    assert!(commands.try_recv().is_err());
    outbox.bevy_reward_wall(panel());
    app.update();
    assert!(!texts(&mut app).contains("within reach of a reward shrine"));
    Ok(())
}

fn click_caption(app: &mut App, caption: &str) -> TestResult {
    let entity = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| (text.0 == caption).then_some(parent.parent()))
        .ok_or("reward wall caption missing")?;
    assert!(app.world().get::<Control>(entity).is_some());
    app.world_mut().trigger(Activate { entity });
    app.update();
    Ok(())
}

#[test]
fn reward_wall_store_buttons_request_filtered_catalogues() -> TestResult {
    for (caption, search) in [
        ("Premium offers", "Premium"),
        ("Instant reward offers", "Instant Reward"),
    ] {
        let (mut app, mut commands, outbox) = fixture()?;
        outbox.bevy_store_initialize();
        outbox.bevy_reward_wall(panel());
        app.update();
        let entity = app
            .world_mut()
            .query::<(&Text, &ChildOf)>()
            .iter(app.world())
            .find_map(|(text, parent)| (text.0 == caption).then_some(parent.parent()))
            .ok_or_else(|| format!("missing {caption} button"))?;
        app.world_mut().trigger(Activate { entity });
        app.update();
        let link = &app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link;
        assert!(link.store_panel().open && !link.daily_reward_panel().open);
        assert_eq!(link.store_panel().browser.search, search);
        assert!(matches!(
            commands.try_recv()?,
            PlayCommand::ServerMechanic(_)
        ));
    }
    Ok(())
}

#[test]
fn reward_reset_clock_uses_the_matching_server_save_notice() -> TestResult {
    reward_wall_server_countdown(false)
}

#[test]
fn review_3557_remote_reward_wall_refreshes_from_server_countdown() -> TestResult {
    reward_wall_server_countdown(true)
}

fn reward_wall_server_countdown(remote: bool) -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    let mut wall = panel();
    wall.access_selected = remote;
    let mut details = wall.details.take().ok_or("reward details")?;
    // The absolute boundary is useless to a client with a skewed wall clock.
    details.next_reset_at = remote.then_some(1);
    assert!(oteryn_client_ui::daily_reward::request_details(&mut wall).is_some());
    assert!(oteryn_client_ui::daily_reward::apply_details(
        &mut wall,
        &oteryn_session::GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_session::CommandStatus::Accepted,
            payload: details.encode()?,
        },
    ));
    outbox.bevy_reward_wall(wall.clone());
    app.update();
    for (sequence, epoch) in [(1, 41), (2, 42)] {
        outbox.push(vec![oteryn_session::SessionEvent::ServerSaveCountdown(
            oteryn_session::AppliedDelta {
                server_sequence: sequence,
                base_revision: sequence - 1,
                new_revision: sequence,
                value: oteryn_session::ServerSaveCountdown {
                    ending_epoch: epoch,
                    minutes_remaining: 3,
                },
            },
        )]);
        app.update();
        assert_eq!(
            texts(&mut app).contains("Reward resets in about 3 min"),
            epoch == 42
        );
    }
    assert!(
        commands.try_recv().is_err(),
        "no refresh before the countdown expires"
    );
    app.insert_resource(bevy::time::TimeUpdateStrategy::ManualInstant(
        std::time::Instant::now() + std::time::Duration::from_secs(181),
    ));
    app.update();
    assert!(!texts(&mut app).contains("Reward resets in"));
    assert!(matches!(commands.try_recv()?, PlayCommand::DailyReward(_)));
    outbox.bevy_reward_wall(wall);
    app.update();
    assert!(
        commands.try_recv().is_err(),
        "one refresh per expired notice"
    );
    Ok(())
}

#[test]
fn review_unavailable_store_gives_feedback_on_the_wall() -> TestResult {
    let (mut app, _, outbox) = fixture()?;
    outbox.bevy_reward_wall(panel());
    app.update();
    click(&mut app, Kind::Offers("Premium"))?;
    assert!(texts(&mut app).contains("Store unavailable"));
    Ok(())
}

#[test]
fn reward_store_send_refusal_keeps_the_wall_open() -> TestResult {
    let (mut app, commands, outbox) = fixture()?;
    outbox.bevy_store_initialize();
    outbox.bevy_reward_wall(panel());
    app.update();
    drop(commands);
    click(&mut app, Kind::Offers("Premium"))?;
    assert!(texts(&mut app).contains("The session has ended"));
    let owner = app.world().non_send::<HostOwner>();
    assert!(!owner.play.as_ref().ok_or("play")?.link.store_panel().open);
    Ok(())
}

#[path = "tests/access.rs"]
mod access;

#[test]
fn cgap_0032_daily_reward() -> Result<(), Box<dyn std::error::Error>> {
    reward_wall_collect_guard().map_err(|error| format!("{error:?}"))?;
    crate::registration_tests::assert_handler("0032-daily-reward", "retired", &[32, 33])
}

#[test]
#[ignore = "requires fresh G16 live captures"]
fn e2e_g16_replays_live_shrine_claim() -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()?
        .block_on(replay_g16())
}

async fn replay_g16() -> TestResult {
    use crate::play::Stepper;
    use oteryn_client_runtime::{daily_reward as native, raw_feature};
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    use oteryn_protocol_oteryn::{
        CharacterId, MessageType,
        container_tree::STATE_DOMAIN_CONTAINER_VIEWS,
        decode_server_accepted, decode_wire_envelope,
        item_view::{STATE_DOMAIN_CHARACTER_INVENTORY, STATE_DOMAIN_OPEN_CONTAINER},
        store::{browse, cosmetic_tokens},
        world_spatial::{self, StepDisposition},
    };
    use oteryn_session::{
        Admission, CLIENT_SUPPORTED_CAPABILITIES, CommandStatus, Session, read_frame,
    };

    let dir = std::env::var_os("G16_CAPTURE_DIR").ok_or("G16 requires a live capture")?;
    let bytes = std::fs::read(std::path::PathBuf::from(dir).join("journey.bin"))?;
    let run = std::env::var("G16_CAPTURE_RUN")?;
    let input = bytes
        .strip_prefix(format!("{run}\n").as_bytes())
        .ok_or("G16 run mismatch")?;
    let (session, input) = input.split_first_chunk::<16>().ok_or("missing session")?;
    let (character, input) = input.split_first_chunk::<16>().ok_or("missing character")?;
    let (size, input) = input
        .split_first_chunk::<4>()
        .ok_or("missing wire length")?;
    let (mut incoming, captured_commands) = input
        .split_at_checked(usize::try_from(u32::from_le_bytes(*size))?)
        .ok_or("truncated server wire")?;
    let uuid_hex = |id: &[u8; 16]| id.iter().map(|b| format!("{b:02x}")).collect::<String>();
    assert_eq!(
        uuid_hex(session),
        std::env::var("G16_LIVE_SESSION")?.replace('-', "")
    );
    assert_eq!(
        uuid_hex(character),
        std::env::var("G16_LIVE_CHARACTER")?.replace('-', "")
    );

    let mut start = incoming;
    let first = read_frame(&mut start).await?;
    let envelope = decode_wire_envelope(&first)?;
    assert_eq!(envelope.message_type(), MessageType::ServerAccepted);
    let accepted = decode_server_accepted(envelope.payload())?;
    assert_eq!(accepted.game_session_id.as_bytes(), session);

    // Recover the setup route from the actual client wire. The replay compares
    // every byte it sends, including probe acknowledgements, at the end.
    let mut setup = captured_commands;
    let mut route = Vec::new();
    while !setup.is_empty() {
        let frame = read_frame(&mut setup).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::ClientCommand {
            let command = envelope.client_command(accepted.connection_generation)?;
            if command.command_type == world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT {
                route.push(
                    world_spatial::decode_step_intent_selected(
                        &accepted.selected_capabilities,
                        command.payload,
                    )
                    .map_err(|error| format!("captured route: {error:?}"))?,
                );
            }
        }
    }

    let mut outgoing = Vec::new();
    let mut session = Session::admit(
        tokio::io::join(&mut incoming, &mut outgoing),
        Admission {
            appearance_items: None,
            schema_revision: accepted.schema_revision,
            character_id: CharacterId::decode(character)?,
            // Session needs a nonempty bootstrap value offline. The live credential
            // is never retained and the bootstrap is excluded from comparison.
            admission_material: b"offline-replay",
            client_build_id: "oteryn-dev-client/world-qualification",
            supported_capabilities: CLIENT_SUPPORTED_CAPABILITIES,
            deadline: std::time::Duration::from_secs(5),
        },
    )
    .await?;
    let capability = daily_reward::CAPABILITY_DAILY_REWARD_V2;
    let query = daily_reward::COMMAND_TYPE_DAILY_REWARD_QUERY;
    let details = daily_reward::details::COMMAND_TYPE;
    let claim = daily_reward::COMMAND_TYPE_DAILY_REWARD_CLAIM;
    assert_eq!(
        session
            .gated_command(capability, details, &[])
            .await?
            .status,
        CommandStatus::Accepted
    );
    assert_eq!(
        session.gated_command(capability, query, &[]).await?.status,
        CommandStatus::Accepted
    );
    for direction in route {
        assert_eq!(
            session.step(direction).await?.disposition,
            StepDisposition::Moved
        );
        assert!(!session.take_events().into_iter().any(|event| matches!(
            event.domain_id(),
            STATE_DOMAIN_CHARACTER_INVENTORY
                | STATE_DOMAIN_OPEN_CONTAINER
                | STATE_DOMAIN_CONTAINER_VIEWS
        )));
    }
    let (mut app, mut commands, outbox) = fixture_with_store(true)?;
    outbox.store_initialize(session.is_selected(154), false);
    outbox.store_tokens_initialize(session.is_selected(cosmetic_tokens::CAPABILITY));
    read_g16_balance(&mut app, &mut commands, &outbox, &mut session, 0).await?;
    let access_selected = session.is_selected(daily_reward::CAPABILITY_DAILY_REWARD_ACCESS_V1);
    assert!(
        !access_selected,
        "G16 requires the local shrine command path"
    );
    outbox.daily_reward_initialize(session.is_selected(capability), access_selected);
    app.world_mut().non_send_mut::<HostOwner>().route_input(
        &[NormalizedInputEvent::Key {
            code: KeyCode::new(7)?,
            state: ButtonState::Pressed,
            modifiers: Modifiers::one(Modifier::Control),
            repeat: false,
        }],
        false,
    );
    for after_claim in [false, true] {
        if after_claim {
            click(&mut app, Kind::Refresh)?;
        }
        let PlayCommand::DailyReward(intent @ native::DailyRewardCommand::Query) =
            commands.try_recv()?
        else {
            return Err("G16 wall did not send native Query".into());
        };
        let response = native::send(&mut session, &intent).await?;
        assert_eq!(response.status, CommandStatus::Accepted);
        let Some(native::DailyRewardReply::Wall(wall)) = response.reply else {
            return Err("G16 query did not deliver the wall".into());
        };
        assert_eq!(
            (wall.lane_day, wall.streak, wall.claimed, wall.claim_enabled),
            if after_claim {
                (2, 1, true, false)
            } else {
                (1, 0, false, true)
            }
        );
        outbox.daily_reward_result(&response);
        app.update();

        let PlayCommand::Feature(command) = commands.try_recv()? else {
            return Err("G16 wall did not request details".into());
        };
        assert_eq!((command.capability, command.kind), (capability, details));
        assert!(command.payload.is_empty());
        let response = raw_feature::send(&mut session, &command).await?;
        assert_eq!(response.status, CommandStatus::Accepted);
        outbox.daily_reward_details_result(&response);
        app.update();

        if !after_claim {
            let labels = texts(&mut app);
            assert_eq!(
                labels
                    .lines()
                    .filter(|label| *label == "2 Cosmetic Tokens")
                    .count(),
                1
            );
            assert_eq!(
                labels
                    .lines()
                    .filter(|label| *label == "4 Cosmetic Tokens")
                    .count(),
                1
            );
            assert!(labels.contains("Streak: 0"));
            assert!(!labels.contains("Bounty Reroll Token"));
            assert_eq!(
                app.world_mut()
                    .query::<&DayCell>()
                    .iter(app.world())
                    .count(),
                7
            );

            click(&mut app, Kind::Collect)?;
            let PlayCommand::DailyReward(intent @ native::DailyRewardCommand::Claim) =
                commands.try_recv()?
            else {
                return Err("G16 collect did not send native Claim".into());
            };
            let response = native::send(&mut session, &intent).await?;
            assert_eq!(response.status, CommandStatus::Accepted);
            let Some(native::DailyRewardReply::Result(result)) = response.reply else {
                return Err("G16 claim reply missing".into());
            };
            assert_eq!(result.disposition, 1);
            assert!(result.transaction_id.is_some());
            outbox.daily_reward_result(&response);
            app.update();
            assert_eq!(
                texts(&mut app)
                    .lines()
                    .filter(|label| *label == "Daily reward claimed")
                    .count(),
                1
            );
            assert!(commands.try_recv().is_err());
            read_g16_balance(&mut app, &mut commands, &outbox, &mut session, 2).await?;
        }
    }

    assert!(texts(&mut app).contains("Streak: 1"));
    assert_eq!(
        app.world_mut()
            .query::<(
                &Control,
                bevy::ecs::query::Has<bevy::ui::InteractionDisabled>
            )>()
            .iter(app.world())
            .filter(|(control, disabled)| control.kind == Kind::Collect && *disabled)
            .count(),
        1,
    );
    click(&mut app, Kind::Collect)?;
    assert!(commands.try_recv().is_err());
    click(&mut app, Kind::History)?;
    let rendered = texts(&mut app);
    assert_eq!(
        rendered
            .matches(": day 1, streak 1, jokers spent 0 — this character")
            .count(),
        1
    );
    assert_eq!(rendered.matches("jokers spent").count(), 1);
    assert!(!rendered.contains("No recorded claims"));
    assert!(commands.try_recv().is_err());

    let duplicate = session.gated_command(capability, claim, &[]).await?;
    assert_eq!(duplicate.status, CommandStatus::Accepted);
    let native::DailyRewardReply::Result(duplicate) =
        native::decode_reply(native::DailyRewardCommand::Claim, &duplicate.payload)?
    else {
        return Err("G16 duplicate disposition missing".into());
    };
    assert_eq!((duplicate.disposition, duplicate.transaction_id), (2, None));
    read_g16_balance(&mut app, &mut commands, &outbox, &mut session, 2).await?;
    assert_eq!(
        session.gated_command(capability, query, &[]).await?.status,
        CommandStatus::Accepted
    );
    assert_eq!(
        session
            .gated_command(capability, details, &[])
            .await?
            .status,
        CommandStatus::Accepted
    );
    click(&mut app, Kind::Close)?;
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .store_open_products();
    let PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
        return Err("G16 store did not open through the native command".into());
    };
    assert_eq!(
        (command.capability, command.command_type),
        (154, browse::COMMAND_TYPE)
    );
    let catalogue = session.server_mechanic(&command).await?;
    assert_eq!(catalogue.status, CommandStatus::Accepted);
    let page = browse::Page::decode(&catalogue.payload)
        .map_err(|error| format!("G16 Store browse reply: {error:?}"))?;
    assert!(!page.categories.is_empty());
    outbox.store_result(&catalogue);
    app.update();
    let store = texts(&mut app);
    assert_eq!(
        store
            .lines()
            .filter(|label| *label == "Cosmetic Tokens (this character): 2")
            .count(),
        1
    );
    assert!(!store.contains("Cosmetic Tokens (this character): 0"));
    assert!(commands.try_recv().is_err());

    let logout = session.logout().await?;
    session.drain_through_logout(logout).await?;
    drop(session);
    assert!(incoming.is_empty());
    let mut sent = outgoing.as_slice();
    read_frame(&mut sent).await?; // Exclude the offline bootstrap.
    assert_eq!(
        sent, captured_commands,
        "commands differ from the live journey"
    );
    Ok(())
}

async fn read_g16_balance(
    app: &mut App,
    commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    outbox: &Outbox,
    session: &mut impl crate::play::Stepper,
    expected: u64,
) -> TestResult {
    use oteryn_protocol_oteryn::store::cosmetic_tokens as tokens;
    use oteryn_session::CommandStatus;
    let owner = app.world().non_send::<HostOwner>();
    let link = &owner.play.as_ref().ok_or("play")?.link;
    link.store_request(tokens::BALANCE, Vec::new());
    let PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
        return Err("G16 balance did not use the native Store command".into());
    };
    assert_eq!(
        (command.capability, command.command_type),
        (tokens::CAPABILITY, tokens::BALANCE)
    );
    assert!(command.payload.is_empty());
    let reply = session.server_mechanic(&command).await?;
    assert_eq!(reply.status, CommandStatus::Accepted);
    assert_eq!(tokens::decode_balance(&reply.payload), Ok(expected));
    outbox.store_result(&reply);
    assert_eq!(link.store_panel().cosmetic_tokens, Some(expected));
    Ok(())
}

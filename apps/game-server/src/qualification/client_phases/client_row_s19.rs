//! S19.client (player typing indicator), two live clients: the sender's panels and composer send
//! each transition, and the observer's panel adds and clears the indicator from the pushed delta.
//! A relogged observer starts with no indicator, receives none before a later chat line of the
//! sender, and then follows new transitions.
use super::client_row_i17::{hex, write_capture};
use super::client_row_s14a::{ensure, logout, report};
use super::*;
use oteryn_dev_client::client_runtime::player_typing as wire;
use oteryn_dev_client::client_ui::player_typing::{self as typing_ui, PlayerTypingPanel, protocol};
use oteryn_dev_client::{DevClientSession, EntityKind, EntityRef, SessionEvent};
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::chat::{ChatDisposition, ChatIntent, ChatLine, ChatSpeechMode};
use oteryn_protocol_oteryn::player_typing::CAPABILITY_PLAYER_TYPING_V1;

const WAIT: Duration = Duration::from_secs(10);

fn panel(client: &DevClientSession) -> TestResult<PlayerTypingPanel> {
    let selected = client
        .selected_capabilities()
        .contains(&CAPABILITY_PLAYER_TYPING_V1);
    ensure(
        selected,
        "capability",
        "needed:capability-233-selected-at-join",
    )?;
    let mut panel = PlayerTypingPanel::default();
    panel.initialize(selected);
    Ok(panel)
}

fn own_actor(client: &DevClientSession) -> TestResult<EntityRef> {
    let entities = client
        .world_entities()
        .ok_or("step=setup;observed=missing-entity-snapshot")?;
    entities
        .iter()
        .find(|entry| {
            entry.kind == EntityKind::Player && entry.entity.identity == *entities.own_identity()
        })
        .map(|entry| entry.entity)
        .ok_or_else(|| "step=setup;observed=own-actor-absent".into())
}

/// Send one transition from the sender's panel, either through the composer or the panel action.
async fn send(
    client: &mut DevClientSession,
    panel: &mut PlayerTypingPanel,
    log: &mut String,
    composer: bool,
    typing: bool,
) -> TestResult {
    let command = if composer {
        typing_ui::composer(
            panel,
            true,
            if typing { "x" } else { "" },
            std::time::Instant::now(),
        )
    } else {
        protocol::request(panel, typing)
    }
    .ok_or("step=typing;observed=panel-built-no-command")?;
    let reply = wire::send(client.session_mut(), &command).await?;
    protocol::apply_result(panel, command, reply);
    let text = typing_ui::panel_text(panel);
    log.push_str(&format!(
        "typing {:?} {} {:?} {}\n",
        command.origin,
        u8::from(typing),
        reply.status,
        hex(text.as_bytes())
    ));
    ensure(
        reply.status == CommandStatus::Accepted && panel.own_typing == typing && !panel.pending,
        "typing",
        (reply.status, text),
    )
}

/// The observer's panel applies the sender's next pushed transition.
async fn observe(
    client: &mut DevClientSession,
    panel: &mut PlayerTypingPanel,
    log: &mut String,
    sender: EntityRef,
    typing: bool,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + WAIT;
    let update = 'wait: loop {
        client.service_liveness(Duration::from_millis(25)).await?;
        for event in client.take_events() {
            if let SessionEvent::PlayerTyping(delta) = event
                && delta.value.speaker.identity == sender.identity
            {
                break 'wait delta.value;
            }
        }
        ensure(
            tokio::time::Instant::now() < deadline,
            "observer",
            format!("no-typing={typing}-delta"),
        )?;
    };
    ensure(
        update.typing == typing && update.speaker.generation.get() == sender.generation,
        "observer",
        update,
    )?;
    protocol::reduce(panel, update);
    let entities: Vec<_> = client
        .world_entities()
        .ok_or("step=observer;observed=missing-entity-snapshot")?
        .iter()
        .copied()
        .collect();
    protocol::retain_visible(panel, &entities);
    let text = typing_ui::panel_text(panel);
    log.push_str(&format!(
        "seen {} {} {} {}\n",
        hex(&update.speaker.identity),
        update.speaker.generation,
        u8::from(update.typing),
        hex(text.as_bytes())
    ));
    ensure(
        panel.indicators.len() == usize::from(typing)
            && text.contains(&format!("Visible typing players: {}", u8::from(typing))),
        "observer-panel",
        text,
    )
}

/// The sender speaks and the observer reads up to that line: no typing delta may come first.
async fn quiet_through_line(
    sender_client: &mut DevClientSession,
    observer: &mut DevClientSession,
    sender: EntityRef,
    marker: &str,
) -> TestResult {
    let outcome = sender_client
        .chat(&ChatIntent::Say {
            mode: ChatSpeechMode::Say,
            text: marker.into(),
        })
        .await?;
    ensure(
        outcome.status == CommandStatus::Accepted && outcome.disposition == ChatDisposition::Ok,
        "marker",
        outcome.status,
    )?;
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        observer.service_liveness(Duration::from_millis(25)).await?;
        for event in observer.take_events() {
            match event {
                SessionEvent::PlayerTyping(delta)
                    if delta.value.speaker.identity == sender.identity =>
                {
                    return Err("step=relog;observed=typing-before-the-marker-line".into());
                }
                SessionEvent::ChatLine(line) => {
                    if matches!(&line.value, ChatLine::Local { text, .. } if text == marker) {
                        return Ok(());
                    }
                }
                _ => {}
            }
        }
        ensure(
            tokio::time::Instant::now() < deadline,
            "marker",
            "observer-never-received-the-line",
        )?;
    }
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let mut log = String::new();
    let mut sender = connect_world(clients, 0x1c).await?;
    let mut observer = connect_character(clients, 0x1d, 0).await?;
    let actor = own_actor(&sender)?;
    ensure(
        observer
            .world_entities()
            .is_some_and(|entities| entities.iter().any(|entry| entry.entity == actor)),
        "setup",
        "observer-does-not-see-the-sender",
    )?;
    let mut sent = panel(&sender)?;
    let mut seen = panel(&observer)?;
    for typing in [true, false, true] {
        send(&mut sender, &mut sent, &mut log, false, typing).await?;
        observe(&mut observer, &mut seen, &mut log, actor, typing).await?;
    }

    logout(&mut observer).await?;
    drop(observer);
    wait_character_released(clients, 0).await?;
    let mut observer = connect_character(clients, 0x1e, 0).await?;
    let mut seen = panel(&observer)?;
    quiet_through_line(
        &mut sender,
        &mut observer,
        actor,
        "typing check after relog",
    )
    .await?;
    let text = typing_ui::panel_text(&seen);
    ensure(
        seen.indicators.is_empty() && text.contains("Visible typing players: 0"),
        "relog-panel",
        &text,
    )?;
    log.push_str(&format!("relog {}\n", hex(text.as_bytes())));

    // The panel action first, then the composer's start and stop.
    for (composer, typing) in [(false, true), (false, false), (true, true), (true, false)] {
        send(&mut sender, &mut sent, &mut log, composer, typing).await?;
        observe(&mut observer, &mut seen, &mut log, actor, typing).await?;
    }
    logout(&mut observer).await?;
    logout(&mut sender).await?;
    write_capture("s19-exchanges.txt", &log)?;
    Ok("two-client-typing-panels-follow-each-transition-and-relog-clean".to_owned())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    report("S19.client", 120, journey(clients)).await;
}

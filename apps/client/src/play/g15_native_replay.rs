//! G15 Party Hunt over the live admission and the complete wire prefix.
use super::{
    capture_test_support::Error, play_channel, session_initialize, session_loop, session_stepper,
};
use crate::bevy_shell::game_ui::analyser::tests as native_panel;
use crate::combat_input::PlayCommand;
use oteryn_client_ui::analyser::Tool;
use oteryn_session::analyser_catalogue::COMMAND_TYPE_ANALYSER_ITEM_QUERY;
use oteryn_session::{Admission, CommandStatus, Session, test_support::wire};
use sha2::{Digest, Sha256};
use std::{
    io,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
    time::Duration,
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

#[derive(serde::Deserialize)]
struct Capture {
    schema: String,
    character: [u8; 16],
    session: [u8; 16],
    command: u64,
    sequence: u64,
    sent: Vec<u8>,
    received: Vec<u8>,
    write_barriers: Vec<(usize, usize)>,
}

#[derive(Default)]
struct Progress {
    sent: usize,
    received: usize,
}

struct Playback {
    capture: Arc<Capture>,
    progress: Arc<Mutex<Progress>>,
}

impl AsyncRead for Playback {
    fn poll_read(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let mut progress = self
            .progress
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let end = self
            .capture
            .write_barriers
            .iter()
            .find(|(sent, _)| *sent >= progress.sent)
            .map_or(self.capture.received.len(), |(_, received)| *received);
        let count = buf.remaining().min(end - progress.received);
        if count == 0 {
            return Poll::Pending;
        }
        buf.put_slice(&self.capture.received[progress.received..progress.received + count]);
        progress.received += count;
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Playback {
    fn poll_write(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let mut progress = self
            .progress
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Session writes its bootstrap before consuming ServerAccepted. Credential
        // bytes are omitted from the recording and never leave this local transport.
        if progress.received == 0 {
            return Poll::Ready(Ok(bytes.len()));
        }
        if self.capture.write_barriers.iter().any(|&(sent, received)| {
            (progress.sent..progress.sent + bytes.len()).contains(&sent)
                && (progress.sent != sent || progress.received != received)
        }) {
            return Poll::Ready(Err(io::Error::other(
                "G15 command crossed its live server sequence",
            )));
        }
        let end = progress.sent + bytes.len();
        if self.capture.sent.get(progress.sent..end) != Some(bytes) {
            return Poll::Ready(Err(io::Error::other(format!(
                "G15 native output differs from live bytes at {}",
                progress.sent
            ))));
        }
        progress.sent = end;
        Poll::Ready(Ok(bytes.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

fn frames(mut input: &[u8]) -> Result<Vec<&[u8]>, Error> {
    let mut frames = Vec::new();
    while !input.is_empty() {
        let prefix = input.get(..4).ok_or("truncated capture length")?;
        let end = 4 + wire::FrameLength::from_prefix(prefix)?.get() as usize;
        frames.push(input.get(4..end).ok_or("truncated capture frame")?);
        input = &input[end..];
    }
    Ok(frames)
}

#[tokio::test]
#[ignore = "requires the fresh G15 live capture from the qualification runner"]
async fn g15_client_native_replay() -> Result<(), Error> {
    use oteryn_session::analyser_party::{self, COMMAND_TYPE_ANALYSER_PARTY_QUERY};
    let bytes = std::fs::read(
        std::env::var_os("OTERYN_G15_CAPTURE_PATH").ok_or("missing G15 capture path")?,
    )?;
    assert_eq!(
        Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>(),
        std::env::var("OTERYN_G15_CAPTURE_SHA256")?,
        "capture must match the live runner receipt"
    );
    let capture = Arc::new(serde_json::from_slice::<Capture>(&bytes)?);
    assert_eq!(capture.schema, "G15.native/v1");
    assert!(!capture.write_barriers.is_empty());
    assert!(
        capture
            .write_barriers
            .windows(2)
            .all(|p| p[0].0 < p[1].0 && p[0].1 < p[1].1)
    );
    assert!(capture.write_barriers.iter().all(|&(sent, received)| sent < capture.sent.len() && received < capture.received.len()));
    let received = frames(&capture.received)?;
    let accepted = wire::decode_wire_envelope(received.first().ok_or("missing admission")?)?;
    assert_eq!(accepted.message_type(), wire::MessageType::ServerAccepted);
    let accepted = wire::decode_server_accepted(accepted.payload())?;
    assert_eq!(accepted.game_session_id.as_bytes(), &capture.session);

    let progress = Arc::new(Mutex::new(Progress::default()));
    let mut session = Session::admit(
        Playback {
            capture: capture.clone(),
            progress: progress.clone(),
        },
        Admission {
            appearance_items: None,
            schema_revision: accepted.schema_revision,
            character_id: wire::CharacterId::decode(&capture.character)?,
            admission_material: b"offline-transport",
            client_build_id: "g15-replay",
            supported_capabilities: accepted.selected_capabilities.as_slice(),
            deadline: Duration::from_secs(5),
        },
    )
    .await?;
    assert_eq!(
        session.join_snapshot().game_session_id.as_bytes(),
        &capture.session
    );
    let (link, mut commands, outbox) = play_channel();
    session_initialize::initialize(&session, &outbox)?;
    let mut held = Vec::new();
    session_stepper::publish(&mut session, &outbox, &mut held);
    let mut sent = Vec::new();
    for frame in frames(&capture.sent)? {
        let envelope = wire::decode_wire_envelope(frame)?;
        match envelope.message_type() {
            wire::MessageType::ClientCommand => sent.push(envelope),
            wire::MessageType::LivenessAck => {}
            other => return Err(format!("unexpected captured client frame: {other:?}").into()),
        }
    }
    let target = sent.pop().ok_or("missing hunt command")?;
    let target_command = target.client_command(accepted.connection_generation)?;
    assert_eq!(
        target_command.command_type,
        COMMAND_TYPE_ANALYSER_PARTY_QUERY
    );
    assert_eq!(target_command.command_id, capture.command);
    if let Some(game_session) = target.client_command_session_id()? {
        assert_eq!(game_session, capture.session);
    }
    let loot_only = sent.pop().ok_or("missing loot-only hunt command")?;
    let loot_only_command = loot_only.client_command(accepted.connection_generation)?;
    assert_eq!(
        loot_only_command.command_type,
        COMMAND_TYPE_ANALYSER_PARTY_QUERY
    );
    assert_eq!(loot_only_command.command_id + 1, capture.command);
    let unpriced = sent.pop().ok_or("missing unpriced hunt command")?;
    let unpriced_command = unpriced.client_command(accepted.connection_generation)?;
    assert_eq!(
        unpriced_command.command_type,
        COMMAND_TYPE_ANALYSER_PARTY_QUERY
    );
    assert_eq!(
        unpriced_command.command_id + 1,
        loot_only_command.command_id
    );
    let catalogue = sent.pop().ok_or("missing catalogue command")?;
    let catalogue_command = catalogue.client_command(accepted.connection_generation)?;
    assert_eq!(
        catalogue_command.command_type,
        COMMAND_TYPE_ANALYSER_ITEM_QUERY
    );
    assert_eq!(
        catalogue_command.command_id + 1,
        unpriced_command.command_id
    );
    for envelope in sent {
        let setup = envelope.client_command(accepted.connection_generation)?;
        assert_ne!(setup.command_type, COMMAND_TYPE_ANALYSER_PARTY_QUERY);
        session.service_liveness(Duration::from_millis(5)).await?;
        session
            .replay_setup_command(setup.command_type, setup.payload)
            .await?;
        session_stepper::publish(&mut session, &outbox, &mut held);
    }
    session.service_liveness(Duration::from_millis(5)).await?;
    session_stepper::publish(&mut session, &outbox, &mut held);

    assert!(link.analyser_panel().party.is_empty());
    let position = session.world_spatial().actor_position;
    let mut app = native_panel::panel_app(
        None,
        link,
        oteryn_renderer::TileCoord::new(position.x.try_into()?, position.y.try_into()?),
        position.floor.try_into()?,
    )
    .map_err(|error| error.to_string())?;
    native_panel::select(&mut app, Tool::Party).map_err(|error| error.to_string())?;
    let before = native_panel::report(&mut app).map_err(|error| error.to_string())?;
    assert!(before.contains("No party accounting received"));
    let PlayCommand::Feature(catalogue) = commands.try_recv()? else {
        return Err("Party Hunt selector did not request live item identities".into());
    };
    assert_eq!(catalogue.kind, COMMAND_TYPE_ANALYSER_ITEM_QUERY);
    assert_eq!(catalogue.payload, catalogue_command.payload);
    let identities = session_loop::analyser_feature(&mut session, &outbox, &catalogue).await?;
    assert_eq!(identities.status, CommandStatus::Accepted);
    assert_eq!(identities.command_id, catalogue_command.command_id);
    session.service_liveness(Duration::from_millis(5)).await?;
    session_stepper::publish(&mut session, &outbox, &mut held);
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("Party Hunt refresh did not emit a feature command".into());
    };
    assert_eq!(command.kind, COMMAND_TYPE_ANALYSER_PARTY_QUERY);
    assert_eq!(command.payload, unpriced_command.payload);
    let result = session_loop::analyser_feature(&mut session, &outbox, &command).await?;
    session_stepper::publish(&mut session, &outbox, &mut held);
    assert_eq!(result.status, CommandStatus::Accepted);
    assert_eq!(result.command_id, unpriced_command.command_id);
    let rows = analyser_party::decode_reply(&result.payload)?;
    let [first, second] = rows.as_slice() else {
        return Err("expected exactly two live Party Hunt rows".into());
    };
    assert_ne!(first.handle, second.handle);
    assert_ne!(first.name, second.name);
    app.update();
    let rendered = native_panel::report(&mut app).map_err(|error| error.to_string())?;
    assert!(
        !rendered.contains("No party accounting received"),
        "{rendered}"
    );
    assert_eq!(rendered.lines().next(), Some("Party Hunt"));
    let lines: Vec<_> = rendered
        .lines()
        .filter(|line| !line.starts_with("  "))
        .collect();
    assert_eq!(
        lines.get(..3),
        Some([
            "Party Hunt",
            "Confirmed current-party members · each current connection interval",
            "Name | seconds | kills | XP | loot items/value | supplies/cost | balance | damage/healing",
        ].as_slice())
    );
    for (line, row) in lines
        .get(3..5)
        .ok_or("missing rendered member rows")?
        .iter()
        .zip(&rows)
    {
        assert!(row.available && !row.incomplete);
        assert_eq!([row.xp, row.raw_xp, row.healing], [0; 3]);
        let measured = row.kills == 1;
        let quantity = u64::from(measured);
        assert_eq!(
            (row.kills, row.loot_items, row.supplies, row.damage),
            (quantity, quantity, quantity, quantity)
        );
        assert_eq!(
            (
                row.loot_value,
                row.supply_cost,
                row.unpriced_loot,
                row.unpriced_supplies
            ),
            (0, 0, quantity, quantity)
        );
        assert_eq!(
            *line,
            format!(
                "{} | {} | {quantity} | 0 | {quantity}/0 | {quantity}/0 | 0 | {quantity}/0",
                row.name, row.elapsed_seconds
            )
        );
    }
    let reported_prices: Vec<_> = rendered
        .lines()
        .filter(|line| line.starts_with("  Price needed for item #"))
        .collect();
    assert_eq!(reported_prices.len(), 2);
    let expected_prices: Vec<_> = rows
        .iter()
        .flat_map(|row| &row.needed_prices)
        .map(|price| {
            format!(
                "  Price needed for item #{}: {}{}",
                price.item,
                if price.loot { "loot " } else { "" },
                if price.supply { "supply" } else { "" },
            )
        })
        .collect();
    assert_eq!(reported_prices, expected_prices);
    assert_eq!(first.kills + second.kills, 1);
    let adjustments: Vec<_> = rows
        .iter()
        .map(|row| format!("{} | extra cost 0 | included", row.name))
        .collect();
    assert_eq!(
        lines.get(5..7),
        Some(
            adjustments
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .as_slice()
        )
    );
    assert_eq!(
        lines.get(7).copied(),
        Some("Split unavailable until every member has complete, priced measurements.")
    );
    assert_eq!(
        lines
            .iter()
            .filter(|line| line.split(" | ").count() == 8)
            .count(),
        3
    );
    let measured = rows
        .iter()
        .find(|row| row.kills == 1)
        .ok_or("measured leader")?;
    let loot = measured
        .needed_prices
        .iter()
        .find(|price| price.loot)
        .ok_or("live loot identity")?
        .item;
    let supply = measured
        .needed_prices
        .iter()
        .find(|price| price.supply)
        .ok_or("live supply identity")?
        .item;
    assert_ne!(loot, supply);
    assert!(commands.try_recv().is_err(), "duplicate unpriced request");
    session.service_liveness(Duration::from_millis(5)).await?;
    session_stepper::publish(&mut session, &outbox, &mut held);
    native_panel::set_party_price(&mut app, loot, 23, false).map_err(|error| error.to_string())?;
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("native loot price control did not emit a hunt command".into());
    };
    assert_eq!(command.kind, loot_only_command.command_type);
    assert_eq!(command.payload, loot_only_command.payload);
    let partial = session_loop::analyser_feature(&mut session, &outbox, &command).await?;
    session_stepper::publish(&mut session, &outbox, &mut held);
    assert_eq!(partial.status, CommandStatus::Accepted);
    assert_eq!(partial.command_id, loot_only_command.command_id);
    app.update();
    let partial_report = native_panel::report(&mut app).map_err(|error| error.to_string())?;
    let partial_prices: Vec<_> = partial_report
        .lines()
        .filter(|line| line.starts_with("  Price needed for item #"))
        .collect();
    assert_eq!(
        partial_prices,
        [format!("  Price needed for item #{supply}: supply")]
    );
    assert!(commands.try_recv().is_err(), "duplicate loot price request");
    session.service_liveness(Duration::from_millis(5)).await?;
    session_stepper::publish(&mut session, &outbox, &mut held);
    native_panel::set_party_price(&mut app, supply, 7, true).map_err(|error| error.to_string())?;
    let pending = native_panel::report(&mut app).map_err(|error| error.to_string())?;
    assert!(
        pending.contains("No party accounting received"),
        "{pending}"
    );
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("native supply price control did not emit the priced hunt command".into());
    };
    assert_eq!(command.kind, target_command.command_type);
    assert_eq!(command.payload, target_command.payload);
    let result = session_loop::analyser_feature(&mut session, &outbox, &command).await?;
    session_stepper::publish(&mut session, &outbox, &mut held);
    assert_eq!(result.status, CommandStatus::Accepted);
    assert_eq!(result.command_id, capture.command);
    assert_eq!(result.server_sequence, capture.sequence);
    let priced = analyser_party::decode_reply(&result.payload)?;
    assert_eq!(priced.len(), 2);
    app.update();
    let report = native_panel::report(&mut app).map_err(|error| error.to_string())?;
    let lines: Vec<_> = report.lines().collect();
    for ((line, before), after) in lines
        .get(3..5)
        .ok_or("missing priced member report")?
        .iter()
        .zip(&rows)
        .zip(&priced)
    {
        assert_eq!((&before.name, before.handle), (&after.name, after.handle));
        let quantity = before.kills;
        let (loot, supply, balance) = (23 * quantity, 7 * quantity, 16 * quantity);
        assert_eq!((after.loot_value, after.supply_cost), (loot, supply));
        assert_eq!([after.unpriced_loot, after.unpriced_supplies], [0; 2]);
        assert!(after.needed_prices.is_empty());
        assert_eq!(
            *line,
            format!(
                "{} | {} | {quantity} | 0 | {quantity}/{loot} | {quantity}/{supply} | {balance} | {quantity}/0",
                after.name, after.elapsed_seconds
            )
        );
    }
    assert_eq!(
        lines
            .iter()
            .filter(|line| line.split(" | ").count() == 8)
            .count(),
        3
    );
    assert!(!report.contains("Price needed for item"), "{report}");
    native_panel::select(&mut app, Tool::LootTracker).map_err(|error| error.to_string())?;
    let tracker = native_panel::report(&mut app).map_err(|error| error.to_string())?;
    assert_eq!(tracker.lines().next(), Some("Loot Tracker"));
    let tracked_items: Vec<_> = tracker
        .lines()
        .filter(|line| line.starts_with('#'))
        .collect();
    assert_eq!(
        tracked_items,
        [format!(
            "#{loot} cockroach leg (observed) · 1 confirmed items"
        )]
    );
    let (_, recent) = tracker
        .split_once("Recent confirmed drops · newest first")
        .ok_or("missing Loot Tracker drop history")?;
    let drops: Vec<_> = recent
        .lines()
        .filter(|line| line.starts_with('+'))
        .collect();
    let [drop] = drops.as_slice() else {
        return Err(format!("expected one live Loot Tracker drop: {tracker}").into());
    };
    let (_, item_and_source) = drop.split_once("s · ").ok_or("missing drop timestamp")?;
    let (item_count, _) = item_and_source
        .split_once(" · ")
        .ok_or("missing drop source")?;
    assert_eq!(item_count, format!("#{loot} × 1"));
    assert!(commands.try_recv().is_err(), "duplicate native request");
    let progress = progress
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    assert_eq!(
        progress.sent,
        capture.sent.len(),
        "unconsumed captured client bytes"
    );
    assert_eq!(
        progress.received,
        capture.received.len(),
        "unconsumed captured server bytes"
    );
    Ok(())
}

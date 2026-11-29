//! Replay exact W19c server bytes through the native shop and item-use drivers.
use super::*;
use oteryn_session::test_support::wire;
use oteryn_session::{Admission, CharacterId, Session, StepDirection, npc_service};
use sha2::{Digest, Sha256};
use std::{
    io,
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    task::{Context, Poll},
    time::Duration,
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

type Error = Box<dyn std::error::Error + Send + Sync>;

#[derive(serde::Deserialize)]
struct Capture {
    incoming: Vec<u8>,
    outgoing: Vec<u8>,
    boundaries: [usize; 5],
    character: [u8; 16],
    session: [u8; 16],
    items: [u32; 2],
    coins: [u32; 3],
}

struct Transcript {
    incoming: Vec<u8>,
    available: Arc<AtomicUsize>,
    consumed: Arc<AtomicUsize>,
    outgoing: Arc<Mutex<Vec<u8>>>,
}

impl AsyncRead for Transcript {
    fn poll_read(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let start = self.consumed.load(Ordering::Relaxed);
        let end = self.available.load(Ordering::Relaxed);
        if start == end && end != self.incoming.len() {
            return Poll::Pending;
        }
        let count = buf.remaining().min(end - start);
        buf.put_slice(&self.incoming[start..start + count]);
        self.consumed.store(start + count, Ordering::Relaxed);
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Transcript {
    fn poll_write(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.outgoing
            .lock()
            .map_err(|_| io::Error::other("replay write lock"))?
            .extend_from_slice(buf);
        Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

type CommandFrame = (u64, u32, Vec<u8>, Option<Vec<u8>>);

fn command_frames(mut bytes: &[u8]) -> Result<Vec<CommandFrame>, Error> {
    let mut commands = Vec::new();
    while !bytes.is_empty() {
        let size =
            wire::FrameLength::from_prefix(bytes.get(..4).ok_or("truncated replay frame prefix")?)?
                .get() as usize;
        let end = 4 + size;
        let envelope =
            wire::decode_wire_envelope(bytes.get(4..end).ok_or("truncated replay frame")?)?;
        bytes = &bytes[end..];
        if envelope.message_type() == wire::MessageType::ClientCommand {
            let command = envelope.client_command(envelope.connection_generation())?;
            commands.push((
                command.command_id,
                command.command_type,
                command.payload.to_vec(),
                envelope.client_command_session_id()?.map(<[u8]>::to_vec),
            ));
        }
    }
    Ok(commands)
}

async fn drive(capture: Capture) -> Result<(), Error> {
    use crate::combat_input::PlayCommand;
    use oteryn_client_runtime::world_interaction::Action;
    let [shop, bought, played, decayed, ended] = capture.boundaries;
    if !(0 < shop
        && shop < bought
        && bought < played
        && played < decayed
        && decayed < ended
        && ended == capture.incoming.len())
    {
        return Err("invalid W19c transcript boundaries".into());
    }
    let expected = command_frames(&capture.outgoing)?;
    if expected.len() < 6
        || expected
            .windows(2)
            .any(|pair| pair[0].0.checked_add(1) != Some(pair[1].0))
        || expected
            .iter()
            .any(|command| command.3.as_deref().is_some_and(|id| id != capture.session))
    {
        return Err("missing or foreign W19c command chain".into());
    }
    let available = Arc::new(AtomicUsize::new(shop));
    let consumed = Arc::new(AtomicUsize::new(0));
    let outgoing = Arc::new(Mutex::new(Vec::new()));
    let mut session = Session::admit(
        Transcript {
            incoming: capture.incoming,
            available: available.clone(),
            consumed: consumed.clone(),
            outgoing: outgoing.clone(),
        },
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: CharacterId::decode(&capture.character)?,
            admission_material: b"offline-replay",
            client_build_id: "w19c-native-replay",
            supported_capabilities: oteryn_session::CLIENT_SUPPORTED_CAPABILITIES,
            deadline: Duration::from_secs(5),
        },
    )
    .await?;
    assert_eq!(
        session.join_snapshot().game_session_id.as_bytes(),
        &capture.session
    );
    let (link, mut commands, outbox) = play_channel();
    let mut view = PlayView::from_join(session.join_snapshot())?.with_join_scene(&session)?;
    session_initialize::initialize(&session, &outbox)?;
    let mut held = Vec::new();
    let consume = async |session: &mut Session<Transcript>, boundary| -> Result<(), Error> {
        available.store(boundary, Ordering::Relaxed);
        session.service_liveness(Duration::from_millis(25)).await?;
        assert_eq!(consumed.load(Ordering::Relaxed), boundary);
        Ok(())
    };

    let step = session.step(StepDirection::West).await?;
    assert_eq!(
        step.disposition,
        wire::world_spatial::StepDisposition::Moved
    );
    let stan = wire::entity_names::EntityDisplayName::new("Stan").map_err(|e| format!("{e:?}"))?;
    let actors: Vec<_> = session
        .world_entities()
        .ok_or("visible Stan")?
        .iter()
        .filter(|actor| {
            actor.kind == oteryn_session::EntityKind::Npc && actor.display_name == Some(stan)
        })
        .map(|actor| actor.entity)
        .collect();
    let [stan] = actors.as_slice() else {
        return Err("Stan identity is absent or ambiguous".into());
    };
    assert_eq!(
        outbox.npc_shop_greet(&mut session, *stan).await?,
        npc_service::NpcIntentDisposition::Ok
    );
    assert_eq!(
        oteryn_client_runtime::npc_shop::talk(
            &mut session,
            &npc_service::NpcTalkIntent {
                npc_actor: *stan,
                text: "trade".into(),
            }
        )
        .await?,
        npc_service::NpcIntentDisposition::Ok
    );
    consume(&mut session, shop).await?;
    session_stepper::publish(&mut session, &outbox, &mut held);
    view.tick(&link).map_err(|e| format!("{e:?}"))?;
    let panel = link.npc_shop_panel();
    assert!(link.npc_shop_is_open());
    assert_eq!(panel.live.window.open.map(|(actor, _)| actor), Some(*stan));
    let quotes: Vec<_> = panel
        .live
        .quotes()
        .into_iter()
        .filter(|quote| {
            quote.item == capture.items[0] && quote.side == npc_service::NpcTradeSide::Buy
        })
        .collect();
    let [quote] = quotes.as_slice() else {
        return Err("shop must render exactly one trumpet quote".into());
    };
    assert_eq!((quote.price, quote.count), (80, 1));
    assert!(
        panel
            .live
            .quote_name(*quote)
            .ok_or("live trumpet label absent")?
            .eq_ignore_ascii_case("party trumpet")
    );
    assert_eq!(panel.live.total(*quote, 1), "1 items; 80 gold");
    let rows = || link.inventory_panel().rows();
    let gold = |items: &[oteryn_session::ItemEntry]| -> u64 {
        items
            .iter()
            .map(|entry| {
                capture
                    .coins
                    .iter()
                    .zip([1, 100, 10_000])
                    .find(|(coin, _)| **coin == entry.item_definition_ref.get())
                    .map_or(0, |(_, value)| value * u64::from(entry.count.get()))
            })
            .sum()
    };
    let before = gold(&rows());
    assert!(
        !rows()
            .iter()
            .any(|entry| capture.items.contains(&entry.item_definition_ref.get()))
    );
    link.npc_trade_request(*quote, 1);
    let PlayCommand::NpcTrade(intent) = commands.try_recv()? else {
        return Err("native shop did not queue a purchase".into());
    };
    available.store(bought, Ordering::Relaxed);
    outbox.npc_trade_run(&mut session, &intent).await?;
    consume(&mut session, bought).await?;
    session_stepper::publish(&mut session, &outbox, &mut held);
    view.tick(&link).map_err(|e| format!("{e:?}"))?;
    assert_eq!(before.checked_sub(gold(&rows())), Some(80));
    if session.is_selected(272) {
        assert_eq!(
            link.npc_shop_panel()
                .live
                .balances
                .ok_or("native shop balance absent")?
                .carried_gold,
            gold(&rows())
        );
    }

    let exactly_one = |definition| -> Result<oteryn_session::ItemEntry, Error> {
        let mut items = rows()
            .into_iter()
            .filter(|item| item.item_definition_ref.get() == definition);
        let item = items
            .next()
            .ok_or("native inventory panel omitted the trumpet")?;
        assert_eq!(item.count.get(), 1);
        assert_ne!(item.appearance_id, 0);
        assert!(items.next().is_none());
        Ok(item)
    };
    let normal = exactly_one(capture.items[0])?;
    assert!(link.inventory_select(normal.handle));
    assert!(view.inventory_context_choose(&link, normal.handle, Action::Use));
    let PlayCommand::WorldContext(intent) = commands.try_recv()? else {
        return Err("native USE command absent".into());
    };
    available.store(played, Ordering::Relaxed);
    outbox.world_context_run(&mut session, &intent).await?;
    consume(&mut session, played).await?;
    session_stepper::publish(&mut session, &outbox, &mut held);
    view.tick(&link).map_err(|e| format!("{e:?}"))?;
    let active = exactly_one(capture.items[1])?;
    assert_ne!(active.appearance_id, normal.appearance_id);
    assert!(
        !rows()
            .iter()
            .any(|item| item.item_definition_ref.get() == capture.items[0])
    );

    consume(&mut session, decayed).await?;
    session_stepper::publish(&mut session, &outbox, &mut held);
    view.tick(&link).map_err(|e| format!("{e:?}"))?;
    let effects = view
        .visuals
        .iter()
        .filter(|cue| {
            matches!(
                cue.kind,
                oteryn_session::PresentationEventKind::MagicEffect {
                    effect_id: 19,
                    source: wire::presentation::PresentationSource::Own,
                    ..
                }
            )
        })
        .count();
    assert_eq!(
        effects, 1,
        "native view must publish the Global green notes cue"
    );
    let rendered = view.scene().sprites().instances().len();
    view.visuals.retain(|cue| {
        !matches!(
            cue.kind,
            oteryn_session::PresentationEventKind::MagicEffect {
                effect_id: 19,
                source: wire::presentation::PresentationSource::Own,
                ..
            }
        )
    });
    view.project_presentation(std::time::Instant::now())?;
    assert!(
        view.scene().sprites().instances().len() < rendered,
        "green notes did not reach the rendered scene"
    );
    assert_eq!(
        exactly_one(capture.items[0])?.appearance_id,
        normal.appearance_id
    );
    assert!(
        !rows()
            .iter()
            .any(|item| item.item_definition_ref.get() == capture.items[1])
    );
    assert_eq!(before.checked_sub(gold(&rows())), Some(80));

    available.store(ended, Ordering::Relaxed);
    let logout = session.logout().await?;
    session.drain_through_logout(logout).await?;
    assert_eq!(consumed.load(Ordering::Relaxed), ended);
    assert_eq!(
        command_frames(&outgoing.lock().map_err(|_| "replay write lock")?)?,
        expected
    );
    Ok(())
}

#[test]
#[ignore = "requires fresh live W19c capture from node boot"]
fn w19c_live_native_replay() -> Result<(), Error> {
    let path = std::env::var_os("OTERYN_W19C_CAPTURE").ok_or("missing W19c live capture")?;
    let digest = std::env::var("OTERYN_W19C_CAPTURE_SHA256")?;
    let bytes = std::fs::read(path)?;
    if Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
        != digest
    {
        return Err("W19c capture changed after live collection".into());
    }
    let capture = serde_json::from_slice(&bytes)?;
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || oteryn_client_runtime::ClientRuntime::new()?.block_on(drive(capture))?)?
        .join()
        .map_err(|_| "W19c replay panicked")?
}

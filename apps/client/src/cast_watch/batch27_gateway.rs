//! Watching a cast through the real connection: the ticket, the picture, the keys and the end.
//! The peer sends what `serve_joined` of the dispatch's `cast_observer.rs` sends to an observer.
use super::*;
use crate::{
    cast_watch::{WatchConfig, spawn},
    native_entry::test_support::Stack,
};
use oteryn_client_runtime::ClientRuntime;
use oteryn_session::{
    cast::Envelope,
    world_map::{VIEW_LEFT, VIEW_TOP},
    write_frame,
};
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex, PoisonError},
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const DEADLINE: Duration = Duration::from_secs(10);
/// The generation that the server draws for the connection.
const GENERATION: u64 = 9;

fn ticket() -> String {
    format!("ocv1.{}", "a".repeat(64))
}

/// Everything the observer sent, or what was wrong with it.
type Heard = Arc<Mutex<Vec<Result<Message, String>>>>;

fn heard(heard: &Heard) -> Vec<Result<Message, String>> {
    heard.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// The watch window on the observer's connection to a scripted server.
struct Watch {
    app: App,
    client: ClientRuntime,
    stack: Stack,
    heard: Heard,
    say: UnboundedSender<Message>,
    link: crate::cast_watch::WatchLink,
}

/// The server's side: it logs what it hears and says what the test tells it to.
async fn serve(
    stream: tokio_rustls::server::TlsStream<tokio::net::TcpStream>,
    first: Vec<u8>,
    log: Heard,
    lines: Arc<Mutex<Option<UnboundedReceiver<Message>>>>,
) {
    let note = |frame: &[u8]| {
        let message = Envelope::decode(frame, true)
            .map_err(|error| format!("{error:?}"))
            .and_then(|envelope| {
                let joins = matches!(envelope.message, Message::Join(_));
                (envelope.generation == if joins { 0 } else { GENERATION })
                    .then_some(envelope.message)
                    .ok_or_else(|| "wrong generation".to_owned())
            });
        log.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(message);
    };
    note(&first);
    let lines = lines.lock().unwrap_or_else(PoisonError::into_inner).take();
    let Some(mut lines) = lines else { return };
    let (mut reader, mut writer) = tokio::io::split(stream);
    let read = async {
        while let Ok(frame) = oteryn_session::read_frame(&mut reader).await {
            note(&frame);
        }
    };
    let write = async {
        while let Some(message) = lines.recv().await {
            let envelope = Envelope {
                generation: GENERATION,
                message,
            };
            let Ok(frame) = envelope.encode() else { return };
            if write_frame(&mut writer, &frame).await.is_err() {
                return;
            }
        }
    };
    // Either side ends the connection: the observer that leaves, or the server that stops.
    tokio::select! {
        () = read => {}
        () = write => {}
    }
}

impl Watch {
    fn new() -> TestResult<Self> {
        let heard = Heard::default();
        let (say, lines) = unbounded_channel();
        let lines = Arc::new(Mutex::new(Some(lines)));
        let log = Arc::clone(&heard);
        let stack = Stack::start_with_game_script(Box::new(move |stream, _, first| {
            Box::pin(serve(stream, first, Arc::clone(&log), Arc::clone(&lines)))
        }))?;
        let config = WatchConfig::from_env(|name| match name {
            "OTERYN_WATCH_ADDRESS" => Some(format!("127.0.0.1:{}", stack.game_port)),
            "OTERYN_WATCH_TLS_NAME" => Some("localhost".into()),
            "OTERYN_WATCH_ROOT_CERT" => Some(stack.root_path.to_string_lossy().into_owned()),
            "OTERYN_WATCH_TICKET" => Some(ticket()),
            _ => None,
        })?;
        let client = ClientRuntime::new()?;
        let link = spawn(&client, config)?;
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Font>()
            .add_message::<KeyboardInput>();
        install(&mut app, link.clone());
        Ok(Self {
            app,
            client,
            stack,
            heard,
            say,
            link,
        })
    }

    fn wait(&mut self, what: &str, mut ready: impl FnMut(&mut Self) -> bool) -> TestResult {
        let end = Instant::now() + DEADLINE;
        loop {
            self.app.update();
            if ready(self) {
                return Ok(());
            }
            if Instant::now() >= end {
                let text = shown_text(&mut self.app)?;
                return Err(format!("no {what}: {text:?}, heard {:?}", heard(&self.heard)).into());
            }
            std::thread::yield_now();
        }
    }

    fn reads(&mut self, part: &str) -> TestResult {
        self.wait(part, |watch| {
            shown_text(&mut watch.app).is_ok_and(|text| text.contains(part))
        })
    }

    /// The tiles of the picture that are not black, as column and row of the view.
    fn lit_tiles(&self) -> TestResult<BTreeSet<(i32, i32)>> {
        let mut lit = BTreeSet::new();
        for (index, pixel) in (0_i32..).zip(canvas_pixels(&self.app)?.as_chunks::<4>().0) {
            if pixel[..3] != [0, 0, 0] {
                let width = WIDTH.cast_signed();
                lit.insert((index % width / 32, index / width / 32));
            }
        }
        Ok(lit)
    }

    fn press(&mut self, logical: Key, text: Option<&str>) {
        self.app.world_mut().write_message(key(logical, text));
        self.app.update();
    }

    fn finish(self) {
        drop(self.say);
        self.client.shutdown(Duration::from_millis(500));
        self.stack.finish();
    }
}

fn media(sequence: u64, media: PublicMedia) -> Message {
    Message::Media {
        epoch: 1,
        sequence,
        media,
    }
}

fn map(sequence: u64, reset: bool, last: bool, x: u16) -> Message {
    media(
        sequence,
        PublicMedia::Map {
            reset,
            last,
            tiles: vec![DisplayTile {
                x,
                y: 16,
                floor: 7,
                appearances: vec![100],
            }],
        },
    )
}

/// The view's tile of a place in the cast, whose caster stands at (16, 16).
fn place(x: i32) -> (i32, i32) {
    (x - 16 + VIEW_LEFT, VIEW_TOP)
}

#[test]
fn a_viewer_sees_the_cast_after_the_delay_and_no_key_of_his_moves_a_character() -> TestResult {
    let mut watch = Watch::new()?;
    // The server answers the ticket and sends no picture until the delay has passed.
    watch.say.send(Message::Ready {
        epoch: 1,
        chat: true,
        delay: 2,
    })?;
    watch.reads("Waiting for cast picture / delay warm-up")?;
    watch.reads("delay 2 s")?;
    assert_eq!(
        heard(&watch.heard).first(),
        Some(&Ok(Message::Join(ticket().into_bytes())))
    );
    for message in [
        Message::Scene {
            epoch: 1,
            sequence: 1,
            scene: Scene {
                tiles: vec![],
                actors: vec![(1, 12, 272, 1, 75)],
            },
        },
        media(2, PublicMedia::Camera { floor: 7 }),
        map(3, true, false, 21),
        Message::State {
            revision: 1,
            epoch: 1,
            delay: 2,
            count: 3,
        },
    ] {
        watch.say.send(message)?;
    }
    watch.reads("3 viewers")?;
    watch.reads("Waiting for cast picture")?;
    assert!(watch.lit_tiles()?.is_empty(), "half a map is drawn");
    watch.say.send(map(4, false, true, 23))?;
    watch.reads("Watching")?;
    let picture = watch.lit_tiles()?;
    for x in [12, 21, 23] {
        assert!(picture.contains(&place(x)), "{x} is not in {picture:?}");
    }

    // No key but Enter and Escape reaches the server, and the picture stays where it was.
    for arrow in [
        Key::ArrowUp,
        Key::ArrowDown,
        Key::ArrowLeft,
        Key::ArrowRight,
        Key::F1,
    ] {
        watch.press(arrow, None);
    }
    for letter in ["w", "a", "s", "d"] {
        watch.press(Key::Character(letter.into()), Some(letter));
    }
    watch.press(Key::Enter, None);
    watch.wait("cast chat", |watch| {
        heard(&watch.heard).contains(&Ok(Message::Chat("wasd".into())))
    })?;
    assert_eq!(watch.lit_tiles()?, picture);

    watch.say.send(Message::ChatLine {
        epoch: 1,
        sequence: 5,
        handle: [1; 16],
        text: "Knight: hello".into(),
    })?;
    watch.reads("Knight: hello")?;
    // A bystander without consent came into view.
    watch.say.send(Message::Slate {
        epoch: 1,
        sequence: 6,
    })?;
    watch.reads("Cast hidden: bystander consent required")?;
    assert!(watch.lit_tiles()?.is_empty(), "the hidden cast is drawn");

    watch.press(Key::Escape, None);
    assert_eq!(watch.app.should_exit(), Some(AppExit::Success));
    watch.wait("leave", |watch| {
        heard(&watch.heard).contains(&Ok(Message::Leave))
    })?;
    let said: Vec<_> = heard(&watch.heard)
        .into_iter()
        .filter(|message| *message != Ok(Message::Keepalive))
        .collect();
    assert_eq!(
        said,
        [
            Ok(Message::Join(ticket().into_bytes())),
            Ok(Message::Chat("wasd".into())),
            Ok(Message::Leave),
        ]
    );
    watch.finish();
    Ok(())
}

/// The dispatch closes the connection of a ticket that it does not accept, without a word.
#[test]
fn a_refused_ticket_says_how_to_watch_again_and_shows_no_picture() -> TestResult {
    let mut watch = Watch::new()?;
    let (closed, _) = unbounded_channel();
    drop(std::mem::replace(&mut watch.say, closed));
    watch.reads("Cast unavailable. Obtain a new account observer ticket to watch again.")?;
    watch.reads("Cast ended")?;
    assert!(watch.lit_tiles()?.is_empty());
    assert_eq!(
        heard(&watch.heard),
        [Ok(Message::Join(ticket().into_bytes()))]
    );
    watch.finish();
    Ok(())
}

#[test]
fn a_line_sent_as_the_caster_closes_the_chat_does_not_end_the_cast() -> TestResult {
    let mut watch = Watch::new()?;
    for (revision, chat, count) in [(1, true, 3), (2, false, 4)] {
        watch.say.send(Message::Ready {
            epoch: revision,
            chat,
            delay: 0,
        })?;
        watch.say.send(Message::State {
            revision,
            epoch: revision,
            delay: 0,
            count,
        })?;
        watch.reads(&format!("{count} viewers"))?;
    }
    // Enter was pressed while the chat was still open.
    watch
        .link
        .commands
        .send(crate::cast_watch::Input::Chat("late".into()))
        .map_err(|_| "the watch has ended")?;
    watch.reads("Cast chat is disabled")?;
    watch.say.send(Message::State {
        revision: 3,
        epoch: 2,
        delay: 0,
        count: 9,
    })?;
    watch.reads("9 viewers")?;
    assert!(!heard(&watch.heard).contains(&Ok(Message::Chat("late".into()))));
    watch.finish();
    Ok(())
}

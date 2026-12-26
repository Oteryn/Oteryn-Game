use super::*;
use oteryn_foundation::CancellationToken;
use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use tokio::sync::mpsc;

type Work = Pin<Box<dyn Future<Output = ()>>>;

#[derive(Default)]
struct Task(AtomicBool);

impl Wake for Task {
    fn wake(self: Arc<Self>) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// The two ways to poll the connections of one listener.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    Everyone,
    Woken,
}

struct Peers {
    way: Way,
    task: Arc<Task>,
    wakes: Wakes,
    open: Vec<Tracked<Work>>,
    polls: usize,
}

impl Peers {
    fn new(way: Way, work: impl IntoIterator<Item = Work>) -> Self {
        let wakes = Wakes::default();
        let open = work.into_iter().map(|work| wakes.track(work)).collect();
        Self {
            way,
            task: Arc::new(Task(AtomicBool::new(true))),
            wakes,
            open,
            polls: 0,
        }
    }

    /// Runs the listener task until nothing wakes it.
    fn run(&mut self) {
        while self.task.0.swap(false, Ordering::SeqCst) {
            let waker = Waker::from(Arc::clone(&self.task));
            let mut context = Context::from_waker(&waker);
            self.wakes.listen(&context);
            let polls = &mut self.polls;
            let way = self.way;
            self.open.retain_mut(|peer| {
                match way {
                    Way::Everyone => {
                        *polls += 1;
                        peer.item.as_mut().poll(&mut context)
                    }
                    Way::Woken => peer.poll_woken(|work, context| {
                        *polls += 1;
                        work.as_mut().poll(context)
                    }),
                }
                .is_pending()
            });
        }
    }
}

struct Dice(u64);

impl Dice {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).unwrap_or(0) % bound
    }
}

/// What every peer did, in order, when random peers get random messages and some of them pass
/// a message on to another peer.
fn play(way: Way, seed: u64) -> (Vec<(usize, usize)>, usize, usize) {
    const PEERS: usize = 40;
    let done = Rc::new(RefCell::new(Vec::new()));
    let (senders, receivers): (Vec<_>, Vec<_>) = (0..PEERS)
        .map(|_| mpsc::unbounded_channel::<usize>())
        .unzip();
    let work = receivers.into_iter().enumerate().map(|(at, mut inbox)| {
        let (done, senders) = (Rc::clone(&done), senders.clone());
        Box::pin(async move {
            while let Some(message) = inbox.recv().await {
                done.borrow_mut().push((at, message));
                if message % 1_000 == 999 {
                    return;
                }
                if message % 3 == 0 && message > 0 {
                    let _ = senders[message % PEERS].send(message / 2);
                }
                if message % 5 == 0 {
                    tokio::task::yield_now().await;
                }
            }
        }) as Work
    });
    let mut peers = Peers::new(way, work);
    peers.run();
    let mut dice = Dice(seed);
    for _ in 0..200 {
        for _ in 0..=dice.below(4) {
            let _ = senders[dice.below(PEERS)].send(dice.below(100_000));
        }
        peers.run();
    }
    let done = done.borrow().clone();
    (done, peers.open.len(), peers.polls)
}

#[test]
fn x7a_wakes_random_messages_play_as_when_every_peer_is_polled() {
    for seed in 1..=25 {
        let (all, all_open, all_polls) = play(Way::Everyone, seed);
        let (woken, woken_open, woken_polls) = play(Way::Woken, seed);
        assert!(all.len() > 200, "seed {seed}");
        assert_eq!(all, woken, "seed {seed}");
        assert_eq!(all_open, woken_open, "seed {seed}");
        assert!(woken_polls * 4 < all_polls, "{woken_polls} of {all_polls}");
    }
}

#[test]
fn x7a_wakes_one_message_polls_one_peer_however_many_are_open() {
    for open in [2, 50, 500] {
        for (way, expected) in [(Way::Everyone, open), (Way::Woken, 1)] {
            let (senders, receivers): (Vec<_>, Vec<_>) =
                (0..open).map(|_| mpsc::unbounded_channel::<()>()).unzip();
            let work = receivers.into_iter().map(|mut inbox| {
                Box::pin(async move { while inbox.recv().await.is_some() {} }) as Work
            });
            let mut peers = Peers::new(way, work);
            peers.run();
            assert_eq!(peers.polls, open, "every new peer is polled once");
            peers.polls = 0;
            assert!(senders[open / 2].send(()).is_ok());
            peers.run();
            assert_eq!(peers.polls, expected, "{way:?} with {open} open");
        }
    }
}

#[test]
fn x7a_wakes_a_wake_during_the_own_poll_is_not_lost() {
    let turns = Rc::new(Cell::new(0));
    let seen = Rc::clone(&turns);
    let work = Box::pin(async move {
        for _ in 0..5 {
            seen.set(seen.get() + 1);
            let mut yielded = false;
            std::future::poll_fn(|context| {
                if std::mem::replace(&mut yielded, true) {
                    return Poll::Ready(());
                }
                context.waker().wake_by_ref();
                Poll::Pending
            })
            .await;
        }
    }) as Work;
    let mut peers = Peers::new(Way::Woken, [work]);
    peers.run();
    assert_eq!(turns.get(), 5);
    assert!(peers.open.is_empty(), "the ended peer is gone");
}

#[test]
fn x7a_wakes_shutdown_reaches_every_idle_peer() {
    let shutdown = CancellationToken::new();
    let work = (0..100).map(|_| {
        let shutdown = shutdown.clone();
        Box::pin(async move { shutdown.cancelled().await }) as Work
    });
    let mut peers = Peers::new(Way::Woken, work);
    peers.run();
    assert_eq!(peers.open.len(), 100);
    shutdown.cancel();
    peers.run();
    assert!(peers.open.is_empty());
    assert_eq!(peers.polls, 200);
}

#[test]
fn x7a_wakes_follow_the_listener_to_a_new_task() {
    let (sender, mut inbox) = mpsc::unbounded_channel::<()>();
    let work = Box::pin(async move { while inbox.recv().await.is_some() {} }) as Work;
    let mut peers = Peers::new(Way::Woken, [work]);
    peers.run();
    let first = std::mem::replace(&mut peers.task, Arc::new(Task(AtomicBool::new(true))));
    peers.run();
    assert!(sender.send(()).is_ok());
    assert!(peers.task.0.load(Ordering::SeqCst), "the new task is woken");
    assert!(!first.0.load(Ordering::SeqCst), "the old one is not");
}

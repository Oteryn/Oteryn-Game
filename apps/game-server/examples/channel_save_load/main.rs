//! How much play one PostgreSQL server saves: synthetic players on the real list, the real saver
//! and the real item writers, for each number of write connections and each size of a save.
//!
//! No CI job starts it, and it is not a test. It needs an empty PostgreSQL 18 database of its own
//! and a superuser there, because it ages corpses and refills runes between two settings, which no
//! role of the game may do:
//!
//! ```text
//! OTERYN_LOAD_DATABASE_URL=... cargo run --release -p oteryn-game-server --example channel_save_load
//! ```
//!
//! `OTERYN_LOAD_PLAYERS` (500 on each Channel), `OTERYN_LOAD_SECONDS` (60 for each setting),
//! `OTERYN_LOAD_RATE` (actions of one player in a second, 1), `OTERYN_LOAD_CONNECTIONS`
//! (`1,2,4,8,16,32,64`) and `OTERYN_LOAD_GROUPS` (`1,16,64`) change the run. It ends with
//! `game_item_custody_findings()` and fails on any finding, on a dropped entry and on play that a
//! planned stop could not save.
mod play;
mod seed;

use play::Setting;
use seed::{Channel, World};
use std::process::ExitCode;
use std::time::Duration;

/// Every error is a text for the operator. None of them may hold the database URL.
type Outcome<T = ()> = Result<T, String>;

const URL: &str = "OTERYN_LOAD_DATABASE_URL";
/// Two processes on one database: write connections of each, and the group size.
const TWO_CHANNELS: [(u32, usize); 2] = [(1, 64), (4, 64)];
/// The connections of a process beside its write connections, and the ones of this tool.
const OTHER_CONNECTIONS: u32 = 12;

fn text(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

struct Settings {
    url: String,
    players: usize,
    time: Duration,
    rate: u32,
    connections: Vec<u32>,
    groups: Vec<usize>,
}

fn list<T: std::str::FromStr>(name: &str, default: &str) -> Outcome<Vec<T>> {
    let value = std::env::var(name).unwrap_or_else(|_| default.to_owned());
    value
        .split(',')
        .map(|part| {
            let number = part.trim().parse();
            number.map_err(|_| format!("{name} needs numbers"))
        })
        .collect()
}

fn number<T: std::str::FromStr>(name: &str, default: &str) -> Outcome<T> {
    let mut values = list(name, default)?;
    match (values.pop(), values.is_empty()) {
        (Some(value), true) => Ok(value),
        _ => Err(format!("{name} needs one number")),
    }
}

impl Settings {
    fn read() -> Outcome<Self> {
        let settings = Self {
            url: std::env::var(URL).map_err(|_| format!("{URL} is not set"))?,
            players: number("OTERYN_LOAD_PLAYERS", "500")?,
            time: Duration::from_secs(number("OTERYN_LOAD_SECONDS", "60")?),
            rate: number("OTERYN_LOAD_RATE", "1")?,
            connections: list("OTERYN_LOAD_CONNECTIONS", "1,2,4,8,16,32,64")?,
            groups: list("OTERYN_LOAD_GROUPS", "1,16,64")?,
        };
        if !(1..=1_000).contains(&settings.players)
            || settings.rate == 0
            || settings.time < Duration::from_secs(5)
        {
            return Err(
                "1 to 1000 players, 5 seconds and one action in a second are needed".into(),
            );
        }
        Ok(settings)
    }

    /// What the largest run opens at the same time.
    fn server_connections(&self) -> u32 {
        let one = self.connections.iter().max().map_or(0, |most| most + 1);
        let two = TWO_CHANNELS.iter().map(|(most, _)| 2 * (most + 1)).max();
        one.max(two.unwrap_or(0)) + 2 * OTHER_CONNECTIONS
    }
}

/// Run every future of `work` on a thread and a runtime of its own, as processes would, and wait
/// for all of them. The stacks are those of the node.
fn beside<T, F>(works: Vec<F>) -> Outcome<Vec<T>>
where
    T: Send,
    F: AsyncFnOnce() -> Outcome<T> + Send,
{
    let on_thread = |work: F| {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_stack_size(16 << 20)
            .build()
            .map_err(text)?;
        runtime.block_on(work())
    };
    std::thread::scope(|scope| {
        let threads: Vec<_> = works
            .into_iter()
            .map(|work| {
                std::thread::Builder::new()
                    .stack_size(64 << 20)
                    .spawn_scoped(scope, move || on_thread(work))
            })
            .collect();
        threads
            .into_iter()
            .map(|thread| {
                let ended = thread.map_err(text)?.join();
                ended.map_err(|_| "a thread of the load panicked".to_owned())?
            })
            .collect()
    })
}

fn run(world: &World, channels: &mut [Channel], setting: Setting) -> Outcome {
    let works: Vec<_> = channels
        .iter_mut()
        .map(|channel| async move || play::run(world, channel, setting).await)
        .collect();
    let mut rows = beside(works)?;
    for (row, number) in rows.iter_mut().zip(1..) {
        row.channel = number;
    }
    for row in &rows {
        println!("{row}");
    }
    Ok(())
}

fn start() -> Outcome {
    let settings = Settings::read()?;
    // Node boot parses these callbacks. The first drop reads them inside its pass.
    oteryn_gameplay_quests::quest::reward_callbacks::load().map_err(text)?;
    println!(
        "Seeding two Channels with {} players each.",
        settings.players
    );
    let needed = settings.server_connections();
    let seeded = beside(vec![async || {
        seed::seed(&settings.url, settings.players, needed).await
    }])?;
    let Some((world, mut channels)) = seeded.into_iter().next() else {
        return Err("nothing was seeded".into());
    };

    println!(
        "One row for each Channel. rec/s and saved/s are entries of the list, items is the mean \
         number of entries in a COMMIT.\nlag: from an action to its COMMIT. tx: one save without \
         the wait for a connection. old: the oldest unsaved entry when play ends.\nused, idle, \
         queue: write connections with a pass (most), without one (at the end), and requests that \
         wait (most).\nThe columns from wait on count for the whole process, so with two Channels \
         both rows show the same work.\nnot: actions that play had to refuse (brake, full list). \
         bodies: corpses made from memory."
    );
    println!("{}", play::HEADER);
    let setting = |connections, group| Setting {
        connections,
        group,
        time: settings.time,
        rate: settings.rate,
    };
    for connections in &settings.connections {
        for group in &settings.groups {
            run(&world, &mut channels[..1], setting(*connections, *group))?;
        }
    }
    println!("Two Channel processes on one database:");
    for (connections, group) in TWO_CHANNELS {
        run(&world, &mut channels, setting(connections, group))?;
    }

    let findings = beside(vec![async || seed::findings(&world).await])?;
    let findings: Vec<_> = findings.into_iter().flatten().collect();
    for (item, finding) in findings.iter().take(20) {
        println!("{item} {finding}");
    }
    if !findings.is_empty() {
        return Err(format!("{} items have a custody finding", findings.len()));
    }
    println!("Every item is in one place and has one owner.");
    std::fs::remove_dir_all(&world.fence).map_err(text)
}

fn main() -> ExitCode {
    match start() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("channel_save_load: {error}");
            ExitCode::FAILURE
        }
    }
}

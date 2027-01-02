//! Every writer of stored items is known, and says how it sees the actions that are not saved yet.
//!
//! An item action is shown to its player before it is written (channel memory save design 8.3). A
//! writer that does not know this takes an item away under such an action; the action is refused
//! then and its player loses up to five seconds of play. So a new writer is a decision, and this
//! table is where it is made: the test fails until the writer is here.
//!
//! The scan reads the statements in the sources and the functions of the migrations that contain
//! one, also through other functions. It does not see a table name that is put together at run
//! time, nor what a trigger writes.
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[allow(
    clippy::duplicate_mod,
    reason = "three source scans share one package list"
)]
#[path = "../../../../../tools/architecture-check/src/dispatch_packages.rs"]
mod dispatch_packages;

/// How a writer sees the unsaved actions of the Characters whose items it changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unsaved {
    /// Waits: a command of the player starts it, and `before_stored_items` runs before every
    /// such command.
    Command,
    /// Goes through the list as one entry, or waits as a command does.
    Listed,
    /// Waits: the server starts it (some of these also a command). These files of the transport
    /// ask the list first, through `server_item_write` or `commit_first`.
    Started(&'static [&'static str]),
    /// Changes nothing that a Character carries: the floor, a corpse, a House, an inbox, the
    /// market. For corpses see [`CORPSE_WRITERS`].
    Elsewhere,
    /// Refuses a Character with a session. A session ends only when all of it is saved.
    Offline,
    /// Waits: the pass of the server over all deadlines of a Channel. It gets the items of the
    /// unsaved actions and leaves the items of players alone while one of these is due.
    Deadlines,
}
use Unsaved::{Command, Deadlines, Elsewhere, Listed, Offline, Started};

/// The source file, its writing statements, the writing SQL functions it calls, and its answer.
#[rustfmt::skip]
const WRITERS: &[(&str, usize, usize, Unsaved)] = &[
    ("apps/admin_item_compensation.rs", 0, 1, Offline),
    ("apps/admin_item_confiscation_effect.rs", 0, 1, Offline),
    ("backpack_tree.rs", 1, 0, Command),
    ("bank.rs", 4, 0, Command),
    ("bazaar/items.rs", 2, 2, Elsewhere),
    ("character_atelier/custody.rs", 8, 0, Command),
    ("character_equipment.rs", 14, 0, Listed),
    ("character_inbox/reward_claim.rs", 0, 1, Elsewhere),
    ("character_inbox/reward_claim/mint.rs", 0, 1, Elsewhere),
    // Nested withdrawals and ground stow share the command's before_stored_items fence.
    ("character_stash.rs", 7, 0, Command),
    ("coin_exchange.rs", 10, 0, Started(&["coin_use.rs"])),
    ("consume_transform.rs", 10, 1, Command),
    ("consume_transform/cake.rs", 4, 0, Started(&["cake_event.rs"])),
    ("consume_transform_house.rs", 0, 1, Command),
    ("container_sort.rs", 1, 0, Listed),
    ("dawnport_departure.rs", 3, 1, Started(&["dawnport_departure.rs"])),
    ("depot_move.rs", 1, 0, Command),
    ("field_removal.rs", 4, 0, Elsewhere),
    ("house_disposition.rs", 0, 1, Elsewhere),
    ("house_furniture_destroy.rs", 0, 2, Elsewhere),
    ("house_interior.rs", 0, 3, Command),
    ("house_rent.rs", 0, 1, Elsewhere),
    ("house_wrap.rs", 0, 1, Command),
    ("item_craft.rs", 11, 0, Command),
    ("item_craft/carried_debit.rs", 3, 0, Command),
    ("item_craft/elemental_energy.rs", 2, 0, Command),
    ("item_craft/enchanting.rs", 5, 0, Command),
    ("item_craft/event_containers.rs", 1, 0, Command),
    ("item_craft/harvest.rs", 3, 0, Command),
    ("item_craft/marriage.rs", 4, 0, Command),
    ("item_craft/sculpture.rs", 1, 0, Command),
    ("item_craft/skinning.rs", 0, 1, Command),
    ("item_craft/soulpit.rs", 8, 0, Command),
    ("item_craft/soulpit/entry.rs", 3, 0, Command),
    ("item_decay_retire.rs", 5, 2, Elsewhere),
    ("item_decay_retire/world_reset_cause/death_contents.rs", 0, 1, Elsewhere),
    ("item_fee_burn.rs", 4, 0, Command),
    ("item_fee_burn/atelier.rs", 3, 0, Command),
    ("item_forge_live/actions.rs", 7, 0, Command),
    ("item_imbuement.rs", 2, 0, Started(&["imbuement_clock.rs"])),
    ("item_loop_move.rs", 10, 1, Listed),
    ("item_loop_move/altar_arrival.rs", 4, 0, Command),
    ("item_loop_move/dreamer_ring.rs", 2, 0, Command),
    ("item_loop_move/elemental_arrival.rs", 0, 1, Command),
    ("item_loop_move/elemental_arrival/contents.rs", 0, 1, Command),
    ("item_loop_move/floor_assembly.rs", 4, 0, Command),
    ("item_loop_move/floor_transform.rs", 3, 0, Command),
    ("item_loop_move/floor_transform/expiry.rs", 1, 0, Elsewhere),
    ("item_loop_move/ground_add.rs", 2, 0, Command),
    ("item_loop_move/seed_drop.rs", 3, 0, Command),
    ("item_mint.rs", 4, 0, Elsewhere),
    ("item_rotate.rs", 0, 1, Command),
    ("item_text.rs", 1, 0, Command),
    ("item_text/write_once.rs", 1, 0, Command),
    ("item_timed_runtime/repair.rs", 3, 0, Command),
    ("item_timed_state.rs", 9, 0, Started(&["timed_item_clock.rs"])),
    ("item_transfer.rs", 5, 0, Command),
    ("item_use.rs", 7, 0, Listed),
    ("item_use/carried_inventory.rs", 0, 1, Command),
    ("item_use/hireling_lamp.rs", 1, 1, Command),
    ("item_use/premium_scroll.rs", 0, 1, Elsewhere),
    ("mail.rs", 0, 1, Command),
    ("map_item_mint.rs", 2, 0, Elsewhere),
    ("market/settlement.rs", 0, 3, Elsewhere),
    ("native_map_items.rs", 2, 0, Elsewhere),
    ("npc_trade.rs", 4, 0, Command),
    ("npc_trade/hireling.rs", 2, 0, Command),
    ("npc_trade/shop_options.rs", 4, 0, Command),
    ("player_death_items.rs", 7, 0, Started(&["pvp_death.rs", "player_death_items.rs"])),
    ("player_trade/storage.rs", 3, 0, Command),
    ("quest_state/native_kills/outfit.rs", 2, 0, Started(&["quest_kills.rs"])),
    ("quest_world_callback.rs", 5, 0, Started(&["quest_callbacks.rs"])),
    ("quest_world_callback/floor_reward.rs", 2, 0, Elsewhere),
    ("quest_world_callback/portable_output.rs", 2, 0, Started(&["quest_callbacks.rs"])),
    ("quest_world_callback/reward_inputs.rs", 1, 0, Started(&["quest_callbacks.rs"])),
    ("raid_runner/feroxa_ground.rs", 0, 1, Elsewhere),
    ("reward_claim_mint.rs", 2, 0, Command),
    ("reward_claim_mint/backpack_outputs.rs", 1, 0, Command),
    ("reward_claim_mint/belt.rs", 1, 0, Command),
    ("reward_claim_mint/boss_reward/delivery.rs", 3, 0, Command),
    ("reward_claim_mint/charges.rs", 1, 0, Command),
    ("reward_claim_mint/contents.rs", 3, 0, Command),
    ("reward_claim_mint/quest_corpse.rs", 1, 0, Command),
    ("server_save_sweep.rs", 0, 1, Elsewhere),
    ("spell_item_temporal.rs", 12, 1, Deadlines),
    ("spell_item_transaction.rs", 14, 0, Started(&["attack/ranged/commit.rs", "composed_admission/spells.rs"])),
    ("starter_grant.rs", 4, 0, Started(&["tutorial_movement.rs"])),
    ("starter_grant/newhaven.rs", 4, 0, Started(&["tutorial_movement.rs"])),
    ("task_board/custody.rs", 0, 1, Command),
    ("torch_lifecycle.rs", 0, 2, Deadlines),
    ("torch_lifecycle/queued.rs", 0, 1, Listed),
    ("tutorial_viola.rs", 5, 0, Command),
    ("worn_item_exchange.rs", 0, 1, Started(&["quest_callbacks/worn_exchange.rs"])),
];

/// The writers that take something out of a corpse, or a corpse with what is in it, and the files
/// of the transport that start them. Players loot corpses from one copy in memory, so each of these
/// files takes `corpse_write` first: it waits for the save of loot or refuses, and drops the copy.
/// Without a file: why the copies need nothing.
#[rustfmt::skip]
const CORPSE_WRITERS: &[(&str, &[&str], &str)] = &[
    ("arena_match/pit_reset.rs", &["arena_match/pit_reset.rs"], ""),
    ("item_craft/skinning.rs", &["item_craft/skinning.rs"], ""),
    ("item_decay_retire.rs", &["corpse_decay.rs"], "World reset and Instance end run after the last session"),
    ("item_loop_move.rs", &["loop_move/item_movement.rs", "loop_move/movement_support.rs", "quick_loot.rs", "item_ref_admission.rs"], ""),
    ("item_loop_move/altar_arrival.rs", &["loop_move/item_movement.rs"], ""),
    ("item_loop_move/elemental_arrival.rs", &["loop_move/item_movement.rs"], ""),
    ("item_loop_move/elemental_arrival/contents.rs", &["loop_move/item_movement.rs"], ""),
    ("item_mint.rs", &[], "a new corpse"),
    ("item_transfer.rs", &["item_ref_admission.rs"], "from memory it is an entry of the list"),
    ("player_death_items.rs", &[], "a new corpse of a player, which is never looted from memory"),
    ("quest_world_callback.rs", &["quest_callbacks/definition_target.rs"], ""),
    ("raid_runner/feroxa_ground.rs", &["raid_live_world/feroxa_map.rs"], ""),
    ("reward_claim_mint/quest_corpse.rs", &["cosmetic_item_use.rs", "quest_tool_use.rs"], ""),
    ("server_save_sweep.rs", &["server_save_countdown.rs"], ""),
    ("spell_item_temporal.rs", &[], "an item with a set end is not looted from memory"),
    ("spell_item_transaction.rs", &["actor_spell/native_combat_cast.rs"], ""),
];

const TABLES: &[&str] = &[
    "game_character_equipment_slots",
    "game_item_character_depot_locations",
    "game_item_character_inbox_locations",
    "game_item_container_entries",
    "game_item_corpse_container_entries",
    "game_item_ground_locations",
    "game_item_instances",
    "game_item_nested_entries",
    "game_item_timed_states",
];

/// From [`gameplay`].
const APP: &str = "../../apps/game-server";

fn gameplay() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// Lower case, with one space for every run of white space. A statement may go on over lines.
fn compact(source: &str) -> String {
    source
        .replace("\\\n", "\n")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// The name at the start of `text`, without its schema.
fn name(text: &str) -> &str {
    let text = text.strip_prefix("public.").unwrap_or(text);
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .next()
        .unwrap_or_default()
}

/// The statements in `code` that write one of `tables`.
fn writing_statements(code: &str, tables: &[&str]) -> usize {
    ["insert into ", "update ", "delete from "]
        .into_iter()
        .flat_map(|verb| {
            code.match_indices(verb)
                .map(move |(at, _)| (at, at + verb.len()))
        })
        .filter(|(at, after)| {
            let whole = *at == 0 || !is_word(code.as_bytes()[at - 1]);
            let target = &code[*after..];
            let target = target.strip_prefix("only ").unwrap_or(target);
            whole && tables.contains(&name(target))
        })
        .count()
}

/// Every name that is followed by an opening bracket.
fn called(code: &str) -> BTreeSet<&str> {
    code.match_indices('(')
        .filter_map(|(at, _)| {
            let before = code[..at].strip_suffix(' ').unwrap_or(&code[..at]);
            let start = before
                .bytes()
                .rposition(|byte| !is_word(byte))
                .map_or(0, |last| last + 1);
            before.get(start..).filter(|name| !name.is_empty())
        })
        .collect()
}

/// The functions of the migrations that write one of `tables`, also through each other.
fn writing_functions<'a>(migrations: &'a [String], tables: &[&str]) -> BTreeSet<&'a str> {
    let mut bodies = BTreeMap::new();
    let mut triggers = BTreeSet::new();
    for text in migrations {
        for call in ["execute function ", "execute procedure "] {
            triggers.extend(
                text.match_indices(call)
                    .map(|(at, _)| name(&text[at + call.len()..])),
            );
        }
        let mut rest = text.as_str();
        while let Some(at) = ["create function ", "create or replace function "]
            .into_iter()
            .filter_map(|head| rest.find(head).map(|at| at + head.len()))
            .min()
        {
            rest = &rest[at..];
            let function = name(rest);
            let Some(body) = rest.find(" as $").map(|at| &rest[at + 4..]) else {
                continue;
            };
            let Some(tag) = body[1..].find('$').map(|end| &body[..end + 2]) else {
                continue;
            };
            let body = &body[tag.len()..];
            let Some(end) = body.find(tag) else {
                continue;
            };
            bodies.insert(function, &body[..end]);
            rest = &body[end + tag.len()..];
        }
    }
    let mut writers: BTreeSet<&str> = bodies
        .iter()
        .filter(|(_, body)| writing_statements(body, tables) > 0)
        .map(|(function, _)| *function)
        .collect();
    let calls: BTreeMap<_, _> = bodies
        .iter()
        .map(|(function, body)| (*function, called(body)))
        .collect();
    loop {
        let more: Vec<_> = calls
            .iter()
            .filter(|(function, calls)| {
                !writers.contains(*function)
                    && calls
                        .iter()
                        .any(|call| writers.contains(call) && !triggers.contains(call))
            })
            .map(|(function, _)| *function)
            .collect();
        if more.is_empty() {
            break;
        }
        writers.extend(more);
    }
    writers.retain(|function| !triggers.contains(function));
    writers
}

/// The source without its modules of tests, wherever they stand.
fn product(source: &str) -> String {
    let mut product = String::with_capacity(source.len());
    let mut rest = source;
    while let Some((at, _)) = rest.match_indices("\n#[cfg(").find(|(at, _)| {
        let mut lines = rest[at + 1..].lines();
        lines.next().is_some_and(|line| line.contains("test"))
            && lines
                .find(|line| !line.starts_with("#["))
                .is_some_and(|line| line.contains("mod ") && line.ends_with('{'))
    }) {
        product.push_str(&rest[..at]);
        rest = rest[at..]
            .find("\n}")
            .map_or("", |end| &rest[at + end + 2..]);
    }
    product + rest
}

/// The product sources below `root`, each with its path from there.
fn sources(root: &Path) -> std::io::Result<Vec<(String, String)>> {
    let mut found = Vec::new();
    let mut open = vec![root.to_path_buf()];
    while let Some(directory) = open.pop() {
        for entry in std::fs::read_dir(directory)? {
            let path = entry?.path();
            let short = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            if ["test", "fixture", "qualification"]
                .iter()
                .any(|word| short.contains(word))
            {
                continue;
            }
            if path.is_dir() {
                open.push(path);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let source = std::fs::read_to_string(&path)?;
                found.push((short, compact(&product(&source))));
            }
        }
    }
    Ok(found)
}

/// The product sources of the transport, each with its path in its package. A module may have a
/// part in more than one package: the parts are one source.
fn transport_sources() -> std::io::Result<BTreeMap<String, String>> {
    let mut found = BTreeMap::<String, String>::new();
    for root in dispatch_packages::transport_roots(&gameplay())? {
        for (path, code) in sources(&root)? {
            let path = path.strip_prefix("gameplay_transport/").unwrap_or(&path);
            found.entry(path.to_owned()).or_default().push_str(&code);
        }
    }
    Ok(found)
}

/// The migrations in the order in which they run.
fn migrations() -> std::io::Result<Vec<String>> {
    let mut files = std::fs::read_dir(gameplay().join(APP).join("migrations"))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>()?;
    // A later migration replaces the function of an earlier one.
    files.sort();
    files
        .iter()
        .filter(|path| path.extension().is_some_and(|extension| extension == "sql"))
        .map(|path| std::fs::read_to_string(path).map(|text| compact(&text)))
        .collect()
}

#[test]
fn every_writer_of_items_says_how_it_sees_unsaved_actions() -> std::io::Result<()> {
    let app = gameplay().join(APP);
    let migrations = migrations()?;
    let functions = writing_functions(&migrations, TABLES);
    assert!(
        functions.contains("game_torch_drain") && functions.contains("game_mail_posting_apply"),
        "the scan reads the migrations"
    );
    let mut found = BTreeSet::new();
    for (files, prefix) in [
        (sources(&gameplay().join("durability/src/durability"))?, ""),
        (transport_sources()?.into_iter().collect(), "dispatch/"),
        (sources(&app.join("src"))?, "apps/"),
    ] {
        for (path, code) in files {
            let statements = writing_statements(&code, TABLES);
            let calls = called(&code)
                .into_iter()
                .filter(|call| functions.contains(call))
                .count();
            if statements + calls > 0 {
                found.insert((format!("{prefix}{path}"), statements, calls));
            }
        }
    }
    let known: BTreeSet<_> = WRITERS
        .iter()
        .map(|(path, statements, calls, _)| ((*path).to_owned(), *statements, *calls))
        .collect();
    assert_eq!(
        found.difference(&known).collect::<Vec<_>>(),
        Vec::<&(String, usize, usize)>::new(),
        "a new or changed writer of items: decide how it sees unsaved actions, then enter it"
    );
    assert_eq!(
        known.difference(&found).collect::<Vec<_>>(),
        Vec::<&(String, usize, usize)>::new(),
        "these entries are out of date"
    );
    Ok(())
}

/// A writer that the server starts asks the list, and none arms the copies of the steps alone.
#[test]
fn every_writer_that_the_server_starts_asks_the_list() -> std::io::Result<()> {
    let sources = transport_sources()?;
    for (writer, _, _, answer) in WRITERS {
        let Started(files) = answer else { continue };
        for file in *files {
            assert!(
                sources.get(*file).is_some_and(|code| {
                    code.contains("server_item_write(") || code.contains(".commit_first(")
                }),
                "{file} starts {writer} and does not ask the list"
            );
        }
    }
    let alone: BTreeSet<&str> = sources
        .iter()
        .filter(|(_, code)| {
            code.split("writing(").skip(1).any(|call| {
                let call = call.split(';').next().unwrap_or(call);
                call.contains("part::worn") || call.contains("part::all")
            })
        })
        .map(|(path, _)| path.as_str())
        .collect();
    assert_eq!(
        alone,
        BTreeSet::from([
            // The trade package takes it beside its `commit_first` of both traders.
            "player_trade.rs",
            // Beside its `commit_first`.
            "pvp_death.rs",
            // A hit spends worn charges only, and harm between players is commit-first.
            "pvp_live.rs",
        ]),
        "a server writer of carried items takes `server_item_write`"
    );
    Ok(())
}

/// Every durable end of a session, and every move of one out of the list of its Channel, without
/// spaces: the file and the calls.
const ENDS: &[(&str, &[&str])] = &[
    (
        "composed_admission/grace_expiry.rs",
        &[
            ".release_expired_loss(session,",
            ".release_expired_loss_if_out_of_combat(session,",
        ],
    ),
    (
        "composed_admission/release.rs",
        &[
            ".release_abandoned_session(session,",
            ".release_capability_mismatch(session,",
            ".release_logout_session(session,",
            ".release_staff_lost_session(session,",
        ],
    ),
    (
        "house_transfer.rs",
        &[".commit_house_transfer(self.character,"],
    ),
    (
        "native_activity.rs",
        &[
            ".enter(self.character,",
            ".enter_boss_room_with_premium(self.character,",
            ".enter_soulpit(self.character,",
        ],
    ),
];

/// What a player was shown is saved before the lease of the session ends, so the next session of
/// the Character never begins behind it. The guard is kept until the end is durable.
#[test]
fn every_end_of_a_session_saves_its_list_first() -> std::io::Result<()> {
    let sources: Vec<_> = transport_sources()?
        .into_iter()
        .map(|(path, code)| (path, code.replace(' ', "")))
        .collect();
    let calls: Vec<_> = ENDS.iter().flat_map(|(_, calls)| *calls).collect();
    for (path, code) in &sources {
        let known = ENDS.iter().find(|(file, _)| file == path);
        for call in &calls {
            assert_eq!(
                code.contains(*call),
                known.is_some_and(|(_, own)| own.contains(call)),
                "{path} and {call}: an end of a session calls `leave_list` first"
            );
        }
        let Some((_, calls)) = known else { continue };
        let before = calls.iter().filter_map(|call| code.find(call)).min();
        assert!(
            code.find(".leave_list(")
                .is_some_and(|left| before.is_some_and(|end| left < end)),
            "{path} ends a session before its list is saved"
        );
        assert!(
            code.rfind("leaving.released()") > before,
            "{path} does not keep the list closed until the end is durable"
        );
    }
    assert!(
        ENDS.iter()
            .all(|(file, _)| sources.iter().any(|(path, _)| path == file)),
        "these entries are out of date"
    );
    Ok(())
}

/// A writer of the contents of corpses, by its own statement or through a function of the database,
/// is in [`CORPSE_WRITERS`], and whoever starts one takes the guard of the copies.
#[test]
fn every_writer_of_corpses_drops_the_copies_that_players_loot() -> std::io::Result<()> {
    let known: BTreeSet<_> = CORPSE_WRITERS.iter().map(|(path, ..)| *path).collect();
    let migrations = migrations()?;
    let corpses = ["game_item_corpse_container_entries"];
    let functions = writing_functions(&migrations, &corpses);
    assert!(functions.contains("game_server_save_retire_tree"));
    for (path, code) in sources(&gameplay().join("durability/src/durability"))? {
        let writes = writing_statements(&code, &corpses) > 0
            || called(&code).iter().any(|call| functions.contains(call));
        assert!(
            !writes || known.contains(path.as_str()),
            "{path} writes corpses: decide how it sees unsaved loot, then enter it"
        );
    }
    let transport = transport_sources()?;
    for (writer, files, reason) in CORPSE_WRITERS {
        assert!(!files.is_empty() || !reason.is_empty(), "{writer}");
        for file in *files {
            assert!(
                transport.get(*file).is_some_and(|code| {
                    code.contains("corpse_write(corpses::")
                        || code.contains("corpse_write_when_saved(corpses::")
                }),
                "{file} starts {writer} and does not drop the copies"
            );
        }
    }
    Ok(())
}

#[test]
fn the_scan_finds_writers_directly_and_through_functions() {
    let migrations = [
        compact(
            "CREATE FUNCTION a(x int) RETURNS void LANGUAGE plpgsql AS $body$ BEGIN
             UPDATE public.game_item_instances SET quantity = 1; END $body$;
             CREATE FUNCTION b() RETURNS void AS $$ SELECT a (1) $$;
             CREATE FUNCTION c() RETURNS void AS $$ SELECT 1 $$;",
        ),
        compact(
            "CREATE FUNCTION t() RETURNS trigger AS $$ DELETE FROM game_item_instances $$;
             CREATE TRIGGER t1 BEFORE INSERT ON y EXECUTE FUNCTION t();
             CREATE FUNCTION d() RETURNS void AS $$ SELECT t() $$;",
        ),
    ];
    assert_eq!(
        writing_functions(&migrations, TABLES),
        BTreeSet::from(["a", "b"])
    );
    assert_eq!(
        writing_statements(
            "select 1 from game_item_instances for update of game_item_instances",
            TABLES
        ),
        0
    );
    assert_eq!(
        writing_statements(
            "insert into game_item_instances(x); update only game_item_instances_old",
            TABLES
        ),
        1
    );
}

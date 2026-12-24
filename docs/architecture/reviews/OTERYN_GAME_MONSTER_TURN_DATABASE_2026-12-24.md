# What a monster or raid turn reads from and writes to PostgreSQL

Status: working list for the lane "monsters and raids never touch the database during play".
Line numbers name the code before the lane (`b9ed2aa04`). `GT` is
`crates/gameplay/dispatch/src/gameplay_transport`, `D` is
`crates/gameplay/durability/src/durability`, `MAP` is
`crates/gameplay/world/src/movement/monster_map.rs`.

"Pass" is a semantic pass on the single write connection. "Guards" are the channel runtime lock, the
spell-state lock and the attack lock.

## 1. The ordinary turn (`GT/monster_profile_cycle.rs:404-977`)

One pass per turn, opened with all three guards held, for up to 32 thinks.

| # | Statement (function) | Table or lock | R/W | Why the turn needs it | What changes it |
|---|---|---|---|---|---|
| 1 | `begin_spell_owner_transaction`, `assert_spell_item_scope_in_transaction` | recovery fence, admission relations, runtime scope assignment, ground advisory lock 33 | lock | authority for the reads below | a new node generation; never a monster |
| 2 | `read_reference_parties` (twice) | `game_party_members`, `game_parties`, session journal; one lookup per player | R | lowest party level for reference damage | join, leave, presence |
| 3 | `room_taints::read_in_transaction` | handoff participants, sessions, `game_character_quest_tracks` | R | Rotten Blood wave size | a boss kill, an admission |
| 4 | `MAP::ground_scope_empty`, `prefetch_empty_tiles`, `read_items` | `game_item_ground_locations`, `game_item_instances` and their receipts | R | blocked tiles, fields, items to push | any drop, pickup, corpse, field, decay |
| 5 | `MAP::creature_field_candidates` | the same two tables | R | which creatures stand in a field | the same |
| 6 | `qualified_creature_source_tile_in_transaction` | `game_native_map_item_receipts` | R | proof that a placed door or container was initialised | room start, once |
| 7 | `check_scope_transaction` through `validate_transaction` | transaction id | R | the transaction is still the same | a lost connection |
| 8 | `MAP::source_observed_seconds` | `clock_timestamp()` | R | source `os.time()` | the clock |
| 9 | `current_soul_war_taints` | sessions, `game_character_quest_tracks` | R | Soul War boss mechanics | a boss kill, an expiry |
| 10 | `current_rotten_blood_taints` | the same and the party | R | Rotten Blood boss mechanics | a boss kill, a party change |
| 11 | `current_bak_preparation` | `game_rotten_bak_phase_preparations` | R | Bakragore phase | the first think, once |
| 12 | `read_world_party_views_for_death_in_transaction` | party tables | R | herald periodic kill credit | join, leave |
| 13 | `SourceCreatureGroundTile::read_in_transaction` | the tile of row 4 | R | Dead Aspect floor step | the same |
| 14 | `prepare_monster_push`, `push_monster_ground_items_in_transaction`, `commit_prepared_monster_push` | ground rows, `game_monster_item_push_receipts` | W | a strong monster shoves items aside | the monster |
| 15 | `capture_bak_first_think_in_transaction` | Bakragore preparation | W | fixes the source phase before the first think | the monster, once |
| 16 | `MegalomaniaFloodCleanup::execute_in_transaction` | ground rows, creature ground receipts | W | removes the remains when the flood starts | the boss |

Rows 1 to 13 never change a player. They were read again on every turn only because the turn had no
memory of them.

## 2. Beside the turn

| Caller | Statement | R/W | When |
|---|---|---|---|
| `GT/monster_ai_cycle.rs` before the turn | `read_native_health_names` | R, 1 pass | only when a creature's health name is unknown |
| the same | `drain_bak_first_think_claims`, retained Soul War uses, cloak blood, uncredited herald and corpse, herald floor and fire field, selected source step, W01 item expiry, detached Malice and Rotten deaths, primal source work | R/W, passes | each has a memory gate; none runs without retained work |
| the same | `drain_arena_matches` (`resume_arena_projections`) | R, 1 pass | every think interval, also with no arena |
| the same, after the swings | `save_trained_levels` | W | a monster hit trained a player's skill |
| `GT/monster_profile_cycle/source_items.rs` | `commit_creature_source_items` | W, 1 pass per cast | a monster creates or removes a field; guards were held |
| `GT/creature_field.rs:198` | `publish_condition_sources` | R | a field puts a condition on a player |
| `GT/source_death*` | the kill settlement | W | after the turn, outside the guards; exactly once by its receipt |

## 3. Raids

| Caller | Statement | R/W | When |
|---|---|---|---|
| `D/raid_schedule/scheduler.rs`, `check_raid_schedules` | schedule state, `game_raid_firings` | R/W, 1 pass | every 60 s, every 1 s while activity is retained |
| `GT/raid_live.rs`, `page_raid_firings` | `game_raid_firings` | R, 1 pass | every 1 s in every channel, also with no raid |
| the same, `drive_raid_firing_with_clock` | firing receipts | R/W, several passes | while a firing is live |
| `GT/raid_live_world.rs:67,110`, `raid_live_world/{cake,feroxa_map,feroxa_spectators}.rs` | map reads for placement | R | one per cue |
| `GT/soul_war_world_raid.rs:110` | map reads for the claustrophobic cue | R | one per cue |

## 4. What is not in the database at all

Position, HP, target, path, cooldowns, voices, respawn timers and summons of ordinary monsters are
memory only. After a restart monsters spawn again.

## 5. Rules for the turn

1. The turn is computed and applied from memory: no connection, no transaction, no semantic pass and
   no wait for the database while a guard is held.
2. Rows 2, 4 to 9 come from `MonsterTurnFacts` (`D/monster_turn_facts.rs`), one copy per channel. It
   is read outside every guard on the secondary connections, not on the write connection. A copy of
   another owner, scope generation or content is refused; a changed ground epoch, a changed set of
   players or an age of one second asks for a new one. A refresh beside the turns reads it every
   100 ms at most; a turn on its own reads it first. After a failed read the turn uses the copy it
   has, or the database without one: monsters never stand still for a lost read.
3. A fact the copy lacks stops that part of the turn before it changed anything. It is read for the
   next turn. A rule that needs its own rows puts the turns of the next second on the database.
4. Facts only steer the turn. A write never trusts them: its own transaction reads the rows it
   changes again under their lock, and refuses when they moved.
5. Item pushes and creature fields that a turn decided (row 14, `commit_creature_source_items`) are
   written after the turn, by the same exactly-once writers and receipts, without a guard.
6. Kill credit, corpses and loot keep their queue and their exactly-once settlement. The corpse and
   each of its items has one `ItemInstanceId` and one mint receipt; an item can only be minted into a
   corpse that is saved, and a pickup moves that same row. Memory never owns an item.

The switch is `OTERYN_MONSTER_TURN_MEMORY`. It is on by default; exactly `0` returns monster turns,
NPC steps, raid waves and raid waiting to the database. Three changes only removed a needless pass
and have no switch: the raid firing read on the write connection, the guarded pass of a raid
announcement, and the one-second arena read when no arena is retained.

## 6. Raids now

The firings are read on a secondary connection. A firing whose due steps are all acknowledged waits
in memory until its next announcement, wave or end; a death in the channel or ten seconds end the
wait. A refused firing pauses 100 ms, doubling to 5 s (400 ms for raids with their own timers).
Announcements, waves and source cues are proven pending with no guard, applied from memory, and
acknowledged by the same durable step as before. The step stays durable because a restart must not
announce, spawn or finish a raid twice.

## 7. What still waits for the database

None of these is reached by an ordinary monster's turn.

| Place | Why it stays |
|---|---|
| Turn of a pinned quest room; living herald; Bakragore's first think; Megalomania's flood (`GT/monster_profile_cycle.rs`) | the turn itself fixes a durable quest phase, kill credit or removal; the old transaction keeps both sides together |
| Rules that need their own rows (`MAP::database`, `scope_transaction`): Rotten Blood taints, Rotten area players, Bakragore preparation, the Dead Aspect floor step | only their quest rooms and bosses ask; the turn is refused once, then runs on the database for up to a second |
| NPC step with the switch off or without a copy (`GT/npc_actor/current_map.rs`) | the fallback; the ordinary step makes no pass |
| Spell lane of a memory wave, cue or push (`optional_spell_lane_permit`) | not a pass, but it waits for an item writer of the channel; it keeps one order between placement and item writes |
| Ground of more than 65,536 rows in one channel | too large for a copy; the database turn runs, a copy is tried again after 60 s |
| First copy of a channel, and a fact the copy lacks | the turn needs its first facts; no guard is held |
| `read_native_health_names` (`GT/monster_ai_cycle.rs`) | only while a creature whose health name is unknown lives |
| Push and field writes after the turn (`GT/monster_profile_cycle/memory_turn.rs`) | the items are durable; only when a monster pushed or cast |
| `save_trained_levels` (`GT/attack/skill_training.rs`) | the player's skill; belongs to the background save |
| Kill settlement, uncredited herald and corpse (`GT/source_death*`) | what a player keeps; exactly once |
| Quest and boss callbacks: primal, Soul War, Megalomania, taints, Grizzly, Rotten area, spell timers | durable quest or boss phase; each runs only with retained work |
| Raid claim, step, acknowledgement, deaths, end (`D/raid_runner/`) | exactly-once markers; one short pass each, no guard |
| Raid wave or cue whose area does not fit a copy | falls back to the old transaction |
| Cake extraction, Feroxa map and spectators, Pale Count lair (`GT/raid_live_world/`) | the event state is durable and shared by the channels |
| `check_raid_schedules` once a minute, `publish_raid_activity` | the draw changes the durable chance and check slot of the World, which all channels share under one lock; background pass, no guard |
| Item and world sweeps (`GT/source_item_cycle.rs`) | item deadlines and map items; not part of a turn |
| NPC town crier text (`GT/npc_voice.rs`) | the announcement board; only when that NPC speaks |

## 8. Not done

Target ranking still runs on the channel's own task. Moving it to workers would change the order of
the random draws, so it needs its own change and a measurement. Far monsters cost no turn: only
creatures a player can see are admitted, and an arrival wakes the rest.

## 9. World polls that take no write pass while nothing is due

`apps/game-server/src/node/raid_scheduler.rs` asked for a write pass three times a second in every
Channel. Each poll now reads first on a read connection, without a lock, and takes the write pass only
when that read finds something to write. What the Channel shows is put into its memory again on every
tick, so a blocked place or an escorted NPC is still served each second. A read that fails proves
nothing: the poll runs. `OTERYN_WORLD_POLLS_READ_FIRST` is on by default; exactly `0` polls each tick.

| Poll | Can become due through | How the Channel notices |
|---|---|---|
| `poll_bank_robbery` | the hour of the boot clock; the first poll of an epoch; a claim by another Channel | the next hour is computed; the rest by the look every 10 s |
| | the kill of the robber, the returned bag, a new epoch (they only end what is shown) | the look every 10 s |
| `poll_world_creature_cycle` | the next wave and the end of the cycle | computed |
| | a horse brought back in this Channel | the cursor in memory, on the next tick |
| | a paid horse rental in any Channel, a return in another Channel, a new epoch, a retiring World | the look every 10 s |
| `project_world_change_counters` | kills, quests, item burns, extinguished fires, shared objects, the escort, the timed objects, the ordered use, the reset, in any Channel, process or by staff | the versions of those rows are read every second |
| | the deadline of a counter or a timed object | counted in the same read |
| | a spectator in an open personal gate | the positions in memory; it takes the pass every second, as before |
| | anything else | the pass runs at least every 10 s |

A staff command has no path of its own to these rows; an edit by hand is a row change like any other.
Without read connections (`read_connections = 0`) the look itself runs on the write connection.

## 10. To measure on a full World: the Ground scan of the facts copy

`read_ground_cells` (`D/monster_turn_facts.rs`) groups every Ground row of the scope. While monsters or
players are due it runs once a second, and after each Ground change at most every 100 ms. It reads up to
65,536 rows, so a busy Channel can ask for ten full scans a second. It holds no guard and only its own
read connection; the cost is database CPU, and an older copy for the turns when it is slow.

Not measured yet. On a World with all Channels up, one Channel near 65,536 Ground rows and players
who kill and drop there, measure:

| What | Where |
|---|---|
| Time and calls per second of the scan, mean and p95 | PostgreSQL: `log_min_duration_statement` or `pg_stat_statements` for the query on `game_item_ground_locations` |
| Whether its connections run short | the log event `db_tx` with `slow=true`: `ms` there is only the BEGIN of a transaction, not the scan |
| Whether the game feels it | the metric `channel_source_tick_ms` (primary Channel only; the monster turns run in that tick), compared with `OTERYN_MONSTER_TURN_MEMORY=0` |
| Casts and copies lost to it | the log event `monster_field_casts_dropped`, field `count` |

No existing log field times the scan itself, so the first row needs the database's own log. The scan
needs a change (per-area reads, or a version per Ground tile) when its mean time is above 50 ms, half
of the shortest interval, or when all Channels together keep more than one database core busy.

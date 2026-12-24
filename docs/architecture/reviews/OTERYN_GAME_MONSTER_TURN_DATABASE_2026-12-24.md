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
2. Rows 2 to 13 come from `MonsterTurnFacts`. The facts are read outside every guard, on the reader
   pool and not on the write connection. A change of the ground epoch, of the runtime scope
   generation or of the players present makes them stale; a stale turn is dropped before it changed
   anything, the facts are read, and the same turn runs.
3. Facts only steer the turn. A write never trusts them: its own transaction reads the rows it
   changes again under their lock, and refuses when they moved.
4. Rows 14 to 16 are written after the turn, by the same exactly-once writers and receipts, without a
   guard. The turn stops at the point of the write and continues after it.
5. Nothing due: return before the connection is asked for.

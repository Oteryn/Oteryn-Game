# Lane e, packet 3. Tip cf7d36b5ad40267899ec43da6c5aa97043e042b2, parent aaee491e
Nothing was compiled, linted or tested; no PostgreSQL ran. Formatting and `git diff --check` are clean. No refused command.
Commits: A f98da10d1cf9f1967ddd97f7eff43b3067712a90 (checks, uses, dice, missing keys); B 1337300cf21567ec3d5aad891ee606d48d13bb87 (boss retry times); C cf7d36b5ad40267899ec43da6c5aa97043e042b2 **DURABILITY CHANGE, needs its own review** (migration 5317 only; 5318-5320 are free).
## Done (GT/quest_callbacks, Q/quest_scripts.rs; fields and recipes in FORMAT.md section 5)
1. Worn exchange: D/worn_item_exchange.rs, M/5317, worn_exchange.rs, action `exchange_worn`. Same ItemInstanceId, one receipt per (session, command), one audit event; a repeat finds the receipt. Random drop: `worn.every_ms` + `roll` + `drop_worn` (the existing player drop). Boots: `on.use` + `exchange_worn` + `on.exchanged`.
   Deviation: the settle path is `server_item_write(RefuseAny)` (asks for the save, tries again each second, 30 tries), not the waiting path of item commands: this runs in the Channel owner cycle, where a wait would stop the monsters.
2. Missing key: one line per key, no refusal: `event=quest_script_key_missing file= script= key=` (script_players.rs, report_missing_rows).
3. `wearing` of killers is read when the creature dies.
4. `target_inside` (bone flute), `creature_health`, `heal_creatures`, `remove_target`, `feign_death`, creature steps without names; Cults stones with `credit.dice` (one transaction), vortexes, simulated death.
5. Lantern (`on.reward`, `carries`, `inside`) and refused lever (`face`, `say`, `say_at`): engine done, rows needed.
6. Bigfoot (c): no new Rust. `chance_band` + `item_reward` + `item_reward_per_use: true` already grants in the commit-first quest transaction with receipt. Answer to lane f: without `item_reward_per_use` the grindstone pays once ever.
## Ledger keys (table game_character_boss_cooldowns, action `cooldown`, 72000 s)
oteryn:boss.lloyd / oteryn:creature.lloyd; oteryn:boss.essence_of_malice / oteryn:creature.essence_of_malice; oteryn:boss.the_source_of_corruption / oteryn:creature.the_source_of_corruption. Rows: `on.death` + killers all, or the lever callback + `area`; gate with `boss_ready`.
## Rows needed from Content
Amulet (credit, exchange, drop), boots, flute, 216 stone rows, vortexes, ice death, power sources, lantern, spores (lane f's rows), grindstone, three warzone chests, the cooldown rows above. Item 25297 is `materializable: false` in its definition: check that before use. 60 callback keys named by the packet-2 rows were still absent then.
## NOT done
- Map swap: the donor loads two otbm files for 15 s; there is no such loader. Small differences can be `transform`/`place`/`remove` steps if Content lists the tiles.
- Fake relogin window of the ice death (no protocol message). Clearing the Thorn Knight death tile (cosmetic). Boots have no duration in the donor items.xml, so 22774 never turns back.
- Warzone chests: the donor's own text for 5 free slots and 100 oz (the normal capacity refusal answers); bands stop at 100, so Gnomevil's 1/25 house with 1/30 items is only approximate.
## Patch request (lane d): dragon egg takes the damage meant for its owner; needs the damage path.
## Registries: item_writer_contract_tests.rs and the site list in item_mint_audit.rs are updated. Check on the PC: eprintln baseline, holder_fifo, worker TSV, new operator events (quest_script_exchange_*, _items_lost, _debt_lost).
## Riskiest
1. M/5317 patches three item guards by text (as 4153 does); the function has never run.
2. `drop_worn` runs the full item move in the owner cycle, with its retry budget. It can hold that cycle while the database is slow.
3. An exchange is lost after about 30 failed tries (a long outage or never-ending unsaved play): the row must count on past 10. A plain use of worn boots must reach use_item_script before another owner takes it.
## Tests written, not run: quest_scripts_tests.rs, scripts_tests.rs, postgres_tests/worn_item_exchange.rs (unsaved gear, exchange, lost COMMIT answer, repeat). No test for drop_worn, every_ms timing or on.exchanged at run time.

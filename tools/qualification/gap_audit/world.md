# World audit

OK 35 · PARTIAL 5 · DIFFERENT 11 · MISSING 4 · UNSURE 40

Static comparison against Crystal Server 201189f871d23597b82caf88fd611454a2ddefb8 using data-crystal and config.lua.dist. Counts cover the listed cases only. OK is scoped to the stated result, including server decisions and numeric rules. NONE means no exact client_phases assertion identified. UNSURE rows in the TSV are open questions, excluded from confirmed gaps. Individual quest scripts, content placements and final rendering were not exhaustively verified.

## Gaps by cause

### Depot storage

- SERVER `crates/gameplay/durability/src/durability/character_depot.rs:72` — Open the same box in another town. Box contents are filtered by town. Items left elsewhere disappear from this view.
- SERVER `crates/gameplay/durability/src/durability/character_depot.rs:40` — Open boxes 18 through 20. Box requests end at 17.
- SERVER `crates/gameplay/durability/src/durability/depot_move.rs:45` — Fill premium depot to the configured 10000 entries. The limit is 15000.

### Terrain movement

- SERVER `crates/gameplay/world/src/map/floor.rs:468` — Climb height 3 cardinally with clear overhead outside z8. Bundle steps have no height test. An unflagged ledge cannot take the player up.
- SERVER `crates/gameplay/world/src/map/floor.rs:469` — Descend over empty space to height 3 outside z7. Bundle rejects the absent next cell before checking below.

### Teleport destination

- SERVER `crates/gameplay/world/src/map/floor.rs:578` — Walk onto a noncyclic chain of teleporters. Ordinary bundle movement stops at the first destination. Dropped items have a separate loop.
- SERVER `crates/gameplay/world/src/map/floor.rs:578` — Teleport onto an existing solid destination. Player stays on the portal when the landing fails the walkability check.
- SERVER `crates/gameplay/world/src/map/floor.rs:578` — Take a portal into protection while PZ locked. The landing filter holds the player at the entrance. The donor portal moves directly.

### House spell editor

- SERVER `crates/gameplay/durability/src/durability/house_spell_acl.rs:330` — Save * to invite everyone by house spell. The spell rejects the entire list.
- SERVER `crates/gameplay/housing/src/house_spell_acl.rs:78` — Invite @guild through the house spell. The spell parser rejects @ entries. Separate management code has guild support.
- SERVER `crates/gameplay/housing/src/house_spell_acl.rs:78` — Invite a rank within a guild by spell. The spell cannot save the rank selector.

### Swamp digging

- SERVER `crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/terrain.rs:658` — Shovel swamp 17950 for dead snake 42%, small diamond 37%, leech 21%. No matching swamp reward branch or binding found. Unmatched targets return NothingToUse.
- SERVER `crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/terrain.rs:658` — See the named swamp find and green rings with a seven day cooldown. No swamp result or weekly timer found.

### Tile visibility

- SERVER `crates/gameplay/world/src/map/view.rs:389` — See ground, top items, visible creatures then down items within ten slots. Map cut retains bottom plus last nine entries independently of creatures. Crowded stacks can show a different selection.

### Door feedback

- SERVER `crates/gameplay/world/src/map/door.rs:489` — Below action ID minus 1000 see Only the worthy may pass. Failed level check returns generic Locked.
- SERVER `crates/gameplay/world/src/map/door.rs:492` — Unset quest storage gives sealed against unwanted intruders message. Storage failure shares Locked with ordinary keys.

### Reading

- SERVER `crates/gameplay/items/src/look.rs:285` — Read signed distance text with writer and optional date. Reading formatter uses You read without attribution.

### Mail timing

- SERVER `crates/gameplay/durability/src/durability/mail.rs:384` — Post two valid letters less than a second apart. Second post can be refused as exhausted by a sender timer.

### Clock phase

- SERVER `crates/gameplay/world/src/world_clock.rs:162` — Server starts at world minute 705. Default time follows a UTC epoch so reconnecting after a restart can show a different phase.
- SERVER `crates/gameplay/world/src/world_clock.rs:208` — Begin dawn and dusk within less than 8 minutes of 360 and 1050 on a 4 minute tick. Interpolation starts exactly at 360 and 1050 instead of entering the donor tolerance window.

## OK without an identified exact qualification check

- Ascend using north south east west or alternate two cell offsets — `crates/gameplay/world/src/map/floor.rs:543`
- Descend a hole with inverse stair offsets below — `crates/gameplay/world/src/map/floor.rs:525`
- Missing floor destination leaves player on entered tile — `crates/gameplay/world/src/map/floor.rs:557`
- Use ladder up one floor preferring south then other walkable exits — `crates/gameplay/dispatch-movement/src/gameplay_transport/bundle_ladder.rs:151`
- Rope up at a rope spot — `crates/gameplay/dispatch-movement/src/gameplay_transport/rope.rs:234`
- Pull a player from below subject to their PZ lock — `crates/gameplay/dispatch-movement/src/gameplay_transport/rope/pull.rs:177`
- Marked sand action 100 opens on rolls 1 through 20 before coin check — `crates/gameplay/world/src/terrain_tools.rs:152`
- Ordinary sand roll 1 gives scarab coin — `crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/terrain.rs:648`
- Roll above 95 attempts scarab spawn — `crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/terrain.rs:634`
- Sand miss shows puff — `crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/terrain.rs:645`
- Missing portal exit leaves player on portal — `crates/gameplay/world/src/map/floor.rs:578`
- Drop an item through linked portals — `crates/gameplay/dispatch-movement/src/gameplay_transport/loop_move/ground_teleport.rs:28`
- Drop onto a cyclic portal — `crates/gameplay/dispatch-movement/src/gameplay_transport/loop_move/ground_teleport.rs:31`
- Direct use of locked door or reserved action 101 or 1001 refuses — `crates/gameplay/world/src/map/door.rs:481`
- Open an ordinary closed door — `crates/gameplay/world/src/map/door.rs:506`
- Magic wall refuses floor change tile — `crates/gameplay/spell-rules/src/native_items.rs:323`
- Magic wall refuses monster tile — `crates/gameplay/spell-rules/src/native_items.rs:326`
- Read blank nearby sign — `crates/gameplay/items/src/look.rs:283`
- Require premium to sleep with default settings — `crates/gameplay/dispatch-house/src/gameplay_transport/bed_sleep_production.rs:47`
- Sleep through pillow of complete pair — `crates/gameplay/dispatch-house/src/gameplay_transport/bed_sleep_production.rs:562`
- Each full 30 seconds with food gives one health and mana at default rates — `crates/gameplay/housing/src/house_bed_regen.rs:19`
- Regain one soul per 15 minutes asleep — `crates/gameplay/housing/src/house_bed_regen.rs:20`
- Free depot limit 2000 entries — `crates/gameplay/durability/src/durability/depot_move.rs:47`
- Add a known character name to house spell list — `crates/gameplay/durability/src/durability/house_spell_acl.rs:337`
- Ignore comments and blank house list lines — `crates/gameplay/housing/src/house_spell_acl.rs:72`
- Day level 250 and night level 40 — `crates/gameplay/world/src/world_clock.rs:119`
- Change light by seven every four game minutes — `crates/gameplay/world/src/world_clock.rs:151`

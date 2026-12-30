# World audit

OK 52 · PARTIAL 19 · DIFFERENT 15 · MISSING 7 · UNSURE 2

Static comparison with Crystal Server 201189f871d23597b82caf88fd611454a2ddefb8 using data-crystal and config.lua.dist. The optional special-tile rule is explicitly scoped to enabled servers. The 95 rows describe individual results. A test reference identifies an assertion in client_phases, including checks on client-visible protocol state. NONE means no exact check was identified. No game or tests were run.

## Gaps by cause

### Depot storage and locker actions

- SERVER `crates/gameplay/durability/src/durability/character_depot.rs:72` — Open the same box in another town. Box contents are filtered by town. Items left elsewhere disappear from this view.
- SERVER `crates/gameplay/durability/src/durability/character_depot.rs:40` — Open boxes 18 through 20. Box requests end at 17.
- SERVER `crates/gameplay/durability/src/durability/depot_move.rs:45` — Fill premium depot to the configured 10000 entries. The limit is 15000.
- CLIENT `apps/client/src/features/0037-depot/view.rs:36` — Open locker with market inbox stash and chest. Depot actions expose towns and inbox. Market and stash are not entries in this locker action list.

### Bundle movement and portal landing

- SERVER `crates/gameplay/world/src/map/floor.rs:468` — Climb height 3 cardinally with clear overhead outside z8. Bundle steps have no height test. An unflagged ledge cannot take the player up.
- SERVER `crates/gameplay/world/src/map/floor.rs:469` — Descend over empty space to height 3 outside z7. Bundle rejects the absent next cell before checking below.
- SERVER `crates/gameplay/world/src/map/floor.rs:578` — Walk onto a noncyclic chain of teleporters. Ordinary bundle movement stops at the first destination. Dropped items have a separate loop.
- SERVER `crates/gameplay/world/src/map/floor.rs:578` — Teleport onto an existing solid destination. Player stays on the portal when the landing fails the walkability check.
- SERVER `crates/gameplay/world/src/map/floor.rs:578` — Take a portal into protection while PZ locked. The landing filter holds the player at the entrance. The donor portal moves directly.
- SERVER `crates/gameplay/world/src/map/floor.rs:1135` — Face west on westward teleport and east otherwise. Ordinary portal step commits the input direction even for a northward entry with a westward exit. Scripted teleports have separate facing logic.
- SERVER `crates/gameplay/world/src/map/floor.rs:1035` — See configured effect at both portal ends. Ordinary bundle landing returns position and stair cooldown only. No configured endpoint pair is passed to movement effects. Scripted effects are separate.

### House spell editor

- SERVER `crates/gameplay/durability/src/durability/house_spell_acl.rs:330` — Save * to invite everyone by house spell. The spell rejects the entire list.
- SERVER `crates/gameplay/housing/src/house_spell_acl.rs:78` — Invite @guild through the house spell. The spell parser rejects @ entries. Separate management code has guild support.
- SERVER `crates/gameplay/housing/src/house_spell_acl.rs:78` — Invite a rank within a guild by spell. The spell cannot save the rank selector.

### Shovel consequences

- SERVER `crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/terrain.rs:658` — Shovel swamp 17950 for dead snake 42%, small diamond 37%, leech 21%. No matching swamp reward branch or binding found. Unmatched targets return NothingToUse.
- SERVER `crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/terrain.rs:658` — See the named swamp find and green rings with a seven day cooldown. No swamp result or weekly timer found.
- SERVER `crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/terrain.rs:895` — After digging move digger down unless PZ locked then relocate tile contents on success. The successful transform publishes effects and quest credit. No digger descent, destination PZ check or second-depth tile relocation follows in this tool handler.

### Field contact and wall presentation

- SERVER `crates/gameplay/dispatch-movement/src/gameplay_transport/actor_spell/field_step_ingress.rs:796` — Non ghost stepping on nonblocking safe wall or safe growth removes it. Safe wall 10181 and growth 10182 are removed in NoPvp. Both share the world gate and there is no ghost exemption here. Crystal applies the world gate only to the wall.
- SERVER `crates/gameplay/dispatch-items/src/gameplay_transport/item_look.rs:582` — Look at wall for Casted by and caster name. Barrier creation stores a description at native_world_item_cast.rs:928. Instance LOOK only reads special inscriptions here and carried documents at line 693. Ground wall caster text has no reader in this path.
- SERVER `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast/native_world_item_cast.rs:942` — Wall shows energy projectile and cast and impact sounds. The cue list sends the energy projectile and cast cue. It omits the authored impact cue before handing off to the presentation publisher at line 957.

### Movement rules and route input

- SERVER `crates/gameplay/characters/src/speed.rs:112` — Zero base speed prevents a step. Player speed is clamped to a positive minimum. There is no zero-base cancellation in this calculation. Normal level-derived player bases are already positive.
- SERVER `crates/gameplay/world/src/map/floor.rs:468` — Free player gets premium notice and cancelled walk on special tiles when enabled. With toggleSpecialTiles enabled in Crystal, a free player stepping onto 32359,32240,7 should be stopped. Bundle step uses geometry. The premium rectangle check in character_home_town.rs:321 is login-only. Crystal ships this toggle off.
- SERVER `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/target_move.rs:105` — Autowalk a nonempty path of up to 255 directions. The client sends a destination and the server plans the route. It cannot submit a chosen sequence of 1–255 directions including detours.

### Door use and displacement

- SERVER `crates/gameplay/world/src/map/door.rs:489` — Below action ID minus 1000 see Only the worthy may pass. Failed level check returns generic Locked.
- SERVER `crates/gameplay/world/src/map/door.rs:492` — Unset quest storage gives sealed against unwanted intruders message. Storage failure shares Locked with ordinary keys.
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/map_door.rs:293` — Wrong key feedback and correct key toggle. Correct keys toggle via map/door.rs:557. Wrong keys produce KeyMismatch rendered as wrong key at crates/client-runtime/src/features/0011-world-interaction/protocol.rs:379 instead of The key does not match.
- SERVER `crates/gameplay/dispatch-core/src/gameplay_transport/map_door.rs:182` — Passing level gate opens with sound and moves through. The gate moves the player and commits the toggle together. The success branch returns the use result without publishing an opening sound.
- SERVER `crates/gameplay/world/src/map/door.rs:496` — Close door occupied by creature with displacement. Ordinary occupied close returns Occupied. The displacement proof in quest_callbacks/reward_door.rs:107 only covers the reward-door route.

### Rope and ladder restrictions

- SERVER `crates/gameplay/dispatch-movement/src/gameplay_transport/bundle_ladder.rs:190` — PZ lock cancels ladder with specific message. Blocked ascent reports NotPossible instead of the PZ-specific cancellation.
- SERVER `crates/gameplay/dispatch-movement/src/gameplay_transport/rope.rs:241` — PZ locked climber sees PZ refusal. Failed ascent returns generic NotPossible or NothingToUse. No PZ-specific outcome survives.
- SERVER `crates/gameplay/dispatch-movement/src/gameplay_transport/rope/pull.rs:249` — Pull only the movable top visible item through a hole. House tiles are excluded entirely. Elsewhere the last entry must be pickupable ground or a movable base placement. Other added movable entries are rejected.

### Crowded tile selection

- SERVER `crates/gameplay/world/src/map/view.rs:389` — See ground, top items, visible creatures then down items within ten slots. Map cut retains bottom plus last nine entries independently of creatures. Crowded stacks can show a different selection.
- SERVER `crates/gameplay/world/src/map/view.rs:389` — Reserve tenth position for self on crowded tile. The map reserves bottom plus nine items. Actor snapshots use dispatch-movement/src/gameplay_transport/world_spatial.rs:66 independently. No tenth slot is reserved for self in the item cut.

### Mail and readable text

- SERVER `crates/gameplay/items/src/look.rs:285` — Read signed distance text with writer and optional date. Reading formatter uses You read without attribution.
- SERVER `crates/gameplay/durability/src/durability/mail.rs:384` — Post two valid letters less than a second apart. Second post can be refused as exhausted by a sender timer.
- SERVER `crates/gameplay/dispatch-mail/src/gameplay_transport/mail.rs:217` — Online recipient near depot gets mail notification. Post returns the sender result without a recipient arrival cue. Crystal player.cpp:1535 limits the alert to online recipients near a depot box.
- SERVER `crates/gameplay/dispatch-items/src/gameplay_transport/item_look.rs:730` — Stamped letter retains writer. The stamp preserves the item ID and writer record, but carried LOOK appends only You read and text, losing visible attribution.

### Bed and minimap presentation

- SERVER `crates/gameplay/durability/src/durability/bed_sleep/mod.rs:474` — Occupied appearance follows sleeper sex and resets on waking. Sex is stored as occupied_variant. No reader of that variant was found in house map publication to change either bed sprite while occupied.
- CLIENT `apps/client/src/features/local-minimap/state.rs:228` — Show server minimap mark at position with type and description. Quest markers retain coordinates and caption but force color 0. The donor icon type is lost on this path.

### World clock phase

- SERVER `crates/gameplay/world/src/world_clock.rs:162` — Server starts at world minute 705. Default time follows a UTC epoch so reconnecting after a restart can show a different phase.
- SERVER `crates/gameplay/world/src/world_clock.rs:208` — Begin dawn and dusk within less than 8 minutes of 360 and 1050 on a 4 minute tick. Interpolation starts exactly at 360 and 1050 instead of entering the donor tolerance window.

## Experiments needed

- Field appearing under a creature triggers contact. At an open non-PZ PvP tile place a stationary attackable player in a fire bomb rune blast one square off centre. Cast without moving the target. Expect immediate field contact and subsequent burning. Compare with stepping onto the same fire. Creation and step ingress are separate and simultaneous combat damage can mask contact.
- Removing invitation ejects player still inside. In an owned house put a guest one tile inside the front door with access solely from the guest list. Remove their name with the guest-list spell and save while they stand still. Expect immediate relocation to the exterior entry tile before their next action. Check whether session invalidation moves them before another step.

## OK without an identified exact qualification check

- Floor 1000 times ground speed divided by calculated speed then round up to server beat — `crates/gameplay/characters/src/speed.rs:92`
- Stop autowalk midroute — `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/target_move.rs:84`
- Ascend using north south east west or alternate two cell offsets — `crates/gameplay/world/src/map/floor.rs:543`
- Descend a hole with inverse stair offsets below — `crates/gameplay/world/src/map/floor.rs:525`
- Missing floor destination leaves player on entered tile — `crates/gameplay/world/src/map/floor.rs:557`
- Use ladder up one floor preferring south then other walkable exits — `crates/gameplay/dispatch-movement/src/gameplay_transport/bundle_ladder.rs:151`
- Use 435 to descend in place — `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/objects/dropdown.rs:79`
- Rope up at a rope spot — `crates/gameplay/dispatch-movement/src/gameplay_transport/rope.rs:234`
- Pull a player from below subject to their PZ lock — `crates/gameplay/dispatch-movement/src/gameplay_transport/rope/pull.rs:177`
- Dig 593 606 608 867 or 21341 into next ID and decay — `content/interactions/terrain-tools.json:43`
- Advance Undertaker toward 500 digs — `crates/gameplay/durability/src/durability/terrain_tool.rs:259`
- Marked sand action 100 opens on rolls 1 through 20 before coin check — `crates/gameplay/world/src/terrain_tools.rs:152`
- Ordinary sand roll 1 gives scarab coin — `crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/terrain.rs:648`
- Roll above 95 attempts scarab spawn — `crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/terrain.rs:634`
- Sand miss shows puff — `crates/gameplay/dispatch-items/src/gameplay_transport/item_craft/terrain.rs:645`
- Advance Gold Digger toward 100 coins — `crates/gameplay/durability/src/durability/item_craft.rs:1350`
- Missing portal exit leaves player on portal — `crates/gameplay/world/src/map/floor.rs:578`
- Drop an item through linked portals — `crates/gameplay/dispatch-movement/src/gameplay_transport/loop_move/ground_teleport.rs:28`
- Drop onto a cyclic portal — `crates/gameplay/dispatch-movement/src/gameplay_transport/loop_move/ground_teleport.rs:31`
- Direct use of locked door or reserved action 101 or 1001 refuses — `crates/gameplay/world/src/map/door.rs:481`
- Open an ordinary closed door — `crates/gameplay/world/src/map/door.rs:506`
- Check group positions before pulling a lever — `crates/gameplay/dispatch-quests/src/gameplay_transport/boss_activity.rs:659`
- One failed group condition prevents all lever teleports — `crates/gameplay/dispatch-quests/src/gameplay_transport/boss_activity.rs:727`
- Stepping in damaging field starts its condition — `crates/gameplay/dispatch-movement/src/gameplay_transport/actor_spell/field_step_ingress.rs:855`
- Field ownership uses 5000 ms and previous aggression with protection exceptions — `crates/gameplay/dispatch-movement/src/gameplay_transport/actor_spell/field_step_ingress.rs:406`
- Magic wall refuses floor change tile — `crates/gameplay/spell-rules/src/native_items.rs:323`
- Magic wall refuses monster tile — `crates/gameplay/spell-rules/src/native_items.rs:326`
- Optional PvP uses safe magic wall — `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast/native_world_item_cast.rs:785`
- Magic wall lasts 16 to 24 seconds — `crates/gameplay/dispatch-combat/src/gameplay_transport/actor_spell/native_combat_cast/native_world_item_cast.rs:925`
- Rune 3180 level 32 magic 9 three charges 2 second attack and rune cooldown far use — `content/abilities/definitions/player-spells.json:1`
- Read blank nearby sign — `crates/gameplay/items/src/look.rs:283`
- Require premium to sleep with default settings — `crates/gameplay/dispatch-house/src/gameplay_transport/bed_sleep_production.rs:47`
- Sleep through pillow of complete pair — `crates/gameplay/dispatch-house/src/gameplay_transport/bed_sleep_production.rs:562`
- Owner wakes another sleeper on occupied bed — `crates/gameplay/dispatch-house/src/gameplay_transport/server_modal/rules.rs:104`
- Each full 30 seconds with food gives one health and mana at default rates — `crates/gameplay/housing/src/house_bed_regen.rs:19`
- Regain one soul per 15 minutes asleep — `crates/gameplay/housing/src/house_bed_regen.rs:20`
- Free depot limit 2000 entries — `crates/gameplay/durability/src/durability/depot_move.rs:47`
- Uninvited player denied house entry — `crates/gameplay/durability/src/durability/house_scope_handoff.rs:1176`
- Add a known character name to house spell list — `crates/gameplay/durability/src/durability/house_spell_acl.rs:337`
- Ignore comments and blank house list lines — `crates/gameplay/housing/src/house_spell_acl.rs:72`

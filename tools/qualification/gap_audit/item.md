# Item audit

| Status | Count |
|---|---:|
| OK | 124 |
| PARTIAL | 38 |
| DIFFERENT | 22 |
| MISSING | 20 |
| UNSURE | 4 |
| Total | 208 |

Static comparison of Crystalserver `201189f871d23597b82caf88fd611454a2ddefb8` and Oteryn gameplay at `bc1bfab206f725519a9c12c9963eca79ee3bc41d`. Round two reviewed the 86 open rows in `42613399e`. Four need live observation. No builds, game sessions, tests or database queries were run. SQL references identify migration source. NONE means no exact assertion found under client_phases. Each finding covers the route named in the table.

## Gaps by player impact

The numbers below identify lines in item.tsv, counting the header as line 1. The change location is the first relevant restriction or decision in the cited route.

### Forge and equipment selection

- 2 · **SERVER** · DIFFERENT · `crates/gameplay/items/src/forge.rs:158` — Transfer a tier N item normally at the regular price for N−1. The quote uses row N for gold. Cores still come from N−1. The live operation spends the quoted gold.
- 7 · **SERVER** · DIFFERENT · `crates/gameplay/durability/src/durability/character_equipment/hotkey.rs:211` — Press equip with a matching spare in the backpack. The worn copy comes off and the slot empties instead of equipping the spare.
- 8 · **SERVER** · DIFFERENT · `crates/gameplay/durability/src/durability/character_equipment/hotkey.rs:134` — Choose the first matching item even if a later copy has been used. A partly drained or charged-down copy takes precedence over a fresh first match.
- 9 · **SERVER** · PARTIAL · `crates/gameplay/durability/src/durability/character_equipment/hotkey.rs:228` — Search the loot pouch even without a backpack. The carried resolver requires an actual backpack before it queries the pouch.
- 10 · **SERVER** · PARTIAL · `crates/gameplay/durability/src/durability/character_equipment/hotkey.rs:243` — Search all loot pouch entries for a hotkey match. The database reads at most 500 rows before matching, so older entries can be missed.
- 149 · **SERVER** · MISSING · `crates/gameplay/durability/src/durability/character_equipment/queued.rs:393` — Enforce minimum magic level when equipping. The queued eligibility check enforces level and vocation but has no magic-level input.
- 150 · **SERVER** · MISSING · `crates/gameplay/durability/src/durability/character_equipment/queued.rs:393` — Restrict premium-only equipment. No premium entitlement is checked by queued equipment admission.
- 151 · **SERVER** · PARTIAL · `crates/gameplay/dispatch-core/src/gameplay_transport/timed_item_content.rs:80` — Transform item ID on equip before applying bonuses. The worn projection resolves admitted active pairs. Missing timed facts fall back to the base form even with a transform target.
- 153 · **SERVER** · PARTIAL · `crates/gameplay/dispatch-core/src/gameplay_transport/hotkey_equip.rs:88` — Prevent equipment changes while feared and explain why. Fear blocks equipment hotkeys. The condition check returns a boolean, which loses the reason for the refusal.
- 42 · **SERVER** · DIFFERENT · `crates/gameplay/dispatch-items/src/gameplay_transport/hotkey_equip.rs:454` — Press the ammunition hotkey without a quiver. The move returns a slot mismatch where the donor leaves ammunition alone without an error.
- 43 · **CLIENT** · MISSING · `crates/client-ui/src/features/0179-hotkey-equip/protocol.rs:67` — See the speed warning after a successful necklace hotkey. A successful equipment update produces no notice.
- 44 · **CLIENT** · MISSING · `crates/client-ui/src/features/0179-hotkey-equip/protocol.rs:67` — See the speed warning after a successful ring hotkey. The success path suppresses the notice.
- 209 · **CLIENT** · PARTIAL · `apps/client/src/features/0152-item-forge/controller.rs:152` — Browse successive forge history pages. The client requests the newest 50 entries and pages that result locally. Crystal requests nine per page and can continue beyond entry 50.

### House permissions, construction and placement

- 186 · **SERVER** · DIFFERENT · `apps/game-server/migrations/0595_house_furniture_wrap.sql:89` — Only the house owner may construct. The furniture writer accepts both owner and subowner. Crystal requires owner access.
- 148 · **SERVER** · PARTIAL · `crates/gameplay/durability/src/durability/consume_transform_house.rs:541` — Respect house invitation and ownership on item use. The placed transform owner rechecks house access specifically for rotation. Ordinary transformations lack that same role recheck.
- 185 · **SERVER** · PARTIAL · `apps/game-server/migrations/0595_house_furniture_wrap.sql:132` — Require a protected house tile to construct furniture. The placement writer requires an accessible house tile but does not independently require a protection zone.
- 187 · **SERVER** · PARTIAL · `crates/gameplay/durability/src/durability/house_wrap.rs:266` — Walk adjacent before wrapping or report no route. A distant placement rolls back as Blocked when reach is enabled. The writer does not queue a path and retry.
- 189 · **SERVER** · DIFFERENT · `apps/game-server/migrations/0595_house_furniture_wrap.sql:127` — Only wrap or unwrap on an eligible floor. The unwrap source is a backpack entry. Crystal rejects a common decoration kit held by the player.
- 192 · **SERVER** · MISSING · `crates/gameplay/dispatch-house/src/gameplay_transport/house_wrap.rs:302` — Refuse construction beyond the house bed limit. Placement checks the cell and occupants without comparing bed count with a per-house maximum.

### Trade offer sources and cancellation

- 3 · **SERVER** · PARTIAL · `crates/gameplay/durability/src/durability/player_trade/snapshot.rs:174` — Offer a tradeable item from an open nested bag. The picker includes container rows, but the offer snapshot requires the immediate parent to be the equipped backpack. Move the item first.
- 4 · **SERVER** · PARTIAL · `crates/gameplay/durability/src/durability/player_trade/snapshot.rs:173` — Offer a tradeable worn item. Equipment appears in the picker but a worn object has no direct backpack entry and is refused.
- 5 · **SERVER** · PARTIAL · `crates/gameplay/durability/src/durability/player_trade/snapshot.rs:174` — Offer the main backpack itself within the 100-object limit. The backpack slot appears in the picker but is not its own child. The offer fails.
- 6 · **SERVER** · PARTIAL · `crates/gameplay/durability/src/durability/player_trade/snapshot.rs:173` — Offer an eligible item from a nearby open corpse. The open-container row is selectable but the offer query requires a character backpack entry.
- 15 · **CLIENT** · PARTIAL · `crates/client-ui/src/features/0060-player-trade/state/picker.rs:6` — Offer a nearby loose pickupable item directly from its map position. The picker lists inventory and open views. Direct tile selection is absent even if the item could be picked up first.
- 16 · **CLIENT** · MISSING · `crates/client-ui/src/features/0060-player-trade/state/picker.rs:6` — Walk to a distant ground offer and after 400 ms retry the trade request. There is no ground position to walk to in the picker offer.
- 181 · **SERVER** · DIFFERENT · `crates/gameplay/dispatch-core/src/gameplay_transport/player_trade.rs:475` — Cancel trade when an offered item changes. Physical actions close the current trade even for unrelated items. Acting on a reserved item also refuses that action.
- 179 · **SERVER** · PARTIAL · `crates/protocol-oteryn/src/player_trade.rs:66` — Tell which participant is already trading. The busy result always says the partner is already trading, even when the sender has a trade open.
- 180 · **SERVER** · PARTIAL · `crates/protocol-oteryn/src/player_trade.rs:67` — Distinguish capacity failure with object weight from no room. The reply has one singular no-room message and no capacity-specific weight line.
- 45 · **SERVER** · PARTIAL · `crates/gameplay/dispatch-trade/src/gameplay_transport/player_trade/observation.rs:160` — Request trade beyond two squares and see who asks you to move closer. Only a TooFar result is returned for the refusal. The partner-specific sentence is lost.

### Shrine target selection and payment

- 13 · **CLIENT** · MISSING · `apps/client/src/features/0068-imbue/input.rs:89` — Apply an imbuement to worn equipment and gain its effect immediately. The picker excludes equipment. The shrine handler also rejects equipped handles.
- 14 · **CLIENT** · PARTIAL · `apps/client/src/features/0068-imbue/input.rs:87` — Select an item inside a carried subcontainer at a shrine. Only direct backpack entries appear. The storage query also requires the main backpack as immediate parent.
- 200 · **SERVER** · PARTIAL · `crates/gameplay/durability/src/durability/item_imbuement.rs:476` — Count carried and stashed recipe ingredients together. Carried stacks are counted. A remaining shortage ends the operation without taking the balance from stash.
- 201 · **SERVER** · PARTIAL · `crates/gameplay/durability/src/durability/item_imbuement.rs:631` — Combine bank and carried gold for an imbuement. Eligible characters can combine coin and bank balances. Junior payers have no bank contribution.
- 202 · **SERVER** · MISSING · `crates/gameplay/durability/src/durability/item_imbuement.rs:476` — Announce materials withdrawn from stash. No stash withdrawal takes place, so the donor's withdrawal notice cannot appear.

### Container privacy, paging and stack matching

- 165 · **SERVER** · DIFFERENT · `crates/gameplay/items/src/corpse_open.rs:47` — Deny unauthorized corpse opening. A non-owner in reach can see the contents during exclusivity. Ownership blocks taking loot later. See crates/gameplay/dispatch/src/gameplay_transport/corpse_open.rs:8.
- 163 · **SERVER** · DIFFERENT · `crates/gameplay/dispatch-items/src/gameplay_transport/container_view.rs:543` — Use an already open bag to toggle it closed. Plain bag use passes a new-view request. An existing handle reuses the same view instead of closing it.
- 164 · **SERVER** · PARTIAL · `crates/gameplay/dispatch-quests/src/gameplay_transport/boss_rewards.rs:48` — Distinguish empty reward chest from empty reward container. Personal boss reward collection returns a single Empty status without separate empty chest and inner container explanations.
- 167 · **SERVER** · PARTIAL · `crates/gameplay/dispatch-items/src/gameplay_transport/container_view.rs:352` — Enforce ordinary page alignment and bounds. Protocol offsets must align with the requested page size. The owner accepts sizes below capacity rather than requiring capacity alignment.
- 169 · **SERVER** · PARTIAL · `crates/gameplay/durability/src/durability/item_loop_move.rs:1276` — Merge only matching instances with compatible attributes. The receiver must match definition and binding. This selection does not compare the full attribute set.
- 41 · **SERVER** · DIFFERENT · `crates/gameplay/dispatch-items/src/gameplay_transport/container_view.rs:523` — Close a colliding browse slot while preserving other hidden bindings for later refresh. The colliding browse ID closes all aliases and drops the hidden bindings that could otherwise reopen.

### Throw distance and wall placement

- 11 · **SERVER** · PARTIAL · `crates/gameplay/dispatch-movement/src/gameplay_transport/loop_move/movement_support.rs:434` — Throw a pickupable item two or more clear tiles within the 15 per-axis item limit and sight checks. The ordinary drop returns TooFar outside one tile. Special corpse and puzzle routes bypass this check.
- 12 · **SERVER** · DIFFERENT · `crates/gameplay/dispatch-movement/src/gameplay_transport/loop_move/movement_support.rs:434` — Throw through a legal floor opening with vertical distance charged at four per floor. Ordinary drops require the same floor. Crystal applies a vertical cost of four before the trajectory check.
- 172 · **SERVER** · MISSING · `crates/gameplay/dispatch-movement/src/gameplay_transport/loop_move/movement_support.rs:437` — Reject hanging an item from the wrong side of a wall. Ordinary ground placement checks the tile without testing which side of a supporting wall faces the player.
- 173 · **SERVER** · MISSING · `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/autowalk.rs:126` — Pick up and walk to the required hanging side. The move walk target is the source. There is no alternate wall-side destination or staged pickup for hanging.
- 170 · **SERVER** · PARTIAL · `crates/gameplay/dispatch-movement/src/gameplay_transport/loop_move/item_movement.rs:487` — Give directional floor advice before moving an item. A floor mismatch enters the same TooFar path as horizontal distance. The move reply lacks directional stair advice.

### Use dispatch, targeting and cooldowns

- 133 · **SERVER** · PARTIAL · `crates/gameplay/dispatch/src/gameplay_transport/rune_use_bridge.rs:81` — Refuse plain use on multi-use or mismatched items. Stale handles fail, but plain use of a recognized rune is sent to spell resolution instead of a blanket rejection of multi-use items.
- 134 · **SERVER** · PARTIAL · `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/use_item.rs:766` — Require a multi-use source on targeted use. Map-target use dispatches by supported handler. The rune branch rejects non-runes, but there is no common multi-use flag check before these branches.
- 139 · **SERVER** · MISSING · `crates/gameplay/dispatch/src/gameplay_transport/rune_use_bridge.rs:63` — Disable hotkey creature targeting under the donor configuration switch. Targeted use accepts a definition hotkey or handle without a hotkeyAimbotEnabled switch for player targets.
- 140 · **SERVER** · PARTIAL · `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/autowalk.rs:80` — Pick up the source before walking to a distant use-with target. A targeted walk retains the destination handle only. The walk dispatcher does not stage the adjacent ground source in inventory before walking.
- 142 · **SERVER** · MISSING · `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/use_item.rs:943` — Refresh depot search when either used item came from the depot. Map tool and craft results return a use outcome without a depot search reload for either operand.
- 143 · **SERVER** · PARTIAL · `crates/gameplay/dispatch-combat/src/gameplay_transport/rune_use_bridge.rs:166` — Reject runes and potions while walk exhausted. The rune gate checks aggressive stair-hop exhaustion. It does not enforce the donor's shared paralyzed-walk deadline for runes and potions.
- 144 · **SERVER** · PARTIAL · `crates/gameplay/dispatch-core/src/gameplay_transport/item_use.rs:359` — Show a multi-use cooldown icon for the action delay. The action bar reads per-class cooldowns. Other items have no own countdown for the ordinary 200 ms multi-use icon.
- 145 · **SERVER** · PARTIAL · `crates/gameplay/dispatch/src/gameplay_transport/action_bar_cooldowns.rs:89` — Use the extended action delay for the targeted cooldown. Targeted actions have no shared 1000 ms icon in the item cooldown reply. Potions have a class timer and runes can show spell cooldowns.
- 46 · **SERVER** · PARTIAL · `crates/gameplay/dispatch-core/src/gameplay_transport/map_door.rs:104` — Get upstairs or downstairs guidance on a wrong-floor use. Doors, runes and shrines can supply directional refusal detail. The common TooFar response alone has no floor direction.
- 47 · **CLIENT** · DIFFERENT · `crates/client-runtime/src/features/0011-world-interaction/protocol.rs:368` — Use an object with no applicable target action. The generic NothingToUse branch says nothing to use here instead of the donor's cannot-use-object refusal.
- 33 · **CLIENT** · MISSING · `crates/client-runtime/src/features/0011-world-interaction/protocol.rs:360` — Use the last counted item by hotkey. The generic success label does not announce the last copy.
- 34 · **CLIENT** · MISSING · `crates/client-runtime/src/features/0011-world-interaction/protocol.rs:360` — Use one of several counted items by hotkey. No pre-use quantity and plural name in the generic success feedback.
- 35 · **CLIENT** · MISSING · `crates/client-runtime/src/features/0011-world-interaction/protocol.rs:360` — Use a showCount-disabled item by hotkey. No one-of-name acknowledgement in the generic success feedback.

### Look and Inspect presentation

- 17 · **SERVER** · DIFFERENT · `crates/gameplay/items/src/look.rs:302` — Look at a partly used showCharges item for charges left. Maximum charges are shown even after use. item_sweep.rs:388 checks the maximum only.
- 18 · **SERVER** · DIFFERENT · `crates/gameplay/items/src/look.rs:307` — Look at a running showDuration item for remaining lifetime. Full duration in seconds replaces the current state. item_sweep.rs:391 checks full duration only.
- 19 · **SERVER** · PARTIAL · `crates/gameplay/items/src/look.rs:337` — Look at occupied imbuement slots for tier, name and HH:MMh. Only the number of slots appears. Inspect is a separate route.
- 20 · **SERVER** · MISSING · `crates/gameplay/items/src/look.rs:337` — Identify each empty slot in Look. A total cannot distinguish empty from occupied slots.
- 21 · **SERVER** · MISSING · `crates/gameplay/items/src/look.rs:339` — Look at classified gear for classification, tier and tier effect. Ordinary Look omits the classification line even though Inspect has a tier formatter.
- 22 · **SERVER** · MISSING · `crates/gameplay/items/src/look.rs:275` — Read a key action number padded to four digits. The common description lacks a key identifier.
- 23 · **SERVER** · MISSING · `crates/gameplay/dispatch-items/src/gameplay_transport/item_look.rs:848` — Read a level door requirement from action ID minus door base. The shared description has no door action ID from which to calculate the level.
- 24 · **SERVER** · MISSING · `crates/gameplay/dispatch-items/src/gameplay_transport/item_look.rs:124` — Identify liquid in a filled vessel or see that it is empty. Ordinary Look has no fluid subtype input. Filled and empty instances receive the definition name.
- 25 · **SERVER** · DIFFERENT · `crates/gameplay/items/src/look.rs:236` — Read the elemental bond of a bonded weapon. The bond appears as a lowercase inline modifier with the element at line 257. Crystal gives it a separate Elemental Bond line.
- 26 · **SERVER** · PARTIAL · `crates/gameplay/items/src/look.rs:316` — See premium status in wield restrictions. Only shared level and vocation facts are passed to the wield requirement formatter.
- 27 · **SERVER** · PARTIAL · `crates/gameplay/items/src/look.rs:318` — See the required magic level for wielding. The wield formatter receives Unknown for magic level. A separate use requirement can still appear.
- 28 · **SERVER** · PARTIAL · `crates/gameplay/items/src/look.rs:346` — Weigh a filled backpack including its contents at distance 0 or 1. Ordinary Look uses definition weight and stack count without child weights.
- 36 · **SERVER** · PARTIAL · `crates/gameplay/items/src/look.rs:104` — Show an article before a singular item name. Only the admitted name is used.
- 38 · **SERVER** · DIFFERENT · `crates/gameplay/items/src/look.rs:102` — Suppress quantity when showCount is false. The count prefix is unconditional for stackable quantities above one. The plural pass replaces only the name.
- 39 · **SERVER** · DIFFERENT · `crates/gameplay/dispatch-items/src/gameplay_transport/inspection.rs:659` — Inspect a timed instance with Expires marked brand-new. When remaining time exists the field gives seconds.
- 40 · **SERVER** · DIFFERENT · `crates/gameplay/dispatch-items/src/gameplay_transport/inspection.rs:673` — Inspect a timed definition with Total Expire Time marked brand-new. The definition field reports seconds.

### Document authority, limits and attribution

- 198 · **SERVER** · PARTIAL · `crates/gameplay/dispatch-mail/src/gameplay_transport/mail_text.rs:215` — Require same floor and one-tile reach to write on ground. The ordinary mail text route passes no ground authorization. Even an adjacent loose document cannot be written through this route.
- 196 · **SERVER** · DIFFERENT · `crates/gameplay/dispatch-mail/src/gameplay_transport/mail_text.rs:176` — Ignore stale write windows. Writes identify an item and command. No matching active text window ID is required as in Crystal.
- 29 · **SERVER** · PARTIAL · `crates/gameplay/dispatch-items/src/gameplay_transport/item_look.rs:729` — Look at a signed carried distance-readable document for author and short date. The carried addition says You read followed by text. The editor has a separate attribution path.
- 30 · **SERVER** · DIFFERENT · `crates/gameplay/durability/src/durability/item_text.rs:271` — Enforce the item text byte limit for multibyte text. The server compares Unicode character count with the item limit and permits up to four bytes per character. Crystal compares string bytes.
- 31 · **SERVER** · DIFFERENT · `crates/gameplay/durability/src/durability/item_text.rs:842` — Save a third changed document within one second. The third change is refused as exhausted by a character-wide write limit.
- 32 · **SERVER** · DIFFERENT · `crates/gameplay/durability/src/durability/item_text/write_once.rs:138` — Transform a write-once item after two recent edits within one second. The write-once route also refuses the third operation.

## Cross-checks and alternate paths

- **Look and Inspect.** I rechecked the shared formatter against both ordinary instance Look at `crates/gameplay/dispatch-items/src/gameplay_transport/item_look.rs:124` and map Look at line 848. The former passes semantics, quantity and distance. The latter adds ID and base text. Neither supplies live charges, remaining time, tier or occupied slots. The client takes the returned string at `crates/client-runtime/src/features/0011-world-interaction/protocol.rs:308`. Separate Inspect replies supply slot and charge information at `crates/gameplay/dispatch-items/src/gameplay_transport/inspection.rs:595` and line 648. A later pass restores sourced plurals at `crates/gameplay/dispatch-core/src/gameplay_transport/kill_reward/loot_notice.rs:179`. Elemental bonds do appear inline. The sweep at `apps/game-server/src/qualification/client_phases/item_sweep.rs:1233` checks selected substrings, including maximum charges and full duration.
- **Movement.** The dispatcher intercepts distance failures at `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/command.rs:1785`. It walks to the source for moves and to the target for map tools. Line 2077 sends the no-route notice. This explains why a TooFar return alone does not establish a missing walk. House wrap takes a separate route at `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/house_transfer.rs:1323`.
- **Trade.** The picker at `crates/client-ui/src/features/0060-player-trade/state/picker.rs:6` offers equipment, open containers and inventory. The offer owner at `crates/gameplay/dispatch-trade/src/gameplay_transport/player_trade/command.rs:462` reads a snapshot through `crates/gameplay/durability/src/durability/player_trade.rs:297`. A backpack entry can contain children even though those children cannot be independently offered.
- **Imbuement.** The shrine picker excludes worn items. The server repeats that check at `crates/gameplay/dispatch-progression/src/gameplay_transport/imbuement.rs:612`. The query at `crates/gameplay/durability/src/durability/imbuement.rs:363` requires the backpack as direct parent. Material settlement returns MaterialsMissing before the fee writer if carried stacks fall short.
- **Forge.** Crystal selects the receiving tier price at `src/creatures/players/player.cpp:10843`. The live Oteryn owner uses the quote at `crates/gameplay/durability/src/durability/item_forge_live/actions.rs:139` and records gold spent at line 306. Conversion options are bound at `apps/client/src/bevy_shell/game_ui/forge/widgets.rs:130`. History pagination at `apps/client/src/bevy_shell/game_ui/forge.rs:257` only sees the rows returned by the limited request.

## Live checks still needed

- 174 · `crates/gameplay/dispatch-movement/src/gameplay_transport/loop_move/house_container.rs:63` — At an owned house entrance place a wrapped-then-unwrapped store chair just inside. Drag it one tile within the house, then onto the street. Expect the first move to work and the second to leave the chair inside with a house-exit refusal. Check the actual boundary between the house and channel views.
- 190 · `crates/gameplay/dispatch-house/src/gameplay_transport/house_wrap.rs:121` — In an owned house stand beside a filled bath tub 26077 and choose Wrap. Expect a refusal, water retained and no kit. The allowlist includes 26077 but the live bath state may block the action before conversion.
- 193 · `crates/gameplay/durability/src/durability/house_wrap/purchased_kit.rs:44` — In an owned house unwrap a store chair, wrap it again and rebuild it. Inspect the rebuilt chair and have a second resident try to move it out. Expect the original store marking and a refusal. The target lookup proves identity but not visible store status.
- 206 · `crates/gameplay/durability/src/durability/item_forge_live/inventory.rs:390` — At the exaltation forge fill every backpack and nested slot, including exactly 25,000 gold for a class 1 tier 0 pair. Attempt normal fusion with sufficient dust. Expect no-room before any fee or roll. The planner subtracts burned stacks, so verify whether the full-bag preview permits submission.

## OK behaviours without an exact client_phases check

- 37 · Use a supplied plural for stacks — `crates/gameplay/dispatch-core/src/gameplay_transport/kill_reward/loot_notice.rs:179`
- 48 · Search nested backpack entries for equipment — `crates/gameplay/durability/src/durability/character_equipment/hotkey.rs:10`
- 49 · Fall back to the loot pouch for hotkey equipment — `crates/gameplay/durability/src/durability/character_equipment/hotkey.rs:237`
- 50 · Restrict equipment search to requested tier — `crates/gameplay/durability/src/durability/character_equipment/hotkey.rs:144`
- 52 · Unequip a matching worn item when no spare exists — `crates/gameplay/durability/src/durability/character_equipment/hotkey.rs:211`
- 53 · Resolve managed destination for removed equipment — `crates/gameplay/durability/src/durability/character_equipment/hotkey.rs:381`
- 54 · Route ammunition to the worn quiver — `crates/gameplay/dispatch-items/src/gameplay_transport/hotkey_equip.rs:407`
- 55 · Permit an equip hotkey to displace a conflicting opposite hand — `crates/gameplay/durability/src/durability/character_equipment/hotkey.rs:461`
- 56 · Refuse a second jewelry press while its slot clock is busy — `crates/gameplay/dispatch-items/src/gameplay_transport/hotkey_equip.rs:653`
- 57 · Wait out an ordinary equipment delay — `crates/gameplay/dispatch-items/src/gameplay_transport/hotkey_equip.rs:656`
- 62 · Select the strongest worn light and its color — `crates/gameplay/items/src/equipment_effects.rs:146`
- 63 · Extinguish a burning torch while retaining unused stage time — `crates/gameplay/durability/src/durability/torch_lifecycle/queued.rs:167`
- 64 · Relight a paused torch — `crates/gameplay/durability/src/durability/torch_lifecycle/queued.rs:161`
- 65 · Do not relight spent stage 2926 — `crates/gameplay/durability/src/durability/torch_lifecycle/queued.rs:159`
- 66 · Top up a stack only to its per-item maximum — `crates/gameplay/items/src/stacking.rs:27`
- 67 · Retain excess quantity after merging — `crates/gameplay/items/src/stacking.rs:28`
- 71 · Move up into a visible parent container — `crates/gameplay/dispatch-items/src/gameplay_transport/container_view.rs:425`
- 73 · Allocate browse ID 15 minus three times x modulo 3 minus y modulo 3 — `crates/gameplay/dispatch-items/src/gameplay_transport/container_view/browse_rules.rs:48`
- 74 · Browse again at an occupied browse ID to close it — `crates/gameplay/dispatch-items/src/gameplay_transport/container_view.rs:518`
- 75 · Reject unaligned or out-of-range browse offsets — `crates/gameplay/dispatch-items/src/gameplay_transport/container_view/browse_rules.rs:53`
- 76 · Reject trading with yourself — `crates/gameplay/dispatch-trade/src/gameplay_transport/player_trade/command.rs:414`
- 77 · Require a partner on the same floor within two tiles per axis — `crates/gameplay/dispatch-trade/src/gameplay_transport/player_trade/observation.rs:159`
- 78 · Require a clear sight line for trade — `crates/gameplay/dispatch-trade/src/gameplay_transport/player_trade/command.rs:432`
- 79 · Cap a traded container at 100 objects counting the root — `crates/gameplay/durability/src/durability/player_trade/snapshot.rs:150`
- 82 · Examine your own or the other offer — `crates/gameplay/dispatch-trade/src/gameplay_transport/player_trade/command.rs:340`
- 83 · Recheck sight before accepting — `crates/gameplay/dispatch-trade/src/gameplay_transport/player_trade/command.rs:633`
- 86 · Cancel a trade — `crates/gameplay/dispatch-trade/src/gameplay_transport/player_trade/command.rs:70`
- 87 · Publish a committed map rotation — `crates/gameplay/dispatch-items/src/gameplay_transport/item_rotate.rs:227`
- 88 · Wrap a supported furniture target in a kit — `crates/gameplay/dispatch-house/src/gameplay_transport/house_wrap.rs:103`
- 89 · Unwrap a recognized kit into its furniture — `crates/gameplay/dispatch-house/src/gameplay_transport/house_wrap.rs:99`
- 90 · Leave unchanged document text alone — `crates/gameplay/durability/src/durability/item_text.rs:287`
- 91 · Erase a document by submitting empty text — `crates/gameplay/durability/src/durability/item_text.rs:847`
- 92 · Transform a qualified write-once item after writing — `crates/gameplay/durability/src/durability/item_text.rs:542`
- 93 · Reject applying to an occupied slot — `crates/gameplay/dispatch-progression/src/gameplay_transport/imbuement.rs:248`
- 94 · Refuse clearing an empty slot — `crates/gameplay/dispatch-progression/src/gameplay_transport/imbuement.rs:262`
- 96 · Charge 7500 gold for Basic — `content/items/imbuement-tiers.json:3`
- 97 · Charge 60000 gold for Intricate — `content/items/imbuement-tiers.json:4`
- 98 · Charge 250000 gold for Powerful — `content/items/imbuement-tiers.json:5`
- 99 · Start an imbuement with 72000 seconds — `crates/gameplay/items/src/imbuement.rs:37`
- 100 · Clear an occupied slot for 15000 gold — `crates/gameplay/dispatch-progression/src/gameplay_transport/imbuement.rs:739`
- 101 · Count one core per normal fusion boost or protection option — `crates/gameplay/items/src/forge.rs:136`
- 102 · Adjust normal fusion chance for the active event — `crates/gameplay/items/src/forge.rs:95`
- 103 · Convergence fusion raises the target tier on success — `crates/gameplay/items/src/forge.rs:146`
- 104 · Fusion bonus 1 waives dust — `crates/gameplay/items/src/forge.rs:299`
- 105 · Fusion bonus 2 waives cores — `crates/gameplay/items/src/forge.rs:300`
- 106 · Fusion bonus 3 waives gold — `crates/gameplay/items/src/forge.rs:298`
- 107 · Bonus 4 returns the second piece one tier lower with floor zero — `crates/gameplay/items/src/forge.rs:321`
- 108 · Bonus 6 raises the second piece too — `crates/gameplay/items/src/forge.rs:323`
- 109 · Bonus 7 advances two tiers within classification — `crates/gameplay/items/src/forge.rs:337`
- 110 · Normal transfer loses one tier — `crates/gameplay/items/src/forge.rs:153`
- 111 · Convergence transfer preserves tier — `crates/gameplay/items/src/forge.rs:161`
- 117 · Hide weight beyond one tile — `crates/gameplay/items/src/look.rs:340`
- 118 · Show ordinary description within one tile — `crates/gameplay/items/src/look.rs:353`
- 119 · Read supplied distance-readable text through four tiles — `crates/gameplay/items/src/look.rs:281`
- 120 · Refuse supplied distance-readable text past four tiles — `crates/gameplay/items/src/look.rs:290`
- 121 · Show positive current instance charges as current/current in Inspect — `crates/gameplay/dispatch-items/src/gameplay_transport/inspection.rs:656`
- 122 · Show definition charges as count/count in Inspect — `crates/gameplay/dispatch-items/src/gameplay_transport/inspection.rs:666`
- 123 · Inspect an occupied slot for tier, description and hours and minutes — `crates/gameplay/dispatch-items/src/gameplay_transport/inspection.rs:611`
- 124 · Refuse a disallowed base vocation — `crates/gameplay/durability/src/durability/character_equipment/queued.rs:133`
- 125 · Request a bounded forge history list — `crates/gameplay/dispatch-items/src/gameplay_transport/item_forge.rs:233`
- 126 · Deliver transfer results in an exaltation chest — `crates/gameplay/durability/src/durability/item_forge_live/actions.rs:190`
- 127 · Require nominal fusion dust even on a refund roll — `crates/gameplay/items/src/forge.rs:277`
- 128 · Require nominal fusion cores before refunds — `crates/gameplay/items/src/forge.rs:280`
- 129 · Compare the success roll against the quoted chance — `crates/gameplay/items/src/forge.rs:284`
- 130 · Lose one tier on an unprotected failed fusion with a positive tier — `crates/gameplay/items/src/forge.rs:329`
- 131 · Retain the secondary item on a protected failure — `crates/gameplay/items/src/forge.rs:326`
- 132 · Prefer a backpack match over a pouch match — `crates/gameplay/durability/src/durability/character_equipment/hotkey.rs:237`
- 135 · Use a nearby object within one tile per axis — `crates/gameplay/spell-rules/src/dispatch_plans/cast_legality.rs:73`
- 136 · Allow configured far use through seven horizontal and five vertical tiles — `crates/gameplay/spell-rules/src/dispatch_plans/cast_legality.rs:71`
- 137 · Refuse far use through a blocked sight line when enabled — `crates/gameplay/spell-rules/src/dispatch_plans/cast_legality.rs:29`
- 138 · Use with a creature on the same floor in a 7 by 5 radius — `crates/gameplay/dispatch-combat/src/gameplay_transport/rune_use_bridge.rs:312`
- 146 · Refuse an inaccessible door — `crates/gameplay/dispatch-core/src/gameplay_transport/map_door.rs:231`
- 147 · Open offline training from a qualifying bed — `crates/gameplay/dispatch-core/src/gameplay_transport/server_modal/rules.rs:155`
- 154 · Broadcast worn light changes to other players on removal — `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/world_map.rs:436`
- 155 · Burn 2921 for 600 seconds before stage 2923 — `apps/game-server/migrations/4153_torch_lifecycle.sql:44`
- 156 · Burn 2923 for 300 seconds before stage 2925 — `apps/game-server/migrations/4153_torch_lifecycle.sql:44`
- 157 · Burn 2925 for 300 seconds before burnt 2926 — `apps/game-server/migrations/4153_torch_lifecycle.sql:246`
- 158 · Spend a charge on qualifying damage absorption — `crates/gameplay/durability/src/durability/item_timed_runtime.rs:136`
- 159 · Spend a qualifying weapon charge on use — `crates/gameplay/dispatch-core/src/gameplay_transport/weapon_charge.rs:537`
- 160 · Transform an expired item and remove old equipment bonuses — `crates/gameplay/durability/src/durability/item_timed_state.rs:935`
- 161 · Remove an expired item with no successor — `crates/gameplay/durability/src/durability/item_timed_state.rs:979`
- 162 · Do not expire an item when decay is disabled — `crates/gameplay/content/src/content/timed_item_definition.rs:27`
- 166 · Walk to browse and retry after 400 ms — `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/autowalk.rs:149`
- 168 · Move a whole stack upward when count is omitted — `crates/gameplay/durability/src/durability/item_loop_move.rs:1837`
- 175 · Reject immovable or unique objects — `crates/gameplay/items/src/map_pickup.rs:101`
- 176 · Refuse owned and store trade offers — `crates/gameplay/durability/src/durability/player_trade/snapshot.rs:159`
- 177 · Reject a nested store item inside an offer — `crates/gameplay/durability/src/durability/player_trade/snapshot.rs:139`
- 178 · Prevent simultaneous offers of a parent and child — `crates/gameplay/dispatch-core/src/gameplay_transport/player_trade.rs:133`
- 182 · Reject nonrotatable, unique or mismatched objects — `crates/gameplay/dispatch-items/src/gameplay_transport/item_transform.rs:147`
- 183 · Refuse another owner's rotation — `apps/game-server/migrations/3535_generic_item_rotate.sql:149`
- 184 · Walk to rotate within one tile or report no path — `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/autowalk.rs:52`
- 188 · Refuse wrapping a nonempty container — `apps/game-server/migrations/0595_house_furniture_wrap.sql:109`
- 191 · Preserve cask charges through wrapping and unwrapping — `apps/game-server/migrations/2704_house_charged_furniture_wrapping.sql:5`
- 194 · Open writable text with the item's maximum length — `crates/gameplay/dispatch-items/src/gameplay_transport/item_inscription.rs:51`
- 195 · Open read-only documents without editing — `crates/gameplay/dispatch-items/src/gameplay_transport/item_inscription.rs:53`
- 197 · Reject writes to another player's owned item — `crates/gameplay/durability/src/durability/item_text.rs:530`
- 199 · Refuse the same imbuement name in another slot — `crates/gameplay/dispatch-progression/src/gameplay_transport/imbuement.rs:250`
- 203 · Convert a blank scroll into the selected imbuement scroll — `apps/game-server/migrations/0229_imbuement_item_lifecycle.sql:220`
- 204 · Consume one etcher to extract all occupied slots — `apps/game-server/migrations/0229_imbuement_item_lifecycle.sql:86`
- 205 · Apply an imbuement scroll to an eligible target — `apps/game-server/migrations/0229_imbuement_item_lifecycle.sql:81`
- 207 · Enforce extended forge exhaustion and UI delay minus 10 ms — `crates/gameplay/durability/src/durability/item_forge_live/storage.rs:393`
- 208 · Convert forge resources and raise dust limit — `crates/gameplay/durability/src/durability/item_forge_live.rs:635`

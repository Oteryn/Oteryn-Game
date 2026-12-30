# Item audit

| Status | Count |
|---|---:|
| OK | 86 |
| PARTIAL | 16 |
| DIFFERENT | 10 |
| MISSING | 10 |
| UNSURE | 86 |
| Total | 208 |

Crystalserver `201189f871d23597b82caf88fd611454a2ddefb8` against Oteryn `bc1bfab206f725519a9c12c9963eca79ee3bc41d`. Static review only. Each row covers the stated action or result. OK applies to that specific case. NONE means no exact client_phases assertion identified, including when a sweep checks a different value. UNSURE marks an incomplete trace and the listed location is a starting point for review. This is not an exhaustive inventory of scripted item interactions.

## Confirmed gaps by player impact

### Regular transfer uses the source tier for gold

- **SERVER** `crates/gameplay/items/src/forge.rs:158` — Transfer a tier N item normally at the regular price for N−1. The quote uses row N for gold. Cores still come from N−1. The live operation spends the quoted gold.

### Trade accepts only direct backpack entries

- **SERVER** `crates/gameplay/durability/src/durability/player_trade/snapshot.rs:174` — Offer a tradeable item from an open nested bag. The picker includes container rows, but the offer snapshot requires the immediate parent to be the equipped backpack. Move the item first.
- **SERVER** `crates/gameplay/durability/src/durability/player_trade/snapshot.rs:173` — Offer a tradeable worn item. Equipment appears in the picker but a worn object has no direct backpack entry and is refused.
- **SERVER** `crates/gameplay/durability/src/durability/player_trade/snapshot.rs:174` — Offer the main backpack itself within the 100-object limit. The backpack slot appears in the picker but is not its own child. The offer fails.
- **SERVER** `crates/gameplay/durability/src/durability/player_trade/snapshot.rs:173` — Offer an eligible item from a nearby open corpse. The open-container row is selectable but the offer query requires a character backpack entry.

### Equipment selection prefers the worn copy

- **SERVER** `crates/gameplay/durability/src/durability/character_equipment/hotkey.rs:211` — Press equip with a matching spare in the backpack. The worn copy comes off and the slot empties instead of equipping the spare.
- **SERVER** `crates/gameplay/durability/src/durability/character_equipment/hotkey.rs:134` — Choose the first matching item even if a later copy has been used. A partly drained or charged-down copy takes precedence over a fresh first match.
- **SERVER** `crates/gameplay/durability/src/durability/character_equipment/hotkey.rs:228` — Search the loot pouch even without a backpack. The carried resolver requires an actual backpack before it queries the pouch.
- **SERVER** `crates/gameplay/durability/src/durability/character_equipment/hotkey.rs:243` — Search all loot pouch entries for a hotkey match. The database reads at most 500 rows before matching, so older entries can be missed.

### Ordinary drops use pickup distance

- **SERVER** `crates/gameplay/dispatch-movement/src/gameplay_transport/loop_move/movement_support.rs:434` — Throw a pickupable item two or more clear tiles within the 15 per-axis item limit and sight checks. The ordinary drop returns TooFar outside one tile. Special corpse and puzzle routes bypass this check.

### Shrine selection only lists direct backpack entries

- **CLIENT** `apps/client/src/features/0068-imbue/input.rs:89` — Apply an imbuement to worn equipment and gain its effect immediately. The picker excludes equipment. The shrine handler also rejects equipped handles.
- **CLIENT** `apps/client/src/features/0068-imbue/input.rs:87` — Select an item inside a carried subcontainer at a shrine. Only direct backpack entries appear. The storage query also requires the main backpack as immediate parent.

### Offer picker has no direct ground source

- **CLIENT** `crates/client-ui/src/features/0060-player-trade/state/picker.rs:6` — Offer a nearby loose pickupable item directly from its map position. The picker lists inventory and open views. Direct tile selection is absent even if the item could be picked up first.
- **CLIENT** `crates/client-ui/src/features/0060-player-trade/state/picker.rs:6` — Walk to a distant ground offer and after 400 ms retry the trade request. There is no ground position to walk to in the picker offer.

### Ordinary Look builds a description without live item details

- **SERVER** `crates/gameplay/items/src/look.rs:302` — Look at a partly used showCharges item for charges left. Maximum charges are shown even after use. item_sweep.rs:388 checks the maximum only.
- **SERVER** `crates/gameplay/items/src/look.rs:307` — Look at a running showDuration item for remaining lifetime. Full duration in seconds replaces the current state. item_sweep.rs:391 checks full duration only.
- **SERVER** `crates/gameplay/items/src/look.rs:337` — Look at occupied imbuement slots for tier, name and HH:MMh. Only the number of slots appears. Inspect is a separate route.
- **SERVER** `crates/gameplay/items/src/look.rs:337` — Identify each empty slot in Look. A total cannot distinguish empty from occupied slots.
- **SERVER** `crates/gameplay/items/src/look.rs:339` — Look at classified gear for classification, tier and tier effect. Ordinary Look omits the classification line even though Inspect has a tier formatter.
- **SERVER** `crates/gameplay/items/src/look.rs:275` — Read a key action number padded to four digits. The common description lacks a key identifier.
- **SERVER** `crates/gameplay/items/src/look.rs:316` — See premium status in wield restrictions. Only shared level and vocation facts are passed to the wield requirement formatter.
- **SERVER** `crates/gameplay/items/src/look.rs:318` — See the required magic level for wielding. The wield formatter receives Unknown for magic level. A separate use requirement can still appear.
- **SERVER** `crates/gameplay/items/src/look.rs:346` — Weigh a filled backpack including its contents at distance 0 or 1. Ordinary Look uses definition weight and stack count without child weights.

### Document rules and attribution diverge

- **SERVER** `crates/gameplay/dispatch-items/src/gameplay_transport/item_look.rs:729` — Look at a signed carried distance-readable document for author and short date. The carried addition says You read followed by text. The editor has a separate attribution path.
- **SERVER** `crates/gameplay/durability/src/durability/item_text.rs:842` — Save a third changed document within one second. The third change is refused as exhausted by a character-wide write limit.
- **SERVER** `crates/gameplay/durability/src/durability/item_text/write_once.rs:138` — Transform a write-once item after two recent edits within one second. The write-once route also refuses the third operation.

### Use feedback lacks the hotkey count

- **CLIENT** `crates/client-runtime/src/features/0011-world-interaction/protocol.rs:360` — Use the last counted item by hotkey. The generic success label does not announce the last copy.
- **CLIENT** `crates/client-runtime/src/features/0011-world-interaction/protocol.rs:360` — Use one of several counted items by hotkey. No pre-use quantity and plural name in the generic success feedback.
- **CLIENT** `crates/client-runtime/src/features/0011-world-interaction/protocol.rs:360` — Use a showCount-disabled item by hotkey. No one-of-name acknowledgement in the generic success feedback.

### Look naming and tooltip fields use different presentation rules

- **SERVER** `crates/gameplay/items/src/look.rs:104` — Show an article before a singular item name. Only the admitted name is used.
- **SERVER** `crates/gameplay/dispatch-items/src/gameplay_transport/inspection.rs:659` — Inspect a timed instance with Expires marked brand-new. When remaining time exists the field gives seconds.
- **SERVER** `crates/gameplay/dispatch-items/src/gameplay_transport/inspection.rs:673` — Inspect a timed definition with Total Expire Time marked brand-new. The definition field reports seconds.

### Equipment feedback differs even on success

- **SERVER** `crates/gameplay/dispatch-items/src/gameplay_transport/hotkey_equip.rs:454` — Press the ammunition hotkey without a quiver. The move returns a slot mismatch where the donor leaves ammunition alone without an error.
- **CLIENT** `crates/client-ui/src/features/0179-hotkey-equip/protocol.rs:67` — See the speed warning after a successful necklace hotkey. A successful equipment update produces no notice.
- **CLIENT** `crates/client-ui/src/features/0179-hotkey-equip/protocol.rs:67` — See the speed warning after a successful ring hotkey. The success path suppresses the notice.

### Trade distance feedback drops the partner name

- **SERVER** `crates/gameplay/dispatch-trade/src/gameplay_transport/player_trade/observation.rs:160` — Request trade beyond two squares and see who asks you to move closer. Only a TooFar result is returned for the refusal. The partner-specific sentence is lost.

## Evidence for the main findings

- Forge uses the source tier for the regular transfer fee at `crates/gameplay/items/src/forge.rs:158`. The live action builds that quote at `crates/gameplay/durability/src/durability/item_forge_live/actions.rs:139` and records the spend at line 306. Crystal selects the receiving tier's price at `src/creatures/players/player.cpp:10843`. No fixed gold difference is assumed.
- The trade picker at `crates/client-ui/src/features/0060-player-trade/state/picker.rs:6` lists several sources. The offer reaches `crates/gameplay/dispatch-trade/src/gameplay_transport/player_trade/command.rs:462` and the snapshot at `crates/gameplay/durability/src/durability/player_trade.rs:297`. Trading a bag with children is distinct from selecting a child as the offer.
- Shrine selection reaches a second restriction at `crates/gameplay/dispatch-progression/src/gameplay_transport/imbuement.rs:612`. The query at `crates/gameplay/durability/src/durability/imbuement.rs:363` compares the direct parent with the equipped backpack.
- Ordinary drops pass through `crates/gameplay/dispatch-movement/src/gameplay_transport/loop_move/ground_teleport.rs:16` to `crates/gameplay/items/src/reach.rs:4`. Crystal's pickupable range of 15 at `src/items/item.hpp:332` is an upper bound subject to visibility and trajectory checks.
- Look passes definition, count and distance at `crates/gameplay/dispatch-items/src/gameplay_transport/item_look.rs:123`. The client accepts the returned text at `crates/client-runtime/src/features/0011-world-interaction/protocol.rs:308`. The separate Inspect path includes slot details at `crates/gameplay/dispatch-items/src/gameplay_transport/inspection.rs:595`. Plurals are restored after formatting. The sweep compares selected substrings at `apps/game-server/src/qualification/client_phases/item_sweep.rs:1233`.

## OK behaviours without an exact client_phases check

- Use a supplied plural for stacks — `crates/gameplay/dispatch-core/src/gameplay_transport/kill_reward/loot_notice.rs:179`
- Search nested backpack entries for equipment — `crates/gameplay/durability/src/durability/character_equipment/hotkey.rs:10`
- Fall back to the loot pouch for hotkey equipment — `crates/gameplay/durability/src/durability/character_equipment/hotkey.rs:237`
- Restrict equipment search to requested tier — `crates/gameplay/durability/src/durability/character_equipment/hotkey.rs:144`
- Unequip a matching worn item when no spare exists — `crates/gameplay/durability/src/durability/character_equipment/hotkey.rs:211`
- Resolve managed destination for removed equipment — `crates/gameplay/durability/src/durability/character_equipment/hotkey.rs:381`
- Route ammunition to the worn quiver — `crates/gameplay/dispatch-items/src/gameplay_transport/hotkey_equip.rs:407`
- Permit an equip hotkey to displace a conflicting opposite hand — `crates/gameplay/durability/src/durability/character_equipment/hotkey.rs:461`
- Refuse a second jewelry press while its slot clock is busy — `crates/gameplay/dispatch-items/src/gameplay_transport/hotkey_equip.rs:653`
- Wait out an ordinary equipment delay — `crates/gameplay/dispatch-items/src/gameplay_transport/hotkey_equip.rs:656`
- Select the strongest worn light and its color — `crates/gameplay/items/src/equipment_effects.rs:146`
- Extinguish a burning torch while retaining unused stage time — `crates/gameplay/durability/src/durability/torch_lifecycle/queued.rs:167`
- Relight a paused torch — `crates/gameplay/durability/src/durability/torch_lifecycle/queued.rs:161`
- Do not relight spent stage 2926 — `crates/gameplay/durability/src/durability/torch_lifecycle/queued.rs:159`
- Top up a stack only to its per-item maximum — `crates/gameplay/items/src/stacking.rs:27`
- Retain excess quantity after merging — `crates/gameplay/items/src/stacking.rs:28`
- Limit a non-pickupable floor corpse to two tiles per axis on the same floor — `crates/gameplay/dispatch-movement/src/gameplay_transport/loop_move/item_movement.rs:535`
- Refuse a blocked floor corpse throw — `crates/gameplay/dispatch-movement/src/gameplay_transport/loop_move/item_movement.rs:544`
- Move up into a visible parent container — `crates/gameplay/dispatch-items/src/gameplay_transport/container_view.rs:425`
- Allocate browse ID 15 minus three times x modulo 3 minus y modulo 3 — `crates/gameplay/dispatch-items/src/gameplay_transport/container_view/browse_rules.rs:48`
- Browse again at an occupied browse ID to close it — `crates/gameplay/dispatch-items/src/gameplay_transport/container_view.rs:518`
- Reject unaligned or out-of-range browse offsets — `crates/gameplay/dispatch-items/src/gameplay_transport/container_view/browse_rules.rs:53`
- Reject trading with yourself — `crates/gameplay/dispatch-trade/src/gameplay_transport/player_trade/command.rs:414`
- Require a partner on the same floor within two tiles per axis — `crates/gameplay/dispatch-trade/src/gameplay_transport/player_trade/observation.rs:159`
- Require a clear sight line for trade — `crates/gameplay/dispatch-trade/src/gameplay_transport/player_trade/command.rs:432`
- Cap a traded container at 100 objects counting the root — `crates/gameplay/durability/src/durability/player_trade/snapshot.rs:150`
- Examine your own or the other offer — `crates/gameplay/dispatch-trade/src/gameplay_transport/player_trade/command.rs:340`
- Recheck sight before accepting — `crates/gameplay/dispatch-trade/src/gameplay_transport/player_trade/command.rs:633`
- Cancel a trade — `crates/gameplay/dispatch-trade/src/gameplay_transport/player_trade/command.rs:70`
- Publish a committed map rotation — `crates/gameplay/dispatch-items/src/gameplay_transport/item_rotate.rs:227`
- Wrap a supported furniture target in a kit — `crates/gameplay/dispatch-house/src/gameplay_transport/house_wrap.rs:103`
- Unwrap a recognized kit into its furniture — `crates/gameplay/dispatch-house/src/gameplay_transport/house_wrap.rs:99`
- Leave unchanged document text alone — `crates/gameplay/durability/src/durability/item_text.rs:287`
- Erase a document by submitting empty text — `crates/gameplay/durability/src/durability/item_text.rs:847`
- Transform a qualified write-once item after writing — `crates/gameplay/durability/src/durability/item_text.rs:542`
- Reject applying to an occupied slot — `crates/gameplay/dispatch-progression/src/gameplay_transport/imbuement.rs:248`
- Refuse clearing an empty slot — `crates/gameplay/dispatch-progression/src/gameplay_transport/imbuement.rs:262`
- Charge 7500 gold for Basic — `content/items/imbuement-tiers.json:3`
- Charge 60000 gold for Intricate — `content/items/imbuement-tiers.json:4`
- Charge 250000 gold for Powerful — `content/items/imbuement-tiers.json:5`
- Start an imbuement with 72000 seconds — `crates/gameplay/items/src/imbuement.rs:37`
- Clear an occupied slot for 15000 gold — `crates/gameplay/dispatch-progression/src/gameplay_transport/imbuement.rs:739`
- Count one core per normal fusion boost or protection option — `crates/gameplay/items/src/forge.rs:136`
- Adjust normal fusion chance for the active event — `crates/gameplay/items/src/forge.rs:95`
- Convergence fusion raises the target tier on success — `crates/gameplay/items/src/forge.rs:146`
- Fusion bonus 1 waives dust — `crates/gameplay/items/src/forge.rs:299`
- Fusion bonus 2 waives cores — `crates/gameplay/items/src/forge.rs:300`
- Fusion bonus 3 waives gold — `crates/gameplay/items/src/forge.rs:298`
- Bonus 4 returns the second piece one tier lower with floor zero — `crates/gameplay/items/src/forge.rs:321`
- Bonus 6 raises the second piece too — `crates/gameplay/items/src/forge.rs:323`
- Bonus 7 advances two tiers within classification — `crates/gameplay/items/src/forge.rs:337`
- Normal transfer loses one tier — `crates/gameplay/items/src/forge.rs:153`
- Convergence transfer preserves tier — `crates/gameplay/items/src/forge.rs:161`
- Hide weight beyond one tile — `crates/gameplay/items/src/look.rs:340`
- Show ordinary description within one tile — `crates/gameplay/items/src/look.rs:353`
- Read supplied distance-readable text through four tiles — `crates/gameplay/items/src/look.rs:281`
- Refuse supplied distance-readable text past four tiles — `crates/gameplay/items/src/look.rs:290`
- Show positive current instance charges as current/current in Inspect — `crates/gameplay/dispatch-items/src/gameplay_transport/inspection.rs:656`
- Show definition charges as count/count in Inspect — `crates/gameplay/dispatch-items/src/gameplay_transport/inspection.rs:666`
- Inspect an occupied slot for tier, description and hours and minutes — `crates/gameplay/dispatch-items/src/gameplay_transport/inspection.rs:611`
- Refuse a disallowed base vocation — `crates/gameplay/durability/src/durability/character_equipment/queued.rs:133`
- Request a bounded forge history list — `crates/gameplay/dispatch-items/src/gameplay_transport/item_forge.rs:233`
- Deliver transfer results in an exaltation chest — `crates/gameplay/durability/src/durability/item_forge_live/actions.rs:190`
- Require nominal fusion dust even on a refund roll — `crates/gameplay/items/src/forge.rs:277`
- Require nominal fusion cores before refunds — `crates/gameplay/items/src/forge.rs:280`
- Compare the success roll against the quoted chance — `crates/gameplay/items/src/forge.rs:284`
- Lose one tier on an unprotected failed fusion with a positive tier — `crates/gameplay/items/src/forge.rs:329`
- Retain the secondary item on a protected failure — `crates/gameplay/items/src/forge.rs:326`
- Prefer a backpack match over a pouch match — `crates/gameplay/durability/src/durability/character_equipment/hotkey.rs:237`

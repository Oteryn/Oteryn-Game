# Oteryn Game Value Ledger v1

- Status: **PROPOSED, awaiting independent review**
- Contract ID: `oteryn-game-value-ledger-v1`
- Version: 1
- Owner: Oteryn Game, gameplay durability
- Risk class: persistence, durable value, authority
- Inventory baseline: `4699fb13f51a2083f3a05d741dda20b19dc465cc`

A live Tibia incident credited fragments for dismantling a slotted Wheel of
Destiny gem, then restored the gem on relog. The owner authorized server-wide
coverage: “masz zgode ... na tym przykladzie musimy zabezpieczyc caly server
nie tylko rzeczy zwiazane z gemami”. The incident motivates the invariant below.
The cited Oteryn code establishes the baseline for the proposal.

## Authority and scope

This contract extends [DUR-02](../architecture/DUR-02_PERSISTENCE_V1_OWNER_BASELINE.md)
and [DUR-03](../architecture/DUR-03_ITEM_TRANSACTION_AND_ANTI_DUPLICATION_CONTRACT.md).
Game owns its durable value, the ledger, and all Game-side settlement decisions.
Platform and Atlas consume only authorized Game receipts or projections for
this value. Platform retains its existing commercial and wallet authority.
A durable holding includes spendable units, durable custody, earned rights and
unredeemed claims, and durable progression or time budgets that unlock value.
Every current and future durable value writer is covered, including native scripts,
jobs, admin adjustments, migrations, recovery, expiry and account finalization.
Derived perks, views and transport snapshots contribute zero additional holdings.
Each owning read specifies whether its durable source confers live value or
serves as historical evidence.

## Baseline holdings and adapters

The proposed Rust owner is `oteryn_gameplay_durability::durability::value_ledger`
(`crates/gameplay/durability/src/durability/value_ledger.rs`, behind
`DurabilityRoot`). Adapter names below refer to existing durability modules.
Expose their in-transaction primitives to this owner. Existing public domain
entry points delegate to it and retain their validation, immutable binding,
receipt and audit semantics.

| Store and baseline evidence | Canonical units and adapter |
| --- | --- |
| Item instances and ground [0010:12](../../apps/game-server/migrations/0010_item_mint_ground.sql#L12); bag slots and entries [0011:43](../../apps/game-server/migrations/0011_item_transfer_backpack.sql#L43); nested entries [0128:14](../../apps/game-server/migrations/0128_item_loop_move.sql#L14); equipment [0035:42](../../apps/game-server/migrations/0035_character_equipment.sql#L42); corpse entries [0013:93](../../apps/game-server/migrations/0013_corpse_container_mint.sql#L93). | Sum live stack quantity by the admitted fungible asset key below. Non-stackables count once per instance ID. Follow a nested item's custody root; count each instance once across the graph. Use `item_mint`, `item_transfer`, `item_loop_move`, `player_trade`, `character_equipment`, `item_use`, `consume_transform`, `map_item_mint`, `item_decay_retire`, `mail` and `player_death_items`. Materializing a finite source consumes its admitted occurrence. |
| Depot [0151:8](../../apps/game-server/migrations/0151_character_depot.sql#L8); inbox [0076:34](../../apps/game-server/migrations/0076_character_inbox.sql#L34); stash [0189:21](../../apps/game-server/migrations/0189_supply_stash.sql#L21); house placement and reclaim [0025:21](../../apps/game-server/migrations/0025_house_item_custody.sql#L21), house trees [1168:28](../../apps/game-server/migrations/1168_house_container_graph.sql#L28); market and Bazaar escrow [0155:63](../../apps/game-server/migrations/0155_market_offer_book.sql#L63), [0994:84](../../apps/game-server/migrations/0994_bazaar_authority.sql#L84). | Same item units through `character_depot`, `character_inbox`, `character_stash`, `house_interior`, `house_disposition`, `house_wrap`, `market` and `bazaar`. Stash balances use the admitted fungible asset key. Apply the domain's property, reclaim and beneficial-owner rules; use typed custody for unowned ground and escrow (including the beneficial owner where applicable). Display, reservation and delivery history never count a second copy. |
| Carried gold denominations [0082:86](../../apps/game-server/migrations/0082_npc_trade.sql#L86); account bank and physical coin lines [0071:144](../../apps/game-server/migrations/0071_account_bank.sql#L144); guild bank [0174:53](../../apps/game-server/migrations/0174_guild_bank.sql#L53); gold holds and settlement [2507:47](../../apps/game-server/migrations/2507_coin_market.sql#L47), [2603:46](../../apps/game-server/migrations/2603_house_sale_escrow.sql#L46), [0994:88](../../apps/game-server/migrations/0994_bazaar_authority.sql#L88), [0191:39](../../apps/game-server/migrations/0191_market_settlement.sql#L39). | Physical gold uses item stack units with denomination-specific asset IDs; valuation in base gold is derived. Bank available and held gold are exact integer base units by owning account or guild and world, or by escrow and currency. Holds already included in a gross balance are subtracted to give available units. Use `bank`, `guild_bank`, `item_fee_burn`, `coin_exchange`, `coin_market`, `market`, `house_sale`, `npc_trade` and `bazaar`. |
| Store coins [Platform coin wire:3](PLATFORM_COIN_WIRE_V1.md#L3); local purchase and delivery [0345:2](../../apps/game-server/migrations/0345_store_delivery_receipts.sql#L2), item claims [3144:183](../../apps/game-server/migrations/3144_store_item_claim_and_custody.sql#L183). | Platform owns exact wallet units (available and reserved). The Game `store` and `coin_market` adapters account for Game holdings and durable delivery rights backed by the accepted external receipts. A wallet read, purchase history or foreign receipt adds zero Game-side coin units. |
| Cosmetic and bounty-reroll tokens [0547:33](../../apps/game-server/migrations/0547_daily_reward_v2.sql#L33), [0547:110](../../apps/game-server/migrations/0547_daily_reward_v2.sql#L110); cosmetic spends [2729:16](../../apps/game-server/migrations/2729_cosmetic_token_store.sql#L16); task token sources [0622:3](../../apps/game-server/migrations/0622_task_board_reroll_tokens.sql#L3); reward jokers [0159:32](../../apps/game-server/migrations/0159_daily_reward_delivery.sql#L32). | Exact integer count per token key. For cosmetic tokens use earned balance minus the checked cumulative spend; for other balance-row tokens use the native spendable balance. Item-backed tokens follow item custody. Use `task_board`, `daily_reward`, `daily_reward_delivery` and `store`. |
| Timed item charges [0054:26](../../apps/game-server/migrations/0054_item_timed_states.sql#L26), combat charge writes [3333:5](../../apps/game-server/migrations/3333_combat_equipment_charges.sql#L5), and imbuements [0150:10](../../apps/game-server/migrations/0150_game_item_imbuements.sql#L10), checkpoints [0250:3](../../apps/game-server/migrations/0250_imbuement_elapsed.sql#L3). | Count remaining durable charges per item instance and charge type; count an installed imbuement by instance, slot and admitted imbuement key. Track a committed consumable duration budget in its stored unit. Client countdowns are projections; accrual or expiry changes the ledger at the authoritative checkpoint. Use `item_timed_state`, `item_timed_runtime`, `character_equipment`, `item_imbuement` and `imbuement`. An item custody change carries its live subassets. |
| Atelier gems [0313:2](../../apps/game-server/migrations/0313_character_gem_atelier.sql#L2), reveal/dismantle and fragments [0314:313](../../apps/game-server/migrations/0314_character_gem_atelier_paid.sql#L313), Wheel allocation [0070:44](../../apps/game-server/migrations/0070_character_wheel_allocation.sql#L44), vessel links [0314:235](../../apps/game-server/migrations/0314_character_gem_atelier_paid.sql#L235) and current 12-slot guard [2770:107](../../apps/game-server/migrations/2770_gem_vessel_slots.sql#L107), Gift of Life cooldown [0625:13](../../apps/game-server/migrations/0625_character_wheel_gift.sql#L13). | One revealed gem per immutable gem ID in authoritative Atelier state; a vessel is a reference to that ID. Unrevealed gems and basic/supreme fragments are physical item units. Account for Gift of Life readiness, its cooldown and earned grades under their owning rules below. Allocated points distribute the underlying entitlement. Revelation stages are derived from allocation and gem effects [wheel_effects.rs:106](../../crates/gameplay/progression/src/wheel_effects.rs#L106), with no duplicate balance. Use `character_atelier`, `character_wheel`, and the item and fee adapters for Workshop materials and gold. |
| Forge dust [0059:72](../../apps/game-server/migrations/0059_character_forge_dust.sql#L72); live slivers/cores [preview.rs:112](../../crates/gameplay/durability/src/durability/item_forge_live/preview.rs#L112), native Forge operations and history [0723:98](../../apps/game-server/migrations/0723_native_forge_receipts.sql#L98); older wallet [0320:321](../../apps/game-server/migrations/0320_item_forge_live.sql#L321), item tiers [0156:7](../../apps/game-server/migrations/0156_forge_item_tiers.sql#L7). | Count live dust by character, physical slivers/cores by item definition and installed tiers by item and tier. Separately account for earned dust-limit upgrades. Use `character_forge_dust` and `item_forge_live`. The retired wallet mutator `game_commit_character_forge` reads/writes the legacy wallet, and both the function and table are revoked from PUBLIC, runtime and control. The `forge` tier reader does not establish spendability. Verify deployed direct/inherited privileges and caller absence; keep unexplained nonzero rows outside live enrollment until Game approves custody disposition and proves no overlap. [0320_item_forge_live.sql:344](../../apps/game-server/migrations/0320_item_forge_live.sql#L344) [0320_item_forge_live.sql:420](../../apps/game-server/migrations/0320_item_forge_live.sql#L420) [forge.rs:39](../../crates/gameplay/durability/src/durability/forge.rs#L39) |
| Prey slots and account unlocks [0141:3](../../apps/game-server/migrations/0141_party_xp_hunting.sql#L3), wildcards [0214:20](../../apps/game-server/migrations/0214_daily_reward_effects.sql#L20), expansion [0755:14](../../apps/game-server/migrations/0755_prey_list_expansion.sql#L14), hunting stamina [0030:157](../../apps/game-server/migrations/0030_character_build_state.sql#L157), [0181:2](../../apps/game-server/migrations/0181_hunting_stamina.sql#L2), daily effect budgets [0159:2](../../apps/game-server/migrations/0159_daily_reward_delivery.sql#L2). | Count wildcard balances, earned slot/expansion rights and stored minutes/seconds per resource and owner. Free rerolls are period-keyed claims consumed through the existing Prey owner. Use `prey`, `hunting_stamina`, `character_build`, `daily_reward_effects` and `store`. |
| Reward claims [0012:18](../../apps/game-server/migrations/0012_reward_claim_backpack_mint.sql#L18), boss custody [0629:41](../../apps/game-server/migrations/0629_boss_reward_settlement.sql#L41), returner rights [1712:17](../../apps/game-server/migrations/1712_returner_reward.sql#L17), daily claims [0140:33](../../apps/game-server/migrations/0140_daily_reward.sql#L33), finite world stock [3342:3](../../apps/game-server/migrations/3342_captain_iglue_chest_stock.sql#L3). | Count an earned redeemable claim once by stable claim ID until consumed. If a reward already owns concrete escrow items, count that custody. Use `reward_claim_mint`, `quest_state`, `quest_world_callback`, `boss_encounter`, `character_inbox`, `daily_reward_delivery` and `task_board`. |
| Progression and entitlements: XP [0009:6](../../apps/game-server/migrations/0009_character_progression.sql#L6), bestiary [0019:65](../../apps/game-server/migrations/0019_character_bestiary_progress.sql#L65), bosstiary [0445:3](../../apps/game-server/migrations/0445_character_bosstiary_progress.sql#L3), charms [0020:95](../../apps/game-server/migrations/0020_character_charm_state.sql#L95), achievements [0021:41](../../apps/game-server/migrations/0021_account_achievements.sql#L41), appearance (outfits, addons, mounts) [0093:80](../../apps/game-server/migrations/0093_character_appearance.sql#L80), spells [0036:25](../../apps/game-server/migrations/0036_character_spell_privacy.sql#L25), blessing copies [3053:2](../../apps/game-server/migrations/3053_character_store_blessing_copies.sql#L2), hirelings [0719:72](../../apps/game-server/migrations/0719_hireling_identity.sql#L72), premium and loyalty projections [0040:12](../../apps/game-server/migrations/0040_spell_premium_projection.sql#L12), [0406:4](../../apps/game-server/migrations/0406_loyalty.sql#L4), property rights [0143:10](../../apps/game-server/migrations/0143_house_ownership.sql#L10). | Use integral XP/counter units, per-right 0/1 membership, exact balances for repeatable copies, and durable checkpoints for consumable budgets. Also cover skills/proficiency, earned access, promotions, passes, boosts, and finite consumable sources. Use `character_progression`, `character_build`, `character_proficiency`, `bestiary_progress`, `bosstiary`, `charm_state`, `account_achievement`, `character_appearance`, `character_known_spells`, `blessing_purchase`, `house_hireling`, `house_ownership` and `store`. Platform premium and loyalty input is a source-bound projection. Count any locally granted or consumed benefit in the Game owner that persists it. |
| Quest, activity and timed benefits: quest tracks and obligations [0056:89](../../apps/game-server/migrations/0056_character_quest_state.sql#L89), task board [0620:21](../../apps/game-server/migrations/0620_task_board_weekly.sql#L21), boss reward chests [0435:3](../../apps/game-server/migrations/0435_boss_reward_chest.sql#L3), proficiency [0032:92](../../apps/game-server/migrations/0032_character_proficiency.sql#L92), promotions [0133:64](../../apps/game-server/migrations/0133_character_promotion_purchases.sql#L64), saved benefits [0821:3](../../apps/game-server/migrations/0821_character_condition_snapshots.sql#L3), XP boosts [0913:50](../../apps/game-server/migrations/0913_daily_reward_missing_parts.sql#L50), and world/personal credits [1331:2](../../apps/game-server/migrations/1331_world_change_credit_counters.sql#L2). | Use stable keys for live claim/access rights, integer progress where it grants value, and the stored unit for consumable budgets. For checkpointed effects the canonical value is the domain-owned checkpoint, with remaining-time presentation derived at read. Use `quest_state`, `task_board`, `boss_encounter`, `character_proficiency`, `character_promotion`, `character_condition_snapshot`, `daily_reward_effects` and `world_event`. |

### Gold custody and settlement

All quantities below are integer base gold. Open each funded balance using its
typed holder and WorldId. Split holds out of gross bank gold only where the
native store still includes them in that balance.

| Holder and census source | Owning transitions |
| --- | --- |
| House auction bid, `(world, auction, account)`. Read `game_house_bids.escrow_gold` for `state=1`. Guildhall uses the same bid row. Split its total into `escrow_guild_gold` keyed by guild and the remainder keyed by funding account. Both are funded outside their bank balances. [0143_house_ownership.sql:73](../../apps/game-server/migrations/0143_house_ownership.sql#L73) [0228_guildhall_classification.sql:369](../../apps/game-server/migrations/0228_guildhall_classification.sql#L369) | `house_ownership` and `guild_bank` bind bid placement, change, losing release and winner settlement to the existing auction operations. Debit held gold on release or settlement and post the corresponding bank refund, winning burn and first-rent disposition. Include the periodic rent bank debit and the separate warning-letter mint under their native occurrences. [settlement.rs:137](../../crates/gameplay/durability/src/durability/house_ownership/settlement.rs#L137) [0941_house_rent_parity.sql:53](../../apps/game-server/migrations/0941_house_rent_parity.sql#L53) |
| Guild disband claim, `(world, guild, payout_id)` with its beneficiary account. Read `game_guild_disband_claims.amount` where positive. [0174_guild_bank.sql:61](../../apps/game-server/migrations/0174_guild_bank.sql#L61) | `guild_bank` posts the disband debit, immediate payout and any retained claim in the same transaction. Partial claim debits the remaining right and credits the claimant bank. Account finalization checks both the bid and the disband hold. [storage.rs:102](../../crates/gameplay/durability/src/durability/guild_bank/storage.rs#L102) [state.rs:431](../../crates/gameplay/durability/src/durability/character_command/account_deletion/state.rs#L431) |
| BUY coin offer, `(world, offer_id)`. Read side 1, state 1 or 2, positive `game_coin_market_offers.held_gold` (remaining units times price). A pending operation is a separate holder `(world, operation_id)`. Read positive `game_coin_operations.held_gold` for phase 0: a `reserve` holds the SELL fee and a `settle` for taking SELL holds buyer payment. [2507_coin_market.sql:2](../../apps/game-server/migrations/2507_coin_market.sql#L2) [2507_coin_market.sql:16](../../apps/game-server/migrations/2507_coin_market.sql#L16) | `coin_market` opens BUY escrow and reserves operation gold at prepare. Hold through unknown Platform outcomes. Settlement, proved refusal and cancellation release, burn or credit exactly the matching holder. BUY offer take via `reserve_take` uses the offer's funding. `game_coin_gold_events` is settlement evidence. [prepare.rs:72](../../crates/gameplay/durability/src/durability/coin_market/prepare.rs#L72) [prepare.rs:190](../../crates/gameplay/durability/src/durability/coin_market/prepare.rs#L190) [finish.rs:196](../../crates/gameplay/durability/src/durability/coin_market/finish.rs#L196) |
| Bazaar buyer hold, `(world, hold_id)`. Read every positive `game_bazaar_gold_holds.amount`, including residual value on a paid hold until released. Subtract these amounts from gross buyer bank gold. Seller `incoming_net` reserves capacity. [0994_bazaar_authority.sql:88](../../apps/game-server/migrations/0994_bazaar_authority.sql#L88) [gold.rs:144](../../crates/gameplay/durability/src/durability/bazaar/gold.rs#L144) | `bazaar` reserve, update, release, disposition and payout record their exact buyer/gross, held, recipient and fee deltas. A zero amount or released hold contributes zero. |
| Direct house sale, `(world, offer_id)`. Read `game_house_sale_holds.refund` for the accepted offer state 2. It is funded outside bank gold. `incoming` reserves seller capacity. [2603_house_sale_escrow.sql:46](../../apps/game-server/migrations/2603_house_sale_escrow.sql#L46) [2603_house_sale_escrow.sql:217](../../apps/game-server/migrations/2603_house_sale_escrow.sql#L217) | `house_sale` acceptance, cancellation and settlement post the actual escrow and bank movements. Events and historical sale rows supply proof. |

### Rights, budgets and live census predicates

The holder is the native Character or Account unless the row identifies a
separate custody scope. Match source records under that owner's fence, and
deduplicate against the live holding before opening. A receipt may be the
authoritative source for an enduring right when the owning reader expressly
uses it, as with Wheel scrolls. Completion history otherwise contributes no
additional units.

| Holding and authoritative census | Grant, use and terminal writer |
| --- | --- |
| **Store fulfilment.** Key a Game right by the original purchase/fulfilment unit, bound to the paying account and admitted destination. A capacity reservation or unpaid/unknown confirmation counts zero. Accepted payment or authoritative paid fulfilment evidence creates a single locally admitted pending right if delivery has yet to commit. For ordinary purchases use the completed request binding and exact operation IDs in the accepted answer. A completed refusal, capacity reservation or history row alone carries no paid right. Payment and delivery observed in one local transaction may grant and redeem that right there. A committed native delivery replaces it with concrete Inbox custody or the delivered entitlement. | `store` reuses the immutable purchase/retry binding and successful `store_delivery_receipts` with its winning native transaction. Follow the exact instance through claim/move. A refused or retryable delivery preserves accepted pending rights until proved cancellation/refund or delivery. A restore must prove current custody and the authorized restore/recovery decision. It may re-establish one representation only when the prior one is durably removed or conclusively absent under the owning proof. Conflicting or already-claimed instances never remint from history. [3143_store_purchase_recovery.sql:2](../../apps/game-server/migrations/3143_store_purchase_recovery.sql#L2) [3144_store_item_claim_and_custody.sql:183](../../apps/game-server/migrations/3144_store_item_claim_and_custody.sql#L183) [storage.rs:428](../../crates/gameplay/durability/src/durability/store/storage.rs#L428) |
| **Travel and encounters.** Count one `game_character_pending_arrivals` row by `(world, character, occurrence)`, including paid NPC travel and quest NPC teleport. Count one Vampire Coffin right by character and the native payment quest occurrence. Use the stage-9 paid quest proof and the same absence of terminal boss/loot/reward evidence as `pending_encounter`, including legacy proofs before spawn identity was stored. The `game_pending_vampire_coffin_payments` row binds recovery and spawn identity. Its presence alone does not make the right live. | The paid and quest writers create the right with the fare or required quest proof. Runtime placement uses the outstanding right and settles occurrence-bound consumption only through `npc_travel`. Death's pending-arrival delete posts a cancellation debit with the death. Coffin payment, spawn, replacement after a proved ended spawn, and terminal disposition use the same paid occurrence. Spawn recovery preserves a single recoverable right until native terminal proof consumes it. [vampire_coffin.rs:219](../../crates/gameplay/durability/src/durability/quest_world_callback/vampire_coffin.rs#L219) [0136_character_tutorial.sql:17](../../apps/game-server/migrations/0136_character_tutorial.sql#L17) [paid.rs:399](../../crates/gameplay/durability/src/durability/npc_travel/paid.rs#L399) [npc_travel.rs:226](../../crates/gameplay/durability/src/durability/npc_travel.rs#L226) [teleport.rs:157](../../crates/gameplay/durability/src/durability/quest_state/npc_program/teleport.rs#L157) [0136_character_tutorial.sql:39](../../apps/game-server/migrations/0136_character_tutorial.sql#L39) [3127_vampire_coffin_payments.sql:2](../../apps/game-server/migrations/3127_vampire_coffin_payments.sql#L2) [vampire_coffin.rs:97](../../crates/gameplay/durability/src/durability/quest_world_callback/vampire_coffin.rs#L97) |
| **Instant Reward Access.** Read `game_character_daily_reward_access.tokens` by character, deriving the world from the current Character root. **Purchased cosmetics.** Count an active `game_character_store_cosmetics` entitlement keyed by admitted purchaser/character scope, world and offer. Confirm delivery or a committed local token purchase, deduplicated by original purchase ID. Pending reservations are covered by the fulfilment rule above. | Replace direct control-role provisioning with a typed Game ledger grant tied to an authorized admin occurrence before enrollment. `daily_reward_delivery` posts the token debit with the claim; `store` posts token spends, committed cosmetics and authorized restore deletion in their owning transactions. [3050_daily_reward_instant_access.sql:2](../../apps/game-server/migrations/3050_daily_reward_instant_access.sql#L2) [daily_reward_delivery.rs:239](../../crates/gameplay/durability/src/durability/daily_reward_delivery.rs#L239) [cosmetic_tokens.rs:65](../../crates/gameplay/durability/src/durability/store/cosmetic_tokens.rs#L65) [cosmetic_tokens.rs:106](../../crates/gameplay/durability/src/durability/store/cosmetic_tokens.rs#L106) |
| **Blessings.** Count one membership per active `game_character_blessings` character/blessing key. Independently read the integer Store copy balance per character/blessing. | `blessing_purchase` grants ordinary rights, including purchased blessings. Store purchase and activation adjust copies and memberships by their native rules. `character_death` debits exactly the blessings its receipt consumes. [0016_character_death_receipts.sql:93](../../apps/game-server/migrations/0016_character_death_receipts.sql#L93) [3053_character_store_blessing_copies.sql:2](../../apps/game-server/migrations/3053_character_store_blessing_copies.sql#L2) [blessing_purchase.rs:82](../../crates/gameplay/durability/src/durability/blessing_purchase.rs#L82) [commit.rs:410](../../crates/gameplay/durability/src/durability/character_death/commit.rs#L410) |
| **Concoctions and Gourmet.** For each character/effect use the newest eligible `game_character_concoction_effects` activation and authoritative online-time accounting since its start. Count effective positive time remaining at the census cut in integer microseconds for the one-hour source, with milliseconds derived for display. Read `game_hireling_gourmet_state.attributes_ms` and `haste_ms` per character/effect at its checkpoint, binding the attribute-food key and current activation. The Gourmet eligibility cooldown is a separate deadline, never an effect balance. | Post item-use burns and activation credits together. Use the activation transaction and monotonic, durable owned clock checkpoints for decrements, replacement and expiry. Reconnect must reconcile elapsed online time and active snapshots without restarting either budget. [0582_wealth_duplex.sql:13](../../apps/game-server/migrations/0582_wealth_duplex.sql#L13) [concoction.rs:54](../../crates/gameplay/durability/src/durability/item_use/concoction.rs#L54) [concoction.rs:135](../../crates/gameplay/durability/src/durability/item_use/concoction.rs#L135) [0721_hireling_services.sql:422](../../apps/game-server/migrations/0721_hireling_services.sql#L422) [gourmet.rs:236](../../crates/gameplay/durability/src/durability/item_use/gourmet.rs#L236) |
| **Tibiadrome.** Read integral points from `game_character_tibiadrome.body` by character/world. Read `potions - claimed` from `game_tibiadrome_awards` by `(world, rotation, character)` where positive. Scores, ranks and finished rotations are evidence or projections. | `tibiadrome` credits points at settlement and publishes each award once, including its read-triggered publication path. Item and cosmetic purchases debit points with delivery. Potion redemption debits only claimed units with the same native mint. [0973_tibiadrome_lifecycle.sql:2](../../apps/game-server/migrations/0973_tibiadrome_lifecycle.sql#L2) [0973_tibiadrome_lifecycle.sql:25](../../apps/game-server/migrations/0973_tibiadrome_lifecycle.sql#L25) [tibiadrome.rs:178](../../crates/gameplay/durability/src/durability/tibiadrome.rs#L178) [tibiadrome.rs:395](../../crates/gameplay/durability/src/durability/tibiadrome.rs#L395) [tibiadrome.rs:580](../../crates/gameplay/durability/src/durability/tibiadrome.rs#L580) [tibiadrome.rs:100](../../crates/gameplay/durability/src/durability/reward_claim_mint/tibiadrome.rs#L100) |
| **Quest reward rights.** Count each `state=PENDING` reward by its native claim key and remaining output entitlement: Monk shrine `game_character_monk_reward_entitlements`, Grizzly `game_character_grizzly_reward_entitlements`, and Soul War `game_character_soul_war_reward_entitlements`. For Monk use `(character, transition_key)`; for Grizzly use the character and its unique entitlement; for Soul War bind the character and earned occurrence. Open pending rows even when a full bag prevented delivery. Delivered rows are evidence; delivered items count in custody. Echo Warden `game_character_echo_warden_rewards` is authoritative for earned charm point units by character/species. Incorporate the stored `charm_points` in the owning charm balance once, net of native spend accounting. The kill receipt supplies occurrence evidence. | Adopt each native creation occurrence and post claim consumption in the Monk, Grizzly and Soul War mint transactions. Echo Warden qualification and its charm credit post once using the native reward proof. [0548_monk_pilgrimage_rewards.sql:3](../../apps/game-server/migrations/0548_monk_pilgrimage_rewards.sql#L3) [quest_monk_rewards.rs:87](../../crates/gameplay/durability/src/durability/quest_monk_rewards.rs#L87) [monk.rs:65](../../crates/gameplay/durability/src/durability/reward_claim_mint/monk.rs#L65) [0760_grizzly_quest_rewards.sql:24](../../apps/game-server/migrations/0760_grizzly_quest_rewards.sql#L24) [grizzly.rs:673](../../crates/gameplay/durability/src/durability/quest_state/grizzly.rs#L673) [grizzly.rs:98](../../crates/gameplay/durability/src/durability/reward_claim_mint/grizzly.rs#L98) [0709_character_soul_war.sql:127](../../apps/game-server/migrations/0709_character_soul_war.sql#L127) [reward.rs:119](../../crates/gameplay/durability/src/durability/quest_state/soul_war/reward.rs#L119) [soul_war.rs:59](../../crates/gameplay/durability/src/durability/reward_claim_mint/soul_war.rs#L59) [0654_echo_warden_charm_rewards.sql:19](../../apps/game-server/migrations/0654_echo_warden_charm_rewards.sql#L19) [echo_warden.rs:184](../../crates/gameplay/durability/src/durability/charm_state/echo_warden.rs#L184) |
| **Quest currencies, Soulpit and pity.** Read `game_character_quest_tracks` by character and exact track, with separate units for Task Board weekly points (`oteryn:taskboard/weekly/points`), bounty points (`oteryn:taskboard/bounty/points`) and Soulseals (`oteryn:taskboard/weekly/soulseals`). Promotion points use the distinct Wheel source below. Count live paid entry or handoff rights by their accepted source occurrence until consumed or cancelled. `game_character_animus_masteries` confers one right per character/species. `game_character_boss_pity` holds distinct counter units and a 0/1 first-drop flag per character/boss. | `task_board` and `quest_state` post awards and spends under the native transition and scope. `soulpit` binds Soulseal consumption to the durable entry handoff, and credits mastery once on proven species completion. `boss_pity` records increment/reset/first-drop state in reward settlement by death occurrence. Displays and past handoff proofs add zero holdings. [state.rs:52](../../crates/gameplay/durability/src/durability/task_board/state.rs#L52) [seal_entry.rs:40](../../crates/gameplay/durability/src/durability/soulpit/seal_entry.rs#L40) [animus_mastery.rs:163](../../crates/gameplay/durability/src/durability/animus_mastery.rs#L163) [2790_boss_pity_tracker.sql:5](../../apps/game-server/migrations/2790_boss_pity_tracker.sql#L5) [boss_pity.rs:98](../../crates/gameplay/durability/src/durability/boss_pity.rs#L98) |
| **Hazards, titles, cosmetics and proficiency modifications.** Read the durable unlocked hazard level and title membership per character/key, integer `game_character_item_cosmetic_progress.contributions` by character/component key, and one installed proficiency choice per `game_character_proficiency_modifications` character/item key/slot with non-null level. Bind its shaping revision, entry and rank. A non-null `pending_offer` is a separately redeemable choice bound to the last proficiency occurrence, consumed on acceptance or replacement. A selected title or perk display is derived. Superseded and terminal modification rows are evidence. | `character_hazard`, `character_title`, the item-cosmetic owner and `character_proficiency_modification` bind the exact quest/command/activation occurrence for each grant, replacement or removal. Census and writers use identical live predicates. [0332_character_hazard.sql:2](../../apps/game-server/migrations/0332_character_hazard.sql#L2) [0226_character_titles.sql:3](../../apps/game-server/migrations/0226_character_titles.sql#L3) [0882_item_cosmetics.sql:2](../../apps/game-server/migrations/0882_item_cosmetics.sql#L2) [0055_character_proficiency_modification.sql:95](../../apps/game-server/migrations/0055_character_proficiency_modification.sql#L95) |

### Wheel rights and charged items

- **Promotion points.** Adopt each unique scroll burn by
  `(character, scroll definition)` as the grant-once proof for an enduring
  right. Open 3, 5, 9, 13 or 20 point units from the qualifying burn for
  `i43946` through `i43950`, respectively, even when the scroll is gone.
  Read Task Board promotion points from
  `game_character_task_boards.body.promotion_points` and the pilgrimage right
  from the completed final quest track. [entitlements.rs:216](../../crates/gameplay/durability/src/durability/task_board/entitlements.rs#L216) Current-ruleset grade IV contributes
  budget through its earned grade, with no independent credit for the derived
  point. Derive the available and unlock budgets once from those sources and
  level. Allocation and revelation displays add zero. [promotion_scroll.rs:16](../../crates/gameplay/durability/src/durability/item_use/promotion_scroll.rs#L16) [promotion_scroll.rs:196](../../crates/gameplay/durability/src/durability/item_use/promotion_scroll.rs#L196) [presentation.rs:29](../../crates/gameplay/durability/src/durability/character_wheel/presentation.rs#L29)
- **Gift of Life.** `game_character_wheel_gift_state.remaining_micros` is an
  eligible cooldown budget, with zero meaning ready only when the current
  Wheel entitlement qualifies. Count effective cooldown microseconds based
  on its authoritative clock and 0/1 readiness for the qualified character.
  Bind activation to `(world, character, qualifying damage occurrence)`.
  At the hit owner, reserve the exact combat occurrence and expected vitals
  revision without holding the runtime lock across PostgreSQL work. Under
  the transaction fence, revalidate the admitted hit and lock readiness.
  Record the exact rescue and vitals decision, debit readiness and start the
  cooldown before any rescue or competing death result is published. An admitted
  activation whose publication was interrupted is reconciled once from the
  committed decision before replacement admission or another activation.
  An unknown result holds that actor's conflicting progression until resolved.
  Checkpoints only advance the owner's elapsed cooldown accounting or rearm
  at proven expiry. Reconcile pause/resume and replacement without accruing
  elapsed time twice.
  The later vitals pass cannot be the first durable activation write.
  [0625_character_wheel_gift.sql:13](../../apps/game-server/migrations/0625_character_wheel_gift.sql#L13) [actor_conditions.rs:1152](../../crates/gameplay/spell/src/spell/actor_conditions.rs#L1152) [wheel_gift.rs:118](../../crates/gameplay/spell/src/spell/wheel_gift.rs#L118) [vitals.rs:209](../../crates/gameplay/dispatch/src/gameplay_transport/composed_admission/vitals.rs#L209) [wheel_gift.rs:35](../../crates/gameplay/dispatch-core/src/gameplay_transport/composed_admission/wheel_gift.rs#L35)
- **Effective charges.** Start from live instances and their pinned typed
  definitions. Apply explicit live timed overrides and admitted wrapped or
  frozen charge state. With neither, open the definition's full charge count.
  Preserve stable charge identity through wrap/unwrap and follow the owning
  proof for a change of instance. Exclude retired parents even if a timed row
  survives. Use the same resolution at debit and when trading full-charge NPC
  items. [item_timed_state.rs:440](../../crates/gameplay/durability/src/durability/item_timed_state.rs#L440) [0980_item_dispenser_charges.sql:41](../../apps/game-server/migrations/0980_item_dispenser_charges.sql#L41) [NPC subtype trade](OTERYN_NPC_SUBTYPE_TRADE_V1.md#L33)

### Item and gold writer coverage

Each enrolled store needs a checked writer-to-holding manifest identifying
the entry point, transaction or trigger, exact proof and every ledger leg.
The listed writers are mandatory initial entries. Scan runtime and recovery
callers plus SQL functions, trigger bodies, privilege grants and jobs for
each relation. An unclassified writer blocks activation. For each writer,
test through its owning entry point and verify a missing or mismatched leg
fails at the database boundary.

| Path | Store edges to prove |
| --- | --- |
| `player_trade` | Both participants, nested contents and charges, including recovery after a committed disconnect. [player_trade.rs:393](../../crates/gameplay/durability/src/durability/player_trade.rs#L393) |
| Spells and `item_use` | Spell mint/consume, fluid fill/drain and subtype state, numbered keys and proof-owning native doors. [spell_item_transaction.rs:2403](../../crates/gameplay/durability/src/durability/spell_item_transaction.rs#L2403) [fluid.rs:378](../../crates/gameplay/durability/src/durability/item_use/fluid.rs#L378) [npc_trade.rs:1384](../../crates/gameplay/durability/src/durability/npc_trade.rs#L1384) [native_doors.rs:79](../../crates/gameplay/durability/src/durability/quest_state/native_doors.rs#L79) |
| Lifecycle and house | Dawnport retirement, furniture destruction and timed expiry, world-reset retirement, house sale and auctions, guildhall SQL bid/settlement and rent jobs. [dawnport_departure.rs:142](../../crates/gameplay/durability/src/durability/dawnport_departure.rs#L142) [house_furniture_destroy.rs:92](../../crates/gameplay/durability/src/durability/house_furniture_destroy.rs#L92) [1167_house_timed_decorations.sql:180](../../apps/game-server/migrations/1167_house_timed_decorations.sql#L180) [ground_retirement.rs:79](../../crates/gameplay/durability/src/durability/world_reset/ground_retirement.rs#L79) [value.rs:62](../../crates/gameplay/durability/src/durability/house_ownership/value.rs#L62) [guildhall.rs:91](../../crates/gameplay/durability/src/durability/house_ownership/guildhall.rs#L91) |
| Cross-domain writers | Atelier paid/reveal/dismantle and scroll use, Forge, crafting, imbuement, quest/mail/rewards, player/NPC and item/coin markets, store and Bazaar item/currency fulfilment, and authorized lifecycle erasure. These owners must compose their enrolled legs before any touched holding activates. |

### Existing proof and remaining gap

The migration inventory includes named ledgers, audits, idempotency and grant
tables in the appendix. Existing signed or direction-bearing entries already
prove local accounting: bank [0071:111](../../apps/game-server/migrations/0071_account_bank.sql#L111),
guild bank [0174:38](../../apps/game-server/migrations/0174_guild_bank.sql#L38),
stash [0189:30](../../apps/game-server/migrations/0189_supply_stash.sql#L30),
Forge dust [0059:29](../../apps/game-server/migrations/0059_character_forge_dust.sql#L29),
and token/joker/wildcard entries cited above. Item mint reservations and receipts
[0010:53](../../apps/game-server/migrations/0010_item_mint_ground.sql#L53),
gold fee burn lines [0023:69](../../apps/game-server/migrations/0023_character_gold_fee_burn.sql#L69),
market settlement lines [0191:20](../../apps/game-server/migrations/0191_market_settlement.sql#L20),
NPC trade lines [0082:86](../../apps/game-server/migrations/0082_npc_trade.sql#L86),
Atelier and Wheel receipts, Prey receipts [0337:2](../../apps/game-server/migrations/0337_prey_owner.sql#L2),
Forge proofs and store claims already establish domain-specific causality. Timed-state writes
[0054:63](../../apps/game-server/migrations/0054_item_timed_states.sql#L63),
reward mints [0012:60](../../apps/game-server/migrations/0012_reward_claim_backpack_mint.sql#L60)
and store receipts [0345:14](../../apps/game-server/migrations/0345_store_delivery_receipts.sql#L14)
are additional domain idempotency records.
Starter grants [0128:88](../../apps/game-server/migrations/0128_item_loop_move.sql#L88)
and Atelier initialization [0313:44](../../apps/game-server/migrations/0313_character_gem_atelier.sql#L44)
have durable grant-once markers. The admin ledger and idempotency tables bind
operator intent and evidence. The admission session-use ledger and PvP ledger
record their own lifecycle and PvP facts.

The gap is a common, complete accounting relation across these stores, with a
database-enforced link to each authoritative delta, one replay identity across
all conversion legs, and a common reconciliation and reversal path. Existing
proofs remain required and are linked by their native keys. They never contribute
a second delta in the value sum.

## One transaction owner

Game code submits a typed operation to `value_ledger` for every mint, burn,
transfer or transform of durable value. The owner validates the registered cause,
resolves current ownership, obtains the established fences, then invokes the domain
adapters within one owning PostgreSQL transaction. Adapters neither commit
independently nor expose a second value-writing path. Extend the existing
deferred guard chains and role restrictions so an authoritative mutation without
its exact same-transaction legs, or an unpaired leg without its authorized proof,
cannot commit. Use existing transaction, occurrence and receipt identities wherever
they bind the full operation.

The common append-only relation `game_value_ledger_entries` has:

- `entry_id`, signed nonzero integer `amount` in canonical units, `value_class`,
  `asset_id`, typed `holder_kind` and `holder_id`, `world_id`, and
  `character_id` when the holding or originating action has a character.
  Non-character holders record the acting character separately when present.
  World-scoped holdings require a WorldId. Account-global entitlements carry a
  global scope and record the originating world when one exists.
- A registered `reason_code`, `operation_id` grouping all legs, stable leg
  identity, globally unique namespaced `idempotency_key`, and a link to the
  existing domain proof and its exact line when applicable.
- `session_generation`, GameSessionId and the relevant lease/scope generation
  proof for a player write, or an explicit typed offline authority proof for a
  job or administrative write. Offline work records the originating session
  when applicable. A null session never supplies authority.
- Nullable `reversal_of` referencing the exact original leg, with at most one
  committed full inverse per original leg, and a database UTC timestamp.
  Record transaction provenance and index holder/asset, operation and reversal
  lookups. A timestamp does not order competing writes; the domain revisions
  and receipts establish order.

Positive amounts credit a holder and negative amounts debit it. Use the existing
domain receipt when it uniquely binds the full request. Otherwise add one
immutable binding for the operation under the ledger owner. The canonical
operation namespace includes issuer, domain/command family, native owner or
custody scope and full native occurrence tuple, with the reset epoch for a
resettable source. Bind the actor, targets, reason and canonical input digest to
that identity. Examples include `(atelier, world, character, occurrence)`,
`(session command family, world, character, GameSessionId, CommandId)`, and
`(world source family, WorldId, ChannelId, asset, reset epoch)`. Map Atelier's
native `(character_id, occurrence)` proof to the first tuple. An occurrence
alone is never globally unique. Each leg key derives from the operation identity
and a stable leg discriminator. A conflicting payload for a stored key fails
closed. Transport generation, physical attempt and clock time do not rename a
logical occurrence. Retain the reserved CommandRef of an unchanged GameSession through
reconnect and re-prove the current connection generation before any fresh
effect. [0313_character_gem_atelier.sql:36](../../apps/game-server/migrations/0313_character_gem_atelier.sql#L36) [actions.rs:235](../../crates/gameplay/durability/src/durability/character_atelier/actions.rs#L235) [DUR-03 reconnect](../architecture/DUR-03_ITEM_TRANSACTION_AND_ANTI_DUPLICATION_CONTRACT.md#L715)

### Historical acknowledgement and fresh purchases

A historical receipt probe takes the native occurrence lock and verifies the
full request binding and existing read/recovery authority. Player-trade recovery
can acknowledge a decision after either participant leaves. NPC trade preserves
its authorized replay before live conversation checks. Read access gives no
mutation authority. A superseded transport cannot publish a live reply. Any
fresh mutation must lock and prove current session, character lease, scope
and ownership for every participating actor as required by the native command,
or current typed job authority for an admitted recovery step. An ambiguous
commit remains unresolved until its owning proof gives a determinate outcome.
[player_trade.rs:417](../../crates/gameplay/durability/src/durability/player_trade.rs#L417) [NPC subtype trade](OTERYN_NPC_SUBTYPE_TRADE_V1.md#L8)

On Atelier replay, retain the immutable occurrence outcome for acknowledgement
only. For both wire versions, build all displayed gems, grades, vessel slots
and coupled revisions from one current, fenced owner read. Never send the
receipt's old holdings as current or mix them with newly read slots. Where a
coherent read or current transport publication proof fails, withhold the view
and use the owning resync path. Apply the same distinction to queries after
replay and to cached outcome refreshes. [character_atelier.rs:186](../../crates/gameplay/durability/src/durability/character_atelier.rs#L186) [atelier.rs:334](../../crates/gameplay/dispatch/src/gameplay_transport/atelier.rs#L334) [atelier.rs:539](../../crates/gameplay/dispatch/src/gameplay_transport/atelier.rs#L539) [v2.rs:249](../../crates/gameplay/dispatch/src/gameplay_transport/atelier/v2.rs#L249)

For a repeatable purchase that must survive a fresh admission, persist an
owner-issued intent/confirmation ID before the first effect. Bind it to the
account, character, world, command family and purchase payload. Keep its
pending or committed outcome discoverable by the authorized client or recovery
worker after credential and session replacement. Drome item and cosmetic
purchases must explicitly resume the retained ID when acknowledgement is lost.
A separately confirmed second purchase receives a new ID. A selector or a
new session command number cannot decide whether a request is a retry. Resolve
the outstanding intent through an owner-authorized status path before starting
a new occurrence when intent is ambiguous. Gate a legacy route lacking this
proof until the owning contract and protocol provide it. A fresh effect
always re-proves the new fence. [tibiadrome.rs:147](../../crates/gameplay/dispatch/src/gameplay_transport/tibiadrome.rs#L147) [tibiadrome.rs:523](../../crates/gameplay/durability/src/durability/tibiadrome.rs#L523) [arena_match.rs:107](../../crates/gameplay/durability/src/durability/arena_match.rs#L107)

Only the Game transaction owner may append. Enforce immutability with database
privileges and guards against update, delete, truncate and cascades. Holder
references must survive authorized lifecycle finalization through the applicable
retention and identity policy. Account erasure must process value dispositions
through the ledger before removing live holdings. No client, dispatch cache,
projection writer or admin agent can edit authoritative quantities directly.
Use the existing least-privilege migration roles, revoke public access, and
verify both direct and inherited privileges.

### Reason registry

The closed, versioned reason registry is owned by Game durability. The
implementation stores stable identifiers and constrains every entry to a
registered reason and an admitted operation family. Each registration specifies
allowed asset classes, signs, authority source, occurrence namespace and
reversal eligibility. Initial reason codes:

| Codes | Admitted cause |
| --- | --- |
| `OPENING_BALANCE`, `STARTER_GRANT`, `INITIAL_ENTITLEMENT` | Census, character bootstrap, or source-bound initialization. |
| `WORLD_MINT`, `REWARD_GRANT`, `CLAIM_REDEEM`, `PROGRESSION_CHANGE` | Admitted source, reward, claim, or progression occurrence. |
| `CUSTODY_TRANSFER`, `BANK_MOVEMENT`, `MARKET_SETTLEMENT`, `NPC_TRADE` | Custody, money movement, exchange or trade. |
| `ITEM_TRANSFORM`, `CRAFT`, `IMBUE`, `WHEEL_CHANGE`, `WHEEL_GIFT_ACTIVATION`, `ATELIER_CONVERSION`, `FORGE` | Domain transformations and their costs and outputs. |
| `STORE_DELIVERY`, `RESOURCE_USE`, `EXPIRY`, `FEE_BURN`, `FINAL_DISPOSITION` | Receipt-bound delivery, consumption, maturation/expiry, fee, or lifecycle disposition. |
| `ADMIN_ADJUSTMENT`, `OPERATION_REVERSAL` | Approved Game operator action with exact target and lineage. |

A reason and signed quantity alone cannot authorize a write. The typed cause
and exact receipt determine the valid deltas. Retire reason codes without reuse.

## Conservation, conversions and admission

For each `(world scope, holder kind, holder ID, value class, asset ID)`:

```text
authoritative holdings = COALESCE(SUM(committed signed ledger amounts), 0)
```

For a character holder this is the per-character sum across its current
locations. Account, guild, house, world and escrow scopes reconcile once against
their native owner. Acting-character attribution is never used to apportion a
shared balance.

- A unique item uses its global, typed `ItemInstanceId` as identity, with
  definition family/key/revision and live attributes checked separately. At
  most one live custody root may resolve it across every world and holder,
  even if each holder's sum independently matches. A native Character-local
  ID such as a revealed gem uses the originating CharacterId and native ID.
  Preserve that origin namespace for lineage. Reconciliation verifies graph
  uniqueness and absence of duplicate live identities independently of sums.
- Fungible holdings use the typed definition family, production key and an
  admitted equivalence of pinned revisions, subtype and binding/variant
  attributes. Default to distinct keys unless the native owner proves the
  same usable asset and merge compatibility. Record exact source/destination
  instance edges for split or merge. A stack instance still has unique custody.
  A stash or market aggregate must use the same admitted fungibility rule.
- Each identity-bearing subasset follows the parent across custody: charges,
  tier, imbue slot, fluid kind, key number and any admitted state changing
  usability. Record the typed state or its exact proof alongside the
  instance. Check fluid and numbered-key values against the current owner
  relations. A change of subtype posts old/new state legs, with exact before
  and after proof even when quantity and parent identity remain constant.
  A replacement debits the old identity, credits a fresh identity, and
  links permitted subassets to the replacement's native transaction proof.
  [0010_item_mint_ground.sql:12](../../apps/game-server/migrations/0010_item_mint_ground.sql#L12) [0560_item_fluid_states.sql:12](../../apps/game-server/migrations/0560_item_fluid_states.sql#L12) [0086_item_keys.sql:12](../../apps/game-server/migrations/0086_item_keys.sql#L12)

Moving within a holder preserves its sum. An ownership move posts opposite legs.
Slot/unslot records the Wheel custody transition under the same transaction
owner. A gem that stays with the same holder counts once. A transform of a
holding with equal old/new quantity still posts paired legs. Dismantling
currently refuses an occupied socket. A future rule allowing it must clear
the socket and consume its gem in the same transaction. A reference can never
restore a gem. [atelier.rs:242](../../crates/gameplay/progression/src/atelier.rs#L242)

All local inputs and outputs of split, fuse, move, player trade, transfer,
imbue, craft, exchange, NPC trade, store delivery, Wheel slot/unslot and Forge
commit together. Each enrolled writer must publish a lock graph and modes.
Preserve the native order of recovery/admission, scope and session fences, any
native book/advisory prefix, occurrence serialization and domain parent/child
locks. Take the policy locks before native mutation work, in a common prefix
after the admission/authority precheck and before domain locks. Acquire global
then World rows in action-key order using `FOR SHARE` for execution and
`FOR UPDATE` for an authorized policy change. Control acquires its audit and
binding locks without taking gameplay/book locks in the reverse order.
Hold authoritative fences and policy locks through commit.

Keep the coin market's per-World advisory book lock before either its
offer-then-bank prepare path or its bank-then-offer finish path. Keep item
market's `FOR NO KEY UPDATE` where the native owner uses it to coexist with
inbox foreign-key locks. [0191_market_settlement.sql:303](../../apps/game-server/migrations/0191_market_settlement.sql#L303) Preserve trade's occurrence lock and both participants'
native lock order. Within order-independent tiers use canonical keys, sorting
by scope, owner type and primary key. Serialize would-be inserts by the locked
parent or native occurrence lock. An adapter that cannot compose these edges
requires a reviewed unified order before activation. [coin_market.rs:99](../../crates/gameplay/durability/src/durability/coin_market.rs#L99) [prepare.rs:119](../../crates/gameplay/durability/src/durability/coin_market/prepare.rs#L119) [finish.rs:85](../../crates/gameplay/durability/src/durability/coin_market/finish.rs#L85) [finish.rs:196](../../crates/gameplay/durability/src/durability/coin_market/finish.rs#L196) [character_progression.rs:702](../../crates/gameplay/durability/src/durability/character_progression.rs#L702) [player_trade.rs:417](../../crates/gameplay/durability/src/durability/player_trade.rs#L417)

Check balances, capacity, immutable bindings and expected revisions under the
locks. Refuse stale plans, negative holdings, overflow, invalid custody,
conflicting keys and missing destinations before commit. Bounded retries after
a proven rollback keep the same identity. Lost commit acknowledgement follows
the historical receipt protocol. Publish outcomes and projected value only
after commit and under the current transport generation. A missing value
revision or delta gap requires explicit resync or a replacement snapshot,
without repeating the mutation. A cache or snapshot supplies no durable
write input.

### Input proof and receipt ownership

| Transition | Authoritative input and output |
| --- | --- |
| Game outbound coin market, gift or store payment | Persist the exact Game intent and funded escrow where required, then call Platform outside the transaction. Bind external idempotency key and request digest to the Game operation. Consume the exact accepted Platform result and post any local escrow, pending delivery, settlement, or refund allowed by that owning contract. A timeout preserves the hold or pending intent until authoritative resolution. |
| Platform-driven Bazaar commands | Game verifies the authenticated, typed Platform intent and the required prior **Game** decision, binding or custody proof for that transition. ReturnBazaarItem takes the admitted escrow/return intent, moves native custody and emits its Game terminal decision and outbox. Gold payout requires the exact successful prior Game delivery or ownership-transfer proof and digest. It commits gold custody, decision and outbox together. No Platform settlement receipt is a prerequisite for either Game decision. [items.rs:154](../../crates/gameplay/durability/src/durability/bazaar/items.rs#L154) [gold.rs:405](../../crates/gameplay/durability/src/durability/bazaar/gold.rs#L405) [Bazaar authority](OTERYN_GAME_BAZAAR_AUTHORITY_V1.md#L89) |

Each transition has one owning local PostgreSQL transaction. External network
work stays outside it. Unresolved or contradictory inputs cannot authorize a
grant, release or duplicate decision. No distributed transaction is introduced.

Login and reconnect load holdings only from the current authoritative rows in
a consistent fenced read. Resync and presentation can project that committed
state. Runtime snapshots, receipt payloads and saved client views cannot seed
holdings. Reuse `game_durability_reconnect_sessions.current_generation`
[0001:27](../../apps/game-server/migrations/0001_admission_reconnect_journal.sql#L27),
the locked scope/lease/session checks
[character_progression.rs:462](../../crates/gameplay/durability/src/durability/character_progression.rs#L462)
and root checks
[character_progression.rs:670](../../crates/gameplay/durability/src/durability/character_progression.rs#L670).
Reconnect advances authority using the existing locked transition
[reconnect_commit.rs:183](../../crates/gameplay/durability/src/durability/fresh_admission/reconnect_commit.rs#L183).
The existing Atelier read already joins current Atelier state with Wheel slots
[character_atelier.rs:380](../../crates/gameplay/durability/src/durability/character_atelier.rs#L380).
Apply the same guarantees across all value readers. Background conversions use
the owning job/node/recovery or scope proof plus an immutable admitted occurrence
and current custody locks.

Every value grant reachable from login, reconnect, migration, backfill or
“ensure defaults” uses a durable grant-once key based on source, canonical holder
and entitlement or explicitly admitted period. Adopt existing historical
grant-once markers into the ledger operation identity before enabling the new
writer. For an already consumed grant, retain its completed identity or seed
a no-effect completion receipt. Count current effective holdings, including
the legitimate implicit defaults below. A completed grant never authorizes a second credit.

### Effective defaults and offline settlement

Before enrollment or first post-cutover use, materialize proven implicit
holdings and their completed grant markers once under the native parent lock.
A never-initialized character's absent build row represents 2,520 stamina
minutes and 43,200 offline-training pool seconds. Open those effective units
through the build owner after proving absence is legitimate. A present
depleted budget is zero. An absent expected row after initialization is an
integrity failure. Materialization at opening preserves the effective holding
and uses the single opening credit. A genuinely new post-opening character
receives one source-keyed initialization grant. [offline_training_state.rs:12](../../crates/gameplay/durability/src/durability/offline_training_state.rs#L12) [offline_training_state.rs:54](../../crates/gameplay/durability/src/durability/offline_training_state.rs#L54) [first_entry.rs:186](../../crates/gameplay/dispatch/src/gameplay_transport/composed_admission/first_entry.rs#L186)

Each `loop_training` offline settlement uses the proven predecessor logout,
its build occurrence and lease marker, bound to the successor settlement
marker. Take the parent/fence and bind the interval once, irrespective of
admission retry. Debit spent pool, credit regenerated stamina and grant skill
progress in the same owning transaction. Two distinct eligible predecessor
intervals may each settle. A missing or unproven interval grants no offline
progress. [loop_training.rs:265](../../crates/gameplay/durability/src/durability/loop_training.rs#L265) [loop_training.rs:285](../../crates/gameplay/durability/src/durability/loop_training.rs#L285) [mod.rs:225](../../crates/gameplay/dispatch/src/gameplay_transport/loop_training/mod.rs#L225)

For Captain Iglue's chest use `(WorldId, ChannelId, item/source, reset epoch)`.
A proven first missing stock row or reset sentinel represents the native full
stock of one letter and twelve salmon until that epoch's first consumption.
Materialize the flags and their initial/restock proof in the stock owner
without changing the effective value. A depleted flag stays depleted in that
epoch. A later admitted reset retires any remaining prior-epoch stock and
grants the new stock once under the world/channel epoch fence. Include the
existing collection and reset triggers in the guard path. [captain_stock.rs:21](../../crates/gameplay/durability/src/durability/reward_claim_mint/quest/captain_stock.rs#L21) [3342_captain_iglue_chest_stock.sql:63](../../apps/game-server/migrations/3342_captain_iglue_chest_stock.sql#L63) [3342_captain_iglue_chest_stock.sql:79](../../apps/game-server/migrations/3342_captain_iglue_chest_stock.sql#L79)

### Opening balances and mixed cohorts

A census, proof, opening entry and permanent enrollment marker commit together
under the canonical holding lock. The opening identity is the ledger contract
family plus canonical `(scope, holder kind, holder ID, value class, asset ID)`.
It is independent of rollout package, attempt, census partition and deployment
or migration epoch. Aggregate a holding's census sources under the key before
posting its opening amount. Lock and mark zero holdings too. For a holding first
created after its scope activates, establish the zero pre-state and record its
first grant normally. A recognized default is resolved before either step.
Re-enrollment or a different cutover label may validate the existing marker
but cannot post another opening. A genuine new native source period uses a new
source occurrence, never a replacement enrollment namespace.

During staged rollout, the same transaction locks both sides and captures every
signed delta in the immutable operation proof under one operation identity.
Post counted ledger entries for the holdings whose activation marker is already
effective. Pre-enrollment legs stay in the native proof, extended in that same
transaction if needed to retain the exact delta, asset and holder. Never sum or
back-post those historical legs. A mixed-cohort conversion keeps the full pair
in proof and obeys existing domain conservation. When the second holding opens,
its census includes only current effective value at the serialized cut,
including any surviving output. A consumed asset opens at zero. From that cut
forward that holding also posts counted legs. This applies in either direction,
including Atelier gem/fragment conversions and guild payouts/claims.

Quiesce incompatible writers, fence the old route and serialize activation and
all dependent operations on the same owner locks. A competing operation sees
either the full before-cut or the after-cut coverage for each locked holding.
A crash resumes from committed enrollment markers. Unclassified custody,
missing implicit-default proof or unmatched native deltas blocks activation.
Never expose a partial cohort census as passed reconciliation.

## Detection and response

### Operational reconciliation and work limits

For each enrolled holding compare its authoritative value and ledger prefix at
one PostgreSQL snapshot. Use a transactionally advanced, per-holding ordered
checkpoint to serve exact prefix totals with a bounded tail. Verify the
checkpoint independently by paging append-only entries in that per-holding
sequence through a fixed committed watermark and accumulating the exact total.
Publish evidence for a range only when its holding read and checkpoint/tail
have the same cut. Incomplete verification can resume by durable cursor but
cannot report a pass. At the same cut verify custody uniqueness and subasset
state, including missing or extra stock, exact fluid kind and key number.
Flag overdue sweeps and excess true issuance by world, holder, command, class
and reason. Exclude openings, ordinary transfers and approved compensation
from mint-rate counts. Alerts are restricted read-only evidence with a trace
and watermark. Telemetry limits cannot drop mandatory ledger or outbox rows.

Each enrolled semantic operation must register finite maxima for ledger legs,
source/descendant rows read and written, outbox and receipt bytes, lock wait,
statement and total transaction time, and retry and queue depth. Derive the
caps from its largest admitted input and enforce before excessive work, with
pre-commit validation and explicit retryable backpressure or domain refusal.
Batch legs and checks within each native atomic unit. Preserve house
disposition's 100-item steps and 2,000-item census [house_transfer.rs:3](../../crates/gameplay/housing/src/house_transfer.rs#L3), mail's 499-item parcel
boundary, and the market worker's at-most-100-offer batch. Reduce the market
job's staged batch where needed, preserving per-offer atomicity.
Tibiadrome ranking uses frozen rotation/eligibility and deterministic rank
inputs with bounded, resumable publication keyed by world, rotation and
recipient. Record publication progress and ensure each player's award and
ledger post commit together. Do not split single player conversions or trade
transactions to fit a cap. [settlement.rs:447](../../crates/gameplay/durability/src/durability/market/settlement.rs#L447) [tibiadrome.rs:395](../../crates/gameplay/durability/src/durability/tibiadrome.rs#L395) [0424_mail_parcels.sql:22](../../apps/game-server/migrations/0424_mail_parcels.sql#L22)

Before activation, submit measured p95/p99 commit and lock latency, WAL bytes
and worst-case leg and row counts for buys, trade, nested moves, mail and jobs.
Include concurrent control flips, bulk work and a busy reconciliation key.
The owning route's review accepts numerical leg/row/time/retry ceilings and
latency/WAL budgets before enabling the cohort. If a supported input cannot
complete within those bounds, fix composition or keep that cohort disabled.
No hot write requires an unbounded history sum.

### Command controls and targeted reversal

- Persist `game_value_command_controls` under Game control. Pre-create
  global and World policy rows for every admitted action, even if the
  global row currently allows execution. Absent or unreadable policy fails
  closed. Apply global deny before World policy using the transaction lock
  modes above. All ingresses for the same effect use the same registered
  keys. Disable blocks fresh effects once it commits. Receipt probes and
  strictly bound recovery of admitted work remain available to resolve
  existing holds. Recovery cannot originate new work.
- Register both disable and re-enable with the
  [ADM-01](../architecture/ADM-01_ADMIN_CONTROL_PLANE_CONTRACT.md#L71)
  catalogue and actual Game admin verifier/agent before first production
  enrollment. Use Game-side R3 authorization for World scope and R4
  for service-wide scope, binding the expected policy revision, target and
  operator reason to the request. Commit the policy revision and
  `admin_command_ledger` audit together. Verify real agent execution through
  both commands. No deploy or client negotiation is needed to flip an
  already-admitted switch. [verifier.rs:29](../../crates/admin/agent/src/verifier.rs#L29)
- Targeted reversal uses the same owner and a fresh idempotent operation
  linked to the original operation and exact legs. Use a separately
  registered ADM-01 R4 action with dry-run digest, reason, step-up,
  independent approval and audit. Under current locks revalidate lineage,
  custody tree, subtype/attributes, state revisions, quantity and destination
  headroom. For fungible outputs, a balance that recovers after a spend is
  insufficient. Require native evidence proving which output units or their
  exact descendants remain available. Conservatively refuse when a merge,
  spend, transfer or transformation breaks that proof. If restoration needs
  a new instance, link the fresh ID and exact state to the original and post
  all required subasset legs. Commit all eligible inverses together. Failed
  or ambiguous cross-authority compensation remains under its owning
  recovery contract. Reversal never edits history or rolls back a world.

## Error vocabulary and failure scenarios

Use the [Foundation Error Vocabulary](FOUNDATION_ERROR_VOCABULARY.md) and
[Game error registry](OTERYN_GAME_ERROR_CODE_REGISTRY.json). These codes are
Game durability diagnostics. The owning command retains its registered wire
disposition or typed refusal. A future wire code requires FND-02 registration.
Diagnostics use redacted detail, UTC time and correlation trace, with only
the permitted scope fields. Ledger IDs, identities and binding digests stay in
restricted evidence and never appear as raw diagnostic or client payloads.

| Game code and category | Progression and durable result |
| --- | --- |
| `E3013 VALUE_LEDGER_STALE_FENCE` · `STALE_GENERATION` | Terminal for the attempt. No new effect. Re-prove current session, lease, runtime scope or job authority. |
| `E3014 VALUE_LEDGER_IDEMPOTENCY_CONFLICT` · `CONFLICT` | Terminal for the submitted binding. Resolve the original immutable result before opening a genuinely new occurrence. |
| `E3015 VALUE_LEDGER_COMMAND_DISABLED` · `CANCELLED` | Terminal for fresh execution. No new legs. Retry only after enablement and current authority are proven. Historical results remain queryable. |
| `E3016 VALUE_LEDGER_INVARIANT_FAILED` · `INTERNAL_UNAVAILABLE` | Terminal for the attempt. Roll back mismatched writes. Alert and contain an existing mismatch or inconclusive census until Game resolves it. |
| `E3017 VALUE_LEDGER_REVERSAL_CONFLICT` · `CONFLICT` | Terminal for the reversal plan. No partial compensation. Game must re-plan and reauthorize against current custody. |
| `E3012 DURABILITY_TRANSACTION_FAILED` · `INTERNAL_UNAVAILABLE` | Retryable transaction setup failure only, including failure to open the transaction or install its timeouts. Retry through the owning operation. |
| `E3018 VALUE_LEDGER_TRANSACTION_ROLLED_BACK` · `INTERNAL_UNAVAILABLE` | Typed `RolledBack` for a proven abort on a transient transaction error. All effects absent. Retry within budget with the same identity and current authority. Domain refusals retain their existing errors. |
| `E3019 VALUE_LEDGER_COMMIT_UNKNOWN` · `INTERNAL_UNAVAILABLE` | Typed `CommitUnknown`. Retry only the bounded, authorized receipt reconciliation with the original binding. No write retry until the owner proves the original did not commit and cannot still commit. A committed receipt returns the original acknowledgement. |

The matrix uses the [Foundation Failure Scenario Catalogue](FOUNDATION_FAILURE_SCENARIOS.md).
`PASS` here describes architectural coverage in this proposal. The named
implementation tests remain gates in the rollout and supply runtime evidence.

| Applicable scenario | Architecture disposition and named evidence |
| --- | --- |
| `FS-VALUE-RELOG-RESTORE`, `FS-SNAPSHOT-DELTA-MISMATCH` | `PASS`. Conservation and historical acknowledgement require authoritative coherent reload, generation-gated publication and explicit resync at a revision gap. **Wheel activation and replay** covers both wire variants, historic acknowledgement, current query and stale snapshot publication. |
| `FS-STALE-GENERATION`, `FS-LEASE-RENEW-TIMEOUT`, `FS-CHANNEL-SPLIT-OWNER`, `FS-CHANNEL-DRAIN` | `PASS`. The transaction lock graph holds the exact current lease, scope and session through commit. Admission cannot adopt a stale owner's value. **Ledger and operator gate** races replacement and **Custody, escrow and relog** resolves committed work on disconnect/drain. |
| `FS-DUPLICATE-LOGIN`, `FS-ADMISSION-VALIDATION-COMMIT-ELIGIBILITY-CHANGE`, `FS-RECONNECT-CREDENTIAL-REPLAY`, `FS-RECONNECT-PREPARE-COMMIT-ELIGIBILITY-CHANGE`, `FS-RECONNECT-COMMIT-RESPONSE-LOSS`, `FS-GAMENODE-SESSION-CONTINUITY-AMBIGUOUS` | `PASS` at the value boundary. Current admission proof remains required at commit, and a prepared or ambiguous successor can neither write nor publish current value. Reconcile an admitted occurrence before publication under the accepted admission/reconnect owner. **Wheel activation and replay** and **Defaults, partial claims and purchase recovery** cover that boundary. |
| `FS-DUPLICATE-COMMAND` | `PASS`. Native namespace and historical acknowledgement preserve a reserved CommandRef on same-session reconnect. The cross-session purchase rule uses retained intent. **Custody, escrow and relog** and **Local conversion and paid arrival** cover player/NPC receipt recovery. **Wheel activation and replay** covers unchanged CommandRef across reconnect, and **Defaults, partial claims and purchase recovery** distinguishes retry from a deliberate purchase. |
| `FS-DB-OUTBOX-BOUNDARY`, `FS-AUDIT-MUTATION-MISMATCH`, `FS-AUDIT-OUTBOX-BACKLOG`, `FS-EVENT-DUPLICATE-DELIVERY`, `FS-EVENT-OUT-OF-ORDER` | `PASS`. One local commit owns holdings, legs, receipts and required outbox. Consumers retain their existing delivery rules. **Ledger and operator gate** and **Commercial proof direction** inject partial-write and commit-response loss, delay and replay publication, and assert no lost or repeated effect. |
| `FS-VALUE-OPENING-REPLAY`, `FS-VALUE-IMPLICIT-DEFAULT`, `FS-VALUE-PARTIAL-CLAIM` | `PASS`. Permanent opening identity, effective defaults and remaining units govern the locked census. **Custody, escrow and relog** and **Defaults, partial claims and purchase recovery** cover interruption, mixed sides, epoch restart, depleted stock and partially redeemed awards. |
| `FS-VALUE-GIFT-ACTIVATION-LOSS` | `PASS`. Readiness and the durable activation decision commit before publication. **Wheel activation and replay** covers restart between hit, publication and the later clock checkpoint. |
| `FS-VALUE-COMMAND-DISABLED`, `FS-VALUE-REVERSAL-CONFLICT` | `PASS`. Shared execution checks serialize with disable, admitted recovery remains available, and reversal requires exact lineage. **Ledger and operator gate** and **Reversal lineage** exercise concurrent control requests, spend races and retry. |
| `FS-QUEUE-SATURATION`, `FS-SLOW-CLIENT`, `FS-REVISION-MISMATCH`, `FS-CLOCK-SKEW` | `PASS` at the value boundary. Work caps cause explicit refusal, publication can resync without repeating a write, revision mismatches fail closed, and source epochs and durable clock checkpoints own time-based grants. **Ledger and operator gate**, **Wheel activation and replay** and **Defaults, partial claims and purchase recovery** cover capped contention, stale delivery/revisions, and duplicate or stale clock checkpoints. |
| `FS-POSTGRES-UNAVAILABLE` | `PASS`. Without a durable transaction or receipt probe, no fresh effect or guessed outcome is allowed. **Ledger and operator gate** covers setup and unknown-commit recovery. **Commercial proof direction** covers foreign timeout with held custody. |
| `FS-ANALYTICS-TELEMETRY-OVERFLOW`, `FS-ANALYTICS-PRIVACY-POLICY`, `FS-DETECTOR-FALSE-POSITIVE`, `FS-INVESTIGATION-MUTATION-ATTEMPT` | `PASS` at the ledger boundary. Detection reads restricted evidence using read-only authority. Telemetry failure cannot discard authoritative legs. **Ledger and operator gate** tests overflow and denied mutation, and **Reversal lineage** requires independently approved Game control even after an alert. |

The following scenarios are `NOT_APPLICABLE` to this ledger's implementation
scope. [Authority and scope](#authority-and-scope) and the admission rules
consume their accepted owners.

- Admission credentials and trust: `FS-PLATFORM-UNAVAILABLE`,
  `FS-GATEWAY-AFTER-REDEEM`, `FS-ADMISSION-GRANT-REPLAY`,
  `FS-RECOVERY-GRANT-ISSUANCE-AMBIGUITY`,
  `FS-RECOVERY-OWNERSHIP-WORLD-CHANGE` and `FS-KEY-ROTATION`.
- Runtime protection and content/client lifecycle:
  `FS-REENTRY-PROTECTION-REARM-FAILOVER`, `FS-WORLD-BUNDLE-CORRUPT` and
  `FS-CLIENT-CUTOVER-ROLLBACK`.

## Rollout packages

Each package is one implementation PR after independent contract review.
Migration numbers are **allocated by the coordinator**. Each package runs a
real PostgreSQL/dispatch or operator-entry test red and then green. If staging
already has the behavioral safeguard, keep that assertion and require the new
ledger/proof or recovery assertion to go red on the base.

Before the first production enrollment, deploy functioning reconciliation
for the affected scope and register the typed disable and re-enable actions
through the actual ADM-01 verifier, Game agent and Game control path. Exercise
an operator toggling a real command across primary and alternate ingress.
Reversal may arrive later. Each affected package must register or confirm
finite work and latency budgets in its owning route and provide measured
evidence at the maximum supported write set.

### Activation gate and pulled-forward dependencies

For each cohort, attach the writer manifest and lock graph and qualify every
writer reaching any enrolled holding, including cross-package callers and
scheduled and recovery work. Pull forward adapter **composition and proof for
the touched legs**, then enroll the other holding classes at their own cut.
If a prerequisite cannot be pulled forward, keep that cohort disabled.
Run a complete operational opening reconciliation before enabling, check
the post-activation checkpoint, and keep scheduled detection running. Investigate
and contain discrepancies before proceeding to the next cohort.

- **Item and gold activation.** Pull forward the ledger composition of Atelier
  fees, gem dismantle fragment outputs and scroll burns, native Forge/craft
  and imbue inputs/outputs, store and Bazaar delivery/settlement, Drome item
  and cosmetic purchases, paid travel and Coffin payment, prebilled rewards,
  house/guild/coin escrow and all item/fee paths in the writer map. Run the
  incident relog harness and historical-reply test with mixed gem/item
  coverage before this activation. A route lacking required replay identity
  or compatible protocol stays withheld until its owning package qualifies it.
- **Wheel and Forge activation.** Re-run paid material and fee composition
  with both sides enrolled. Enroll durable Gift of Life activation only with
  the hit owner and replacement admission proof. Forge legacy custody needs
  a separately proved disposition before any legacy opening.
- **Commercial, rewards and progression activation.** Pull forward linked
  claim/expiry, lifecycle and read-triggered writers for any affected holding.
  Freeze Tibiadrome rotation eligibility and ranking inputs before resuming
  bounded award publication. Prove no mint replay when a prior cohort's
  winner, claim, payment or delivery already settled.

| Order and package | Migrations (numbers allocated by the coordinator) | PostgreSQL or owning-route test to run red then green |
| --- | --- | --- |
| 1. Foundation, controls and operational reconciliation | Append-only entries and checkpoints, immutable binding where required, reason registry, enrollment markers, policy rows, access/guard indexes, reconciliation cursor and ADM-01 disable/re-enable registration through its owner. | **Ledger and operator gate.** Reject ledger-only and holding-only mutations, prove stale-authority rejection and distinguish setup failure, proven rollback and unknown commit. Exercise a real admin-agent disable and re-enable against concurrent execution and allowed admitted recovery. Inject queue/lock saturation and prove bounded refusal. Detect mismatched holdings, anomalous issuance and stalled reconciliation before the first enrollment. |
| 2. Item custody and gold | Item, subasset and money census and paired proof guards for the writer map, including bids, rent, disband and market/house/Bazaar holds. Include cross-package migrations needed by the activation gate. | **Custody, escrow and relog.** Test fresh/partial/wrapped/exhausted charges, fluid fill/drain, numbered-key mint and effective key checks, stack split/merge and replacement lineage. Trade both participants' nested contents, walk a maximum legal parcel, disconnect after commit and recover its receipt. Open pending bids, payouts and each offer/operation/sale hold, including a Bazaar paid residual and reserved headroom. Prove bid reserve/refund/win, rent debit/letter, disband and partial claim, remote timeout, settlement and refund. For mixed cohorts, convert from enrolled to unenrolled and in reverse, crash/restart and attempt a second opening under a different label. Run Wheel's relog and historical replay tests before affected item/fee activation. |
| 3. Wheel and Atelier | Gem, grade, scroll, task/pilgrimage and Gift of Life opening and guard links. Add durable hit occurrence proof and fenced readiness/cooldown transition before publication. | **Wheel activation and replay.** Refuse dismantling a slotted gem, then unslot and convert once. Fresh login and reconnect show no restored gem, one fragment credit and no stale slot. Replay the earlier reveal after dismantle in both wire versions and query current holdings. Assert immutable acknowledgement, same-session CommandRef replay under the replacement generation, current playable state and unchanged holdings. Drop a delta or change the visible revision, then resync without repeating the mutation. Consume a starter before retrying initialization. Verify all five consumed scroll rights, Task Board, pilgrimage and grade budget. Through a qualifying hit, crash after durable activation and before the deferred checkpoint, including before rescue publication. Admission recovers the committed effect once and cannot rearm early. |
| 4. Forge, crafting, NPC and imbuement | Native dust/limit, tier, imbuement and checkpoint census, legacy wallet disposition proof, paid travel/teleport and cancellation guards and conversion links. | **Local conversion and paid arrival.** Inject failure after one staged leg for dust/core/item, craft, trade or imbue and observe all-or-nothing. Test NPC subtype binding and replay after conversation/session changes. Recover a paid or quest arrival after restart, and verify exact one-time placement consumption or death cancellation. |
| 5. Store, coin market and commercial custody | External intent/receipt links, paid pending right and item claim/restore guards, cosmetic and blessing grants, and house sale/Bazaar proof links as needed. | **Commercial proof direction.** Lose a Platform payment/settlement reply and recover exactly one delivery, with full-then-freed Inbox and duplicate claim/restore. Check active cosmetic deletion and ordinary and Store blessing ownership. Drive Bazaar item return and gold payout from the admitted intent and required prior Game proof, and verify exact Game decisions/outbox and custody without requiring a Platform settlement receipt. |
| 6. Prey, hunting, timed effects and rewards | Offline training/implicit-default, stock, hunting, Prey, token, reward/pity and timed-budget census. Adopt native period/source keys, remove direct token provisioning, and add bounded Drome publication and retained purchase intent through its owning protocol route. | **Defaults, partial claims and purchase recovery.** Settle two distinct predecessor logout intervals, retry both, and assert effective stamina, pool and skill accounting. Test never initialized, depleted and missing expected defaults and chest reset across Channels. Open a partially claimed Drome potion award and pending Monk/Grizzly/Soul War claims. Resume a lost Drome acknowledgement after fresh admission and confirm a deliberate second purchase separately. Race rotation publication/resume, Instant Reward Access, reward claims, Coffin recovery, effect checkpoints, and old session writes. Verify ordinary blessing death consumption with no copy debit. |
| 7. Remaining progression, account lifecycle and coverage | Census hazard, title, cosmetic, proficiency and mastery rights, remaining quest balances and finite sources. Link final-disposition and erasure proofs. | **Progression and closure.** Prove Soulseal spend with entry and species completion grant, independent Task Board track deltas, first-drop pity and reset, native entitlement replacement and account finalization against seeded live rights and an already consumed historical grant. Exercise direct SQL and role bypass refusal. |
| 8. Targeted reversal and anomaly review | Reversal linkage/uniqueness if staged with foundation, restricted disposition records and separate ADM-01 reversal registration through its owner. | **Reversal lineage.** Reverse a selected operation once through the approved admin route. Prove a replacement's exact identity/attribute lineage. Refuse rollback of a merged output followed by a spend and unrelated replenishment unless lineage still proves the original units. Race reversal with a competing spend and retry the same admin request. |

For every package, retain evidence that the DB-backed tests reached real
owning routes, including required restart and reconnect schedules. Preserve
the logical keys across expansion, enforcement and rollback procedures.
Incompatible rollback writers remain fenced under DUR-02.

## Contract compatibility and registration

| Existing owner contract | Integration |
| --- | --- |
| [COIN_MARKET_GAME_V1](COIN_MARKET_GAME_V1.md#L34) | Link the existing conserved local bank, fee and escrow events to the operation. Preserve the immutable Platform request/recovery workflow. |
| [COIN_TRANSFER_GAME_V1](COIN_TRANSFER_GAME_V1.md#L3) | Platform settles coin gifts. Game re-proves sender authority and consumes the receipt. |
| [OTERYN_COIN_PURCHASE_V1](OTERYN_COIN_PURCHASE_V1.md#L3) | Platform owns payer, order and wallet. Game keeps current quote and read semantics. |
| [PLATFORM_COIN_WIRE_V1](PLATFORM_COIN_WIRE_V1.md#L3) | Keep the accepted single transfer class, no World wallet key and existing receipt/idempotency shape. |
| [OTERYN_GAME_BAZAAR_AUTHORITY_V1](OTERYN_GAME_BAZAAR_AUTHORITY_V1.md#L19) | Preserve Game-owned custody, Game decision and outbox. Verify the authenticated Platform intent and required prior Game proof for returns and payouts. |
| [HOUSE_CONTENTS_DISPOSITION_V1](HOUSE_CONTENTS_DISPOSITION_V1.md#L29) | Preserve owner-bound reclaim, wrapping and destination rules. Every local disposition step posts its whole write set. |
| [OTERYN_NPC_SUBTYPE_TRADE_V1](OTERYN_NPC_SUBTYPE_TRADE_V1.md#L8) | Keep existing subtype request binding, same-transaction custody/payment proofs and replay semantics. |

Game-only internal semantics and diagnostics are registered here, in the
Game error code registry and in the foundation failure catalogue. This
proposal registers no new capability, wire message, event export or resource
limit. The rollout requires owning-route resource limits, ADM-01 action/schema
review and an owner-approved FND-02 change wherever a repeatable purchase lacks
a durable confirmation and status path across fresh admissions. The
[cross-repository contract lock](CROSS_REPOSITORY_CONTRACT_LOCK.json) pins
immutable merged external revisions. No lock entry is required for this
proposal. A later change to a Platform coin, store, Bazaar or admin interface,
or a new Atlas export, requires coordinated owner review. Update the owning
producer/consumer schemas, fixture/projection or event registries and the
cross-repository lock for any resulting immutable revision at that time.

### Decisions for independent review

- Verify legacy Forge retirement proof in the deployment and approve the
  disposition of any unexplained legacy rows before census.
- Confirm durable non-character holder and retention rules, including the
  account-closure identity reference and legal holds.
- Confirm ADM-01 command allocation, exact permissions and review thresholds
  for disable, re-enable and reversal, including permitted replacement assets.
- Approve initial reconciliation cadence, alert baselines and cohort cutover
  budgets before package activation.

## Migration audit index

The following declarations match the baseline migration search for named
ledger, audit, idempotency and grant tables. These include control and
security evidence whose native purpose remains authoritative. Equivalent
domain entries and receipt-backed idempotency are cited in the holding and
proof inventory above.

- `game_durability_recovery_grant_consumptions` [0001:127](../../apps/game-server/migrations/0001_admission_reconnect_journal.sql#L127).
- `game_durability_session_use_ledgers` [0002:170](../../apps/game-server/migrations/0002_fresh_admission_authority.sql#L170).
- `game_character_audit_outbox` [0005:65](../../apps/game-server/migrations/0005_character_authority.sql#L65).
- `game_character_audit_legal_holds` [0005:157](../../apps/game-server/migrations/0005_character_authority.sql#L157).
- `game_control_scope_grants` [0006:43](../../apps/game-server/migrations/0006_node_boot_control_plane.sql#L43).
- `game_item_audit_outbox` [0010:121](../../apps/game-server/migrations/0010_item_mint_ground.sql#L121).
- `game_account_achievement_grant_requests` [0021:26](../../apps/game-server/migrations/0021_account_achievements.sql#L26).
- `game_spell_item_audit_outbox` [0034:144](../../apps/game-server/migrations/0034_spell_item_transactions.sql#L144).
- `game_character_equipment_audit_outbox` [0035:50](../../apps/game-server/migrations/0035_character_equipment.sql#L50).
- `game_spell_premium_security_audit` [0040:27](../../apps/game-server/migrations/0040_spell_premium_projection.sql#L27).
- `game_spell_item_temporal_audit` [0045:46](../../apps/game-server/migrations/0045_spell_item_temporal.sql#L46).
- `game_world_party_audit_outbox` [0046:60](../../apps/game-server/migrations/0046_world_parties.sql#L60).
- `game_control_field_policy_grants` [0048:3](../../apps/game-server/migrations/0048_spell_field_world_policy.sql#L3).
- `game_native_map_item_audit` [0049:31](../../apps/game-server/migrations/0049_native_map_item_initialization.sql#L31).
- `game_spell_field_temporal_audit` [0050:52](../../apps/game-server/migrations/0050_spell_item_temporal_chain.sql#L52).
- `game_premium_security_audit` [0057:30](../../apps/game-server/migrations/0057_premium_semantic_conflict.sql#L30).
- `game_account_bank_audit_outbox` [0071:177](../../apps/game-server/migrations/0071_account_bank.sql#L177).
- `game_account_bank_audit_legal_holds` [0071:201](../../apps/game-server/migrations/0071_account_bank.sql#L201).
- `game_control_house_scope_grants` [0074:91](../../apps/game-server/migrations/0074_house_scope_handoff.sql#L91).
- `game_type2_audit_activation` [0079:32](../../apps/game-server/migrations/0079_type2_audit_activation.sql#L32).
- `game_character_pvp_ledger` [0081:38](../../apps/game-server/migrations/0081_pvp_state.sql#L38).
- `game_character_starter_grants` [0128:88](../../apps/game-server/migrations/0128_item_loop_move.sql#L88).
- `game_house_audit_outbox` [0143:121](../../apps/game-server/migrations/0143_house_ownership.sql#L121).
- `game_item_tier_audit` [0156:17](../../apps/game-server/migrations/0156_forge_item_tiers.sql#L17).
- `game_house_disposition_audit_outbox` [0178:47](../../apps/game-server/migrations/0178_house_disposition.sql#L47).
- `game_character_stash_audit_outbox` [0189:64](../../apps/game-server/migrations/0189_supply_stash.sql#L64).
- `game_control_activity_scope_grants` [0247:34](../../apps/game-server/migrations/0247_boss_activity_assignment.sql#L34).
- `game_task_board_item_grants` [0621:10](../../apps/game-server/migrations/0621_task_board_custody.sql#L10).
- `game_task_board_stash_audit_proofs` [0621:49](../../apps/game-server/migrations/0621_task_board_custody.sql#L49).
- `game_task_board_cosmetic_grants` [0621:551](../../apps/game-server/migrations/0621_task_board_custody.sql#L551).
- `admin_command_ledger` [0956:12](../../apps/game-server/migrations/0956_admin_control_plane.sql#L12).
- `admin_idempotency` [0956:50](../../apps/game-server/migrations/0956_admin_control_plane.sql#L50).
- `game_cast_audit_streams` [0967:3](../../apps/game-server/migrations/0967_cast_audit_outbox.sql#L3).
- `game_cast_audit_outbox` [0967:9](../../apps/game-server/migrations/0967_cast_audit_outbox.sql#L9).
- `game_bazaar_audit_outbox` [0995:504](../../apps/game-server/migrations/0995_bazaar_domain_proofs.sql#L504).
- `game_bazaar_audit_legal_holds` [0995:511](../../apps/game-server/migrations/0995_bazaar_domain_proofs.sql#L511).
- `game_account_closure_audit_outbox` [0996:91](../../apps/game-server/migrations/0996_account_deletion_finalization.sql#L91).
- `game_account_closure_audit_holds` [0996:433](../../apps/game-server/migrations/0996_account_deletion_finalization.sql#L433).
- `game_floor_transform_expiry_audit` [1253:24](../../apps/game-server/migrations/1253_floor_transform_expiry.sql#L24).
- `game_carried_step_audit` [1255:63](../../apps/game-server/migrations/1255_carried_step_branches.sql#L63).
- `game_shared_switch_audit` [1257:37](../../apps/game-server/migrations/1257_shared_world_switch_leases.sql#L37).
- `game_quest_timer_audit` [1258:65](../../apps/game-server/migrations/1258_quest_source_expiry.sql#L65).
- `game_house_sale_audit_outbox` [2603:55](../../apps/game-server/migrations/2603_house_sale_escrow.sql#L55).

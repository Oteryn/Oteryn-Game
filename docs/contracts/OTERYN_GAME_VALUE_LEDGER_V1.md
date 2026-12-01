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
Derived perks, views, receipts, and transport snapshots contribute zero
additional holdings.

## Baseline holdings and adapters

The proposed Rust owner is `oteryn_gameplay_durability::durability::value_ledger`
(`crates/gameplay/durability/src/durability/value_ledger.rs`, behind
`DurabilityRoot`). Adapter names below refer to existing durability modules.
Expose their in-transaction primitives to this owner. Existing public domain
entry points delegate to it and retain their validation, immutable binding,
receipt and audit semantics.

| Store and baseline evidence | Canonical units and adapter |
| --- | --- |
| Item instances and ground [0010:12](../../apps/game-server/migrations/0010_item_mint_ground.sql#L12); bag slots and entries [0011:43](../../apps/game-server/migrations/0011_item_transfer_backpack.sql#L43); nested entries [0128:14](../../apps/game-server/migrations/0128_item_loop_move.sql#L14); equipment [0035:42](../../apps/game-server/migrations/0035_character_equipment.sql#L42); corpse entries [0013:93](../../apps/game-server/migrations/0013_corpse_container_mint.sql#L93). | Sum live stack quantity by canonical item definition. Non-stackables count once per instance ID. Follow a nested item's custody root; count each instance once across the graph. Use `item_mint`, `item_transfer`, `item_loop_move`, `character_equipment`, `item_use`, `consume_transform`, `map_item_mint`, `item_decay_retire`, `mail` and `player_death_items`. Materializing a finite source consumes its admitted occurrence. |
| Depot [0151:8](../../apps/game-server/migrations/0151_character_depot.sql#L8); inbox [0076:34](../../apps/game-server/migrations/0076_character_inbox.sql#L34); stash [0189:21](../../apps/game-server/migrations/0189_supply_stash.sql#L21); house placement and reclaim [0025:21](../../apps/game-server/migrations/0025_house_item_custody.sql#L21), house trees [1168:28](../../apps/game-server/migrations/1168_house_container_graph.sql#L28); market and Bazaar escrow [0155:63](../../apps/game-server/migrations/0155_market_offer_book.sql#L63), [0994:84](../../apps/game-server/migrations/0994_bazaar_authority.sql#L84). | Same item units through `character_depot`, `character_inbox`, `character_stash`, `house_interior`, `house_disposition`, `house_wrap`, `market` and `bazaar`. Stash balances count by definition. Apply the domain's property, reclaim and beneficial-owner rules; use typed custody for unowned ground and escrow (including the beneficial owner where applicable). Display, reservation and delivery history never count a second copy. |
| Carried gold denominations [0082:86](../../apps/game-server/migrations/0082_npc_trade.sql#L86); account bank and physical coin lines [0071:144](../../apps/game-server/migrations/0071_account_bank.sql#L144); guild bank [0174:53](../../apps/game-server/migrations/0174_guild_bank.sql#L53); gold holds and settlement [2507:47](../../apps/game-server/migrations/2507_coin_market.sql#L47), [2603:46](../../apps/game-server/migrations/2603_house_sale_escrow.sql#L46), [0994:88](../../apps/game-server/migrations/0994_bazaar_authority.sql#L88), [0191:39](../../apps/game-server/migrations/0191_market_settlement.sql#L39). | Physical gold uses item stack units with denomination-specific asset IDs; valuation in base gold is derived. Bank available and held gold are exact integer base units by owning account or guild and world, or by escrow and currency. Holds already included in a gross balance are subtracted to give available units. Use `bank`, `guild_bank`, `item_fee_burn`, `coin_exchange`, `coin_market`, `market`, `house_sale`, `npc_trade` and `bazaar`. |
| Store coins [Platform coin wire:3](PLATFORM_COIN_WIRE_V1.md#L3); local purchase and delivery [0345:2](../../apps/game-server/migrations/0345_store_delivery_receipts.sql#L2), item claims [3144:183](../../apps/game-server/migrations/3144_store_item_claim_and_custody.sql#L183). | Platform owns exact wallet units (available and reserved). The Game `store` and `coin_market` adapters account for Game holdings and durable delivery rights backed by the accepted external receipts. A wallet read, purchase history or foreign receipt adds zero Game-side coin units. |
| Cosmetic and bounty-reroll tokens [0547:33](../../apps/game-server/migrations/0547_daily_reward_v2.sql#L33), [0547:110](../../apps/game-server/migrations/0547_daily_reward_v2.sql#L110); cosmetic spends [2729:16](../../apps/game-server/migrations/2729_cosmetic_token_store.sql#L16); task token sources [0622:3](../../apps/game-server/migrations/0622_task_board_reroll_tokens.sql#L3); reward jokers [0159:32](../../apps/game-server/migrations/0159_daily_reward_delivery.sql#L32). | Exact integer count per token key from its balance, or item custody for item-backed tokens. Use `task_board`, `daily_reward`, `daily_reward_delivery` and `store`. |
| Timed item charges [0054:26](../../apps/game-server/migrations/0054_item_timed_states.sql#L26), combat charge writes [3333:5](../../apps/game-server/migrations/3333_combat_equipment_charges.sql#L5), and imbuements [0150:10](../../apps/game-server/migrations/0150_game_item_imbuements.sql#L10), checkpoints [0250:3](../../apps/game-server/migrations/0250_imbuement_elapsed.sql#L3). | Count remaining durable charges per item instance and charge type; count an installed imbuement by instance, slot and admitted imbuement key. Track a committed consumable duration budget in its stored unit. Client countdowns are projections; accrual or expiry changes the ledger at the authoritative checkpoint. Use `item_timed_state`, `item_timed_runtime`, `character_equipment`, `item_imbuement` and `imbuement`. An item custody change carries its live subassets. |
| Atelier gems [0313:2](../../apps/game-server/migrations/0313_character_gem_atelier.sql#L2), reveal/dismantle and fragments [0314:313](../../apps/game-server/migrations/0314_character_gem_atelier_paid.sql#L313), Wheel allocation [0070:44](../../apps/game-server/migrations/0070_character_wheel_allocation.sql#L44), vessel links [0314:235](../../apps/game-server/migrations/0314_character_gem_atelier_paid.sql#L235) and current 12-slot guard [2770:107](../../apps/game-server/migrations/2770_gem_vessel_slots.sql#L107), gift balance [0625:13](../../apps/game-server/migrations/0625_character_wheel_gift.sql#L13). | One revealed gem per immutable gem ID in authoritative Atelier state; a vessel is a reference to that ID. Unrevealed gems and basic/supreme fragments are physical item units. Count durable Wheel gifts and separately earned grades as their own units. Allocated points distribute the underlying entitlement. Revelation stages are derived from allocation and gem effects [wheel_effects.rs:106](../../crates/gameplay/progression/src/wheel_effects.rs#L106), with no duplicate balance. Use `character_atelier`, `character_wheel`, and the item and fee adapters for Workshop materials and gold. |
| Forge dust [0059:72](../../apps/game-server/migrations/0059_character_forge_dust.sql#L72); live slivers/cores [preview.rs:112](../../crates/gameplay/durability/src/durability/item_forge_live/preview.rs#L112), native Forge operations and history [0723:98](../../apps/game-server/migrations/0723_native_forge_receipts.sql#L98); older wallet [0320:321](../../apps/game-server/migrations/0320_item_forge_live.sql#L321), item tiers [0156:7](../../apps/game-server/migrations/0156_forge_item_tiers.sql#L7). | Count live dust by character, physical slivers/cores by item definition and installed tiers by item and tier. Separately account for earned dust-limit upgrades. Use `character_forge_dust` and `item_forge_live`; resolve older wallet custody through `forge` before enrollment. Only a proven live legacy holding is eligible for opening; never import its overlap with native custody twice. |
| Prey slots and account unlocks [0141:3](../../apps/game-server/migrations/0141_party_xp_hunting.sql#L3), wildcards [0214:20](../../apps/game-server/migrations/0214_daily_reward_effects.sql#L20), expansion [0755:14](../../apps/game-server/migrations/0755_prey_list_expansion.sql#L14), hunting stamina [0030:157](../../apps/game-server/migrations/0030_character_build_state.sql#L157), [0181:2](../../apps/game-server/migrations/0181_hunting_stamina.sql#L2), daily effect budgets [0159:2](../../apps/game-server/migrations/0159_daily_reward_delivery.sql#L2). | Count wildcard balances, earned slot/expansion rights and stored minutes/seconds per resource and owner. Free rerolls are period-keyed claims consumed through the existing Prey owner. Use `prey`, `hunting_stamina`, `character_build`, `daily_reward_effects` and `store`. |
| Reward claims [0012:18](../../apps/game-server/migrations/0012_reward_claim_backpack_mint.sql#L18), boss custody [0629:41](../../apps/game-server/migrations/0629_boss_reward_settlement.sql#L41), returner rights [1712:17](../../apps/game-server/migrations/1712_returner_reward.sql#L17), daily claims [0140:33](../../apps/game-server/migrations/0140_daily_reward.sql#L33), finite world stock [3342:3](../../apps/game-server/migrations/3342_captain_iglue_chest_stock.sql#L3). | Count an earned redeemable claim once by stable claim ID until consumed. If a reward already owns concrete escrow items, count that custody. Use `reward_claim_mint`, `quest_state`, `quest_world_callback`, `boss_encounter`, `character_inbox`, `daily_reward_delivery` and `task_board`. |
| Progression and entitlements: XP [0009:6](../../apps/game-server/migrations/0009_character_progression.sql#L6), bestiary [0019:65](../../apps/game-server/migrations/0019_character_bestiary_progress.sql#L65), bosstiary [0445:3](../../apps/game-server/migrations/0445_character_bosstiary_progress.sql#L3), charms [0020:95](../../apps/game-server/migrations/0020_character_charm_state.sql#L95), achievements [0021:41](../../apps/game-server/migrations/0021_account_achievements.sql#L41), appearance (outfits, addons, mounts) [0093:80](../../apps/game-server/migrations/0093_character_appearance.sql#L80), spells [0036:25](../../apps/game-server/migrations/0036_character_spell_privacy.sql#L25), blessing copies [3053:2](../../apps/game-server/migrations/3053_character_store_blessing_copies.sql#L2), hirelings [0719:72](../../apps/game-server/migrations/0719_hireling_identity.sql#L72), premium and loyalty projections [0040:12](../../apps/game-server/migrations/0040_spell_premium_projection.sql#L12), [0406:4](../../apps/game-server/migrations/0406_loyalty.sql#L4), property rights [0143:10](../../apps/game-server/migrations/0143_house_ownership.sql#L10). | Use integral XP/counter units, per-right 0/1 membership, exact balances for repeatable copies, and durable checkpoints for consumable budgets. Also cover skills/proficiency, earned access, promotions, passes, boosts, and finite consumable sources. Use `character_progression`, `character_build`, `character_proficiency`, `bestiary_progress`, `bosstiary`, `charm_state`, `account_achievement`, `character_appearance`, `character_known_spells`, `blessing_purchase`, `house_hireling`, `house_ownership` and `store`. Platform premium and loyalty input is a source-bound projection. Count any locally granted or consumed benefit in the Game owner that persists it. |
| Quest, activity and timed benefits: quest tracks and obligations [0056:89](../../apps/game-server/migrations/0056_character_quest_state.sql#L89), task board [0620:21](../../apps/game-server/migrations/0620_task_board_weekly.sql#L21), boss reward chests [0435:3](../../apps/game-server/migrations/0435_boss_reward_chest.sql#L3), proficiency [0032:92](../../apps/game-server/migrations/0032_character_proficiency.sql#L92), promotions [0133:64](../../apps/game-server/migrations/0133_character_promotion_purchases.sql#L64), saved benefits [0821:3](../../apps/game-server/migrations/0821_character_condition_snapshots.sql#L3), XP boosts [0913:50](../../apps/game-server/migrations/0913_daily_reward_missing_parts.sql#L50), and world/personal credits [1331:2](../../apps/game-server/migrations/1331_world_change_credit_counters.sql#L2). | Use stable keys for live claim/access rights, integer progress where it grants value, and the stored unit for consumable budgets. For checkpointed effects the canonical value is the domain-owned checkpoint, with remaining-time presentation derived at read. Use `quest_state`, `task_board`, `boss_encounter`, `character_proficiency`, `character_promotion`, `character_condition_snapshot`, `daily_reward_effects` and `world_event`. |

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

Positive amounts credit a holder and negative amounts debit it. A separate
immutable binding for each operation uses the existing domain receipt when it
uniquely binds the full request, or a ledger-owned receipt when no such proof
exists. Bind the canonical actor, targets, command, reason, inputs and logical
occurrence to one operation ID. Each leg key derives from that binding's stable
operation identity and a deterministic leg discriminator. A replay of the same
authorized request returns the committed outcome. A key with a different
payload fails closed. Attempt IDs, reconnect generations and timestamps cannot
rename a logical occurrence. Accepted replacements may query a prior result
after current ownership is proven. Old results can acknowledge an occurrence
without supplying current holdings.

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
| `ITEM_TRANSFORM`, `CRAFT`, `IMBUE`, `WHEEL_CHANGE`, `ATELIER_CONVERSION`, `FORGE` | Domain transformations and their costs and outputs. |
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
shared balance. The reconciliation checks both directions and verifies unique
custody, identity, capacity and denomination conversion independently of net
quantity. Moving within a holder preserves its sum; an ownership move posts
opposite legs. For a slot/unslot, use the same atomic owner and record the
custody transition through its Wheel receipt. When the gem stays with the same
holder its net balance stays one; paired debit/credit legs can bind a relocation
where the owner records a custody transition. A transform that preserves the
asset identity and quantity records paired legs with the exact before/after
state proof. Dismantling currently refuses an occupied socket
[atelier.rs:242](../../crates/gameplay/progression/src/atelier.rs#L242). A future
rule allowing it must clear the socket and consume its gem in the same
transaction. A reference can never restore a gem.

All local inputs and outputs of split, fuse, move, transfer, imbue, craft,
exchange, NPC trade, store delivery, Wheel slot/unslot and Forge commit together.
Lock the complete write set in stable order. Preserve the existing recovery,
admission, node/scope and parent-row lock prefix and domain dependencies.
Within each lock tier, sort by canonical scope/owner type and primary-key bytes.
Serialize would-be inserts by the existing locked parent or established
transaction key, then check balances, capacity, bindings and expected revisions.
Each implementation package verifies the lock order against existing consumers.
Refuse stale plans, negative holdings, overflow, invalid custody, conflicting
keys and missing destinations before commit. Retries after bounded PostgreSQL
contention reuse the immutable operation. On ambiguous commit, look up the owning
receipt under a fresh authority proof before deciding whether to retry. Publish
receipts, outbox rows and value success only from committed state. A cache or
snapshot supplies no durable write input.

Game/Platform workflows have one atomic Game transaction per durable local
transition. Prepare exact Game intent and any escrow first, perform network I/O
outside the transaction, then settle against the exact accepted Platform receipt.
The exact external idempotency key, request digest and receipt bind to the Game
operation; a timeout leaves the original hold or pending delivery recoverable.
Unresolved or contradictory receipts cannot authorize a grant or release.
No distributed transaction is introduced.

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
a no-effect completion receipt. No positive opening row is created for absent
units, even when the legacy grant receipt survives. Missing expected durable
state after a completed grant is an integrity fault, never evidence of eligibility.

### Opening balances

An opening balance is a grant-once accounting entry for value already present.
It has zero holding-side change: census, proof, opening entry and enrollment
marker commit together against the locked authoritative rows. Use an immutable
cutover namespace and one stable key per canonical holding or census line.
Count only live custody and available/held amounts at cutover. Prior local
histories stay linked evidence; sum the opening and subsequent ledger entries
only. Record enrollment even when an authoritative holding is empty so a
restart cannot reopen it. A retry resumes from committed enrollment markers
and never re-censuses a completed holding. A conflicting opening or ambiguous
legacy custody blocks enrollment. Fence older writers and serialize the census
against live writes before admitting a cohort. Keep active cross-store operations
atomic across the cutover, including holds and outstanding settlement intents.

## Detection and response

- Reconcile from one consistent PostgreSQL read view, comparing enrolled
  holdings and ledger totals at the same cut. Check missing and extra stock,
  duplicate custody and orphan subassets as well as signed totals. Use bounded
  key-range comparisons with both sides read at the same PostgreSQL snapshot
  for each range. Resume the sweep from a durable per-scope cursor with a
  new snapshot per range. Record each range watermark and alert on overdue
  sweeps. Alert on discrepancies and on abnormal positive issuance rates by
  world, holder, command, value class and reason. Count true issuance
  separately from opening balances, transfers and approved compensation.
  Alerts carry the comparison watermark and trace to restricted evidence,
  and cannot mutate value or sanction players.
- Store the per-command kill switch in Game PostgreSQL
  (`game_value_command_controls`), keyed by a registered command/action and
  world, with an optional global deny for that action. Use pre-registered keys
  and durable revisions. Game control authorizes changes through a typed
  [ADM-01](../architecture/ADM-01_ADMIN_CONTROL_PLANE_CONTRACT.md) operation
  with request binding and `admin_command_ledger` audit. Use R3 for a
  world-scoped switch and R4 controls for a service-wide change. No deploy or
  client capability negotiation is required. The value transaction checks
  and locks the policy row for that command before any new durable effect.
  A disable serializes with in-flight writes and bars new effects after it
  commits, including alternate ingress for the same operation. Missing or
  unreadable policy fails closed for enrolled commands. Receipt lookup and
  authorized recovery of already-started settlements remain available. A
  kill switch cannot strand a transfer that has already committed remotely.
- Targeted reversal uses the same owner and a new, idempotent operation linked
  to the original operation and its individual legs. Game operators use an
  ADM-01 R4 typed action with a dry-run digest, reason, step-up, independent
  approval and audit. Recheck the preview against current custody, descendants,
  state revisions, balance and destination capacity under locks. Commit all
  authorized inverses together. Existing instance non-reuse rules still
  apply. An eligible restoration that requires a fresh instance records the
  approved replacement identity and complete restoration proof. Already
  spent, transformed or transferred outputs require separately authorized
  resolution if their exact inverse cannot commit. Never post an unfunded
  negative balance, infer clawbacks from a downstream transfer or remove
  unrelated holdings. Unresolved cross-authority cases remain held for the
  owning contract's explicit compensation path. Reversal never edits historic
  rows or rolls back a world.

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
| `E3014 VALUE_LEDGER_IDEMPOTENCY_CONFLICT` · `CONFLICT` | Terminal for the submitted binding. Original result remains immutable. Resolve the original intent and use a new key only for a genuinely new authorized operation. |
| `E3015 VALUE_LEDGER_COMMAND_DISABLED` · `CANCELLED` | Terminal for fresh execution. No new legs. Retry only after Game enables the command and current authority is established. Already-committed outcomes remain queryable. |
| `E3016 VALUE_LEDGER_INVARIANT_FAILED` · `INTERNAL_UNAVAILABLE` | Terminal for the attempt. Roll back a mismatched transaction. Alert and quarantine an existing mismatch or unknown policy/legacy holding until Game resolves it. |
| `E3017 VALUE_LEDGER_REVERSAL_CONFLICT` · `CONFLICT` | Terminal for the reversal plan. No partial compensation. Game must re-plan and reauthorize against current custody. |
| `E3012 DURABILITY_TRANSACTION_FAILED` · `INTERNAL_UNAVAILABLE` | Bounded retry with the original identity after a proven abort. Resolve ambiguous commits against the owning receipt before another execution. |

Domain-owned refusals cover insufficient input, invalid choices and full
destinations. The full local transaction rolls back. The outcomes below
specify the proposed architecture evidence. Runtime evidence is deferred to
the named rollout packages after contract acceptance.

| Failure scenario | Required outcome |
| --- | --- |
| `FS-VALUE-RELOG-RESTORE` | After a committed conversion, disconnect or restart and load via fresh login and reconnect. No consumed gem, slot reference or other input is restored. A refused action leaves all holdings and receipts unchanged. |
| `FS-STALE-GENERATION` | Replace the actor between intent and commit and race its old generation against the new one. At most the current authorized writer has new effects. |
| `FS-DB-OUTBOX-BOUNDARY`, `FS-AUDIT-MUTATION-MISMATCH` | Inject a failure between legs and a lost response after commit. Test both missing ledger and ledger-only writes. Either all holdings, legs, receipts and required outbox records commit once or they all abort. |
| `FS-VALUE-OPENING-REPLAY` | Interrupt and resume a census with a competing writer. A historical grant already consumed stays consumed and each enrolled holding opens once. |
| `FS-VALUE-COMMAND-DISABLED` | Race a switch flip with two ingress paths. Fresh effects stop at the committed disable boundary. Already-started external settlement remains recoverable. |
| `FS-VALUE-REVERSAL-CONFLICT` | An intervening spend or custody change prevents an inverse. No unrelated or partial effects commit. Exact repeat of a successful reversal returns its prior outcome. |
| `FS-POSTGRES-UNAVAILABLE`, `FS-DETECTOR-FALSE-POSITIVE` | A database outage prevents durable effects. A foreign timeout holds recoverable local intent. Detector alerts alone cannot mutate holdings. |

## Rollout packages

Each numbered package is one implementation PR after independent contract
review. Every migration number is **allocated by the coordinator**.
Use a fresh forward migration per required schema change. Before touching
an adapter, enumerate every live writer (including PostgreSQL functions,
scripts and jobs), its scope, locks and owners. Establish one fenced, atomic
cutover per enrolled cohort. Expand and test schema and writer guards before
enforcing them against enrolled rows. Old and new writers cannot both retain
write authority after enrollment. Include every writer touching an enrolled
holding, including conversion callers whose other holding classes are in a later
package. Those other classes keep their existing guards until their census and
enrollment. Keep all local legs atomic throughout. A failed census or writer
qualification prevents cohort activation.

| Order and package | Migrations (numbers allocated by the coordinator) | PostgreSQL test to run red then green |
| --- | --- | --- |
| 1. Durability foundation and command controls | Append-only entries, operation binding where required, reason registry, enrollment markers, controls, indexes, grants and immutable guards. | An integration transaction through an existing adapter with a test-enrolled holding fails to enforce exact linkage on the base. With the package, mismatched holding/ledger commits and stale writers fail, switch races serialize, and an ambiguous commit replays once. |
| 2. Item custody and gold | Item, charge and money census/proof adapters and guard extensions for inventory, nested, world, depot, inbox, house, stash, bank, guild bank, escrow and all callers. | Split/move a nested stack and move a separate charged item across custody while settling gold concurrently through real owners. Inject a failure after the first leg and restart. Verify quantities, identity and account/world balance once, including both sides of an owner change. |
| 3. Wheel and Atelier | Opening census for gems, grades and gifts, grant-once binding adoption, coupled Wheel/Atelier guards and material/fee proof links. | Drive the production split/dismantle route with the recipient fragment stack and a currently slotted gem. Assert an atomic refusal if slotted use is disallowed, then unslot and convert once. Fresh login and reconnect must show no restored gem or stale vessel, one fragment credit and matching ledger legs. Also retry initialization after the starter gem has been consumed. |
| 4. Forge, crafting, NPC and imbuement | Forge dust and limit census, legacy wallet disposition, tier/imbuement census, item/charge/checkpoint and conversion guard links. | Fail a mixed dust/core/item or material/fee/imbuement transaction after input validation or one staged leg. Verify full rollback, then commit, reconnect and prove exact input/output counts and one receipt under repeated occurrence. Exercise NPC subtype proofs on the same boundary. |
| 5. Store, coin market and commercial custody | Link existing immutable external references, pending settlement/claim census and coverage guards for service entitlements, house sale and Bazaar disposition. | Lose a Platform receipt response, retry the same signed binding, and deliver locally exactly once after proof. Full destination and cancellation cases preserve exact escrow. Game never materializes wallet coins. |
| 6. Prey, hunting and rewards | Census wildcards, slots, stamina, tokens, timed budgets, earned claims and world stock. Adopt existing period/source keys and extend reward, world-stock and job guards. | Race the same free/default reward or claim against session replacement, day boundary and an offline worker. Verify one grant, atomic spend, retry-safe period semantics and no replenishment on relog. |
| 7. Remaining progression, account lifecycle and coverage | Census remaining counters/entitlements and finite sources. Link the relevant revision, reward, final-disposition and erasure proofs. Require registered coverage for every durable writer. | Race account/character finalization and a stale grant with a seeded live entitlement and a consumed historic one. Check authorized disposition, one opening and replay marker, zero phantom holdings and no direct-writer bypass. |
| 8. Reconciliation and reversal | Durable job cursor and restricted evidence access, reversal linkage/uniqueness if staged in package 1, and ADM-01 registration through its owner. | A seeded mismatch and excess issuance generate distinct alerts. A typed reversal compensates a selected operation once. A competing spend and a duplicate admin request demonstrate atomic refusal and idempotent replay respectively. |

For every package, retain red and green evidence from a DB-backed test that
reaches the real owning route. When staging already prevents the reported
behavior, the pre-change red assertion is missing ledger proof, reconciliation
or the new cross-domain atomicity guarantee. Keep the behavioral assertion.
Use the production dispatch and PostgreSQL targets for the relog harness and
include both disconnect-after-commit and stale-generation race schedules.
Expansion, backfill, enforcement and restart must preserve the same logical
keys. Incompatible rollback writers remain fenced under DUR-02.

## Contract compatibility and registration

| Existing owner contract | Integration |
| --- | --- |
| [COIN_MARKET_GAME_V1](COIN_MARKET_GAME_V1.md#L34) | Link the existing conserved local bank, fee and escrow events to the operation. Preserve the immutable Platform request/recovery workflow. |
| [COIN_TRANSFER_GAME_V1](COIN_TRANSFER_GAME_V1.md#L3) | Platform settles coin gifts. Game re-proves sender authority and consumes the receipt. |
| [OTERYN_COIN_PURCHASE_V1](OTERYN_COIN_PURCHASE_V1.md#L3) | Platform owns payer, order and wallet. Game keeps current quote and read semantics. |
| [PLATFORM_COIN_WIRE_V1](PLATFORM_COIN_WIRE_V1.md#L3) | Keep the accepted single transfer class, no World wallet key and existing receipt/idempotency shape. |
| [OTERYN_GAME_BAZAAR_AUTHORITY_V1](OTERYN_GAME_BAZAAR_AUTHORITY_V1.md#L19) | Preserve Game-owned custody and holds and the Platform saga boundary. Link each Game transition to its local proof. |
| [HOUSE_CONTENTS_DISPOSITION_V1](HOUSE_CONTENTS_DISPOSITION_V1.md#L29) | Preserve owner-bound reclaim, wrapping and destination rules. Every local disposition step posts its whole write set. |
| [OTERYN_NPC_SUBTYPE_TRADE_V1](OTERYN_NPC_SUBTYPE_TRADE_V1.md#L8) | Keep existing subtype request binding, same-transaction custody/payment proofs and replay semantics. |

Game-only internal semantics and diagnostics are registered here, in the
Game error code registry and in the foundation failure catalogue. This
proposal introduces no capability, wire message, event export or resource limit
registration. ZONES_NOLOGOUT and TARGET_MOVE registered those artifacts for
their actual protocol surfaces. The
[cross-repository contract lock](CROSS_REPOSITORY_CONTRACT_LOCK.json) pins
immutable merged external revisions. No lock entry is required for this
proposal. A later change to a Platform coin, store, Bazaar or admin interface,
or a new Atlas export, requires coordinated owner review. Update the owning
producer/consumer schemas, fixture/projection or event registries and the
cross-repository lock for any resulting immutable revision at that time.

### Decisions for independent review

- Confirm which legacy Forge wallet rows can still be spent and their one-time
  disposition before census.
- Confirm durable non-character holder and retention rules, including the
  account-closure identity reference and legal holds.
- Confirm that Wheel retains the current refusal for a slotted dismantle, and
  whether any future rule may clear a socket and dismantle within one command.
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

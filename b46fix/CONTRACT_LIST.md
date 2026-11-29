# b46 CONTRACT rows for coordinator decision (row | document | amendment | risk)

## Group A: GUILD-0 guild bank (one amendment)
- soc-047 | GUILD-0 §5.2, 0174 ledger | Allow officer guild-to-guild transfer by name as a paired ledger record (debit and credit in one tx, one audit pair). | Durable value, ledger shape change (new paired entry kind): HIGH, needs persistence review.
- soc-048 | GUILD-0:499 | Guild deposit/withdraw at a banker may deliver receipt items to the Inbox (on success and on insufficient funds), replay-safe by operation id. | Item mint into Inbox: MEDIUM-HIGH (dupe risk on replay).
- wld-027 | GUILD-0:302/499 | Same as soc-047/048 plus banker NPC dialogue wiring. | Same as above, dialogue part low.

## Group B: DUR-03 rat corpse (one amendment)
- wld-010 | DUR-03:1392 | A materialized Rat corpse may be carried: decay timer ownership moves with custody (Ground -> carried), with loot, recovery and retirement rules. | Custody/decay model change: HIGH (persistence, restart recovery).
- wld-053 | DUR-03:1332 | Same exception (fresh corpse 3994 pickup), then Seymour's 2 gp trade entry. | Depends on wld-010.

## Group C: DUR-03 other destruction/movement causes
- wld-002 | DUR-03, CREATURE-AI-0:48 | Typed monster-step Ground cause to push/retire items, with destruction audit. Orc Shaman flag: wiki yes vs Crystal/Canary no (pick source). | Item destruction by AI: MEDIUM-HIGH.
- wld-042 | DUR-03:402 | Typed door-cleanup destruction cause for clutter left in a closing door (incl. containers; authored placements excluded or included: decide). | Item destruction: MEDIUM.

## Group D: combat/conditions
- cmb-021 | CONDITIONS-0 | Drunk gets sub-IDs: coexisting applications with independent expiry, strength from the highest. | Condition key model change: MEDIUM.
- itm-061 | TIMED-ITEM-0B | Victim-fenced hit receipt for monster melee/spells that authorizes per-item protection charge spend (extend the #3548 PvP pattern). | Durable charge spend per hit: MEDIUM-HIGH (hot path, write volume).
- cmb-066 | PARTY-PVP-0 §6.1 | Accept the Retro Hardcore ruleset plus a durable cycle-scoped kill-XP award ledger (server-save cycle, damage share, recipient fence). | New ruleset + durable ledger: HIGH; probably out of scope (no Retro worlds).

## Group E: world/AI/raids/quests
- wld-001 | CREATURE-AI-0 §4.2 / CREATURE-AI-1:179 | Monster perception may target faction enemies (monster vs monster) under the runtime owner. | AI targeting model: MEDIUM.
- wld-047 | BOSS-RAID-0:165 | Recurring forced reward-boss placement (Mad Mage every 4 h, Crystal), timer origin, alive-Mage rule across Channels. | Raid authority: MEDIUM.
- qst-046 | EVENTS_WORLD1 decision:143 | Allocate World Quest authority: cross-Channel seasonal progress, fenced credit, shared final encounter. | Cross-Channel authority: HIGH (multichannel invariant).
- qst-051 | NATIVE_ACTIVITY_SOURCE_ROOMS_V1:167 | Accept a committed Elder Bloodjaw step as charge proof and distinguish unanswered expiry (80% HP fail hit). | Note: Bakragore lever is in flight; MEDIUM.

## Group F: economy/wire
- soc-007 | market-details-t124.md:77, IMBUE-FORGE-0 §13 | Market carries item tier in placement, escrow, offer book and settlement. | Wire + durable value: HIGH.
- soc-016 | GUILD-0:103/444 | MOTD 255 chars does not fit GUILD_INTENT 128 B: allocate a new command type (additive) rather than raising the bound. | Wire, additive if new command: MEDIUM.
- soc-045 | BANK-0 | Junior capped balance with promotion and a durable starter-island departure fact. | Durable value: HIGH; touches Dawnport (owner-excluded?) - check.
- itm-043 | item-forge-v1.md:138 | AUDIT-STALE (BASE already +20 to 4600); only confirm the 4600 cap source. | Close.

## soc-011 (packet ready)
- b46fix/b46-soc-011r2.md: additive GuildIntent.edit_rank_name, capability 740, old-bytes test, consumer S6.

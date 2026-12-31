# Talking and systems

OK 21 | PARTIAL 7 | DIFFERENT 20 | MISSING 4 | UNSURE 101

Static comparison with CrystalServer `201189f871d23597b82caf88fd611454a2ddefb8`. This inventory is incomplete. UNSURE rows identify investigation points, not confirmed defects. NONE means no exact visible assertion identified in client_phases. No scenarios were executed. Differences include intentional rules from other revisions.

## Gaps in player impact order

### SERVER | Market pricing and placement

- **Place an item offer worth 10,000 gold at 2%**. 250 gold fee instead of 200. See `crates/gameplay/economy/src/market.rs:101`.
- **Limit placement fee to 1,000,000 gold**. At 100 million gold the fee reaches 2,500,000. See `crates/gameplay/economy/src/market.rs:39`.
- **Sell transferable store coins at the same 2% rate**. Coin offers also charge 2.5% up to 2,500,000. See `crates/gameplay/durability/src/durability/coin_market/prepare.rs:5`.
- **Check 999,999,999,999 price limit per unit**. Two units at 500 billion each fail the aggregate ceiling even when each price fits. See `crates/gameplay/economy/src/market.rs:94`.
- **Reject creation when 700 offers already fill one item side**. 700 limits displayed rows only. A new offer can be outside the visible book. See `crates/gameplay/economy/src/market.rs:31`.

### SERVER | Shared experience multipliers

- **Two distinct vocations gain 35%**. 30% bonus. With 100 XP each of two players gets 65 instead of 68. See `crates/gameplay/social-rules/src/shared_experience_split.rs:127`.
- **Three distinct vocations gain 70%**. 60% bonus. With 300 XP each of three players gets 160 instead of 170. See `crates/gameplay/social-rules/src/shared_experience_split.rs:128`.
- **Single vocation gains 20% even on small kills**. Below 20 base XP the bonus vanishes. Two members splitting 10 receive 5 each instead of 6. See `crates/gameplay/social-rules/src/shared_experience_split.rs:121`.

### SERVER | Ordinary NPC quote limits

- **Buy unpacked — up to 100 nonstackables**. The ordinary single-item quote permits only one. See `crates/gameplay/dispatch-npc/src/gameplay_transport/npc_shop.rs:291`.
- **Buy unpacked — up to 10,000 stackable units**. A count-one quote with stack size 100 permits at most 2,000 units (20 stacks). See `crates/gameplay/dispatch-npc/src/gameplay_transport/npc_shop.rs:289`.
- **Sell by quantity — up to 100 nonstackables**. The ordinary single-item quote permits only one. See `crates/gameplay/dispatch-npc/src/gameplay_transport/npc_shop.rs:291`.
- **Sell by quantity — up to 10,000 stackable units**. A count-one quote with stack size 100 permits at most 2,000 units (20 stacks). See `crates/gameplay/dispatch-npc/src/gameplay_transport/npc_shop.rs:289`.

### SERVER | Extra restrictions on talking

- **Send an ordinary private message at level 1 or 2**. Level too low before the recipient lookup. Minimum level is 3. See `crates/gameplay/dispatch-social/src/gameplay_transport/chat_intent.rs:574`.
- **Yell at level 8 without premium after cooldown**. Free players must reach level 20. Other players hear nothing. See `crates/gameplay/social-rules/src/spam.rs:65`.
- **Message a 21st distinct online recipient within ten minutes while respecting spam cooldowns**. A separate recipient limit blocks delivery. See `crates/gameplay/social-rules/src/spam.rs:298`.

### CLIENT | Trade inspection lacks an item index

- **Look at a nested item by index in the own offer**. Look identifies the side and trade only. A player cannot request the description of a particular child. See `crates/client-ui/src/features/0060-player-trade/mod.rs:54`.
- **Look at a nested item by index in the counterparty offer**. Look identifies the side and trade only. A player cannot request the description of a particular child. See `crates/client-ui/src/features/0060-player-trade/mod.rs:58`.

### CLIENT | One-click claims omit item selection

- **Choose from vocation-specific daily supplies**. The claim sends no item IDs or amounts. The catalogue is read-only. See `crates/client-ui/src/features/0182-daily-reward/protocol.rs:32`.
- **Split the claim across several item types and counts**. The claim sends no item IDs or amounts. The catalogue is read-only. See `crates/client-ui/src/features/0182-daily-reward/protocol.rs:32`.
- **Compare item names and weights before choosing**. The claim sends no item IDs or amounts. The catalogue is read-only. See `crates/client-ui/src/features/0182-daily-reward/protocol.rs:32`.
- **Choose among eight day-six exercise items with 50 charges**. The claim sends no item IDs or amounts. The catalogue is read-only. See `crates/client-ui/src/features/0182-daily-reward/protocol.rs:32`.

### CONTENT | Weekly reward table (free then premium)

- **Day 1 reward — 5 or 10 selected supplies**. Base schedule gives 2 or 4 cosmetic tokens. See `content/interactions/daily-rewards.json:28`.
- **Day 2 reward — 5 or 10 selected supplies**. Base schedule gives 1 or 2 prey wildcards. See `content/interactions/daily-rewards.json:47`.
- **Day 3 reward — 1 or 2 prey rerolls**. Base schedule gives one temple teleport scroll for both tiers. See `content/interactions/daily-rewards.json:66`.
- **Day 4 reward — 10 or 20 selected supplies**. Base schedule gives 30 minutes of 10% or 25% XP. See `content/interactions/daily-rewards.json:85`.
- **Day 5 reward — 1 or 2 prey rerolls**. Base schedule gives 3 or 6 cosmetic tokens. See `content/interactions/daily-rewards.json:104`.
- **Day 6 reward — 1 or 2 exercise items**. Base schedule gives 1 or 2 prey wildcards. See `content/interactions/daily-rewards.json:123`.
- **Day 7 reward — free 50% XP for 10 minutes**. Base schedule gives free 20% XP for 30 minutes. See `content/interactions/daily-rewards.json:142`.

### CLIENT | Reward history scope

- **View last 15 claims for this character**. History shows up to 30 account/world receipts. See `crates/client-ui/src/features/0182-daily-reward/state/details.rs:66`.

### CLIENT | Composer byte limit

- **Drop a 256-byte UTF-8 message after trimming**. 128 two-byte letters fit. The server accepts up to 255 Unicode scalars and 1,020 bytes. See `crates/client-ui/src/features/0007-chat/protocol.rs:144`.

### SERVER | Guild Leaders formatting

- **Keep all 255 ASCII message characters after prefixing guild and leader names**. The prefix consumes the message allowance and the end is cut off. See `crates/gameplay/dispatch-social/src/gameplay_transport/chat_intent/public_channels.rs:44`.

## Cross-checks

- Party payouts flow through `crates/gameplay/dispatch-social/src/gameplay_transport/party_xp.rs:467`. The two-member qualification formula at `apps/game-server/src/qualification/client_phases/full_e2ef4.rs:4704` uses Oteryn rates. It does not independently check donor bonuses.
- Shop limits reach quote text and validation at `crates/client-ui/src/features/0081-npc-shop/state.rs:147` and line 213. Packed purchases and Sell All have separate paths.
- The market scenario at `apps/game-server/src/qualification/client_phases/full_row_e06.rs:201` derives its expected fee from the same helper. The donor default of 100 total open offers still applies before the separate per-side checks.
- Daily reward content is loaded at `crates/gameplay/content/src/content/daily_reward.rs:75`. The seven-day cycle survived the catalogue change. History and remote collection are separate from item selection.

## OK behaviours without an exact check

- Seven days appear in the reward cycle — Seven entries match progression/src/daily_reward.rs line 7. `crates/client-ui/src/features/0182-daily-reward/state/details.rs:92`
- Ordinary yell cooldown — 30 seconds between ordinary yells. `content/services/yell-cooldown.json:2`
- Speak in English Chat below 20 — Premium required. `crates/gameplay/social-rules/src/public_channels.rs:62`
- Speak in Help at level one as a normal player — Refused. `crates/gameplay/social-rules/src/public_channels.rs:63`
- Speak in World Chat as an ordinary level one — Refused. `crates/gameplay/social-rules/src/public_channels.rs:61`
- Advertise below level 20 as a normal player — Premium required. `crates/gameplay/social-rules/src/public_channels.rs:65`
- Join Guild Leaders — Requires leadership or staff access. `crates/gameplay/social-rules/src/public_channels.rs:52`
- Party activity window — 120 seconds. `crates/gameplay/social-rules/src/shared_experience.rs:6`
- Stay in shared XP range — Within 30 squares on each axis and one floor of leader. `crates/gameplay/social-rules/src/shared_experience_split.rs:106`
- Reach minimum party level at default multiplier — At least two thirds of highest level rounded up. `crates/gameplay/social-rules/src/shared_experience_split.rs:105`
- Four distinct vocations share XP — 100% bonus. `crates/gameplay/social-rules/src/shared_experience_split.rs:129`

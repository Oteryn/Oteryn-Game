# Talking and systems

OK 100 | PARTIAL 22 | DIFFERENT 26 | MISSING 5 | UNSURE 0

Static comparison of the existing 153 rows with CrystalServer `201189f871d23597b82caf88fd611454a2ddefb8`. Ratings cover the named action or result only. NONE means no exact visible check identified in client_phases. A cited scenario can assert Oteryn’s divergent result. No scenarios ran.

## Gaps by cause and player impact

### Market prices and order limits

- **SERVER · Place an item offer worth 10,000 gold at 2%** — 250 gold fee instead of 200. `crates/gameplay/economy/src/market.rs:101`
- **SERVER · Limit placement fee to 1,000,000 gold** — At 100 million gold the fee reaches 2,500,000. `crates/gameplay/economy/src/market.rs:39`
- **SERVER · Sell transferable store coins at the same 2% rate** — Coin offers also charge 2.5% up to 2,500,000. `crates/gameplay/durability/src/durability/coin_market/prepare.rs:5`
- **SERVER · Check 999,999,999,999 price limit per unit** — Two units at 500 billion each fail the aggregate ceiling even when each price fits. `crates/gameplay/economy/src/market.rs:94`
- **SERVER · Reject creation when 700 offers already fill one item side** — 700 limits displayed rows only. A new offer can be outside the visible book. `crates/gameplay/economy/src/market.rs:31`
- **SERVER · Browse offers by item and tier** — Only tier zero matches. Selecting a positive forge tier excludes every ware, and the book query has no separate tier. `crates/protocol-oteryn/src/market_details.rs:107`
- **SERVER · View own transaction history** — History stops at 600 combined entries. Crystal allocates 810 per side and lends unused slots to the other side, up to 1,620. `crates/gameplay/durability/src/durability/market/settlement.rs:359`
- **CLIENT · Leave market** — Closing hides the market or restores the stash. No leave command reaches the market owner. `apps/client/src/features/0063-market/input.rs:105`

### Party experience splits

- **SERVER · Two distinct vocations gain 35%** — 30% bonus. With 100 XP each of two players gets 65 instead of 68. `crates/gameplay/social-rules/src/shared_experience_split.rs:127`
- **SERVER · Three distinct vocations gain 70%** — 60% bonus. With 300 XP each of three players gets 160 instead of 170. `crates/gameplay/social-rules/src/shared_experience_split.rs:128`
- **SERVER · Single vocation gains 20% even on small kills** — Below 20 base XP the bonus vanishes. Two members splitting 10 receive 5 each instead of 6. `crates/gameplay/social-rules/src/shared_experience_split.rs:121`

### NPC quotes, placement and shop lifetime

- **SERVER · Buy unpacked — up to 100 nonstackables** — The ordinary single-item quote permits only one. `crates/gameplay/dispatch-npc/src/gameplay_transport/npc_shop.rs:291`
- **SERVER · Buy unpacked — up to 10,000 stackable units** — A count-one quote with stack size 100 permits at most 2,000 units (20 stacks). `crates/gameplay/dispatch-npc/src/gameplay_transport/npc_shop.rs:289`
- **SERVER · Sell by quantity — up to 100 nonstackables** — The ordinary single-item quote permits only one. `crates/gameplay/dispatch-npc/src/gameplay_transport/npc_shop.rs:291`
- **SERVER · Sell by quantity — up to 10,000 stackable units** — A count-one quote with stack size 100 permits at most 2,000 units (20 stacks). `crates/gameplay/dispatch-npc/src/gameplay_transport/npc_shop.rs:289`
- **CLIENT · Buy ignoring capacity** — Ignore capacity skips local weight and slot checks. The direct purchase has no equivalent flag to request the donor’s fallback onto the player tile. `crates/client-ui/src/features/0081-npc-shop/state/options.rs:92`
- **CLIENT · Close shop** — Close hides the window locally. It does not tell the merchant to end the shop session. `apps/client/src/features/0081-npc-shop/view.rs:25`

### Store wallet and history

- **SERVER · Refuse insufficient transferable coins** — Review uses the combined wallet. All Oteryn coins are transferable, so the donor distinction between restricted and transferable funds is absent. `crates/gameplay/dispatch/src/gameplay_transport/coin_transfer.rs:93`
- **SERVER · Record coin transfer for both accounts** — The store reads purchase orders only. A gift creates a transfer operation and receipt, without the paired sender and recipient entries in this view. `crates/gameplay/durability/src/durability/store/purchase_history.rs:42`
- **SERVER · Reject self transfer** — Sending to yourself is refused with the same-account message instead of the specific self-transfer warning. `crates/gameplay/durability/src/durability/coin_market/gift.rs:12`
- **SERVER · Page through transactions** — The server uses 32 entries per cursor page. Crystal takes a client page size and an explicit page number. `crates/gameplay/dispatch-store/src/gameplay_transport/store.rs:646`

### Chat eligibility and private messages

- **SERVER · Send an ordinary private message at level 1 or 2** — Level too low before the recipient lookup. Minimum level is 3. `crates/gameplay/dispatch-social/src/gameplay_transport/chat_intent.rs:574`
- **SERVER · Yell at level 8 without premium after cooldown** — Free players must reach level 20. Other players hear nothing. `crates/gameplay/social-rules/src/spam.rs:65`
- **SERVER · Message a 21st distinct online recipient within ten minutes while respecting spam cooldowns** — A separate recipient limit blocks delivery. `crates/gameplay/social-rules/src/spam.rs:298`
- **SERVER · Privileged red private delivery** — The private line carries name and text only. No privileged colour is passed to the reader. `crates/gameplay/social/src/chat/line.rs:51`
- **CLIENT · Confirm private delivery using canonical recipient name** — An outgoing echo labels the recipient. The relay returns only a disposition, without the donor confirmation using the resolved name. `crates/client-ui/src/features/0007-chat/view.rs:143`
- **CLIENT · Level one yell refusal** — The refusal just says the level is too low. It omits the level-one yell rule. `crates/client-ui/src/features/0259-chat-public-channels/protocol.rs:47`

### Player trade inspection and reachability

- **CLIENT · Look at a nested item by index in the own offer** — Look identifies the side and trade only. A player cannot request the description of a particular child. `crates/client-ui/src/features/0060-player-trade/mod.rs:54`
- **CLIENT · Look at a nested item by index in the counterparty offer** — Look identifies the side and trade only. A player cannot request the description of a particular child. `crates/client-ui/src/features/0060-player-trade/mod.rs:58`
- **SERVER · Require unobstructed throw path** — Blocked sight prevents trade but returns TooFar instead of an unreachable-creature warning. `crates/gameplay/dispatch-trade/src/gameplay_transport/player_trade/observation.rs:231`
- **SERVER · Refuse trade over 100 items** — More than 100 items returns a generic untradeable result. The player loses the explicit 100-item warning. `crates/gameplay/durability/src/durability/player_trade/snapshot.rs:151`

### Reward selection and history

- **CLIENT · Choose from vocation-specific daily supplies** — The claim sends no item IDs or amounts. The catalogue is read-only. `crates/client-ui/src/features/0182-daily-reward/protocol.rs:32`
- **CLIENT · Split the claim across several item types and counts** — The claim sends no item IDs or amounts. The catalogue is read-only. `crates/client-ui/src/features/0182-daily-reward/protocol.rs:32`
- **CLIENT · Compare item names and weights before choosing** — The claim sends no item IDs or amounts. The catalogue is read-only. `crates/client-ui/src/features/0182-daily-reward/protocol.rs:32`
- **CLIENT · Choose among eight day-six exercise items with 50 charges** — The claim sends no item IDs or amounts. The catalogue is read-only. `crates/client-ui/src/features/0182-daily-reward/protocol.rs:32`
- **CLIENT · View last 15 claims for this character** — History shows up to 30 account/world receipts. `crates/client-ui/src/features/0182-daily-reward/state/details.rs:66`

### Weekly rewards, free then premium

- **CONTENT · Day 1 reward — 5 or 10 selected supplies** — Base schedule gives 2 or 4 cosmetic tokens. `content/interactions/daily-rewards.json:28`
- **CONTENT · Day 2 reward — 5 or 10 selected supplies** — Base schedule gives 1 or 2 prey wildcards. `content/interactions/daily-rewards.json:47`
- **CONTENT · Day 3 reward — 1 or 2 prey rerolls** — Base schedule gives one temple teleport scroll for both tiers. `content/interactions/daily-rewards.json:66`
- **CONTENT · Day 4 reward — 10 or 20 selected supplies** — Base schedule gives 30 minutes of 10% or 25% XP. `content/interactions/daily-rewards.json:85`
- **CONTENT · Day 5 reward — 1 or 2 prey rerolls** — Base schedule gives 3 or 6 cosmetic tokens. `content/interactions/daily-rewards.json:104`
- **CONTENT · Day 6 reward — 1 or 2 exercise items** — Base schedule gives 1 or 2 prey wildcards. `content/interactions/daily-rewards.json:123`
- **CONTENT · Day 7 reward — free 50% XP for 10 minutes** — Base schedule gives free 20% XP for 30 minutes. `content/interactions/daily-rewards.json:142`

### Forge history and prey prices

- **SERVER · Browse forge history** — History accepts a recent-entry limit up to 50. Crystal supports numbered pages of nine. The empty-list qualification does not check older pages. `crates/gameplay/dispatch-items/src/gameplay_transport/item_forge.rs:233`
- **CLIENT · Show reroll prices** — Confirmation estimates 200 gold per level or shows an unknown price. It does not read all three prices from the server as the donor does. `apps/client/src/bevy_shell/game_ui/prey/view.rs:378`

### Channels, console and guild presentation

- **SERVER · Open channel with participant list** — The public room set has no participant names. Private membership uses a separate extension. `crates/gameplay/dispatch-core/src/gameplay_transport/chat_intent/public_channels.rs:166`
- **CLIENT · Receive guild MOTD after 150 ms** — Opening requests the current guild record or displays cached text immediately. There is no 150 ms schedule. `apps/client/src/features/0036-chat-guild-room/input.rs:41`
- **CLIENT · Drop a 256-byte UTF-8 message after trimming** — 128 two-byte letters fit. The server accepts up to 255 Unicode scalars and 1,020 bytes. `crates/client-ui/src/features/0007-chat/protocol.rs:144`
- **SERVER · Keep all 255 ASCII message characters after prefixing guild and leader names** — The prefix consumes the message allowance and the end is cut off. `crates/gameplay/dispatch-social/src/gameplay_transport/chat_intent/public_channels.rs:44`
- **CLIENT · Route server text by message class** — Window notices retain only the latest per category between frames. Two system notices in the same frame collapse to one in that view. `apps/client/src/features/local-text-messages/view.rs:44`

### Dialogue variants and progression notices

- **SERVER · Conditional custom greeting** — Focus variants select by trigger and female-only condition. Arbitrary Lua predicates are not represented in this selector. `crates/gameplay/npc/src/npc_talk.rs:1532`
- **CLIENT · Announce bestiary progress** — Stage changes are polled for optional captures. A screenshot refresh is conditional and does not supply the donor’s per-race entry-change notification. `apps/client/src/features/local-reference-preferences/screenshot_backlog.rs:307`
- **CLIENT · Banner and screenshot for quest progress** — List changes produce start and completion banners. They do not trigger a quest screenshot. The banner queue counts those notices before its screenshot check. `apps/client/src/features/0016-quest-log/protocol.rs:267`

## Cross-checks

The reward family was checked again across the local and remote claim routes. Both pass through `apps/client/src/features/0182-daily-reward/input.rs:70` and `crates/client-ui/src/features/0182-daily-reward/protocol.rs:30`. Neither carries an item selection. The separate catalogue and history request is read-only. The runtime table loads at `crates/gameplay/content/src/content/daily_reward.rs:75`. Promotions can multiply quantities or duration but do not restore the item picker. The seven-day cycle itself matches.

The market accepts a tier field during negotiation at `crates/gameplay/dispatch-market/src/gameplay_transport/market.rs:153`. The active filter still admits only the default tier. The order book at `crates/gameplay/dispatch-market/src/gameplay_transport/market/details.rs:13` uses a definition and page. Market placement checks the charged fee against the calculated amount at `crates/gameplay/durability/src/durability/market/settlement.rs:297`.

The wallet is deliberately unified at `crates/gameplay/dispatch-store/src/gameplay_transport/store.rs:2442`. Gift confirmation at `crates/gameplay/durability/src/durability/coin_market/gift.rs:33` records a transfer operation. The history finding concerns the in-game purchase list only.

The two-member XP scenario uses the local formula at `apps/game-server/src/qualification/client_phases/full_e2ef4.rs:4704`. The production caller is `crates/gameplay/dispatch-social/src/gameplay_transport/party_xp.rs:467`. Shop amount validation uses the projected limits at `crates/client-ui/src/features/0081-npc-shop/state.rs:213`. Packed orders have a separate path.

## Paths checked by family

The TSV gives the decisive location. These shared paths connect the input or automatic event to the owner and the client reader.

- **Chat and private messages** — `apps/client/src/features/0007-chat/input.rs:24` → `crates/gameplay/dispatch-social/src/gameplay_transport/chat_intent.rs:518` → `crates/client-ui/src/features/0007-chat/view.rs:143` → `crates/client-ui/src/features/0259-chat-public-channels/protocol.rs:43`
- **Private channels** — `apps/client/src/features/0080-chat-private-channel/input.rs:27` → `crates/gameplay/dispatch-social/src/gameplay_transport/private_channel_world.rs:210` → `crates/gameplay/dispatch-social/src/gameplay_transport/private_channel_world.rs:305` → `apps/client/src/features/0080-chat-private-channel/protocol.rs:12`
- **Public rooms** — `apps/client/src/features/0259-chat-public-channels/input.rs:15` → `crates/gameplay/dispatch-social/src/gameplay_transport/chat_intent/public_channels.rs:207` → `apps/client/src/features/0259-chat-public-channels/protocol.rs:47`
- **Guild** — `apps/client/src/features/0036-chat-guild-room/input.rs:23` → `crates/gameplay/dispatch-social/src/gameplay_transport/guild_chat/admission.rs:25` → `apps/client/src/features/0036-chat-guild-room/protocol.rs:57`
- **NPC dialogue** — `apps/client/src/features/0003-npc-service/input.rs:42` → `crates/gameplay/dispatch-npc/src/gameplay_transport/npc_command.rs:694` → `crates/gameplay/npc/src/npc_talk.rs:1569`
- **NPC shop** — `apps/client/src/features/0081-npc-shop/input.rs:34` → `crates/gameplay/dispatch-npc/src/gameplay_transport/npc_shop.rs:182` → `apps/client/src/features/0081-npc-shop/protocol.rs:182` → `crates/client-ui/src/features/0081-npc-shop/state.rs:124`
- **Party** — `apps/client/src/features/0042-party/input.rs:10` → `crates/gameplay/dispatch-social/src/gameplay_transport/party_command.rs:492` → `crates/gameplay/dispatch-social/src/gameplay_transport/party_command.rs:433` → `apps/client/src/features/0042-party/protocol.rs:82`
- **Party analyser** — `crates/client-ui/src/features/0010-analyser/state/party.rs:98` → `crates/gameplay/dispatch-social/src/gameplay_transport/analyser_party_shared.rs:64` → `crates/gameplay/dispatch-social/src/gameplay_transport/analyser_party_shared.rs:198`
- **VIP** — `apps/client/src/features/0043-vip/input.rs:36` → `crates/gameplay/dispatch-social/src/gameplay_transport/vip.rs:13` → `crates/gameplay/durability/src/durability/vip.rs:323` → `apps/client/src/features/0043-vip/protocol.rs:12` → `apps/client/src/features/0043-vip/view.rs:71`
- **VIP presence** — `crates/gameplay/dispatch-social/src/gameplay_transport/vip_presence.rs:33` → `apps/client/src/features/0258-vip-presence/protocol.rs:10`
- **Trade** — `apps/client/src/features/0060-player-trade/input.rs:6` → `crates/gameplay/dispatch-trade/src/gameplay_transport/player_trade/command.rs:164` → `apps/client/src/features/0060-player-trade/protocol.rs:45`
- **Market** — `crates/client-ui/src/features/0063-market/protocol.rs:113` → `crates/gameplay/dispatch-market/src/gameplay_transport/market.rs:408` → `crates/gameplay/durability/src/durability/market/settlement.rs:287` → `apps/client/src/features/0063-market/protocol.rs:60`
- **Prey** — `crates/client-ui/src/features/0140-prey/protocol.rs:50` → `crates/gameplay/dispatch-progression/src/gameplay_transport/prey.rs:115` → `crates/gameplay/durability/src/durability/prey/command.rs:819` → `apps/client/src/features/0140-prey/protocol.rs:9`
- **Bestiary** — `crates/gameplay/dispatch-progression/src/gameplay_transport/charm_progression/catalogue.rs:14` → `apps/client/src/bevy_shell/game_ui/bestiary/widgets.rs:181` → `apps/client/src/bevy_shell/game_ui/bestiary/widgets.rs:550`
- **Tracker** — `crates/gameplay/dispatch/src/gameplay_transport/cyclopedia_tracker.rs:127` → `apps/client/src/features/0197-cyclopedia-tracker/protocol.rs:11`
- **Charms** — `apps/client/src/features/0067-bestiary-charm-progression/protocol.rs:28` → `crates/gameplay/dispatch-progression/src/gameplay_transport/charm_progression.rs:295` → `apps/client/src/features/0067-bestiary-charm-progression/protocol.rs:112`
- **Forge** — `crates/client-ui/src/features/0152-item-forge/protocol.rs:16` → `crates/gameplay/dispatch-items/src/gameplay_transport/item_forge.rs:95` → `crates/gameplay/durability/src/durability/item_forge_live/actions.rs:130` → `apps/client/src/features/0152-item-forge/protocol.rs:24`
- **Wheel and gems** — `apps/client/src/features/0148-wheel-allocation/input.rs:11` → `crates/gameplay/dispatch-progression/src/gameplay_transport/wheel_allocation.rs:17` → `apps/client/src/features/0148-wheel-allocation/protocol.rs:21`
- **Gem changes** — `crates/gameplay/dispatch/src/gameplay_transport/atelier.rs:25` → `crates/gameplay/dispatch-items/src/gameplay_transport/atelier.rs:147` → `apps/client/src/features/0148-wheel-allocation/gem_surface.rs:7`
- **Store** — `apps/client/src/features/0154-store/input.rs:244` → `crates/gameplay/dispatch-store/src/gameplay_transport/store.rs:438` → `apps/client/src/features/0154-store/protocol.rs:147`
- **Gift** — `apps/client/src/features/0154-store/input/gift.rs:20` → `crates/gameplay/dispatch/src/gameplay_transport/coin_transfer.rs:97` → `crates/client-ui/src/features/0154-store/state/gift.rs:126`
- **Quest log** — `apps/client/src/features/0016-quest-log/input.rs:49` → `crates/gameplay/dispatch-quests/src/gameplay_transport/connection/quest_log.rs:299` → `apps/client/src/features/0016-quest-log/protocol.rs:314`
- **Quest notices** — `apps/client/src/features/0016-quest-log/protocol.rs:347` → `apps/client/src/bevy_shell/game_ui/feature_dialogs/banner_queue.rs:124` → `apps/client/src/bevy_shell/game_ui/feature_dialogs/banner_queue.rs:186`
- **Achievements** — `crates/gameplay/dispatch-core/src/gameplay_transport/composed_admission/achievements.rs:58` → `apps/client/src/features/0008-achievement-notices/protocol.rs:52` → `apps/client/src/features/local-reference-preferences/screenshot_backlog.rs:417`
- **Character achievements** — `apps/client/src/features/0199-cyclopedia-character/protocol.rs:20` → `crates/gameplay/dispatch-core/src/gameplay_transport/cyclopedia_character.rs:36` → `apps/client/src/features/0199-cyclopedia-character/protocol.rs:195`
- **Window messages** — `apps/client/src/features/local-text-messages/view.rs:42` → `apps/client/src/features/local-text-messages/view.rs:21`

## OK behaviours without an exact check

- Seven days appear in the reward cycle — `crates/client-ui/src/features/0182-daily-reward/state/details.rs:92`
- Ghost receives PM but appears offline — `crates/gameplay/dispatch-social/src/gameplay_transport/chat_intent.rs:628`
- Announce membership change — `crates/gameplay/dispatch-core/src/gameplay_transport/private_channel_world/members.rs:130`
- List accessible public channels — `crates/gameplay/dispatch-core/src/gameplay_transport/chat_intent/public_channels.rs:62`
- Distinguish guild rank above member in chat — `apps/client/src/bevy_shell/game_ui/chat/widgets/messages.rs:247`
- Buy in backpacks — `crates/gameplay/dispatch-npc/src/gameplay_transport/npc_trade_command.rs:177`
- Sell ignoring equipment — `crates/client-ui/src/features/0081-npc-shop/state/options.rs:34`
- Refresh counts of sellable items — `crates/client-ui/src/features/0081-npc-shop/state/options.rs:41`
- Leader resets analyser — `crates/gameplay/dispatch-social/src/gameplay_transport/analyser_party_shared.rs:64`
- Leader switches price source — `crates/gameplay/dispatch-social/src/gameplay_transport/analyser_party_shared.rs:65`
- Leader edits item prices — `crates/gameplay/dispatch-social/src/gameplay_transport/analyser_party_shared.rs:77`
- Refresh party skulls — `crates/gameplay/dispatch-social/src/gameplay_transport/party_skull.rs:214`
- Refresh member health — `crates/gameplay/dispatch-social/src/gameplay_transport/party_command/list.rs:43`
- Refresh member mana — `crates/gameplay/dispatch-social/src/gameplay_transport/party_command/list.rs:45`
- Show member vocation — `crates/gameplay/dispatch-social/src/gameplay_transport/party_command/list.rs:40`
- Clamp VIP icon to ten — `crates/gameplay/domain/src/domain/vip.rs:6`
- Assign several VIP groups — `crates/gameplay/durability/src/durability/vip.rs:40`
- Place anonymous offer — `crates/gameplay/durability/src/durability/market/settlement.rs:291`
- Partially accept an offer — `crates/gameplay/durability/src/durability/market/settlement.rs:291`
- Inspect market item details — `crates/gameplay/dispatch-market/src/gameplay_transport/market.rs:326`
- Set prey option — `crates/gameplay/durability/src/durability/prey/command.rs:1014`
- Select any prey by race — `crates/gameplay/durability/src/durability/prey/command.rs:858`
- Refresh remaining prey time — `apps/client/src/bevy_shell/game_ui/prey/view.rs:573`
- Browse bestiary race classes — `crates/gameplay/dispatch-progression/src/gameplay_transport/charm_progression/catalogue.rs:221`
- Inspect monster data — `crates/gameplay/dispatch-progression/src/gameplay_transport/charm_progression/catalogue.rs:309`
- Open forge with eligible items — `crates/gameplay/dispatch-items/src/gameplay_transport/forge_preview.rs:76`
- Use fusion core — `crates/gameplay/durability/src/durability/item_forge_live/actions.rs:132`
- Reduce tier loss — `crates/gameplay/durability/src/durability/item_forge_live/actions.rs:133`
- Show fusion outcome — `crates/client-ui/src/features/0152-item-forge/protocol.rs:123`
- Show forge failure — `crates/client-ui/src/features/0152-item-forge/protocol.rs:166`
- Reject unknown character — `crates/gameplay/durability/src/durability/coin_market/gift.rs:10`
- Reject same-account character — `crates/gameplay/durability/src/durability/coin_market/gift.rs:12`
- Inspect character achievements — `crates/gameplay/dispatch-core/src/gameplay_transport/cyclopedia_character.rs:36`
- Banner and screenshot on achievement unlock — `apps/client/src/features/0008-achievement-notices/protocol.rs:52`
- Ordinary yell cooldown — `content/services/yell-cooldown.json:2`
- Speak in English Chat below 20 — `crates/gameplay/social-rules/src/public_channels.rs:62`
- Speak in Help at level one as a normal player — `crates/gameplay/social-rules/src/public_channels.rs:63`
- Speak in World Chat as an ordinary level one — `crates/gameplay/social-rules/src/public_channels.rs:61`
- Advertise below level 20 as a normal player — `crates/gameplay/social-rules/src/public_channels.rs:65`
- Join Guild Leaders — `crates/gameplay/social-rules/src/public_channels.rs:52`
- Party activity window — `crates/gameplay/social-rules/src/shared_experience.rs:6`
- Stay in shared XP range — `crates/gameplay/social-rules/src/shared_experience_split.rs:106`
- Reach minimum party level at default multiplier — `crates/gameplay/social-rules/src/shared_experience_split.rs:105`
- Four distinct vocations share XP — `crates/gameplay/social-rules/src/shared_experience_split.rs:129`

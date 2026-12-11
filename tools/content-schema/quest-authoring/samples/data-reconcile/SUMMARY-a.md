# CTGAP-QDATA-A reconciliation

Base `2b59f53a31bf25a7de863a20ce16bcc29947fcc9`. Counts cover the 82 assigned quest definitions and count each committed data hold once.

| Hold kind | Resolved | Unresolved |
| --- | ---: | ---: |
| `reported_source_gap.interactions_with_gaps` | 27 | 10 |
| `reported_source_gap.unresolved_items` | 42 | 20 |
| `requirement_unknown.min_level` | 0 | 8 |
| `requirement_unknown.premium` | 0 | 4 |
| `claim_item_semantics_missing` | 8 | 0 |
| `claim_source_data_missing` | 0 | 0 |
| `source_kind_log_flag_conflict` | 2 | 0 |
| Total | 79 | 42 |

An aggregate target lists its interaction and operand members, separated by ` | `. For a resolved aggregate, the root source locates its first entry. Later entries carry their own source. JSON Pointer fragments identify source operands and coverage checks.

CrystalServer `201189f871d23597b82caf88fd611454a2ddefb8` and Canary main `666a60f6fef803b043cbaf1c7b5fab219da9bfa9` were reviewed as donor revisions. TibiaWiki’s live API returned HTTP 402. Requirement review used the repository’s pinned MediaWiki captures where available.

## Unresolved holds

### `a_pirates_tail`

- `reported_source_gap.interactions_with_gaps`, `reported_source_gap.unresolved_items`. The shortcut and wave callbacks use position-indexed and randomized encounter operands, and the kill callbacks use distinct damage-map recipients. The full set of operands across those source scopes remains unverified. Wiki walkthroughs do not specify those donor callback operands.

### `adventurers_guild`

- `requirement_unknown.premium`. The donors register a quest-log group with mission-specific access. The wiki guild page describes the location and supplies no premium requirement for the grouped missions.
- `requirement_unknown.min_level`. Crystal registers Adventurers Guild as a quest-log group keyed by QuestLine with individual missions such as The Great Dragon Hunt. Neither donor provides a group-wide minimum. The wiki guild page describes the location and has no group-wide quest level.

### `an_uneasy_alliance_quest`

- `requirement_unknown.min_level`. The donor crystal-ball and renegade-orc gates check quest storage. Neither pins a quest-wide minimum. TibiaWiki lists 0? and recommends 70+, leaving the actual minimum indeterminate.

### `ancient_aucar_outfits_quest`

- `reported_source_gap.unresolved_items`. Crystal’s Ahau loot includes item 40578 and the named use callback consumes it to grant the base looks. The pinned wiki describes a timed equipment-qualified Ahau award and a separate Mitmah Vanguard award, but neither donor’s cited outfit callback supplies those addon or achievement operations.

### `awash_world_change`

- `reported_source_gap.unresolved_items`. Junkar Mines dialogue supplies join points, but the counted check also needs the pump, 202-coal drainage, Deepling kill and server-save transitions attached to the same world event. The donors and wiki do not supply an unambiguous shared event owner or complete transition mapping.

### `barbarian_arena_quest`

- `reported_source_gap.interactions_with_gaps`, `reported_source_gap.unresolved_items`. The arena death, pit and door callbacks depend on per-character arena indices, monster ownership and arena lifecycle. The donors furnish Lua parts, while the rounds and map binding required by the coverage check remain unverified and the wiki does not document those bindings.

### `battle_mage_outfits_quest`

- `requirement_unknown.min_level`. Dedoras gates the base and addons on Secret Library progress and item checks. Neither donor declares an outfit-specific numeric minimum. In the pinned wiki capture the level field is blank and 300+ is recommended.

### `bigfoot_s_burden_quest`

- `reported_source_gap.interactions_with_gaps`, `reported_source_gap.unresolved_items`. The aggregate mixes task cooldowns and dynamically selected mushroom, task-match and warzone operands. The pinned donors provide isolated callback logic and the wiki documents task outcomes, but a complete mapping to the held operands across those scopes remains unverified.
- `requirement_unknown.premium`. The pinned wiki field is partial. The donor routes use separate travel, task and warzone checks and supply no single quest-wide premium boolean.

### `blood_brothers_quest`

- `reported_source_gap.interactions_with_gaps`, `reported_source_gap.unresolved_items`. Shared fire-bug and Blood Brothers callbacks have different graph coverage across the pinned sources. The complete mapping for their target-dependent effects and repeat loops remains unverified. The wiki does not identify the donor callback operands.

### `bored_mini_world_change`

- `reported_source_gap.unresolved_items`. The Wyda reward exchange and giant-spider death handler do not establish an accepted monster attachment or event schedule. The wiki describes the event and herb but cannot establish the missing donor bindings.

### `chyllfroest_mini_world_change`

- `reported_source_gap.unresolved_items`. The Ursagrodon callback is a shared Tinder Box component. Its donor registration does not establish seasonal activation, access or population for the entire event, and the wiki supplies no matching donor bindings.

### `cults_of_tibia_quest`

- `reported_source_gap.interactions_with_gaps`, `reported_source_gap.unresolved_items`. The aggregate contains several independent cult encounter lever loops, wave spawns and room-dependent participant lists. A complete mapping of those operands to the joined graphs remains unverified. The wiki does not list the Lua participant scopes or map operand bindings.

### `dangerous_depths_quest`

- `reported_source_gap.interactions_with_gaps`, `reported_source_gap.unresolved_items`. The lava-pump source writes access to nearby player spectators, and other callbacks use different player and boss-zone selectors. A complete recipient and access mapping across the aggregate remains unverified. Wiki routes do not specify the selectors.

### `dark_trails_quest`

- `requirement_unknown.min_level`. Ezebeth begins the first mission with a dialogue topic and storage check. The donors provide no explicit quest-wide level floor, and the pinned wiki level field is ?.

### `decaying_defender_outfits_quest`

- `reported_source_gap.unresolved_items`. The sources describe separate Rotten Blood encounter and consumable actions. The complete boss-to-item acquisition and award mapping for this outfit remains unverified.

### `dream_warrior_outfits_quest`

- `reported_source_gap.unresolved_items`. Undal, Vanys and Dream Courts death callbacks contain separate exchanges and encounter effects. A complete mapping of encounters to item acquisition and subsequent award remains unverified.

### `dreamer_s_challenge_quest`

- `reported_source_gap.interactions_with_gaps`, `reported_source_gap.unresolved_items`. The puzzle callbacks depend on ordered well, wall, clock and tile configurations. The coverage check also needs NPC and map bindings beyond the named callbacks. A complete mapping of these operands remains unverified in the donors or wiki.

### `factions`

- `requirement_unknown.premium`. Neither donor gives a premium predicate for the whole Factions quest-log group. The wiki category page supplies no group-wide premium boolean.
- `requirement_unknown.min_level`. Factions is a donor quest-log group with Marid and Efreet branches. Neither the group registration nor the wiki category page gives a quest-wide minimum for the group.

### `falconer_outfits_quest`

- `reported_source_gap.unresolved_items`. Crystal’s Walter Jaeger dialogue grants looktypes 1282 and 1283. Its separate Hunting Task Shop purchase code grants only the configured looktype 1282. The pinned wiki describes the outfit and achievement but does not identify an executable achievement grant for either donor route.
- `requirement_unknown.min_level`. Crystal gives prices and looktype 1282 in the hunting-task shop offers with no minimum level field. The pinned wiki level field is blank.

### `feral_trappers_quest`

- `reported_source_gap.unresolved_items`. Crystal’s Hunting Task Shop passes only looktype 1907 to addOutfit. The outfit registry defines female looktype 1906, but the purchase code does not grant it or the Feral Trapper achievement. The pinned wiki describes the rewards without donor delivery semantics.
- `requirement_unknown.min_level`. Crystal gives prices and looktype 1907 in the hunting-task shop offers with no minimum level field. The pinned wiki level field is blank.

### `ferumbras_ascension_quest`

- `reported_source_gap.interactions_with_gaps`, `reported_source_gap.unresolved_items`. Multiple independent boss seals share operands across encounter and puzzle scripts. The donors have code for individual callbacks, but a complete mapping of the flower, room, recipient and boss-stage operands is unverified. The wiki gives routes without the donor bindings.

### `forgotten_knowledge_quest`

- `reported_source_gap.interactions_with_gaps`, `reported_source_gap.unresolved_items`. The joined boss and encounter callbacks use distinct spectator selection, scheduled cleanup and temporary map operations. A complete mapping across those operands remains unverified. Wiki walkthroughs omit the donor callback values.

### `formal_dress_outfits_quest`

- `reported_source_gap.unresolved_items`. Crystal grants the base via LordRetroMonsterDeath and drops the decorative plume and brass button from Lord Retro. Both outfit item rows omit an achievement, while the shared completion branch reads that field. The pinned wiki names Sharp Dressed but supplies no matching donor grant operand.

### `friends_and_traders`

- `requirement_unknown.premium`. The donors register Friends and Traders as a quest-log group. Premium values on individual trade pages do not give a premium requirement for the group.
- `requirement_unknown.min_level`. The donors register Friends and Traders as a quest-log group. The wiki group lists separately scoped trades, with no group-wide numeric level minimum.

### `goblin_merchant_quest`

- `reported_source_gap.unresolved_items`. Rafzan has task dialogue but the six task implementations, progress writers and full reward/acquisition effects are absent from the cited callback. Wiki descriptions do not identify those donor operands.

### `grave_danger_quest`

- `reported_source_gap.interactions_with_gaps`, `reported_source_gap.unresolved_items`. The pinned Crystal release has no creaturescripts_zelosDeath.lua or equivalent InquisitionOutfitReceived grant in its Grave Danger scripts. Canary main has King Zelos phase callbacks, but these do not supply the removed callback’s recipient and outfit-grant operands. The wiki does not identify an equivalent donor event binding.

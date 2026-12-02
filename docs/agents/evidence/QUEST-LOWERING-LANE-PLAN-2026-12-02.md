# Quest lowering lane plan · 2026-12-02

## Staging inventory

Base is `origin/staging` at `ddbc75d2d2fafac21559fd41e54ec57ad7386eed`.
The fetched CTGAP report is at `770a5f570ce5c07989fa384be0c994e4c39b0c78` and
uses main `2b59f53a31bf25a7de863a20ce16bcc29947fcc9`. Reading each revision's
index, then decoding every listed shard's `records[].definition` and comparing
the complete records by identity, produced identical records. The index is the
only changed path under `definitions/` between those bases.
[CTGAP report, Definition readiness](https://github.com/Oteryn/Oteryn-Game/blob/770a5f570ce5c07989fa384be0c994e4c39b0c78/docs/agents/evidence/CTGAP-QUEST-2026-12-02.md#definition-readiness) ·
[`content/quests/definitions/index.json:1`](../../../content/quests/definitions/index.json#L1)

| Staging filter | Definitions |
| --- | ---: |
| All indexed | 352 |
| `definition_ready` / `waiting_data` / `waiting_native_bindings` | 43 / 241 / 68 |
| Donor with `quest_native_lowering_missing` | 179 |
| Donor with `claim_native_lowering_missing` | 59 |
| Donor with both | 13 |
| Donor with either / donor waiting on other data only | 225 / 16 |
| Authored with both quest and trigger/delivery holds | 68 |
| Distinct definitions allocated | 293 |

Count each `missing_data[].code` once per definition for the table. Count all
claim hold rows separately by `source_key` to obtain **90 claims** on those 59
definitions: 29 `kv/*`, 16 `quest/key/id*`, 44 `quest/u*`, and one
`quest/pre_u6_0/*` under `ornamented_shield_quest`. The 13 overlapping quest
keys and all their claims travel together. The remaining 46 claim-only
definitions receive chest/claim scope. For the 68 authored recipes, occurrences
by stage kind are talk 79, explore 58, use 111, collect 36, kill 64, complete 68.
Reward intents are item 76, achievement 30, outfit 22, access 13, experience 6
and none 1. These are stage and intent occurrences. They give no count of
unimplemented mechanics.

The checked-in journey census maps 29 journeys, 19 slices and 2 other-lane
assignments across the 179 donor quests. It maps another 5 journeys and 8 slices
in the 46 claim-only definitions, and 5 journeys and 8 slices in the 68 authored
definitions. The respective embedded binding counts are 25, 5 and 9. Treat both
signals as leads for reuse. Check each test's scope against the selected recipe.
For an other-lane assignment, the listed lane owns reconciliation of the
evidence and new per-key paths, with the existing implementation owner retaining
their files. No PostgreSQL cases were executed for this plan.
[`quest-journey-evidence.tsv:1`](../../../tools/content-schema/quest-authoring/quest-journey-evidence.tsv#L1) ·
[`quest-journey-coverage.md:7`](../../reference/quest-journey-coverage.md#L7)

## What closes a quest or claim

**One donor quest.** The source projection always sets
`quest_native_lowering_missing` on a non-`reward_only` donor and describes
missing tracks, bounds, transitions and requested-by bindings. A server patch
by itself cannot clear that row. Use either a source-faithful lowering with
evidence for each original track, bound and transition, or an executable
chosen route with that same canonical Quest identity. All 179 have a
data-complete chosen recipe in the staging record. For a chosen route, use
`oteryn_recipe.payload.recipe` with its verified digest, owner and admission.
For authored use the direct `recipe` and its evidence. Declare bounded tracks
and objective transitions, bind each stage to the authoritative event and
concrete selector, preserve predecessor/default compatibility, project the
journal, and bind a terminal transition and the actual deliveries. Prove the
ordered journey from fresh eligibility through completion, including refusal,
replay and persisted state. A chest, a TALK callback, or a progress candidate
on its own proves that slice. Original donor data and fidelity holds may coexist
with an executable chosen route. A source-faithful hold removal or a separate
chosen-runtime status is a content-session change.
[`quest_tree_authoring.py:254`](../../../tools/content-schema/quest-authoring/quest_tree_authoring.py#L254) ·
[`quest_tree_authoring.py:297`](../../../tools/content-schema/quest-authoring/quest_tree_authoring.py#L297) ·
[`quest_completion_authoring.py:109`](../../../tools/content-schema/quest-authoring/quest_completion_authoring.py#L109) ·
[`authored_quest_authoring.py:86`](../../../tools/content-schema/quest-authoring/authored_quest_authoring.py#L86) ·
[`authored_bindings/imported_recipe.rs:27`](../../../crates/gameplay/quests/src/quest/authored_bindings/imported_recipe.rs#L27) ·
[`authored_bindings/embedded.rs:209`](../../../crates/gameplay/quests/src/quest/authored_bindings/embedded.rs#L209)

**Worked donor supersession · Outlaw Camp.** The runtime boot input is the
completion242 chosen recipe (the attachment reads `recipes.json`) plus the
exact recipe digest in `outlaw_camp_journey.json`. The latter declares
bounded tracks, collects the chest keys, binds two native STEP selectors, and
uses an exact treasure placement for terminal USE. The chest input has its own
placement capture. The Rust build scans the binding directory and boot attaches
the recipe-verified bindings to the quest catalogue. Dispatch observes
inventory changes and routes native STEP and USE. The dedicated PG journey
uses production World claims, passes the gates and checks journal completion.
The source quest hold and the two reported-source-gap rows are still present.
The generator independently reconciles the four chest-key holds against
qualified exact native USE evidence and the PG cohort.
[`completion242/recipes.json:36080`](../../../tools/content-schema/quest-authoring/samples/completion242/recipes.json#L36080) ·
[`quest_completion_authoring.py:60`](../../../tools/content-schema/quest-authoring/quest_completion_authoring.py#L60) ·
[`outlaw_camp_journey.json:5`](../../../content/quests/authored-bindings/outlaw_camp_journey.json#L5) ·
[`outlaw_camp_journey.json:175`](../../../content/quests/authored-bindings/outlaw_camp_journey.json#L175) ·
[`outlaw-camp.json:1`](../../../tools/content-schema/world-authoring/samples/quest-chest-bindings/outlaw-camp.json#L1) ·
[`build_authored_bindings.rs:53`](../../../crates/gameplay/quests/build_authored_bindings.rs#L53) ·
[`loader.rs:202`](../../../crates/gameplay/quests/src/quest/loader.rs#L202) ·
[`quest_collections.rs:9`](../../../crates/gameplay/dispatch/src/gameplay_transport/quest_collections.rs#L9) ·
[`quest_callbacks.rs:1640`](../../../crates/gameplay/dispatch/src/gameplay_transport/quest_callbacks.rs#L1640) ·
[`quest_callbacks.rs:2311`](../../../crates/gameplay/dispatch/src/gameplay_transport/quest_callbacks.rs#L2311) ·
[`outlaw_camp_journey.rs:65`](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/outlaw_camp_journey.rs#L65) ·
[`outlaw_camp_journey.rs:353`](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/outlaw_camp_journey.rs#L353) ·
[`quest_tree_authoring.py:606`](../../../tools/content-schema/quest-authoring/quest_tree_authoring.py#L606) ·
[`quest_catalogue_chests_qchk4.rs:25`](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/quest_catalogue_chests_qchk4.rs#L25)

**One claim.** Resolve the exact RewardClaim owner, source key and revision to
one canonical grant identity. Specify scope, eligibility, exact item/container
contents, count and attributes, key number where relevant, and claim grouping
or alternatives. Bind the exact native world placement or the authorized NPC
or world callback, then grant through the fenced, idempotent mint path with
the correct progress effects. Prove USE or the actual callback from the
production binding plus replay/refusal. For ordinary RewardClaims the quest
projection stops emitting the hold when the projected claim is ready.
`authored_variant_v1` always emits the hold in the historical projection.
Retain that evidence and have the content session reconcile the precise row
after frozen SOURCE validation. One qualified placement cannot stand in for
other placements or sibling claim keys. The runtime-applied placement check and
the PG qualification serve different purposes.
[`quest_tree_authoring.py:254`](../../../tools/content-schema/quest-authoring/quest_tree_authoring.py#L254) ·
[`quest_tree_authoring.py:735`](../../../tools/content-schema/quest-authoring/quest_tree_authoring.py#L735) ·
[`reward_claim_runtime.py:10`](../../../tools/content-schema/quest-authoring/reward_claim_runtime.py#L10) ·
[`quest_callback_coverage.py:673`](../../../tools/content-schema/quest-authoring/quest_callback_coverage.py#L673) ·
[`bundle_chest.rs:356`](../../../crates/gameplay/dispatch/src/gameplay_transport/bundle_chest.rs#L356)

**Worked claim removal · Botany Almanach.** The native route document and
Rabaz offer cover the story. The claim is
`oteryn:reward-claim.quest.u8_6.an_interest_in_botany.botany_almanach`.
The generated claim variant and World capture identify the exact chest and Crystal UID 6296. The embedded
World RewardClaim binder checks the placement against admitted definitions.
Dispatch owns USE and durable mint. The PG chest cohort lists the precise
claim and tests USE, replay and refusal. A separate journey acquires and
returns the Almanach. The generator reads the live claim and the callback
coverage input, checks provenance/owner, position, UID and a single item
11699, then removes that exact hold. The staging Quest row is
`definition_ready` with zero holds.
[`an_interest_in_botany_journey.json:5`](../../../content/quests/authored-bindings/an_interest_in_botany_journey.json#L5) ·
[`npc-offers/an-interest-in-botany.json:1`](../../../content/quests/npc-offers/an-interest-in-botany.json#L1) ·
[`reward-claim-variants-00100-00104.json:1`](../../../content/interactions/reward_claims/reward-claim-variants-00100-00104.json#L1) ·
[`quest-chest-bindings/an-interest-in-botany.json:11`](../../../tools/content-schema/world-authoring/samples/quest-chest-bindings/an-interest-in-botany.json#L11) ·
[`world_reward_claims.rs:207`](../../../crates/gameplay/content/src/content/world_reward_claims.rs#L207) ·
[`bundle_chest.rs:106`](../../../crates/gameplay/dispatch/src/gameplay_transport/bundle_chest.rs#L106) ·
[`quest_catalogue_chests.rs:462`](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/quest_catalogue_chests.rs#L462) ·
[`quest_catalogue_chests.rs:782`](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/quest_catalogue_chests.rs#L782) ·
[`an_interest_in_botany_journey.rs:466`](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/an_interest_in_botany_journey.rs#L466) ·
[`quest_tree_authoring.py:388`](../../../tools/content-schema/quest-authoring/quest_tree_authoring.py#L388)

**Content-session requests.** Publish a quest/stage/claim witness input keyed
by identity and revision, carrying the selected recipe digest, native file
and entry, admitted event or delivery, and PG case. Generalize the post-snapshot
claim reconciliations and add independently verifiable descriptions for
source-faithful and chosen-route coverage. Project authored trigger/delivery
holds from full stage and reward evidence. Preserve other data holds and the
frozen completion242 originals. Update the schema and guards with the
projection, validity and negative cases. Update the matrix and binding packet
consumers together. The current matrix classifies hold codes and progress
candidates. The TALK verifier checks exact compiled references, recipe
membership, owner and bounded writes and can enable an individual binding stage.
It expressly disallows certifying completion from that TALK evidence. Treat NPC,
recipe, reward and source packets as evidence proposals before approval and
boot admission.
[`quest_completion_authoring.py:45`](../../../tools/content-schema/quest-authoring/quest_completion_authoring.py#L45) ·
[`quest_completion_matrix.py:173`](../../../tools/content-schema/quest-authoring/quest_completion_matrix.py#L173) ·
[`quest_binding_authoring.py:124`](../../../tools/content-schema/quest-authoring/quest_binding_authoring.py#L124) ·
[`binding_packets/source.py:9`](../../../tools/content-schema/quest-authoring/binding_packets/source.py#L9) ·
[`native_talk_binding_evidence.py:68`](../../../tools/content-schema/quest-authoring/native_talk_binding_evidence.py#L68) ·
[`native_talk_binding_evidence.py:165`](../../../tools/content-schema/quest-authoring/native_talk_binding_evidence.py#L165)

## Native mechanisms and Rust ownership

Staging already has a native path for all six trigger categories and the five
reward categories. Missing work sits at specific composition boundaries
below. The lane should ship the smallest missing extension demonstrated by
a real row and its selected route. Here **Q** is
`crates/gameplay/quests/src/quest/`, **T** is
`crates/gameplay/dispatch/src/gameplay_transport/`, **W** is
`crates/gameplay/content/src/content/` and **D** is
`crates/gameplay/durability/src/durability/`.

| Trigger or reward | Existing path and missing capability | Single owner for the gap |
| --- | --- | --- |
| NPC dialogue | Exact speaker, keywords and native bounded callbacks exist. The native TALK profile rejects participants and increment/at-least storage. Reuse admitted NPC rules for richer dialogue where available. For proven routes that require a missing predicate or grouped hand-in, extend the native offer/rule path and preserve active topic, exact NPC and per-route admission. | A3 · `T/npc_command/reward_callbacks.rs` for routing. A1 owns any change to the binding validator. |
| Explore / arrival | STEP and exact placement selectors exist. Bind known placements and server-observed arrivals. If the recipe requires geometry or an arrival path outside those selectors, fill the specific authoritative observation gap with single-credit and before/after presence semantics. Travel or a marker alone supplies no credit. | A2 · `T/quest_callbacks.rs` |
| Use | Native MapUse, CarriedUse, TerrainUse, TaskBoardUse and DoorUse exist. The generic world directory is still a hardcoded list. Load per-entry native objects and counterpart evidence; extend only a missing exact operand/effect for a reviewed recipe, including refusal at a wrong tile or ordinal. | A2 · `Q/world_callbacks.rs` |
| Collect | Inventory and reward changes already invoke collection evaluation. Use that for possession. For genuine delivery, require exact item debits and durable transition in the same write via the existing NPC hand-in. Extend `after_inventory_change` only for an identified missing accepted acquisition event. | A4 · `T/quest_collections.rs` for collection credit |
| Kill | Authored counters and native death capture already run via kill settlement. The source-death registry embeds an explicit file list. Admit per-entry death sources with stable creature/area/encounter identities and preserve recipient eligibility, caps and deduplication. A quest that needs encounter creation first depends on the encounter owner. | A4 · `Q/source_deaths.rs` |
| Terminal completion | `Stage.completes` drives a transition and the native Quest Log already exists. Boot verifies owner/recipe/admission but lacks general end-to-end stage/terminal/delivery coverage; some existing files intentionally bind a slice. Add a reviewed full-route admission profile, keep slice admission, consume per-quest journal entries and preflight predecessor compatibility. Terminal credit must come from the actual last authorized event after reachable predecessors. | A1 · `Q/authored_bindings/embedded.rs` |
| Item | Native chest mint, NPC exchange and world delivery exist. Bind exact item/variant, quantity, custody, inventory-full behavior and grant identity. Close only demonstrated source/output shapes missing from the existing admission path. | A5 · `W/world_reward_claims.rs` for claim shapes; A3 · `D/reward_claim_mint/quest.rs` for callback value execution. |
| Achievement | The native NPC transaction already has typed grant and progress effects. Resolve exact achievement key and use the registered source; where a non-NPC endpoint genuinely grants it, require the existing grant owner in that fenced completion. | A3 · `D/reward_claim_mint/quest.rs` |
| Outfit | Earned base/addon grants and full-outfit achievement conditions exist. Resolve the cosmetic/addon/sex and exact custody/duplicate rules; use a qualified source grant. A route needing a new catalogue definition is a cosmetic-owner handoff. | A3 · `D/reward_claim_mint/quest.rs` |
| Access | Bounded tracks, completed-quest guards and authorized World passages exist. Bind the actual consumer at the gate, with the correct character or World scope. Extend only a gate check that current selectors cannot express. | A2 · `T/quest_callbacks.rs` |
| Experience | NPC and world callbacks already carry XP, and admission pays pending obligations once. Bind the amount to the terminal transition. Any additional event should create the existing durable obligation through its transition, without an additional payout path. | A2 · `D/quest_world_callback/completion.rs` for world completion, with payout unchanged in `T/quest_admission.rs`. |

Trigger and reward implementation anchors.
[`authored_bindings.rs:49`](../../../crates/gameplay/quests/src/quest/authored_bindings.rs#L49) ·
[`authored_bindings.rs:209`](../../../crates/gameplay/quests/src/quest/authored_bindings.rs#L209) ·
[`reward_callbacks.rs:381`](../../../crates/gameplay/quests/src/quest/reward_callbacks.rs#L381) ·
[`world_callbacks.rs:513`](../../../crates/gameplay/quests/src/quest/world_callbacks.rs#L513) ·
[`world_callbacks.rs:808`](../../../crates/gameplay/quests/src/quest/world_callbacks.rs#L808) ·
[`source_deaths.rs:148`](../../../crates/gameplay/quests/src/quest/source_deaths.rs#L148) ·
[`grizzly_kills.rs:56`](../../../crates/gameplay/dispatch/src/gameplay_transport/grizzly_kills.rs#L56) ·
[`quest_kill_objectives.rs:303`](../../../crates/gameplay/dispatch/src/gameplay_transport/quest_kill_objectives.rs#L303) ·
[`quest_stage_events.rs:7`](../../../crates/gameplay/dispatch/src/gameplay_transport/quest_stage_events.rs#L7) ·
[`log/loader.rs:79`](../../../crates/gameplay/quests/src/quest/log/loader.rs#L79) ·
[`reward_claim_mint/quest.rs:570`](../../../crates/gameplay/durability/src/durability/reward_claim_mint/quest.rs#L570) ·
[`reward_claim_mint/quest.rs:623`](../../../crates/gameplay/durability/src/durability/reward_claim_mint/quest.rs#L623) ·
[`quest_world_callback/completion.rs:12`](../../../crates/gameplay/durability/src/durability/quest_world_callback/completion.rs#L12) ·
[`quest_admission.rs:92`](../../../crates/gameplay/dispatch/src/gameplay_transport/quest_admission.rs#L92)

| Claim target family | Reuse and remaining work | Single owner for the gap |
| --- | --- | --- |
| `kv/*` | Existing grant identity and chest mint cover scalar one-shot claims. Resolve donor KV scope and exact grant/placements, especially shared KV alternatives. Preserve a single receipt across aliases. A per-entry alias loader is needed for native counterpart rows outside the current singleton. | A5 · `W/world_reward_claims/native_aliases.rs` |
| `quest/key/id*` | The binder accepts a narrow key-only pending profile and parses an explicit key binding. Outlaw Camp is production precedent. Preserve distinct numbered keys, exact source UID/revision and minted key metadata so the intended door opens. Extend the exact candidate profile only when evidence reveals a new shape. | A5 · `W/world_reward_claims.rs` |
| `quest/u*` and `quest/pre_u6_0/*` | Version prefixes express provenance. Reuse native root/ordinal, source variant and container/item/attribute readers. Lower held claim-specific grant and progress semantics, including peer groups. Keep unsupported charges, text, choice and nested contents held until exact evidence exists. Treat the historical Ornamented Shield companion as its own source key and reconcile to the evidenced grant identity. | A5 · `W/world_reward_claims.rs` for placement/output admission; `Q/completion_sets.rs` owns peer-group completion. |

[`world_reward_claims.rs:384`](../../../crates/gameplay/content/src/content/world_reward_claims.rs#L384) ·
[`world_reward_claims.rs:490`](../../../crates/gameplay/content/src/content/world_reward_claims.rs#L490) ·
[`world_reward_claims.rs:634`](../../../crates/gameplay/content/src/content/world_reward_claims.rs#L634) ·
[`world_reward_claims.rs:1018`](../../../crates/gameplay/content/src/content/world_reward_claims.rs#L1018) ·
[`native_aliases.rs:50`](../../../crates/gameplay/content/src/content/world_reward_claims/native_aliases.rs#L50) ·
[`completion_sets.rs:188`](../../../crates/gameplay/quests/src/quest/completion_sets.rs#L188) ·
[`reward_claim_mint/quest.rs:1121`](../../../crates/gameplay/durability/src/durability/reward_claim_mint/quest.rs#L1121)

## File ownership and registration

Phase B writes uniquely named native inputs and auto-mounted test files. A
JSON directory is a lane surface only when the runtime loader actually reads
it. Today `authored-bindings/` is scanned, but its global document/quest
limits are 128 and its stage cap is 2,048. Staging already has 40 documents,
43 quests and 294 stages there. The proposed per-key package exceeds the
document/quest limit. A1 must measure the combined catalogue, set and test
explicit bounded budgets, and make dynamic registry discovery deterministic
and fail closed on collisions, invalid input or missing required evidence.
Check both single-lane and aggregate package boot. Rust-generated includes
in Cargo's output directory require no tracked changes.
[`build_authored_bindings.rs:5`](../../../crates/gameplay/quests/build_authored_bindings.rs#L5) ·
[`build_authored_bindings.rs:53`](../../../crates/gameplay/quests/build_authored_bindings.rs#L53) ·
[`authored_bindings.rs:33`](../../../crates/gameplay/quests/src/quest/authored_bindings.rs#L33) ·
[`authored_bindings/embedded.rs:14`](../../../crates/gameplay/quests/src/quest/authored_bindings/embedded.rs#L14)

| Shared surface excluded from Phase B | One writer or alternative |
| --- | --- |
| `tools/content-schema/quest-authoring/**`, including binding packet, matrix, authoring, test and frozen source projection guards. `content/quests/definitions/**`, including all shards and index. | Content session owns both through `claude/happy-davinci-ijz3wy-ctpkg`. Receive witness packets and implement any projection changes there. |
| World pins, placement index/regions, RewardClaim definition shards/index, generated missions/objectives, binding plans and derived registries, including coverage and any derived reward declarations. | qint regenerates once from the combined package. Coordinate new placements or canonical claim inputs with their World or RewardClaim authoring owner before cutover. Phase B submits exact required inputs with its per-entry evidence and retains the hold while the physical or canonical dependency is outstanding. |
| `world-callbacks.json`, `native-counterparts.json`, `native-world-callback-bindings.json`, `authored-world-callbacks.json` | A2 adds per-entry `world-callbacks/` and `native-counterparts/` variants through the same validators. Existing shared rows stay with their current owner. |
| `claim-sets.json`, `native-reward-placement-aliases.json` and shared reward callback registries | A5 loads per-entry `claim-sets/` and `native-reward-placement-aliases/`. A3 owns NPC/native reward callback and offer discovery. Direct recipe-owned callbacks stay inside the compiled binding document where possible. |
| Shared mission/objective registries, hardcoded Rust lists, `mod.rs`, static boot configs and test mounts | A1 owns the common build discovery and journal composition. Individual consumer registries have the Phase A owners below. Phase B uses existing auto-mount hooks and does not add any registration line. |

A scanned directory with legacy shared documents can reserve the
`r4_<lane>_` prefix for automatic discovery and leave the existing
`include_str!` list in place. It must read each document exactly once.
If the existing key is in a multi-quest document, use its evidence as-is
or request one migration by its registry owner before adding a successor.
Preserve published IDs, save hashes, predecessor semantics and claim
receipts. Reject two active writers for one event or reward. World anchor
collisions, shared NPC slots and claim peers are semantic collisions even when
the files are disjoint. Have their mechanism owner resolve them before
issuing the affected packets. Every lane excludes all shared files outside
its declared ownership.
[`world_callbacks.rs:17`](../../../crates/gameplay/quests/src/quest/world_callbacks.rs#L17) ·
[`world_callbacks/counterparts.rs:26`](../../../crates/gameplay/quests/src/quest/world_callbacks/counterparts.rs#L26) ·
[`completion_sets.rs:111`](../../../crates/gameplay/quests/src/quest/completion_sets.rs#L111) ·
[`reward_callbacks.rs:738`](../../../crates/gameplay/quests/src/quest/reward_callbacks.rs#L738) ·
[`npc offers.rs:13`](../../../crates/gameplay/dispatch/src/gameplay_transport/npc_command/reward_callbacks/offers.rs#L13) ·
[`apps/game-server/build.rs:23`](../../../apps/game-server/build.rs#L23) ·
[`dispatch/build.rs:28`](../../../crates/gameplay/dispatch/build.rs#L28)

The S06/S10 gap train shows per-entry offers and existing shared assembly
edits arriving together. Use Make Believe's native NPC case as a precedent
for a slice. The S06 addon PG case shows the separate earned-cosmetic owner. #3688 models separate auto-mounted journey tests and a
coverage manifest. Here the manifest and other tracked outputs go to qint
and Phase B tests keep lane-private fixtures in the mounted file.
[`make-believe.json:1`](../../../content/quests/npc-offers/make-believe.json#L1) ·
[`questpc7_eligibility.rs:50`](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/questpc7_eligibility.rs#L50) ·
[`s06cosm_alias_addon.rs:1`](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/s06cosm_alias_addon.rs#L1) ·
[#3547](https://github.com/Oteryn/Oteryn-Game/pull/3547) ·
[#3502](https://github.com/Oteryn/Oteryn-Game/pull/3502) ·
[#3688](https://github.com/Oteryn/Oteryn-Game/pull/3688)

## Lane schedule and paths

Phase A has no quest-key assignments and owns Rust only. Its lanes can work
against the same baseline once A1 publishes the entry shape and filename
contract. A1 owns build discovery across the three consumer crates. Generate each
include list in its consumer crate’s output directory, using a shared
build-time filename contract and preserving existing module interfaces. A5 consumes A2 only for a claim that needs a world callback or access
effect. A2 consumes A3's existing value transaction API when a covered
world terminal needs its effects. These are integration dependencies. The
core Rust patches have disjoint file sets.

| Lane | Phase | Quests | Owned paths | Depends on |
| --- | --- | ---: | --- | --- |
| A1 Catalogue and terminal | A | 0 | `crates/gameplay/{quests,content,dispatch}/build.rs`, `crates/gameplay/quests/build_authored_bindings.rs`, `Q/{loader.rs,log/loader.rs,authored_bindings.rs,authored_bindings/{embedded,imported_recipe,embedded_tests}.rs}` | — |
| A2 World events | A | 0 | `Q/{world_callbacks.rs,world_callbacks/**}`, `T/{quest_callbacks.rs,quest_callbacks/**,quest_terrain_uses.rs,quest_door_uses.rs}`, `D/quest_world_callback/completion.rs` | A1 registry contract |
| A3 NPC and reward execution | A | 0 | `Q/{reward_callbacks.rs,reward_callbacks/**,npc_rules/evaluate.rs}`, `T/npc_command/{reward_callbacks.rs,reward_callbacks/**,quest_dialogue.rs}`, `D/reward_claim_mint/quest.rs` | A1 registry contract |
| A4 Collect and death | A | 0 | `Q/{source_deaths.rs,native_kill_goals.rs,authored_bindings/{collection,kills}.rs}`, `T/{quest_collections.rs,quest_kill_objectives.rs,grizzly_kills.rs}` | A1 registry contract |
| A5 Claim admission | A | 0 | `W/{world_reward_claims.rs,world_reward_claims/**}`, `T/{bundle_chest.rs,native_claim_reward.rs}`, `Q/completion_sets.rs` | A1 registry contract |
| D01 | B | 18 | D01 per-key paths below | A1, A2, A3, A4, A5 |
| D02 | B | 18 | D02 per-key paths below | A1, A2, A3, A4, A5 |
| D03 | B | 18 | D03 per-key paths below | A1, A2, A3, A4, A5 |
| D04 | B | 18 | D04 per-key paths below | A1, A2, A3, A4, A5 |
| D05 | B | 18 | D05 per-key paths below | A1, A2, A3, A4, A5 |
| D06 | B | 18 | D06 per-key paths below | A1, A2, A3, A4, A5 |
| D07 | B | 18 | D07 per-key paths below | A1, A2, A3, A4, A5 |
| D08 | B | 18 | D08 per-key paths below | A1, A2, A3, A4, A5 |
| D09 | B | 18 | D09 per-key paths below | A1, A2, A3, A4, A5 |
| D10 | B | 17 | D10 per-key paths below | A1, A2, A3, A4, A5 |
| C01 | B | 16 | C01 per-key paths below | A1, A5 |
| C02 | B | 15 | C02 per-key paths below | A1, A5 |
| C03 | B | 15 | C03 per-key paths below | A1, A5 |
| H01 | B | 17 | H01 per-key paths below | A1, A2, A3, A4, A5 |
| H02 | B | 17 | H02 per-key paths below | A1, A2, A3, A4, A5 |
| H03 | B | 17 | H03 per-key paths below | A1, A2, A3, A4, A5 |
| H04 | B | 17 | H04 per-key paths below | A1, A2, A3, A4, A5 |

Each Phase B row owns the following globs expanded **only** for keys in its
membership below. Set `<lane>` to the lowercase lane ID and `<key>` to the
listed suffix, replacing the authored dot with an underscore for filenames.
Keep the full canonical key in the document. Globs denote optional files;
choose the smallest number of inputs supported by the appropriate loader.

- **D and H** use `content/quests/{authored-bindings,missions,objectives,npc-callbacks,npc-offers,world-callbacks,native-counterparts,native-death-bindings,native-reward-callbacks,native-reward-placement-aliases,rewards,claim-sets}/r4_<lane>_<key>.json`.
- **C** uses `content/quests/{native-reward-callbacks,native-reward-placement-aliases,rewards,claim-sets}/r4_<lane>_<key>.json`. For a claim that must use an existing access or callback program, consume its existing route and hand any missing common mechanism to A2/A3 before binding it.
- **All B** may add `apps/game-server/tests/support/authority_cases/r4_<lane>_<key>*.rs`, `apps/game-server/src/lifted_tests/auto/r4_<lane>_<key>*.rs` and `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/r4_<lane>_<key>*.rs`. Begin with a single file per case. Use the route-less convention and an isolated PG scenario. Use an existing reusable harness via its public test API.
- **All B** exclude the shared surfaces above and all other Rust, including
  test harnesses and mounts. Reuse a shipped registration in place if it
  proves the route. A split or correction to a legacy multi-entry file is
  routed to its single mechanism owner and lands before the affected key.
- Where a documented route fits the existing embedded profile and needs no
  new registry, a lane may validate it while Phase A runs. Listed dependencies
  are package readiness gates. C lanes finish claim scope without waiting for
  new full journeys, with A2/A3 only for cases flagged by the claim preflight. D and H lanes reserve all Phase A interfaces because
  their recipes and native placements may span trigger families and claims.

Before integration, each B lane returns canonical keys and revisions, recipe
digest where applicable, exact placed or actor identity, binding and test
paths, actual typed grants, predecessor behavior, and a list of unresolved
data or owner dependencies. A completed journey should cover positive
input, wrong actor/tile/item/sequence or eligibility where relevant, replay
and restart, and persisted journal/receipt truth. A claim-only case covers
delivery at its real source and claim-specific refusal and replay. A slice
status remains when a dependency cannot be evidenced. qint recomputes
shards/index, pins and derived registries once on the assembled package,
runs package boot and the affected routed PG cases, and rechecks hold
membership per proof. Each parallel branch publishes only its declared
inputs. Before assembly, intersect changed-path manifests and reconcile any
semantic collisions under the named owner.

## Phase B quest keys

Every suffix below expands to `oteryn:quest.<suffix>`. D lanes cover the
donor quest obligation plus any claim obligations on the same key. C lanes
cover the claim-only donor definitions. H lanes cover authored recipes.
D and H order prioritizes existing journey or slice evidence for
reconciliation, then groups similar recipe kinds. C is ordered by claim
family. Coverage tags are from the committed journey manifest. An embedded
binding tag means a compiled document exists for the key.

### D01 (18)

Chosen recipe stage kinds: collect, complete, explore, kill, talk, use.
Reward intents: access, achievement, experience, item, outfit.

- `grimvale_quest` · journey · embedded binding
- `the_ape_city_quest` · journey · embedded binding
- `the_shattered_isles_quest` · journey · embedded binding
- `the_outlaw_camp_quest` · journey · embedded binding
- `forgotten_knowledge_quest` · journey · embedded binding
- `the_explorer_society_quest` · journey · embedded binding
- `the_new_frontier_quest` · journey · embedded binding
- `the_paradox_tower_quest` · journey · embedded binding
- `serpentine_tower_quest` · journey · embedded binding
- `thais_lighthouse_quest` · journey · embedded binding
- `pilgrimage_of_ashes` · journey · embedded binding
- `the_secret_library_quest` · journey · claim holds 1 key, 6 u
- `life_ring_quest` · journey · claim holds 1 kv
- `formogar_mine_hoist` · journey
- `the_travelling_trader_quest` · journey
- `the_white_raven_monastery_quest` · journey
- `friends_and_traders` · journey
- `golden_outfits_quest` · journey

### D02 (18)

Chosen recipe stage kinds: collect, complete, explore, kill, talk, use.
Reward intents: access, achievement, experience, item, none, outfit.

- `the_djinn_war_efreet_faction` · journey
- `the_djinn_war_marid_faction` · journey
- `twenty_miles_beneath_the_sea_quest` · journey
- `grave_danger_quest` · journey
- `heart_of_destruction_quest` · journey
- `hero_of_rathleton_quest` · journey
- `treasure_island_quest` · journey
- `steal_from_thieves_quest` · journey
- `tinder_box_quest_chyllfroest` · journey
- `killing_in_the_name_of_quest` · journey
- `tower_defence_quest` · journey
- `threatened_dreams_quest` · slice · embedded binding
- `sam_s_old_backpack_quest` · slice · embedded binding
- `shadows_of_yalahar_quest` · slice · embedded binding
- `goblin_merchant_quest` · slice · embedded binding
- `wrath_of_the_emperor_quest` · slice · claim holds 1 u
- `the_inquisition_quest` · slice · claim holds 1 u
- `the_first_dragon_quest` · slice

### D03 (18)

Chosen recipe stage kinds: collect, complete, explore, kill, talk, use.
Reward intents: access, achievement, experience, item, outfit.

- `feaster_of_souls_quest` · slice
- `kilmaresh_quest` · slice
- `the_dream_courts_quest` · slice
- `rottin_wood_and_the_married_men_quest` · slice
- `winterlight_solstice` · slice
- `hot_cuisine_quest` · slice
- `the_postman_missions_quest` · slice
- `between_the_lines_quest` · slice
- `children_of_the_revolution_quest` · slice
- `cults_of_tibia_quest` · slice
- `the_ancient_tombs_quest` · slice
- `too_hot_to_handle_quest` · slice
- `soul_war_quest` · other lane
- `rotten_blood_quest` · other lane
- `25_years_of_tibia_quest` · embedded binding
- `ancient_aucar_outfits_quest` · embedded binding
- `decaying_defender_outfits_quest` · embedded binding
- `machinery_of_war_quest` · embedded binding

### D04 (18)

Chosen recipe stage kinds: collect, complete, explore, kill, talk, use.
Reward intents: access, achievement, item, outfit.

- `illuminator_outfits_quest` · embedded binding
- `stampede_mini_world_change` · embedded binding
- `grimvale_mini_world_change` · embedded binding
- `falconer_outfits_quest` · embedded binding
- `feral_trappers_quest` · embedded binding
- `barbarian_test` · embedded binding
- `desert_dungeon_quest` · claim holds 1 kv
- `the_hidden_city_of_beregar_quest` · claim holds 1 u
- `dawnport_quest` · claim holds 1 key
- `dreamer_s_challenge_quest` · claim holds 3 u
- `the_ice_islands_quest` · claim holds 2 u
- `the_thieves_guild_quest` · claim holds 1 u
- `what_a_foolish_quest` · claim holds 1 u
- `secret_service_quest` · claim holds 1 u
- `barbarian_arena_quest` · claim holds 6 u
- `small_health_potion`
- `pick_quest`
- `blood_brothers_quest`

### D05 (18)

Chosen recipe stage kinds: collect, complete, explore, kill, talk, use.
Reward intents: access, achievement, experience, item, outfit.

- `newhaven_quest`
- `demon_oak`
- `fire_fighter_outfits_quest`
- `liquid_black_quest`
- `no_rest_for_the_wicked_quest`
- `the_isle_of_evil_quest`
- `chayenne_realm`
- `opticording_sphere_quest`
- `the_order_of_the_stag_quest`
- `oriental_outfits_quest`
- `oriental_trader_mini_world_change`
- `steamship_world_change`
- `troll_sabotage_quest`
- `makeshift_warrior_outfits_quest`
- `oramond_quest`
- `the_hunt_for_the_sea_serpent`
- `treasure_hunt_quest`
- `unnatural_selection_quest`

### D06 (18)

Chosen recipe stage kinds: collect, complete, explore, kill, talk, use.
Reward intents: access, achievement, experience, item, mount, outfit.

- `chyllfroest_mini_world_change`
- `formal_dress_outfits_quest`
- `horse_station_world_change`
- `lions_rock`
- `marlin_trophy_quest`
- `sanctuary_of_the_lizard_god`
- `thornfire_world_change`
- `the_order_of_the_lion_quest`
- `bored_mini_world_change`
- `cave_explorer_outfits_quest`
- `the_beginning_quest`
- `a_piece_of_cake`
- `an_uneasy_alliance_quest`
- `awash_world_change`
- `bigfoot_s_burden_quest`
- `bloody_tusks_quest`
- `cradle_of_monsters`
- `dangerous_depths_quest`

### D07 (18)

Chosen recipe stage kinds: collect, complete, kill, talk, use.
Reward intents: access, achievement, experience, item, outfit.

- `elemental_spheres_quest`
- `elementalist_outfits_quest`
- `in_service_of_yalahar_quest`
- `krailos_quest`
- `the_rookie_guard_quest`
- `the_scatterbrained_sorcerer_quest`
- `within_the_tides_quest`
- `the_tainted_soul`
- `tutorial`
- `a_father_s_burden_quest`
- `assassin_outfit`
- `battle_mage_outfits_quest`
- `citizen_outfits_quest_on_rook`
- `dream_warrior_outfits_quest`
- `druid_outfits_quest_on_rook`
- `royal_costume_outfits_quest`
- `sinatuki_quest`
- `swamp_fever_world_change`

### D08 (18)

Chosen recipe stage kinds: collect, complete, talk, use.
Reward intents: access, achievement, experience, item, outfit.

- `the_spirit_will_get_you_quest`
- `warmaster_outfits_quest`
- `wayfarer_outfits_quest`
- `yalaharian_outfits_quest`
- `afflicted_outfits_quest`
- `brotherhood_outfits_quest`
- `crystal_warlord_outfits_quest`
- `dream_warden_outfits_quest`
- `festive_outfits_quest`
- `fiend_slayer_outfits_quest`
- `hand_of_the_inquisition_outfits_quest`
- `hunting_for_tokens`
- `nightmare_outfits_quest`
- `nobleman_outfits_quest`
- `obsidian_knife_quest`
- `outfit_and_addon_quests`
- `rift_warrior_outfits_quest`
- `sea_of_light_quest`

### D09 (18)

Chosen recipe stage kinds: collect, complete, explore, kill, talk, use.
Reward intents: access, achievement, experience, item, mount, outfit.

- `soil_guardian_outfits_quest`
- `the_cursed_crystal`
- `the_gravedigger_of_drefia_quest`
- `tibia_tales`
- `poltergeist_outfits_quest`
- `rascoohan_outfits_quest`
- `revenant_outfits_quest`
- `roshamuul_quest`
- `rapier_quest`
- `the_mages_tower_world_change`
- `a_pirates_tail`
- `adventurers_guild`
- `adventures_of_galthen_quest`
- `targuna_quest`
- `deeplings_worldchange`
- `fury_gates_mini_world_change`
- `giant_smithhammer_quest`
- `hydra_egg_quest`

### D10 (17)

Chosen recipe stage kinds: complete, explore, kill, talk, use.
Reward intents: access, achievement, item, outfit.

- `nightmare_isles_mini_world_change`
- `primal_ordeal_quest`
- `the_mummys_curse_world_change`
- `the_ultimate_challenges`
- `demon_outfits_quest`
- `overhunting_world_change`
- `the_queen_of_the_banshees_quest`
- `skull_of_ratha`
- `thawing_mini_world_change`
- `spike_task`
- `the_roost_of_the_graveborn_quest`
- `their_masters_voice`
- `factions`
- `glooth_engineer_outfits_quest`
- `illuminator_outfit_quest`
- `spirithunters_quest`
- `the_way_of_the_monk_quest`

### C01 (16)

- `bear_room_quest` · claim holds 1 key, 1 kv
- `black_knight_quest` · journey · embedded binding · claim holds 1 key
- `deeper_fibula_quest` · journey · claim holds 1 key
- `devil_helmet_quest` · claim holds 2 key
- `draconia_quest` · slice · embedded binding · claim holds 2 key, 2 kv
- `emperor_s_cookies_quest` · claim holds 2 key, 1 u
- `fanfare_quest` · slice · embedded binding · claim holds 1 key
- `ghoul_room_quest` · slice · claim holds 1 key
- `katana_quest` · claim holds 1 key
- `panpipe_quest` · slice · claim holds 1 key, 1 kv
- `the_pits_of_inferno_quest` · slice · claim holds 1 key, 4 u
- `behemoth_quest` · slice · claim holds 1 kv
- `dead_archer_quest` · embedded binding · claim holds 1 kv
- `dragon_corpse_quest` · embedded binding · claim holds 1 kv
- `fire_axe_quest` · claim holds 1 kv
- `geomancer_quest` · claim holds 1 kv

### C02 (15)

- `goblin_temple_quest` · claim holds 2 kv
- `iron_helmet_quest` · claim holds 1 kv
- `longsword_quest` · claim holds 1 kv
- `minotaur_hell_quest` · claim holds 1 kv
- `orc_shaman_quest` · claim holds 1 kv
- `ornamented_shield_quest` · claim holds 1 kv, 1 pre
- `poison_daggers_quest` · claim holds 1 kv
- `power_bolts_quest` · claim holds 2 kv
- `present_quest` · claim holds 1 kv
- `scale_armor_quest` · claim holds 1 kv
- `shaman_treasure_quest` · claim holds 1 kv
- `short_sword_quest` · claim holds 1 kv
- `silver_brooch_quest` · claim holds 1 kv
- `steel_helmet_quest` · claim holds 1 kv
- `triangle_tower_quest` · claim holds 1 kv

### C03 (15)

- `vampire_shield_quest` · journey · claim holds 1 kv
- `berserk_potion_quest` · claim holds 1 u
- `berserker_treasure_quest` · claim holds 1 u
- `dark_trails_quest` · claim holds 2 u
- `dragon_tower_quest` · slice · claim holds 2 u
- `fishing_box_quest` · claim holds 1 u
- `frost_dragon_quest` · claim holds 1 u
- `inukaya_quest` · claim holds 1 u
- `lion_trophy_quest` · claim holds 1 u
- `medusa_shield_quest` · journey · claim holds 1 u
- `parchment_room_quest` · claim holds 1 u
- `skeleton_decoration_quest` · claim holds 1 u
- `strong_potions_quest` · claim holds 1 u
- `the_annihilator_quest` · journey · claim holds 1 u
- `waterfall_quest` · slice · claim holds 1 u

### H01 (17)

Chosen recipe stage kinds: collect, complete, explore, kill, talk, use.
Reward intents: access, achievement, experience, item.

- `authored.top_of_the_city_quest` · journey · embedded binding
- `authored.demon_wars_world_change` · journey · embedded binding
- `authored.braindeath_quest` · journey
- `authored.elvenbane_quest` · journey
- `authored.venore_daily_tasks_quest` · journey
- `authored.make_believe_quest` · slice · embedded binding
- `authored.small_sapphire_quest` · slice · embedded binding
- `authored.asura_palace_quest` · slice · embedded binding
- `authored.child_of_destiny_quest` · slice · embedded binding
- `authored.mystery_of_the_valley_quest` · slice
- `authored.kingdom_of_kormarak_quest` · slice
- `authored.magic_sword_quest` · slice
- `authored.mastermind_potion_quest` · slice
- `authored.bank_robbery_mini_world_change` · embedded binding
- `authored.annual_autumn_vintage` · embedded binding
- `authored.a_pirate_s_death_to_me` · embedded binding
- `authored.hive_born_world_change`

### H02 (17)

Chosen recipe stage kinds: collect, complete, explore, kill, talk, use.
Reward intents: achievement, experience, item, outfit.

- `authored.shards_of_a_broken_moon_quest`
- `authored.bewitched`
- `authored.devovorga_s_essence_mini_world_change`
- `authored.nomads_land_quest`
- `authored.spring_into_life`
- `authored.dragon_slayer_outfits_quest`
- `authored.ravenous_madness_quest`
- `authored.tibia_anniversary`
- `authored.citizen_of_issavi_outfits_quest`
- `authored.demon_s_lullaby`
- `authored.draccoon_herald_outfits_quest`
- `authored.illuminated_warrior_outfits_quest`
- `authored.kissing_a_pig_quest`
- `authored.nimmersatt_s_lair`
- `authored.rootwalker_outfits_quest`
- `authored.the_colours_of_magic`
- `authored.the_repenters_quest`

### H03 (17)

Chosen recipe stage kinds: complete, explore, kill, talk, use.
Reward intents: access, achievement, experience, item, none, outfit.

- `authored.small_ruby_quest`
- `authored.chakoya_iceberg_mini_world_change`
- `authored.down_the_drain_mini_world_change`
- `authored.fire_from_the_earth_mini_world_change`
- `authored.insectoid_invasion_world_change`
- `authored.jungle_camp_mini_world_change`
- `authored.poacher_caves_mini_world_change`
- `authored.spider_nest_mini_world_change`
- `authored.spirit_grounds_mini_world_change`
- `authored.the_fire_feathered_serpent_world_change`
- `authored.warpath_mini_world_change`
- `authored.podzilla_quest`
- `authored.hive_outpost_mini_world_change`
- `authored.torch_quest`
- `authored.voodoo_doll_quest`
- `authored.kingsday_mini_world_change`
- `authored.lumberjack_mini_world_change`

### H04 (17)

Chosen recipe stage kinds: complete, explore, kill, talk, use.
Reward intents: access, achievement, experience, item, outfit.

- `authored.measuring_tibia_quest`
- `authored.20_years_a_cook_quest`
- `authored.noodles_is_gone_mini_world_change`
- `authored.the_lightbearer`
- `authored.nomads_mini_world_change`
- `authored.orcsoberfest`
- `authored.river_runs_deep_mini_world_change`
- `authored.waterskin_of_mead_quest`
- `authored.rise_of_devovorga`
- `authored.royal_bounacean_advisor_outfits_quest`
- `authored.war_against_the_hive_quest`
- `authored.cartography_101_quest`
- `authored.insectoid_outfits_quest`
- `authored.last_creep_standing`
- `authored.rathleton_quest`
- `authored.the_great_expedition`
- `authored.twisted_waters_world_change`

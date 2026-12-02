# TRAIN 5 lane plan · 2026-12-02

- **Implementation base** `origin/staging` at `c164aca68ab888803ff21fb238561bca5f796abb`.
- **Quest coverage snapshot** `origin/claude/happy-davinci-ijz3wy-r4pkg` at `8383e126ea318588799ffa9f19313e2cdb0f5b11` (PR #3712). Coverage line numbers below refer to `docs/reference/quest-journey-coverage.md` on that ref. Code line numbers refer to the implementation base.
- **Selection** Existing prepared behavior with missing callers or admission comes first, followed by small partial closures and a missing world-object grant. The November Markdown ledger and JSON agree on the candidate PARTIAL rows. Current production and tests supersede stale ledger cells.
- **Parity** Follow the Global evidence order in `docs/architecture/OTERYN_GLOBAL_DEVIATIONS.md`, with Crystal `201189f8` and Canary as donor evidence. Owner exclusions remain out of scope, including W14, S17, Dawnport, Hunting Tasks inside Prey and X01–X06.
- **Implementation checks** Use rustfmt, Clippy on touched crates and focused lib cases. New PostgreSQL cases use the auto-mounted dispatch directory and return `Ok(())` when `OTERYN_TEST_POSTGRES_ADMIN_URL` is absent. Record red and green observations on the production entry point, with the qualification-only exception stated in T5-07. Use an isolated database when a PG route exists.
- **Ownership** Each packet owns only the exact files below. All other callers and owners are read-only interfaces. Hold a lane if it needs an unlisted write. Keep any registration in sorted position. These lanes use existing commands, capabilities, offers and persistence. The per-lane numbers below are pre-assigned **reserves**, with zero registry or migration edits planned. Confirm live availability before claiming a reserve in a revised packet.

Paths in evidence code spans are repository-relative. Paths shortened to a filename in caller descriptions refer to the files in the evidence or the dispatch transport directory.

## T5-01 · S10 / W15d — repeat guest passage

**Missing on staging.** The Isle of Evil selector reaches the donor's repeat-passage confirmation at topic 9 but returns `Decision::held()`; the adapter drops held choices. The existing talk caller therefore cannot hand that confirmed trip to the travel owner. [Selector](../../../crates/gameplay/quests/src/quest/isle_of_evil/dialogue.rs#L103) · [Adapter](../../../crates/gameplay/dispatch/src/gameplay_transport/npc_command/isle_of_evil.rs#L9)

**Real caller.** `npc_bank_talk` in `npc_command.rs:1363`, through `isle_of_evil::prepare`. Carry a typed repeat-passage choice through the existing `npc_command/catalogue/teleport` departure owner. Leave the first trip's compound quest writes for a separate slice.

1. `train5_repeat_guest_passage_reaches_island` fails at the held confirmation on base. It passes when an authorized passenger can ask the live boat NPC for “evil isle,” confirm and arrive at the pinned destination with quest tracks intact.
2. `train5_repeat_guest_passage_rejects_stale_confirmations` covers another actor or conversation, missing eligibility, blocked destination and duplicate command delivery. A failed departure leaves the player at origin.

**Donor.** Crystal `rapanaio_boat.lua:70–85`, recorded in [S10 audit](../../../content/npcs/S10-AUDIT.md#out-of-scope-quest--other-lanes).

**Owned paths**

- `crates/gameplay/dispatch/src/gameplay_transport/npc_command/isle_of_evil.rs`
- `crates/gameplay/quests/src/quest/isle_of_evil/dialogue.rs`
- `crates/gameplay/dispatch/src/gameplay_transport/npc_command.rs`
- `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/train5_repeat_guest_passage.rs` (new)

**Reserved migration / capability / command / offer order** `3571 / 724 / 6468 / 708`.

## T5-02 · W15d — stateless step-in teleport on blocked source tiles

**Missing on staging.** The movement owner already invokes the callback after a legal step. Its pre-step portal qualification admits guarded or carried transitions, leaving the authored stateless cliff and cave-entry triggers behind base collision. The Waterfall journey goes around the cliff and relocates to the cave landing. [Portal predicate](../../../crates/gameplay/dispatch/src/gameplay_transport/quest_callbacks.rs#L2864) · [Blocked route](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/classic_quest_native_fixtures.rs#L1189) · Train 4 coverage line 368.

**Real caller.** `ordinary_paced_step` in `paced_movement.rs:287,535`, through `CallbackPortals::owns_native_transition` and `step_quest_callback`. Qualify the exact unique spatial source, action, stack entry and destination. Keep the collision exception scoped to the qualified transition and roll back a refused step.

1. `train5_stateless_step_portal_waterfall_route` fails at the blocked trigger on base and passes when the live movement owner executes the cliff, cave entry and exit with the existing reward route in one session, without fixture relocation.
2. `train5_stateless_step_portal_rejects_changed_source` covers wrong action, ambiguous source, hidden entry and blocked destination. Nearby ordinary blocked terrain remains blocked.

**Donor.** Crystal `movements_waterfall.lua:16–32`, pinned in [the existing callbacks](../../../content/quests/shared-access-callbacks.json#L4507).

**Owned paths**

- `crates/gameplay/dispatch/src/gameplay_transport/quest_callbacks.rs`
- `crates/gameplay/dispatch/src/gameplay_transport/paced_movement.rs`
- `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/train5_stateless_step_portal.rs` (new)

**Reserved migration / capability / command / offer order** `3572 / 725 / 6469 / 709`.

## T5-03 · W15d — literal child text on native reward placements

**Missing on staging.** The placement parser can pin an ordered container child with literal text and the reward type can read text by child ordinal. The live callback selector rejects every child with text, even an exact match. [Placement proof](../../../crates/gameplay/content/src/content/world_reward_claims.rs#L1750) · [Existing accessor](../../../crates/gameplay/quests/src/quest/reward_callbacks/reward_text.rs#L37) · [Live refusal](../../../crates/gameplay/dispatch/src/gameplay_transport/native_claim_reward.rs#L136). Train 4 coverage line 170 illustrates the distinction between an access item and the final reward. Use an existing pinned written-reward fixture to prove the carrier mechanism and keep access-key mappings independent.

**Real caller.** `use_bundle_chest_bound` in `bundle_chest.rs:239` calls `use_native_claim_reward`. Match literal child text in exact order through the existing callback admission and Item mint. Keep exact claim digest, carrier, item and count checks.

1. `train5_native_claim_mints_exact_child_text` fails on base at callback admission. A qualified native chest use mints the correct text on the correct child once, including after retry.
2. `train5_native_claim_rejects_swapped_or_changed_child_text` proves metadata mismatches refuse before mint or quest advancement.

**Donor.** Preserve ordered donor chest contents and original book text under Crystal's chest semantics. Use the pinned carrier and body fixture at [world_reward_claims.rs:1750](../../../crates/gameplay/content/src/content/world_reward_claims.rs#L1750) for exact expected text.

**Owned paths**

- `crates/gameplay/dispatch/src/gameplay_transport/native_claim_reward.rs`
- `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/train5_native_claim_child_text.rs` (new)

**Reserved migration / capability / command / offer order** `3573 / 726 / 6470 / 710`.

## T5-04 · W05d — Cake bridge floor projection

**Missing on staging.** The approved 48227 identity and exact binding are already authored. The durable projector chooses the first eligible placement by ordinal. After the bridge opens, the map view still takes its ground speed from the immutable base. A bridge replacing an entry on a tile with zero stored speed can therefore be rendered with zero ground speed even when the movement overlay admits it. [Source scan](../../../crates/gameplay/dispatch/src/gameplay_transport/cake_event.rs#L238) · [Projection](../../../crates/gameplay/dispatch/src/gameplay_transport/cake_event.rs#L405) · [Ordinal selection](../../../apps/game-server/migrations/2711_cake_bridge_completion.sql#L38) · [Map view](../../../crates/gameplay/dispatch/src/gameplay_transport/world_map.rs#L351)

**Real caller.** `refresh_terrain_tools_inner` in `item_craft/terrain.rs:608` calls `refresh_cake_world_map`. Feed the live bridge ground facts into `world_map::plan_with_house` for the exact scoped overlay. Keep the established ordinal, receipt and clean-up path.

1. `train5_cake_bridge_projects_native_floor_facts` compares a donor-shaped bridge tile with a distinct original ground and stack. It fails when the live map view reports the immutable zero speed and passes with 48227 on the five inner columns, 12113 on the rails and walkable floor at source speed 150.
2. `train5_cake_bridge_replay_and_cleanup_restore_stack` checks duplicate refresh, owner reconstruction and event end restore the exact original floor, stack and collision with no duplicate bridge entries.

**Donor.** [W05d evidence lines 167–185](../../../docs/reference/content-prep/season-20261107/W05d.md#L167), Crystal `a_piece_of_cake_config.lua:249–350,473–483`.

**Owned paths**

- `crates/gameplay/dispatch/src/gameplay_transport/cake_event.rs`
- `crates/gameplay/dispatch/src/gameplay_transport/world_map.rs`
- `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/train5_cake_bridge_floor.rs` (new)

**Reserved migration / capability / command / offer order** `3574 / 727 / 6471 / 711`.

## T5-05 · W18 — rotation catalogue reachability

**Missing on staging.** The three unavailable target IDs already have Crystal no-op rows and execution tests. The installed-furniture catalogue still advertises bound placements because `query` filters by source key and house cell while `house_base_decoration_action` refuses `before.bound`. Close that player-visible catalogue mismatch. [Catalogue](../../../crates/gameplay/dispatch/src/gameplay_transport/house_rotation.rs#L263) · [Action refusal](../../../crates/gameplay/dispatch/src/gameplay_transport/house_base_decorations.rs#L392)

**Real caller.** Existing `house_rotation::execute` query arm and `query`. Filter installed bound entries on the same projected facts used for their plot and revision. Preserve normal portable and installed rotations and the donor's no-op rows.

1. `train5_house_rotation_catalogue_omits_bound_placements` fails when the real query advertises a bound placement and passes when only the eligible neighbour is advertised. The bound placement still refuses direct rotate.
2. `train5_house_rotation_catalogue_keeps_crystal_noops` validates that the three qualified unbound source items retain their original item and revision after rotate. A normal container rotation still retains its contents.

**Donor.** [W18 evidence lines 7–33](../../../docs/reference/content-prep/season-20261107/W18.md#L7), Crystal `src/game/game.cpp:3054–3057` and the three Item XML rows.

**Owned paths**

- `crates/gameplay/dispatch/src/gameplay_transport/house_rotation.rs`
- `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/train5_house_rotation_catalogue.rs` (new)

**Reserved migration / capability / command / offer order** `3575 / 728 / 6472 / 712`.

## T5-06 · W16 / W15d — access acknowledgement with a live arrival proof

**Missing on staging.** Wayland's briefing confirmation deliberately reports passage unavailable and leaves the story at 2. The Summer coverage verifies outfit eligibility independently of Make Believe. Train 4 line 68 also holds the final report. Take only the confirmed access step, the first player-visible blocked edge. [Briefing](../../../content/quests/npc-offers/make-believe.json#L22) · [Eligibility test](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/questpc7_wayland.rs#L4)

**Real caller.** `reward_callbacks::prepare` in `npc_command/reward_callbacks.rs:307` on the current NPC conversation. Qualify the existing briefing/access callback against the admitted Wayland placement and the source arrival or access gate, then reuse the fenced quest writer. Keep the outfit offer independent. The later final report and full quest chain are separate work.

1. `train5_confirmed_quest_briefing_opens_source_access` fails with the hold line on base. It passes when a qualified character gets the donor acknowledgement and usable access through the exact source gate.
2. `train5_confirmed_quest_briefing_refuses_forged_or_stale_access` proves that an unrelated actor, stale conversation, unavailable destination or missing prerequisite cannot unlock access. Replayed confirmation cannot duplicate progress.

**Donor.** Thalassara entry and infiltration programme, [Make Believe native handoff lines 139–158](../../../docs/agents/evidence/OTV2-20261006-make-believe-native-handoff.md#L139). Resolve the exact donor gate and landing from the pinned evidence before enabling the callback.

**Owned paths**

- `crates/gameplay/dispatch/src/gameplay_transport/npc_command/reward_callbacks.rs`
- `content/quests/npc-offers/make-believe.json`
- `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/train5_quest_access_acknowledgement.rs` (new)

**Reserved migration / capability / command / offer order** `3576 / 729 / 6473 / 713`.

## T5-07 · W16 — live Radiant corpse settlement qualification

**Missing on staging.** Six corpses are admitted and all six loot plans run in isolation. The planner test explicitly stops before durable settlement. Qualify one live boss as a representative entry-to-loot path through the existing caller. [Corpse cases](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/summer_population.rs#L192) · [Planner scope](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/summer_population.rs#L377)

**Real caller.** Already wired through the owner tick and `kill_reward.rs::settle_durably` (line 3962). Drive it from the mounted PG case via native entry and normal lethal settlement. This is a qualification lane. The base may pass the positive case and the red check here is a negative control with the settlement handoff removed in the fixture.

1. `train5_radiant_warden_entry_to_loot` proves native entry, real death, scoped corpse and native loot access, including duplicate drive and a fresh observation of the settled result. The same assertion fails if the fixture withholds the real settlement turn.
2. `train5_radiant_warden_refuses_other_scope_loot` proves that another scope cannot claim the corpse or advance its receipt. Use the pinned native loot table and a deterministic qualifying occurrence.

**Donor.** Use the Crystal-pinned Radiant Warden corpse and loot rows exercised by [Summer population evidence](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/summer_population.rs#L192).

**Owned paths**

- `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/train5_radiant_live_settlement.rs` (new)

**Reserved migration / capability / command / offer order** `3577 / 730 / 6474 / 714`.

## T5-08 · S06 / W15d — mount grant from a completed quest’s world object

**Missing on staging.** The source index identifies the Mutated Abomination laboratory lever as the earned source. The active world callback set has no mount grant for it. The existing grant owner already atomically records world-use rewards, but needs an admitted source grant and the native lever completion predicate for this source. Train 4 line 132 has no Cradle journey. [Grant qualification](../../../crates/gameplay/content/src/content/native_gameplay/cosmetics_view.rs#L164) · [World-use grant](../../../crates/gameplay/durability/src/durability/quest_mount_rewards.rs#L49)

**Real caller.** `use_quest_callback_with_tool` in `quest_callbacks.rs:1651` through the existing world-callback commit and `quest_mount_rewards::earn`. Use one existing callback input and exact lever placement with the already-earned completion state. Keep route-less proof independent of full Cradle authoring and shared generated indexes.

1. `train5_completed_quest_mount_use_grants_once` fails for the unbound lever on base. After binding, a completed character using the exact lever earns the existing mount once and sees it in the next appearance read, including after reconnect.
2. `train5_completed_quest_mount_use_refuses_wrong_source` covers incomplete progress, wrong placement or action, and duplicate/replayed use with no second grant.

**Donor.** Laboratory lever after Cradle of Monsters, Crystal mount ID 206, [mount source evidence line 332](../../../docs/reference/content-prep/S06-mount-sources-2026-11-25.md#L332). Use the Global lever location and its completion requirement as the placement proof.

**Owned paths**

- `crates/gameplay/content/src/content/native_gameplay/cosmetics_view.rs`
- `crates/gameplay/durability/src/durability/quest_mount_rewards.rs`
- `content/quests/world-callbacks.json`
- `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/train5_completed_quest_mount_use.rs` (new)

**Reserved migration / capability / command / offer order** `3578 / 731 / 6475 / 715`.

## Deferred until trains 2-4 merge

- **W17 native Tibiadrome waves.** The production substitution remains in `tibiadrome.rs:697`. Native wave roles also intersect `tibiadrome/modifiers.rs` and `entities/src/carrier/tibiadrome_modifiers/roles.rs`. Keep the five profiles, room and scaling together when those paths clear. The retained source profiles also have unresolved executable details. [W17 profile evidence](../../../docs/reference/content-prep/arena-rules-content-1/README.md#L17)
- **W15d source-death binding expansion.** Additional authored death rules in the active set intersect `quests/src/quest/source_deaths.rs` and `source_deaths/r4a4_source_deaths.rs`. Targuna already has the enabled Herald native death binding through `quest_batch3_c::capture` and `quest_kills::settle` on staging. Its older standalone adapter needs no second delivery path.
- **W15d new generated claim aliases, reward offers and bindings.** New entries that require `world_reward_claims/native_aliases.rs`, `world_reward_claims/r4a5_native_placement_aliases.rs`, `npc_command/reward_callbacks/offers.rs`, `quests/src/quest/reward_callbacks.rs`, `quests/src/quest/world_callbacks.rs` or the protected build modules wait. The train 5 slices reuse mounted inputs.
- **W11 behavior changes that need the protected combat or death owners.** `actor_spell/soul_war_attacks.rs`, `attack/drain.rs` and `composed_admission/death.rs` stay outside this train. Staging already has both chain cases in `postgres_tests/w11_world_journeys.rs:45,55` and both client cases in `0117-boss-encounter/tests/activity_additional.rs:363,379`. Reassess a concrete runtime failure before allocating more W11 work.

**Other dispositions.** W12 has an owner-final formula in [W12 evidence](../../../docs/reference/content-prep/season-20261107/W12.md) and needs no parity lane. Halloween Hare still lacks authoritative raid-wave data and exact placements under [W05d evidence](../../../docs/reference/content-prep/season-20261107/W05d.md#L187). Keep this source hold outside the implementation batch.

## File and number check

Files below are the counts of the exact owned-path lists above. Numbers are migration / capability / command / offer order and are reserved only.

| Lane | Files | Numbers |
| --- | ---: | --- |

| T5-01 | 4 | 3571 / 724 / 6468 / 708 |
| T5-02 | 3 | 3572 / 725 / 6469 / 709 |
| T5-03 | 2 | 3573 / 726 / 6470 / 710 |
| T5-04 | 3 | 3574 / 727 / 6471 / 711 |
| T5-05 | 2 | 3575 / 728 / 6472 / 712 |
| T5-06 | 3 | 3576 / 729 / 6473 / 713 |
| T5-07 | 1 | 3577 / 730 / 6474 / 714 |
| T5-08 | 4 | 3578 / 731 / 6475 / 715 |

**Ownership check** 22 path assignments, 22 distinct files, zero repeated paths. Each number column is unique. No lane owns a shared routing file, capability registry, golden file or `Cargo.lock`.

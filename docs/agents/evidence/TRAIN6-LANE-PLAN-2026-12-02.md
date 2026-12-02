# TRAIN 6 lane plan · 2026-12-02

- **Base** `origin/staging` at `c164aca68ab888803ff21fb238561bca5f796abb`. Base evidence uses repository-relative paths and line numbers.
- **Inputs** The November 25 Markdown ledger and JSON “what remains” fields set the scope. Quest coverage line numbers refer to `docs/reference/quest-journey-coverage.md` at Train 4 head `8383e126ea318588799ffa9f19313e2cdb0f5b11` (PR #3712). Train 5 ownership and gap reservations come from its plan at `6e90238b0c32928f7d456c62c8f9bb68c41bdb7d`. Staging already carries the T5-01 repeat passage in #3685.
- **Selection** Start with production handoffs for existing behavior, followed by small partial closures at one entry point. Each packet targets roughly 20 minutes of implementation with one or two focused tests. W15d packets exercise a shared mechanism with a representative source. They close the stated slice of the row.
- **Parity** Apply the source order in `docs/architecture/OTERYN_GLOBAL_DEVIATIONS.md`: current Global, TibiaWiki, Crystal `201189f8` and Canary. The owner exclusions cover the register's deliberate deviations plus W14, S17, Dawnport, Hunting Tasks inside Prey and X01–X06.
- **Lane checks** Format changed Rust, run Clippy on touched crates and run focused lib tests. Mounted PG cases return `Ok(())` without `OTERYN_TEST_POSTGRES_ADMIN_URL` and use an isolated database when a route exists. Observe red at the described boundary before implementation and green after. Where a case isolates a live helper, invoke the same helper used in production. The plan itself is docs-only.
- **Ownership** Each lane owns only the exact paths listed. Unlisted callers and interfaces are read-only. If a case needs extra code, a shared pin, registry, golden or lockfile, return the packet for rescoping. Keep existing registration blocks sorted. All numbers are exclusive per-lane reserves in migration / capability / command / offer order. The planned slices reuse existing protocol registrations. T6-01 uses its reserved migration for a source-specific receipt shape.

## T6-01 · W15d — Seed the seven-note soul melody

**Missing on base.** The source-qualified seven-draw helper lives in the test-only Bigfoot module. The durable NPC planner supplies a Matchmaker draw to inventory exchanges and sends storage-only dialogue through a planner without a melody resolution. The authored start writes quest line, melody status and all seven tones. `crates/gameplay/quests/src/quest/batch3_a/bigfoot_burden.rs:1,12,155` · `crates/gameplay/durability/src/durability/quest_state/npc_program.rs:298–323` · `content/dialogues/quest-rules/quest-batch3-a-bigfoot_burden.json:12156–12169. Train 4 line 117`

**Real caller.** `evaluate_source` in `npc_program.rs`, reached by both TALK preview and locked commit. Supply a command-bound, independently indexed four-way draw for each tone through the existing native-resolution validator. Keep all nine writes atomic. Migration 3580 follows the exact-shape exception in `apps/game-server/migrations/1314_npc_receipt_track_shape.sql:13–20`, restricted to the Gnomelvis start transition and the nine named tracks. Keep the ordinary cap. This lane has the widest edit set in the train.

**Acceptance**

1. `train6_melody_uses_native_owner`. Eligible Gnomelvis TALK currently fails planning. It must persist stage 21, status 1 and seven values in 1–4 in one receipt. Replay returns the saved result and later requests for instructions preserve the tones.

**Donor.** Crystal `gnomelvis.lua:75–77`, cited in `crates/gameplay/quests/src/quest/npc_rules/evaluate.rs:569`.

**Owned paths**

- `apps/game-server/migrations/3580_bigfoot_soul_melody_receipt.sql` (new)
- `crates/gameplay/durability/src/durability/quest_state/npc_program.rs`
- `crates/gameplay/quests/src/quest/npc_rules.rs`
- `crates/gameplay/quests/src/quest/npc_rules/evaluate.rs`
- `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/train6_melody.rs` (new)

**Numbers** `3580 / 733 / 6476 / 716`. Use migration 3580 and reserve the other three.

## T6-02 · S06 / W05d — Put Frosty on the committed Winterlight calendar

**Missing on base.** The exchange has a durable Winterlight gate, but the placement is static because the conditional owner omits Frosty. The source bundle has the admitted Frosty anchor. `apps/game-server/src/node/serve/bundle_npcs/conditional.rs:17–49` · `apps/game-server/src/node/serve/bundle_npcs.rs:626–629` · `crates/gameplay/durability/src/durability/reward_claim_mint/quest.rs:540–542` · `content/world/npc-placements/placements-00000-00055.json:1. Train 4 line 385`

**Real caller.** `ConditionalNpcSpawns::admit` and `tick` in `conditional.rs`. Classify Frosty as a conditional contact using the existing exact bundle anchor and facing. Reuse the static placement exclusion and reset window.

**Acceptance**

1. `train6_frosty_follows_committed_winterlight_window` is an inline server lib test. Boot and tick a qualified contact across opening and closing reset dates, with exactly one actor inside the window and none outside. Base lacks conditional ownership.

**Donor.** Global Frosty exchange in `docs/reference/content-prep/S06-mount-sources-2026-11-25.md:73`. Crystal world NPC XML line 484 pins `(33888,31016,6)`. Use the existing Winterlight boundary at `crates/gameplay/durability/src/durability/world_event.rs:53`.

**Owned paths**

- `apps/game-server/src/node/serve/bundle_npcs/conditional.rs`

**Reserved numbers** `3581 / 734 / 6477 / 717`.

## T6-03 · S10 — Restore voices and wandering after an actor replacement

**Missing on base.** The live census retains scheduling by placement identity alone. A replacement in the same slot between ticks leaves the old exact actor in the schedule and each subsequent think uses that retired reference. `crates/gameplay/dispatch/src/gameplay_transport/npc_voice.rs:84–125,174–200,328–335`

**Real caller.** `emit_npc_voices` in `npc_voice.rs`. Reinitialize the voice and walk state before scheduling when the current exact actor differs, using the current actor's placement and the existing profile constructors.

**Acceptance**

1. `train6_replaced_npc_resumes_source_thinks` is an inline dispatch lib test. Replace an admitted NPC in the same slot between cadence passes. The next due think must use the replacement and a fresh sequence, and a stale proposal must remain inert. Base retains the retired actor.

**Donor.** Crystal voice and wander assignment and cadence in `content/npcs/S10-AUDIT.md:12–33`.

**Owned paths**

- `crates/gameplay/dispatch/src/gameplay_transport/npc_voice.rs`

**Reserved numbers** `3582 / 735 / 6478 / 718`.

## T6-04 · W15d — Select the initial branch of a shared step tile

**Missing on base.** The STEP phase selector drops a candidate when an eligible initial track is absent from the stored map. The source-transform selector already resolves missing tracks through the pinned catalogue. `crates/gameplay/dispatch/src/gameplay_transport/quest_callbacks/phase.rs:34–45` · `crates/gameplay/quests/src/quest/world_callbacks/phase.rs:129–145` · `crates/gameplay/dispatch/src/gameplay_transport/quest_callbacks/source_transforms.rs:83–95`

**Real caller.** `select_step_phase` in dispatch `quest_callbacks/phase.rs`. Use the current exact and legacy read order and then the pinned default for the specific guarded track. Preserve ambiguity refusal and the retained receipt branch.

**Acceptance**

1. `train6_step_phase_uses_native_owner`. A fresh character with an absent eligible track selects the unique stage-initial branch through native STEP. Base drops it. A stored value selects the corresponding later branch and an unknown track still refuses.

**Donor.** Use the retained Crystal-backed authored phase semantics in `crates/gameplay/quests/src/quest/world_callbacks/phase.rs:149–157` and Train 4 Feaster line 171 as the coverage boundary.

**Owned paths**

- `crates/gameplay/dispatch/src/gameplay_transport/quest_callbacks/phase.rs`
- `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/train6_step_phase.rs` (new)

**Reserved numbers** `3583 / 736 / 6479 / 719`.

## T6-05 · W15d / S10 — Recheck a quest passage landing before writing its acknowledgement

**Missing on base.** The travel start checks the destination door. The fresh commit turn rechecks actor position and conversation, then writes the quest response and pending arrival without rechecking the door. `crates/gameplay/dispatch/src/gameplay_transport/npc_command/catalogue/teleport.rs:47–67,141–196`

**Real caller.** `commit` in `npc_command/catalogue/teleport.rs`. Reuse the start landing predicate just before fresh write admission. Replay of an existing receipt follows the existing arrival recovery path. Use a non-Isle source fixture.

**Acceptance**

1. `train6_quest_landing_uses_native_owner`. Close the destination door after native TALK admits the passage and before the fresh commit turn. Base records the pending arrival. After the fix the refused confirmation leaves progress and origin intact, and a fresh confirmation succeeds when the landing is admissible.

**Donor.** Use Ape City source passage semantics and exact receipt binding in `docs/reference/content-prep/QMECH-M37-npc-teleport.md:3–18`.

**Owned paths**

- `crates/gameplay/dispatch/src/gameplay_transport/npc_command/catalogue/teleport.rs`
- `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/train6_quest_landing.rs` (new)

**Reserved numbers** `3584 / 737 / 6480 / 720`.

## T6-06 · W15d — Check a native chest root vessel before mint

**Missing on base.** The direct native placement branch validates liquid-bearing children against the native variable-vessel policy. It forwards root liquid metadata without the same check. This is a bounded admission regression for typed reward placements. `crates/gameplay/dispatch/src/gameplay_transport/bundle_chest.rs:239–280,321–334`

**Real caller.** `use_bundle_chest_bound` in `bundle_chest.rs`. Apply the existing variable-vessel predicate to a liquid-bearing root before constructing the direct native reward request. Exercise the non-callback branch.

**Acceptance**

1. `train6_direct_reward_root_uses_native_vessel_policy` is an inline dispatch lib test at the bound-placement admission boundary. Supply root and child facts directly to the same validator the live USE calls, since the embedded source parser also restricts root fluids. The validator preserves a valid filled vessel subtype and refuses a non-vessel root before constructing the mint request. Base checks only the children.

**Donor.** Crystal subtype forwarding and native fluid custody evidence in `docs/architecture/reviews/QUEST-FINISH-2026-11-06.md:170–174` and `docs/agents/evidence/quest-finish-source-decisions.md:66–76`.

**Owned paths**

- `crates/gameplay/dispatch/src/gameplay_transport/bundle_chest.rs`

**Reserved numbers** `3585 / 738 / 6481 / 721`.

## T6-07 · W15d — Resolve one monster pressure plate before publishing its effect

**Missing on base.** The monster census adapter applies the callback for every matching top-level placement on the tile. A duplicated matching plate can publish both changes instead of refusing the ambiguous source. `crates/gameplay/dispatch/src/gameplay_transport/quest_callbacks/monsters.rs:20–99. Train 4 line 279`

**Real caller.** `settle_monster_puzzles` in `quest_callbacks/monsters.rs`. Resolve exactly one qualified placement before applying the existing transform and item-presence projection. Reuse the same source resolution for release.

**Acceptance**

1. `train6_monster_plate_uses_native_owner`. Crystal Serpentine scene `content/quests/native-scene-callbacks.json:425` and Global Serpentine Tower journey, Train 4 line 279. Preserve the existing plate-controlled ladder lifecycle.

**Donor.** Serpentine Tower source scene and monster plate binding in `crates/gameplay/quests/src/quest/world_callbacks.rs` (locate the Serpentine source through the loaded callbacks) and Train 4 line 279.

**Owned paths**

- `crates/gameplay/dispatch/src/gameplay_transport/quest_callbacks/monsters.rs`
- `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/train6_monster_plate.rs` (new)

**Reserved numbers** `3586 / 739 / 6482 / 722`.

## T6-08 · W15d — Apply scene scope checks on the post-receipt recheck

**Missing on base.** The initial scene projection checks evacuation source and both destinations. After a durable item-scene receipt, the live actor recheck calls the movement helper directly. That helper checks only unconditional relocation destinations. `crates/gameplay/dispatch/src/gameplay_transport/quest_callbacks/scene.rs:19–29` · `crates/gameplay/dispatch/src/gameplay_transport/quest_callbacks/scene_items.rs:629–651` · `crates/gameplay/dispatch/src/gameplay_transport/quest_callbacks/scene_actors.rs:67–92`

**Real caller.** `prepare_quest_scene_moves` in `quest_callbacks/scene_actors.rs`. Apply the existing scene destination rule to the selected evacuation sources, player landings and creature landings before constructing the movement proof. Use a focused adapter test to target the recheck boundary.

**Acceptance**

1. `train6_scene_move_recheck_enforces_scene_scope` is an inline dispatch lib test. A direct recheck using a House-scoped evacuation source or destination refuses before creating a relocation proof. Base accepts an otherwise clear tile. The original configured evacuation still prepares the expected moves.

**Donor.** Crystal mission-four scene behavior in `crates/gameplay/quests/src/quest/children_puzzle.rs:110`. Train 4 line 127 records partial timed-scene coverage.

**Owned paths**

- `crates/gameplay/dispatch/src/gameplay_transport/quest_callbacks/scene_actors.rs`

**Reserved numbers** `3587 / 740 / 6483 / 723`.

## T6-09 · W17 — Retry the Svargrond timeout kick through transient landing contention

**Missing on base.** The timed pit path discards the result of relocation. Inspect the current live walkability predicate, which only reads the baked collision class plus the door lock and omits the current bundle collision override. A temporarily blocked kick tile can be accepted as a landing. `crates/gameplay/dispatch/src/gameplay_transport/arena_match.rs:134–151,235–251`

**Real caller.** `tick` in `arena_match.rs`. Use the current scoped bundle collision when checking the kick cell and retain the existing deadline/retry owner until the native kick can succeed.

**Acceptance**

1. `train6_arena_kick_uses_native_owner`. With a transient blocking overlay on a baked-walkable kick cell, native expiry does not land the player in that cell. Removing the blocker permits the next tick to move the expired player once. Base tests only baked and door collision.

**Donor.** Crystal Svargrond timeout and kick, `crates/gameplay/quests/src/quest/barbarian_arena.rs:1–9`.

**Owned paths**

- `crates/gameplay/dispatch/src/gameplay_transport/arena_match.rs`
- `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/train6_arena_kick.rs` (new)

**Reserved numbers** `3588 / 741 / 6484 / 724`.

## T6-10 · W18 — Keep static aqueduct state readable when an unrelated timed policy is unsupported

**Missing on base.** Installed-decoration hydration walks temporal policies from every native transform pair. One unsupported unrelated policy aborts `timed_keys` and prevents hydration for every house before any relevant placement is considered. `crates/gameplay/dispatch/src/gameplay_transport/house_base_decorations.rs:65–104,192–236`

**Real caller.** `house_base_decoration_facts` in `house_base_decorations.rs`. Associate qualification with the actual installed decay chain. Keep an unsupported chain ineligible without suppressing a separately qualified aqueduct chain.

**Acceptance**

1. `train6_aqueduct_hydration_uses_native_owner`. A scoped house with a valid static aqueduct hydrates and shows its source phase even when the catalogue also contains a separate unsupported timing policy. Base returns no projection. The unsupported chain must remain ineligible.

**Donor.** Crystal portable aqueduct 35949–35952 and 35969–35972 with alternating 200-second and one-second phases, `docs/reference/content-prep/season-20261107/W18.md:144–148`.

**Owned paths**

- `crates/gameplay/dispatch/src/gameplay_transport/house_base_decorations.rs`
- `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/train6_aqueduct_hydration.rs` (new)

**Reserved numbers** `3589 / 742 / 6485 / 725`.

## T6-11 · S10 — Use exact offer identity when projecting a quest shop

**Missing on base.** The quest-shop visible set keys only NPC, Item key and direction. Price, count and revision already participate in the source lookup, but the projection drops them when testing cached eligibility. Two qualified source rows for the same item and direction can alias. `crates/gameplay/dispatch/src/gameplay_transport/npc_command/quest_shop.rs:8,112–154` · `crates/gameplay/dispatch/src/gameplay_transport/npc_command/grizzly_shop.rs:51–77`

**Real caller.** `eligible_items` and `visible` in `npc_command/quest_shop.rs`. Use a canonical exact-offer identifier in the existing cache tuple's string slot. Include the lookup fields in the identifier and use a distinct encoding for ordinary NPC-wide unlocks. The frozen session field type stays usable.

**Acceptance**

1. Crystal `albinius.lua:73–95` and `telas.lua:633–679`, cited in `crates/gameplay/content/src/content/npc_catalogue/quest_shops.rs:24`. Preserve the source identity fields validated by that catalogue.

**Donor.** Use the Global quest-gated NPC shop contract as retained by `crates/gameplay/content/src/content/npc_catalogue/quest_shops.rs` and the exact source row evidence there.

**Owned paths**

- `crates/gameplay/dispatch/src/gameplay_transport/npc_command/quest_shop.rs`

**Reserved numbers** `3590 / 743 / 6486 / 726`.

## T6-12 · W15d — Preserve the precise reward-door stale result during displacement

**Missing on base.** The ordinary close path returns StaleState when the revision changes. The occupied close path and opening path collapse the same toggle failure into Rejected through the boolean commit closure. `crates/gameplay/dispatch/src/gameplay_transport/quest_callbacks/reward_door.rs:48–70,93–121. Train 4 line 274`

**Real caller.** `execute_reward_door` in `quest_callbacks/reward_door.rs`. Match the existing door stale-result mapping on the movement branches while retaining the all-or-nothing toggle and movement commit.

**Acceptance**

1. `train6_reward_door_revision_uses_native_owner`. Submit a stale but otherwise qualified native reward-door use with an occupant in the doorway. Base returns Rejected. After the change it returns StaleState and leaves both occupant and door unchanged, then a refreshed use closes and displaces exactly once.

**Donor.** Use the Global Sam/Kroox locked reward access and the existing Crystal-compatible door displacement source in `crates/gameplay/dispatch/src/gameplay_transport/quest_callbacks/reward_door.rs:48–66`.

**Owned paths**

- `crates/gameplay/dispatch/src/gameplay_transport/quest_callbacks/reward_door.rs`
- `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/train6_reward_door_revision.rs` (new)

**Reserved numbers** `3591 / 744 / 6487 / 727`.

## Deferred until trains 2-4 merge

- **W17 native Tibiadrome waves.** The live fallback in `crates/gameplay/dispatch/src/gameplay_transport/tibiadrome.rs:697` and the native scaling and role files are protected. Keep native opponents and scaling with their single owner after the file freeze.
- **W15d authored death bindings.** New entries in the shared death catalogue require `crates/gameplay/quests/src/quest/source_deaths.rs` or `crates/gameplay/quests/src/quest/source_deaths/r4a4_source_deaths.rs`. This includes any Krakoloss handoff requiring new Tentugly completion credit.
- **W15d new generated reward and world bindings.** Reward placements requiring `crates/gameplay/content/src/content/world_reward_claims/native_aliases.rs`, callback entries requiring `crates/gameplay/quests/src/quest/world_callbacks.rs`, and new NPC offers needing `crates/gameplay/dispatch/src/gameplay_transport/npc_command/reward_callbacks/offers.rs` wait. Halvar's TALK-to-arena handoff needs the frozen `crates/gameplay/dispatch/src/gameplay_transport/npc_command.rs`.
- **W16 Make Believe finale.** Train 5 owns the access acknowledgement and its offer file. The final report needs its predecessor to land and the protected reward callback and offer owners to clear.
- **W11 chain fixes.** Staging has server and client chain cases. Runtime fixes requiring the protected Soul War cast or composed death owners wait for those files to clear and a concrete failing chain case.

The W12 owner-approved formula is already exercised on staging. Halloween Hare is source-held until the authoritative raid composition and placements are established. Train 5 retains the stateless blocked STEP portal, child reward text, Cake bridge, rotation catalogue, access acknowledgement, Radiant settlement qualification and completed-quest mount use.

## File and number check

Counts refer to the exact lists above. Migration 3580 is planned. The other numbers are reserves.

| Lane | Files | Numbers |
| --- | ---: | --- |
| T6-01 | 2 | 3580 / 733 / 6476 / 716 |
| T6-02 | 2 | 3581 / 734 / 6477 / 717 |
| T6-03 | 2 | 3582 / 735 / 6478 / 718 |
| T6-04 | 2 | 3583 / 736 / 6479 / 719 |
| T6-05 | 2 | 3584 / 737 / 6480 / 720 |
| T6-06 | 1 | 3585 / 738 / 6481 / 721 |
| T6-07 | 2 | 3586 / 739 / 6482 / 722 |
| T6-08 | 2 | 3587 / 740 / 6483 / 723 |
| T6-09 | 2 | 3588 / 741 / 6484 / 724 |
| T6-10 | 2 | 3589 / 742 / 6485 / 725 |
| T6-11 | 2 | 3590 / 743 / 6486 / 726 |
| T6-12 | 2 | 3591 / 744 / 6487 / 727 |

**Ownership check** 24 path assignments and the same number of distinct files. Zero repeated paths or numbers within a column. Zero owned dispatch routing files, capability registry lists, golden files or `Cargo.lock` entries. Migration 3580 belongs solely to T6-01.

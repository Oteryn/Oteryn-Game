**IMPLEMENT** for `b46-prg-004`, first bonus grade only. Staged on `claude/happy-davinci-ijz3wy-b46c-prey` at BASE `daebf3ea4ce0aa3449471d0e22f81192da42fc9f`. No commit or push was made.

**MD5** `2693dd21a1a41bca5b7b96aaa9713a55`

The [patch handoff](/workspace/attachments/b46c-prey-patch.md) contains both requested fenced blocks, `diff` and `b64`, generated directly from the index. The [raw diff](/workspace/attachments/b46c-prey.diff) and [single-line Base64](/workspace/attachments/b46c-prey.b64) are also available. I verified that decoding the Base64 reproduces the staged diff byte for byte.

```text
 .../src/gameplay_transport/postgres_tests/prey.rs  |   2 +-
 .../postgres_tests/prey_first_grade.rs             | 142 +++++++++++++++++++++
 .../durability/src/durability/prey/draw.rs         |  24 +++-
 ...0_PREY_AND_HUNTING_TASKS_DECISION_2026-09-30.md   |   2 +-
 docs/reference/parity/prey-grade-sources-b46c.md   |  11 ++
 5 files changed, 177 insertions(+), 4 deletions(-)
```

### Acceptance criteria

1. PREY-0 §6.2 contains the literal amendment. The Global capture establishes that grade 1 occurs. The uniform `[1, 10]` distribution is an Oteryn assumption. [PREY-0:252](/workspace/Oteryn-Game/docs/architecture/reviews/OTERYN_GAME_PREY0_PREY_AND_HUNTING_TASKS_DECISION_2026-09-30.md:252) · [Source record](/workspace/Oteryn-Game/docs/reference/parity/prey-grade-sources-b46c.md)
2. The first draw now uses `1 + below(10)`. The seeded regression reaches grade 1 for all four bonus types and verifies XP 13%, loot 13%, damage 7%, and reduction 12%. [Draw:183](/workspace/Oteryn-Game/crates/gameplay/durability/src/durability/prey/draw.rs:183) · [Regression test:413](/workspace/Oteryn-Game/crates/gameplay/durability/src/durability/prey/draw.rs:413)
3. Both existing assertions now check `1..=10` because PREY-0 changed the required range. The reroll tests still assert increasing grades below 10 and a different type at grade 10. [Durability assertion:438](/workspace/Oteryn-Game/crates/gameplay/durability/src/durability/prey/draw.rs:438) · [Dispatch assertion:192](/workspace/Oteryn-Game/crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/prey.rs:192)
4. The new PostgreSQL case compiles, resolves to shard `1/3`, sends a real Prey `Select`, and asserts the committed row is `("XP", 1, 13)`. The schema admits grade 1 and enforces the matching percentage. **Database execution is deferred per the packet and requires `cargo test`.** [PostgreSQL assertion:139](/workspace/Oteryn-Game/crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/prey_first_grade.rs:139) · [Grade range](/workspace/Oteryn-Game/apps/game-server/migrations/0141_party_xp_hunting.sql:9) · [Percentage check](/workspace/Oteryn-Game/apps/game-server/migrations/0152_prey_slot_state.sql:25) · [History range](/workspace/Oteryn-Game/apps/game-server/migrations/0754_prey_measurements.sql:9)

The load path reads the stored grade directly. The XP decoder delegates to a validator that accepts `1..=10`. Neither path redraws a stored bonus. [Storage:84](/workspace/Oteryn-Game/crates/gameplay/durability/src/durability/prey/storage.rs:84) · [Decoder:15](/workspace/Oteryn-Game/crates/gameplay/durability/src/durability/prey/decode.rs:15) · [Validator:101](/workspace/Oteryn-Game/crates/gameplay/progression/src/prey.rs:101)

### Sources

- Global records “Cyclopedia says Bonus XP +13%” and “Your current bonus (+13%) Bonus XP will not be affected.” With `3 * grade + 10`, this is grade 1. The bonus reroll tooltip says it gives “a bonus with a higher value.” [Capture](/workspace/Oteryn-Game/docs/reference/parity/evidence/2026-11-15-global-client/ct-static-prey.md:2)
- The requested TibiaWiki page returned HTTP 404 on 2026-11-29. The available Prey System page says “O valor do bônus pode variar entre 5% e 40%.” It gives an overall range. The per-type ranges in the evidence file come from Oteryn’s formulas. [Requested page](https://www.tibiawiki.com.br/wiki/Prey) · [Prey System revision](https://www.tibiawiki.com.br/index.php?title=Prey_System&oldid=443297)
- Crystal `201189f8` and Canary `52550d5e` initialize `uint8_t bonusRarity = 1;` and run `bonusRarity = static_cast<uint8_t>(uniform_random(bonusRarity + 1, 10));` on first selection. This yields `[2, 10]`, the recorded difference. [Crystal draw](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/src/io/ioprey.cpp#L54) · [Crystal initializer](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/src/io/ioprey.hpp#L145) · [Canary draw](https://github.com/opentibiabr/canary/blob/52550d5e3c0ffe565f4bd1014f4e5575abf1059b/src/io/ioprey.cpp#L46)

### Verification

```text
RED  cargo test -p oteryn-gameplay-durability --lib prey_first_bonus_draw_reaches_grade_one
     assertion failed: grade one must occur for every bonus type
       left: [false, false, false, false]
      right: [true, true, true, true]
     test result: FAILED. 0 passed; 1 failed

GREEN cargo test -p oteryn-gameplay-durability --lib prey
      prey_first_bonus_draw_reaches_grade_one ... ok
      test result: ok. 9 passed; 0 failed; 0 ignored

cargo fmt --check                                      exit 0
cargo check -p oteryn-gameplay-durability --tests       exit 0, finished in 2m 11s
cargo check -p oteryn-gameplay-dispatch --tests         exit 0, finished in 6m 09s
git diff --cached --check                              exit 0
```

### Coordinator handoff

- **Two out-of-scope PostgreSQL fixtures need seed updates before the full PostgreSQL suite can pass.** The old `% 9 == 8` predicates choose grade 3 in the solo hunt fixture and grades 8 and 2 in the party XP fixture under the amended draw, based on recomputing their deterministic seeds. Both fixtures still expect grade 10 and are outside the five owned paths. [Solo hunt seed:110](/workspace/Oteryn-Game/crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/scenarios/s1_hunt.rs:110) · [Party XP seed:807](/workspace/Oteryn-Game/crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/party_xp_fixtures.rs:807)
- The paid list-reroll price moves to wave 2 because SQL pins `level * 200`. The first-free rule and list mix move to wave 2/3 pending evidence. [Price CHECK:40](/workspace/Oteryn-Game/apps/game-server/migrations/0752_prey_difficulty.sql:40) · [Original price CHECK:9](/workspace/Oteryn-Game/apps/game-server/migrations/0337_prey_owner.sql:9)
- The loot budget moves to wave 2 for the COMBAT01 D77 decision. The new “select any creature” list state moves to wave 2 because the wire encoder admits only the existing states. S6 requires no first-grade change because the star display reads the slot grade. [PREY-0 R4:126](/workspace/Oteryn-Game/docs/architecture/reviews/OTERYN_GAME_PREY0_PREY_AND_HUNTING_TASKS_DECISION_2026-09-30.md:126) · [Wire state bound:234](/workspace/Oteryn-Game/crates/protocol-oteryn/src/prey.rs:234) · [Star display:67](/workspace/Oteryn-Game/crates/client-ui/src/features/0140-prey/view.rs:67)
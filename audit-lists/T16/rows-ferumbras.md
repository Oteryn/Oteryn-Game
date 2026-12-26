# Lane d, second packet. Tip f99e257528af9a55903c7ecd79ea4a8287d4ecb0 (base d14c6a1f)
Nothing was compiled and no test was run. Only rustfmt in check mode ran, and it was clean.

Commits
- c7c0a28e02f boss rows: rules `hit` (chance, at_most) and `cast`, place `around`, actions `bring` and `share` (Q/world_callbacks/boss_room.rs, GT/encounter_phases/boss_room.rs, E/creature_hit.rs).
- 6111436ba93 `admits` reads the stored K counters from the session picture loaded at login, no database read (Q/death_objectives.rs, GT/encounter_phases/shared_deaths.rs, GT/quest_callbacks/execute.rs ~443). It is the servant-replica portal of Forgotten Knowledge, and it needs B's native-death-bindings/r4_forgotten_knowledge.json; without that row the old behaviour stays.
- f99e257528a area defences and effect-only defences (native_callbacks/plain_area.rs new, malice_heal.rs shares its tile reader, source_heals.rs `only_shows`): plain heals (also players), Plagirath, Frozen Minion, Spawn of the Welter, Cult Prophet, Feverish Citizen's look, effects of Candy Horror, Gorger, Wyrm and others.

JSON for content (S/q/d/json, in no commit, no Rust reads it until merged)
- patches/boss-fights-additions.json: additions to rows of the EXISTING boss-fights shard: zamulosh, mazoran, ragiaz, zyrtarch (Soulcatcher), ravenous-hunger, the-sandking. The point 2 fights work only after content applies it.
- world-callbacks/r4_ferumbras_habitat_renew.json, mechanic-tables/r4_ferumbras_reset.json: garden lever reset and flower. Need lane e's quest_script and lane f's use_start. Positions not checked on the map. Deviation: the reset comes one hour after the last lever and only when a player steps by; the donor's comes one hour after the 7th.

Already there, nothing written: guardian pillar immunity (phase_controller/cults.rs:102), Corrupted Soul vortex stages (native_callbacks/death_items.rs), bone capsule and Disgusting Ooze. The donor registers no Time Guardian health event.

NOT done
- Ugly Monster drops. Items 30059-30061 would be real items made during a fight, and the database accepts such a cause only from a fixed list (migration 1423, game_w01_death_ground_shape: creature, rule, source digest). It needs a new cause in SQL plus a queue outside the monster turn. I did not want to write a value source blind, without PostgreSQL.
- q-ferumbras rows that lane e's fields cover (bone flute, teleport rod, purified and desperate soul, lovely monsters, seals, effect groups, lever terrain): still to be written by content. Boots of homecoming: worn-item exchange, blocks no mission.
- Two Ferumbras mortal-shell speeches (`cry` at 33392,31473,-14): not in the patch file.
- Icicle script (100 damage to the dragon egg). Area defences of a player's own creatures (no map in that turn).

Tests written: boss_room_link_tests (3: shared life, one roll per hit, cast rule), boss_room_tests (validation), death_objectives_stored_tests, shared_deaths_tests, plain_area_tests (2: who a heal or look reaches; effect-only is told apart), PG case canopic_jar_restores_everybody_around_it_postgres in monster_spell_areas.rs.
Requests to lanes: a general `failure_teleport` for the entrance below level 150 (lane e). Registries: none known to shift; line-count ones not checked. No migration used (5313-5316 free).
Riskiest: `share_losses` in boss_room.rs (health linked between bosses); plain heals now reach players; the stored-counter track is derived from the source-death rule of the same quest.

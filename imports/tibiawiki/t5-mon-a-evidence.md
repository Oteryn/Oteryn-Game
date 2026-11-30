# 15.30 creature admission evidence, A–L

## Admissions

Zero new creatures staged. Main at `c942431e12ecf46eda1b2dbd79df1d809b09b321` already contains all 1,640 identities in the committed resolved bundle census, including 820 A–L. The same identities resolve in the native Creature shards and the World Reference registry. [Bundle census](../../tools/content-schema/monster-authoring/samples/population-bundles-canary-47dfd51f.json) · [Native index](../../content/creatures/definitions/index.json) · [World Reference](../../content/world/definitions/reference.json)

The pinned donor tree scan used `wiki_only_candidates.monster_names` to read registered names from exact Git blobs. It compared normalized registered names and exact file bindings with main. All 1,655 Canary names matched. Of 1,875 Crystal names, three were unmatched. Orc Sam Backpack and Pulsating Lava fall outside A–L. The remaining creature, Armenius, is excluded by its donor reward-boss flag. Donor observations are `OTS_HYPOTHESIS_ONLY`. [Canary 47dfd51f](https://github.com/opentibiabr/canary/tree/47dfd51f45280a59a1d3e50ba7edd573d7234446/data-otservbr-global/monster) · [Crystal 201189f8](https://github.com/zimbadev/crystalserver/tree/201189f871d23597b82caf88fd611454a2ddefb8/data-global/monster) · [Armenius flag](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/monster/quests/blood_brothers_quest/armenius.lua#L33-L40)

The retained BR import has 427 source titles that do not match a native key after normalization, 212 in A–L. Those title differences can include alternate page names, bosses, quest actors and events. The resolved census and pinned donor comparison did not reproduce the programme's 374-creature roster. The client-backed wiki-only scan provides seven unmatched A–L candidates, listed below. [BR creature facts](facts/creatures) · [Client-backed candidate sample](../../tools/content-schema/monster-authoring/samples/wiki-only-candidates-2026-09-30.json)

The lane excludes Giant Rat, Greedcarrier Rat, Hoarder Rat, Greater Greed, Greed Elemental and Greedweaver under the 15.40 cutoff.

## Wiki-only candidates and monster spell evidence

All seven candidates are **NEEDS VERIFICATION** and were left out. The BR revisions below came from the MediaWiki API at the repository's 2026-09-27 cut. The English live API returned HTTP 402. The English cross-check used the retained Fandom archive's 2026-06-25 revisions. Both wikis agree on each listed candidate's health, experience and non-boss classification. Those observations are `TIBIAWIKI_STRUCTURED`. Each row records a remaining requirement for authoring a complete bundle. Spell observations are requirements to verify, since the wiki entries supply no exact schedules or Oteryn spell identity binding.

| Creature | Remaining evidence required | Sources |
| --- | --- | --- |
| Albino Dragon | Great Fireball, Fire Wave, fire-field creation and wall removal need cast parameters and schedules. Exact loot chances also need evidence. | [BR 441264](https://www.tibiawiki.com.br/index.php?oldid=441264) · [English archive title](https://tibia.fandom.com/wiki/Albino_Dragon) |
| Bellicose Orger | Earth Berserk and Fire Wave need cast schedules. The English ability list is empty. | [BR 441426](https://www.tibiawiki.com.br/index.php?oldid=441426) · [English archive title](https://tibia.fandom.com/wiki/Bellicose_Orger) |
| Berrypest | The English page describes no attacks. The two sources disagree on pushability and paralysis/invisibility immunity. | [BR 398928](https://www.tibiawiki.com.br/index.php?oldid=398928) · [English archive title](https://tibia.fandom.com/wiki/Berrypest) |
| Cow | The sources disagree on earth attack damage. The earth ball and Haste need exact attack/defense schedules. | [BR 441010](https://www.tibiawiki.com.br/index.php?oldid=441010) · [English archive title](https://tibia.fandom.com/wiki/Cow) |
| Elder Forest Fury | The sources disagree on the attack and skill-debuff roster. Exact spell effects and schedules need confirmation. | [BR 441194](https://www.tibiawiki.com.br/index.php?oldid=441194) · [English archive title](https://tibia.fandom.com/wiki/Elder_Forest_Fury) |
| Furious Fire Elemental | The sources disagree on melee and Fire Explosion damage. Fire-field creation and Fire Explosion need cast parameters and schedules. | [BR 441304](https://www.tibiawiki.com.br/index.php?oldid=441304) · [English archive title](https://tibia.fandom.com/wiki/Furious_Fire_Elemental) |
| Loricate Orger | Earth Berserk and Fire Wave need cast schedules. The English ability list is empty. | [BR 441430](https://www.tibiawiki.com.br/index.php?oldid=441430) · [English archive title](https://tibia.fandom.com/wiki/Loricate_Orger) |

No exact missing Oteryn spell key was established. The six attack/defense rows above are the spell-related holds for the spells lane. The available `wiki_authored.py` authoring path is specific to Dark Merudri and requires exact source-backed values for each emitted field.

## Tool checks

- `population_census.py --bundles` failed with `ModuleNotFoundError: No module named 'lupa'` when evaluating the wiki-authored bundle. It wrote no replacement bundle index.
- `crystal_batch.py self-test` rejects Crystal `201189f8` because the checked-in converter requires `00ce02a5`. At `00ce02a5`, the self-test reaches Lua conversion and fails for missing `lupa`. Both checkouts were used only for read-only evidence.
- `wiki_only_candidates.py --check` passed against the committed 64-row sample at the tool's pinned revisions. `wiki_authored.py self-test` and `wiki_br_capture.py self-test` passed, and the BR capture fetched all seven candidate pages.
- The nine focused `test_creature_admission_stage.py` checks passed. No stage packet was produced because no candidate had a validated input bundle.

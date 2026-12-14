# 15.30 boss content gap evidence

## Admitted and staged

- Creature admissions: zero. The census lists 92 missing definitions with no exact-name monster declaration in either pinned donor. The English archive and BR infoboxes do not establish a complete executable combat, corpse, loot and dependency bundle for those candidates. A name, client appearance or spell description alone cannot supply the missing rules for `creature_admission_stage.py`.
- The Keeper: one staged native Item profile for corpse 11360. Crystal `201189f8` supplies the exact corpse identity, its ground-only non-container physics, and the loader defaults. Official client 15.30 appearance membership confirms the ID. The Crystal action grants one Tail of the Keeper (11367) on use, and the monster's ordinary loot table is empty. BR revision [400419](https://www.tibiawiki.com.br/index.php?oldid=400419) and the English [Wrath of the Emperor Quest spoiler](https://tibia.fandom.com/wiki/Wrath_of_the_Emperor_Quest/Spoiler) both identify corpse use as the reward mechanism. The generated packet includes source paths, lines and hashes. The live quest dispatch and loot table were outside this stage's verification.

## Census and omitted entities

The census joins the BR Category:Bosses and the 15.30 client staticdata by normalized title and uses BR revisions from the 2026-09-27 programme cut. Retained English pages carry page IDs and archive timestamps. The census treats Crystal and Canary monster paths as donor hypotheses and separates the five explicit 15.40 exclusions. Pirate Ship is a classification conflict. BR marks it as a non-boss and 15.30 staticdata includes it.

The base has 303 matching definitions without a world-spawn or a declarative encounter row. Fourteen of those already appear in the active raid catalogue. The lane estimate of 297 data-only definitions does not match this structural query, which does not establish runtime coverage from other paths. The census records loot, corpse, reward flag and lever candidate membership individually.

Thirteen bosses have literal donor spell names without a matching standalone Ability key on the base. See each donor's `named_spells_without_ability` and Lua lines in the census. A named reference can be implemented inline or through an encounter callback. This scan flags closure work and does not establish that a live ability is absent. The 92 missing definitions have no exact donor bodies from which to prove spell dependencies.

The Mutated Pumpkin corpse is held. Crystal and Canary set 8133, for which Crystal XML specifies a 300-second container stage. The BR corpse article [Slain Mutated Pumpkin](https://www.tibiawiki.com.br/wiki/Slain_Mutated_Pumpkin) describes a body that can be opened for only 10 seconds. The English [corpse article](https://tibia.fandom.com/wiki/Slain_Mutated_Pumpkin) lists five minutes, five minutes and 60 seconds of decay.

Dharalion's Cornucopia is held. Crystal `data-global/monster/bosses/dharalion.lua:95` and `data-crystal/monster/bosses/dharalion.lua:95` both use 3257 but disagree on chance. BR lists the drop as very rare, and the English [Cornucopia article](https://tibia.fandom.com/wiki/Cornucopia) identifies the carried item as 3103. Crystal's 3257 appearance has no take flag.

Other existing definitions remain listed per entity in the census. Their encounter or reward closure remains unverified. No new runtime encounter or loot table was staged from those candidates.

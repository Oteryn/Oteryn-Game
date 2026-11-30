# T5 M–Z creature admission evidence

Game version 15.30, base `c942431e12ecf46eda1b2dbd79df1d809b09b321`. The audit reports 374 missing rows across all names, including 92 bosses. Its M–Z slice has 183 rows before exclusions. The committed bundle census has 1,640 identities, 820 in M–Z, and all are already present by exact key in the base's 1,893 creature definitions. The audit and the bundle index have different denominators. [Gap audit](https://github.com/Oteryn/Oteryn-Game/blob/5a1b3c0973664abc53b723258fe9ed2b50b27b85/docs/agents/audits/CONTENT_GAP_2026-11-30_MONSTERS.md) · [Bundle index](../../tools/content-schema/monster-authoring/samples/population-bundles-canary-47dfd51f.json) · [Definition index](../../content/creatures/definitions/index.json)

## Admissions

**Zero new creatures staged.** The audit slice has one matching pinned donor registration. Crystal and BR both report zero HP for Pulsating Lava. The English archive describes it as part of the Eldritch Dragon Lord fight and leaves HP blank. The retained schema-validation receipt rejects both zero-health fields. Its Crystal source blob, `9902668f4211d5e76fd70472b74615e3dd02e41f`, matches the requested Crystal revision byte for byte. The admission stage also requires positive initial and maximum HP. Crystal also marks the fire attack and several other fields as unconfirmed. The Crystal registration Orc Sam Backpack falls outside the audit slice. [Crystal HP](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/monster/winter_update_2025/quests/pulsating_lava.lua#L10-L11) · [Crystal attack](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/monster/winter_update_2025/quests/pulsating_lava.lua#L54) · [BR MediaWiki API, revision 431382](https://www.tibiawiki.com.br/index.php?curid=66424&oldid=431382) · [English wiki](https://tibia.fandom.com/wiki/Pulsating_Lava) · [Retained validation receipt](../../docs/reference/spells/r22-audit/monster-import-current/remaining-blockers.json#L10334) · [Admission HP check](../../tools/content-migration/creature_admission_stage.py#L363)

The wiki-only rows lack complete evidence for a creature bundle. For example, Rabid Wolf and Ragged Rabid Wolf have documented HP, XP, speed and melee ranges, but no exact attack cadence in the cited fields. Wafer Paper Butterfly has explicit empty attacks and loot and documented base stats, but no exact defense and movement policy for the native profile. These rows are **NEEDS VERIFICATION**. [Wiki authoring path](../../tools/content-schema/monster-authoring/wiki_authored.py#L494)

## Monster spells

**Zero confirmed missing native spell keys.** The only donor-backed audit row has an inline fire attack. Rows marked **S** explicitly report spell use and lack verified native spell bindings and casting parameters. The evidence is from the English wiki except for Mad Sheep, whose BR article reports Strong Haste and Self-Healing. This is a source handoff for spell authoring. The wiki names describe observed behavior and cannot establish exact native keys. [Mad Sheep, BR revision 399750](https://www.tibiawiki.com.br/index.php?curid=5629&oldid=399750)

Specific evidence for the spell lane includes Negative Spark's Drown Exori, Positive Spark's Agony Exori, Undead Jester's Paralyzing Confetti Wave, and Vicious Lich's paralysis, healing and Bonebeast summons. Vicious Lich's BR article additionally lists Life Drain Beam, Life Drain and Life Drain Berserk. [Negative Spark](https://tibia.fandom.com/wiki/Negative_Spark) · [Positive Spark](https://tibia.fandom.com/wiki/Positive_Spark) · [Undead Jester](https://tibia.fandom.com/wiki/Undead_Jester) · [Vicious Lich, BR revision 400571](https://www.tibiawiki.com.br/index.php?curid=55747&oldid=400571) · [Vicious Lich, English wiki](https://tibia.fandom.com/wiki/Vicious_Lich)

## Tool checks

- The committed census index joins to 1,640 exact base keys. Source-name scan used pinned Canary `47dfd51f45280a59a1d3e50ba7edd573d7234446` and Crystal `201189f871d23597b82caf88fd611454a2ddefb8` registrations. The committed census's Crystal selection uses the historical `00ce02a57ca5a12e48f32a3476e37471167e4c3f` pin.
- A fresh `population_census.py --bundles` run stopped with `ModuleNotFoundError: No module named 'lupa'` in `lupa.luajit21`. The batch conversion and admission CLI require a successful bundle handoff.
- The pinned wiki-only candidate check passed (64 records), as did the wiki-authored self-test and the admission-stage unit validator (9 tests).
- BR API spot reads succeeded. The bulk revision request returned HTTP 403, so the ledger uses the audit's fixed revision links and the retained BR scalar catalog for available cross-checks. English evidence comes from the retained Fandom wikitext archive because the live API returned HTTP 402. The English column records page ID and archive revision date. [BR catalog manifest](facts/creatures/manifest.json)

## Omitted and excluded names

All 183 M–Z audit rows are below. **B** excludes a boss (55). **V** excludes a release after 15.30 (2). The six expressly excluded 15.40 creatures are absent from this M–Z audit slice. **H** holds the zero-HP encounter actor (1). For wiki-only sources, **S** flags reported spell use (13), **E** flags an unavailable retained cross-check on one or both wikis (24), and **N** flags incomplete source values (88). All S, E and N rows require verification before admission. A dash in the English column means no matching creature infobox was found under the checked titles.

| Name | Disposition | TibiaWiki BR page/revision | English archive page/revision date |
| --- | --- | --- | --- |
| Mad Sheep | S | [BR 5629/399750](https://www.tibiawiki.com.br/index.php?curid=5629&oldid=399750) | — |
| Magma Fiend | N | [BR 52419/399759](https://www.tibiawiki.com.br/index.php?curid=52419&oldid=399759) | [95007 · 2025-06-28](https://tibia.fandom.com/wiki/Magma_Fiend) |
| Magmaoid | N | [BR 51896/399760](https://www.tibiawiki.com.br/index.php?curid=51896&oldid=399760) | [101766 · 2025-06-28](https://tibia.fandom.com/wiki/Magmaoid) |
| Mahatheb | B | [BR 36655/424442](https://www.tibiawiki.com.br/index.php?curid=36655&oldid=424442) | [75413 · 2026-05-02](https://tibia.fandom.com/wiki/Mahatheb) |
| Major Bug | N | [BR 54225/445619](https://www.tibiawiki.com.br/index.php?curid=54225&oldid=445619) · [retained 399764](https://www.tibiawiki.com.br/index.php?curid=54225&oldid=399764) | [96537 · 2025-07-26](https://tibia.fandom.com/wiki/Major_Bug) |
| Major Timedisplaced Anomaly (Fiehonja) | B | [BR 54250/399765](https://www.tibiawiki.com.br/index.php?curid=54250&oldid=399765) | [96469 · 2022-08-24](https://tibia.fandom.com/wiki/Major_Timedisplaced_Anomaly_%28Fiehonja%29) |
| Major Timedisplaced Anomaly (Issavi) | B | [BR 54251/399766](https://www.tibiawiki.com.br/index.php?curid=54251&oldid=399766) | [96468 · 2022-08-24](https://tibia.fandom.com/wiki/Major_Timedisplaced_Anomaly_%28Issavi%29) |
| Major Timedisplaced Anomaly (Rascacoon) | B | [BR 54252/399767](https://www.tibiawiki.com.br/index.php?curid=54252&oldid=399767) | [96467 · 2022-08-24](https://tibia.fandom.com/wiki/Major_Timedisplaced_Anomaly_%28Rascacoon%29) |
| Maliz | B | [BR 61401/445534](https://www.tibiawiki.com.br/index.php?curid=61401&oldid=445534) · [retained 409528](https://www.tibiawiki.com.br/index.php?curid=61401&oldid=409528) | [104362 · 2024-02-17](https://tibia.fandom.com/wiki/Maliz) |
| Mamma Longlegs | B | [BR 25603/445142](https://www.tibiawiki.com.br/index.php?curid=25603&oldid=445142) · [retained 407575](https://www.tibiawiki.com.br/index.php?curid=25603&oldid=407575) | [59936 · 2026-05-02](https://tibia.fandom.com/wiki/Mamma_Longlegs) |
| Massive Magmaoid | N | [BR 51895/399788](https://www.tibiawiki.com.br/index.php?curid=51895&oldid=399788) | [101768 · 2025-06-28](https://tibia.fandom.com/wiki/Massive_Magmaoid) |
| Maw | B | [BR 23396/445337](https://www.tibiawiki.com.br/index.php?curid=23396&oldid=445337) · [retained 399791](https://www.tibiawiki.com.br/index.php?curid=23396&oldid=399791) | [58850 · 2026-03-26](https://tibia.fandom.com/wiki/Maw) |
| Mean Termite | N | [BR 50609/445641](https://www.tibiawiki.com.br/index.php?curid=50609&oldid=445641) · [retained 399799](https://www.tibiawiki.com.br/index.php?curid=50609&oldid=399799) | [93203 · 2025-07-26](https://tibia.fandom.com/wiki/Mean_Termite) |
| Mearidion | N | [BR 51882/445423](https://www.tibiawiki.com.br/index.php?curid=51882&oldid=445423) · [retained 399800](https://www.tibiawiki.com.br/index.php?curid=51882&oldid=399800) | [94632 · 2022-05-16](https://tibia.fandom.com/wiki/Mearidion) |
| Megasylvan Sapling (Criatura) | N | [BR 52097/445664](https://www.tibiawiki.com.br/index.php?curid=52097&oldid=445664) · [retained 399803](https://www.tibiawiki.com.br/index.php?curid=52097&oldid=399803) | [103670 · 2025-02-20](https://tibia.fandom.com/wiki/Megasylvan_Sapling_%28Creature%29) |
| Mental-nexus | N | [BR 51906/399832](https://www.tibiawiki.com.br/index.php?curid=51906&oldid=399832) | [95723 · 2025-07-26](https://tibia.fandom.com/wiki/Mental-Nexus) |
| Merlkin (Anti-Botter) | N | [BR 4949/399837](https://www.tibiawiki.com.br/index.php?curid=4949&oldid=399837) | [33965 · 2022-04-16](https://tibia.fandom.com/wiki/Merlkin_%28Anti-Botter%29) |
| Millennium Bug | E | [BR 18948/399846](https://www.tibiawiki.com.br/index.php?curid=18948&oldid=399846) | — |
| Mindmasher | B | [BR 23428/445338](https://www.tibiawiki.com.br/index.php?curid=23428&oldid=445338) · [retained 399849](https://www.tibiawiki.com.br/index.php?curid=23428&oldid=399849) | [58873 · 2026-05-02](https://tibia.fandom.com/wiki/Mindmasher) |
| Minion of Skyrr | B | [BR 30845/399851](https://www.tibiawiki.com.br/index.php?curid=30845&oldid=399851) | [103789 · 2023-08-20](https://tibia.fandom.com/wiki/Minion_of_Skyrr) |
| Minor Bug | N | [BR 54220/445620](https://www.tibiawiki.com.br/index.php?curid=54220&oldid=445620) · [retained 399854](https://www.tibiawiki.com.br/index.php?curid=54220&oldid=399854) | [96536 · 2025-07-26](https://tibia.fandom.com/wiki/Minor_Bug) |
| Minor Timedisplaced Anomaly (Ankrahmun) | B | [BR 54256/399855](https://www.tibiawiki.com.br/index.php?curid=54256&oldid=399855) | [96446 · 2022-08-24](https://tibia.fandom.com/wiki/Minor_Timedisplaced_Anomaly_%28Ankrahmun%29) |
| Minor Timedisplaced Anomaly (Rookgaard) | B | [BR 54257/399856](https://www.tibiawiki.com.br/index.php?curid=54257&oldid=399856) | [96305 · 2022-08-24](https://tibia.fandom.com/wiki/Minor_Timedisplaced_Anomaly_%28Rookgaard%29) |
| Minor Timedisplaced Anomaly (Thais) | B | [BR 54258/399857](https://www.tibiawiki.com.br/index.php?curid=54258&oldid=399857) | — |
| Mintwarella Cheese | E | [BR 50535/399873](https://www.tibiawiki.com.br/index.php?curid=50535&oldid=399873) | — |
| Mirade (Criatura) | B | [BR 21220/445043](https://www.tibiawiki.com.br/index.php?curid=21220&oldid=445043) · [retained 399874](https://www.tibiawiki.com.br/index.php?curid=21220&oldid=399874) | [57749 · 2022-09-02](https://tibia.fandom.com/wiki/Mirade_%28Creature%29) |
| Moohtant Wallbreaker | B | [BR 35099/399887](https://www.tibiawiki.com.br/index.php?curid=35099&oldid=399887) | [69696 · 2025-06-12](https://tibia.fandom.com/wiki/Moohtant_Wallbreaker) |
| Murderous Ghost | N | [BR 51345/399906](https://www.tibiawiki.com.br/index.php?curid=51345&oldid=399906) | [88548 · 2024-11-26](https://tibia.fandom.com/wiki/Murderous_Ghost) |
| Murmillion | N | [BR 51885/445424](https://www.tibiawiki.com.br/index.php?curid=51885&oldid=445424) · [retained 399907](https://www.tibiawiki.com.br/index.php?curid=51885&oldid=399907) | [94633 · 2022-05-16](https://tibia.fandom.com/wiki/Murmillion) |
| Muse of Penciljack | N | [BR 21556/399908](https://www.tibiawiki.com.br/index.php?curid=21556&oldid=399908) | [58077 · 2024-11-26](https://tibia.fandom.com/wiki/Muse_of_Penciljack) |
| Museum Stone Golem | N | [BR 42100/399909](https://www.tibiawiki.com.br/index.php?curid=42100&oldid=399909) | [84988 · 2025-09-19](https://tibia.fandom.com/wiki/Museum_Stone_Golem) |
| Museum Stone Rhino | N | [BR 40974/399910](https://www.tibiawiki.com.br/index.php?curid=40974&oldid=399910) | [84989 · 2025-09-19](https://tibia.fandom.com/wiki/Museum_Stone_Rhino) |
| Mutated Abomination | E | [BR 58153/399913](https://www.tibiawiki.com.br/index.php?curid=58153&oldid=399913) | — |
| Mystic Energy | N | [BR 54476/399919](https://www.tibiawiki.com.br/index.php?curid=54476&oldid=399919) | [93647 · 2026-03-10](https://tibia.fandom.com/wiki/Mystic_Energy) |
| Mystic Jaguar | N | [BR 61456/409541](https://www.tibiawiki.com.br/index.php?curid=61456&oldid=409541) | [104392 · 2025-04-23](https://tibia.fandom.com/wiki/Mystic_Jaguar) |
| Negative Spark | S | [BR 58267/399928](https://www.tibiawiki.com.br/index.php?curid=58267&oldid=399928) | [101557 · 2023-01-08](https://tibia.fandom.com/wiki/Negative_Spark) |
| Nightslayer | S | [BR 4023/445018](https://www.tibiawiki.com.br/index.php?curid=4023&oldid=445018) · [retained 441384](https://www.tibiawiki.com.br/index.php?curid=4023&oldid=441384) | [41155 · 2026-06-25](https://tibia.fandom.com/wiki/Nightslayer) |
| Noble Pet of Chayenne | N | [BR 21384/399940](https://www.tibiawiki.com.br/index.php?curid=21384&oldid=399940) | [57955 · 2022-06-27](https://tibia.fandom.com/wiki/Noble_Pet_of_Chayenne) |
| Norcferatu Monstrosity | N | [BR 65171/445765](https://www.tibiawiki.com.br/index.php?curid=65171&oldid=445765) · [retained 427901](https://www.tibiawiki.com.br/index.php?curid=65171&oldid=427901) | [109108 · 2025-07-21](https://tibia.fandom.com/wiki/Norcferatu_Monstrosity) |
| Ominous Pillar | E | [BR 61417/409547](https://www.tibiawiki.com.br/index.php?curid=61417&oldid=409547) | — |
| Orc Musician | N | [BR 51347/401394](https://www.tibiawiki.com.br/index.php?curid=51347&oldid=401394) | [95404 · 2022-02-27](https://tibia.fandom.com/wiki/Orc_Musician) |
| Orger | S | [BR 47724/441433](https://www.tibiawiki.com.br/index.php?curid=47724&oldid=441433) | [89581 · 2026-06-25](https://tibia.fandom.com/wiki/Orger) |
| Orger Treasure | B | [BR 51429/401395](https://www.tibiawiki.com.br/index.php?curid=51429&oldid=401395) | [90765 · 2024-10-14](https://tibia.fandom.com/wiki/Orger_Treasure) |
| Owin (Criatura) | B | [BR 36799/445310](https://www.tibiawiki.com.br/index.php?curid=36799&oldid=445310) · [retained 432675](https://www.tibiawiki.com.br/index.php?curid=36799&oldid=432675) | [75771 · 2026-04-26](https://tibia.fandom.com/wiki/Owin_%28Creature%29) |
| Parcel Castle | N | [BR 54218/445632](https://www.tibiawiki.com.br/index.php?curid=54218&oldid=445632) · [retained 399996](https://www.tibiawiki.com.br/index.php?curid=54218&oldid=399996) | [96534 · 2025-07-26](https://tibia.fandom.com/wiki/Parcel_Castle) |
| Penciljack (Criatura) | B | [BR 21507/445045](https://www.tibiawiki.com.br/index.php?curid=21507&oldid=445045) · [retained 400000](https://www.tibiawiki.com.br/index.php?curid=21507&oldid=400000) | [58018 · 2022-08-28](https://tibia.fandom.com/wiki/Penciljack_%28Creature%29) |
| Phant | E | [BR 52105/403832](https://www.tibiawiki.com.br/index.php?curid=52105&oldid=403832) | — |
| Phobia | N | [BR 48127/400006](https://www.tibiawiki.com.br/index.php?curid=48127&oldid=400006) | [89760 · 2022-05-23](https://tibia.fandom.com/wiki/Phobia) |
| Phrodomo | B | [BR 4069/445020](https://www.tibiawiki.com.br/index.php?curid=4069&oldid=445020) · [retained 428676](https://www.tibiawiki.com.br/index.php?curid=4069&oldid=428676) | [48639 · 2025-09-02](https://tibia.fandom.com/wiki/Phrodomo) |
| Pig (Nostalgia) | N | [BR 23199/445055](https://www.tibiawiki.com.br/index.php?curid=23199&oldid=445055) · [retained 400008](https://www.tibiawiki.com.br/index.php?curid=23199&oldid=400008) | [96134 · 2022-02-25](https://tibia.fandom.com/wiki/Pig_%28Nostalgia%29) |
| Pirate Ship | N | [BR 61363/445562](https://www.tibiawiki.com.br/index.php?curid=61363&oldid=445562) · [retained 409551](https://www.tibiawiki.com.br/index.php?curid=61363&oldid=409551) | [104193 · 2026-05-25](https://tibia.fandom.com/wiki/Pirate_Ship) |
| Planedweller | N | [BR 48635/400050](https://www.tibiawiki.com.br/index.php?curid=48635&oldid=400050) | [91237 · 2026-07-03](https://tibia.fandom.com/wiki/Planedweller) |
| Planestrider | B | [BR 48582/445207](https://www.tibiawiki.com.br/index.php?curid=48582&oldid=445207) · [retained 428397](https://www.tibiawiki.com.br/index.php?curid=48582&oldid=428397) | [91235 · 2025-07-26](https://tibia.fandom.com/wiki/Planestrider) |
| Plant Heart | E | [BR 62737/415457](https://www.tibiawiki.com.br/index.php?curid=62737&oldid=415457) | — |
| Positive Spark | S | [BR 58265/400062](https://www.tibiawiki.com.br/index.php?curid=58265&oldid=400062) | [101569 · 2023-01-08](https://tibia.fandom.com/wiki/Positive_Spark) |
| Princess Lumelia (Criatura) | N | [BR 54222/400071](https://www.tibiawiki.com.br/index.php?curid=54222&oldid=400071) | [66952 · 2023-01-03](https://tibia.fandom.com/wiki/Princess_Lumelia) |
| Pulsating Lava | H | [BR 66424/445832](https://www.tibiawiki.com.br/index.php?curid=66424&oldid=445832) · [retained 431382](https://www.tibiawiki.com.br/index.php?curid=66424&oldid=431382) | [109763 · 2026-04-23](https://tibia.fandom.com/wiki/Pulsating_Lava) |
| Pupated Rootthing | N | [BR 62510/421584](https://www.tibiawiki.com.br/index.php?curid=62510&oldid=421584) | [106942 · 2024-07-01](https://tibia.fandom.com/wiki/Pupated_Rootthing) |
| Purple Mutagen | N | [BR 58135/400073](https://www.tibiawiki.com.br/index.php?curid=58135&oldid=400073) | [101661 · 2025-07-26](https://tibia.fandom.com/wiki/Purple_Mutagen) |
| Quara Saboteur | N | [BR 50605/445639](https://www.tibiawiki.com.br/index.php?curid=50605&oldid=445639) · [retained 400086](https://www.tibiawiki.com.br/index.php?curid=50605&oldid=400086) | [93201 · 2025-07-26](https://tibia.fandom.com/wiki/Quara_Saboteur) |
| Rabid Wolf | N | [BR 61704/442967](https://www.tibiawiki.com.br/index.php?curid=61704&oldid=442967) | [104574 · 2026-06-25](https://tibia.fandom.com/wiki/Rabid_Wolf) |
| Raccoon Supplies | N | [BR 50529/400088](https://www.tibiawiki.com.br/index.php?curid=50529&oldid=400088) | [95024 · 2025-07-26](https://tibia.fandom.com/wiki/Raccoon_Supplies) |
| Radicular Totem | N | [BR 60112/400089](https://www.tibiawiki.com.br/index.php?curid=60112&oldid=400089) | [103232 · 2025-06-19](https://tibia.fandom.com/wiki/Radicular_Totem) |
| Ragged Rabid Wolf | N | [BR 61709/442966](https://www.tibiawiki.com.br/index.php?curid=61709&oldid=442966) | [104577 · 2026-06-25](https://tibia.fandom.com/wiki/Ragged_Rabid_Wolf) |
| Raging Monster | E | [BR 57781/400095](https://www.tibiawiki.com.br/index.php?curid=57781&oldid=400095) | — |
| Rampaging Beer Elemental | N | [BR 47892/405963](https://www.tibiawiki.com.br/index.php?curid=47892&oldid=405963) | [100680 · 2025-07-26](https://tibia.fandom.com/wiki/Rampaging_Beer_Elemental) |
| Red Collector Unit | N | [BR 58436/400108](https://www.tibiawiki.com.br/index.php?curid=58436&oldid=400108) | [101667 · 2025-07-26](https://tibia.fandom.com/wiki/Red_Collector_Unit) |
| Red Container | N | [BR 59713/400109](https://www.tibiawiki.com.br/index.php?curid=59713&oldid=400109) | [101684 · 2025-07-26](https://tibia.fandom.com/wiki/Red_Container) |
| Red Mutagen | N | [BR 58137/400110](https://www.tibiawiki.com.br/index.php?curid=58137&oldid=400110) | [101663 · 2025-07-26](https://tibia.fandom.com/wiki/Red_Mutagen) |
| Red Soul Stealer | N | [BR 48117/400111](https://www.tibiawiki.com.br/index.php?curid=48117&oldid=400111) | [89754 · 2022-05-23](https://tibia.fandom.com/wiki/Red_Soul_Stealer) |
| Red Tube | N | [BR 58432/400112](https://www.tibiawiki.com.br/index.php?curid=58432&oldid=400112) | [101679 · 2025-07-26](https://tibia.fandom.com/wiki/Red_Tube) |
| Red Woodworm | V | [BR 68780/442788](https://www.tibiawiki.com.br/index.php?curid=68780&oldid=442788) | — |
| Reflection Of A Mage | B | [BR 43319/445217](https://www.tibiawiki.com.br/index.php?curid=43319&oldid=445217) · [retained 428400](https://www.tibiawiki.com.br/index.php?curid=43319&oldid=428400) | [83843 · 2026-04-21](https://tibia.fandom.com/wiki/Reflection_of_a_Mage) |
| Rejana (Criatura) | B | [BR 21216/445046](https://www.tibiawiki.com.br/index.php?curid=21216&oldid=445046) · [retained 400118](https://www.tibiawiki.com.br/index.php?curid=21216&oldid=400118) | [57751 · 2022-06-27](https://tibia.fandom.com/wiki/Rejana_%28Creature%29) |
| Retros Treasure | B | [BR 53835/445634](https://www.tibiawiki.com.br/index.php?curid=53835&oldid=445634) · [retained 428751](https://www.tibiawiki.com.br/index.php?curid=53835&oldid=428751) | [96103 · 2026-04-19](https://tibia.fandom.com/wiki/Retros_Treasure) |
| Ribbid | E | [BR 58015/445023](https://www.tibiawiki.com.br/index.php?curid=58015&oldid=445023) · [retained 400131](https://www.tibiawiki.com.br/index.php?curid=58015&oldid=400131) | — |
| Ritualwater | N | [BR 61384/442032](https://www.tibiawiki.com.br/index.php?curid=61384&oldid=442032) | [104454 · 2023-12-04](https://tibia.fandom.com/wiki/Ritualwater) |
| Roast Pork | S | [BR 47723/441015](https://www.tibiawiki.com.br/index.php?curid=47723&oldid=441015) | [89587 · 2026-06-25](https://tibia.fandom.com/wiki/Roast_Pork) |
| Rootthing Buckler | E | [BR 62732/415458](https://www.tibiawiki.com.br/index.php?curid=62732&oldid=415458) | — |
| Rotrender | B | [BR 63841/424755](https://www.tibiawiki.com.br/index.php?curid=63841&oldid=424755) | [107899 · 2026-05-02](https://tibia.fandom.com/wiki/Rotrender) |
| Rotspit | B | [BR 23430/445339](https://www.tibiawiki.com.br/index.php?curid=23430&oldid=445339) · [retained 400155](https://www.tibiawiki.com.br/index.php?curid=23430&oldid=400155) | [58892 · 2025-07-26](https://tibia.fandom.com/wiki/Rotspit) |
| Samael | B | [BR 66463/430982](https://www.tibiawiki.com.br/index.php?curid=66463&oldid=430982) | [93388 · 2023-04-14](https://tibia.fandom.com/wiki/Samael) |
| Scissorion | N | [BR 51884/445425](https://www.tibiawiki.com.br/index.php?curid=51884&oldid=445425) · [retained 400179](https://www.tibiawiki.com.br/index.php?curid=51884&oldid=400179) | [94634 · 2022-05-16](https://tibia.fandom.com/wiki/Scissorion) |
| Servant Golem | N | [BR 3684/400187](https://www.tibiawiki.com.br/index.php?curid=3684&oldid=400187) | [31551 · 2023-01-01](https://tibia.fandom.com/wiki/Servant_Golem) |
| Servant Imp | E | [BR 61422/445571](https://www.tibiawiki.com.br/index.php?curid=61422&oldid=445571) · [retained 409555](https://www.tibiawiki.com.br/index.php?curid=61422&oldid=409555) | — |
| Shadowstalker | B | [BR 23528/445340](https://www.tibiawiki.com.br/index.php?curid=23528&oldid=445340) · [retained 400199](https://www.tibiawiki.com.br/index.php?curid=23528&oldid=400199) | [58875 · 2025-07-26](https://tibia.fandom.com/wiki/Shadowstalker) |
| Shimmying Butterfly | N | [BR 32150/400208](https://www.tibiawiki.com.br/index.php?curid=32150&oldid=400208) | [66520 · 2022-02-25](https://tibia.fandom.com/wiki/Shimmying_Butterfly) |
| Shlorg | B | [BR 31031/422606](https://www.tibiawiki.com.br/index.php?curid=31031&oldid=422606) | [64455 · 2026-03-10](https://tibia.fandom.com/wiki/Shlorg) |
| Sinclair (Criatura) | E | [BR 21546/400220](https://www.tibiawiki.com.br/index.php?curid=21546&oldid=400220) | — |
| Siramal (Criatura) | B | [BR 21295/400224](https://www.tibiawiki.com.br/index.php?curid=21295&oldid=400224) | [57879 · 2024-11-24](https://tibia.fandom.com/wiki/Siramal_%28Creature%29) |
| Skyrr (Criatura) | B | [BR 21630/400230](https://www.tibiawiki.com.br/index.php?curid=21630&oldid=400230) | [58126 · 2026-05-02](https://tibia.fandom.com/wiki/Skyrr_%28Creature%29) |
| Slime Puddle | N | [BR 2982/445025](https://www.tibiawiki.com.br/index.php?curid=2982&oldid=445025) · [retained 400917](https://www.tibiawiki.com.br/index.php?curid=2982&oldid=400917) | [50875 · 2026-05-02](https://tibia.fandom.com/wiki/Slime_Puddle) |
| Slippery Northern Pike | N | [BR 21736/400235](https://www.tibiawiki.com.br/index.php?curid=21736&oldid=400235) | [57507 · 2025-06-20](https://tibia.fandom.com/wiki/Slippery_Northern_Pike) |
| Sloth Wraith | N | [BR 4028/445026](https://www.tibiawiki.com.br/index.php?curid=4028&oldid=445026) · [retained 400236](https://www.tibiawiki.com.br/index.php?curid=4028&oldid=400236) | [60747 · 2026-05-02](https://tibia.fandom.com/wiki/Sloth_Wraith) |
| Slowing Slime | N | [BR 47862/401396](https://www.tibiawiki.com.br/index.php?curid=47862&oldid=401396) | [92364 · 2026-05-02](https://tibia.fandom.com/wiki/Slowing_Slime) |
| Solitary Frost Dragon | S | [BR 55745/400247](https://www.tibiawiki.com.br/index.php?curid=55745&oldid=400247) | [99100 · 2026-05-02](https://tibia.fandom.com/wiki/Solitary_Frost_Dragon) |
| Soul Spark | N | [BR 10067/400257](https://www.tibiawiki.com.br/index.php?curid=10067&oldid=400257) | [52253 · 2024-01-20](https://tibia.fandom.com/wiki/Soul_Spark) |
| Spawn of Despair | N | [BR 3428/445027](https://www.tibiawiki.com.br/index.php?curid=3428&oldid=445027) · [retained 400267](https://www.tibiawiki.com.br/index.php?curid=3428&oldid=400267) | [39797 · 2022-05-23](https://tibia.fandom.com/wiki/Spawn_of_Despair) |
| Spawn of Devovorga | B | [BR 4071/445028](https://www.tibiawiki.com.br/index.php?curid=4071&oldid=445028) · [retained 400268](https://www.tibiawiki.com.br/index.php?curid=4071&oldid=400268) | [48822 · 2024-09-02](https://tibia.fandom.com/wiki/Spawn_of_Devovorga) |
| Spawn of the Schnitzel | N | [BR 47837/400270](https://www.tibiawiki.com.br/index.php?curid=47837&oldid=400270) | [90766 · 2026-10-16](https://tibia.fandom.com/wiki/Spawn_of_the_Schnitzel) |
| Spectulus (Criatura) | E | [BR 21545/400274](https://www.tibiawiki.com.br/index.php?curid=21545&oldid=400274) | — |
| Spider (Nostalgia) | N | [BR 23182/400277](https://www.tibiawiki.com.br/index.php?curid=23182&oldid=400277) | [57789 · 2021-10-24](https://tibia.fandom.com/wiki/Spider_%28Nostalgia%29) |
| Spirit Container (Criatura) | E | [BR 61438/445570](https://www.tibiawiki.com.br/index.php?curid=61438&oldid=445570) · [retained 409558](https://www.tibiawiki.com.br/index.php?curid=61438&oldid=409558) | — |
| Spirit of Light | N | [BR 4032/445030](https://www.tibiawiki.com.br/index.php?curid=4032&oldid=445030) · [retained 400286](https://www.tibiawiki.com.br/index.php?curid=4032&oldid=400286) | [37333 · 2022-02-25](https://tibia.fandom.com/wiki/Spirit_of_Light) |
| Spoiler (Criatura) | N | [BR 54226/445626](https://www.tibiawiki.com.br/index.php?curid=54226&oldid=445626) · [retained 400293](https://www.tibiawiki.com.br/index.php?curid=54226&oldid=400293) | [101868 · 2025-07-26](https://tibia.fandom.com/wiki/Spoiler) |
| Spy Rat | N | [BR 50537/400294](https://www.tibiawiki.com.br/index.php?curid=50537&oldid=400294) | [93171 · 2022-02-25](https://tibia.fandom.com/wiki/Spy_Rat) |
| Strange Machine (Criatura) | N | [BR 58458/400319](https://www.tibiawiki.com.br/index.php?curid=58458&oldid=400319) | [101603 · 2023-01-08](https://tibia.fandom.com/wiki/Strange_Machine_%28Creature%29) |
| Strong Orger Beer | N | [BR 51425/400323](https://www.tibiawiki.com.br/index.php?curid=51425&oldid=400323) | [103664 · 2025-07-26](https://tibia.fandom.com/wiki/Strong_Orger_Beer) |
| Stutch (Criatura) | E | [BR 54229/400325](https://www.tibiawiki.com.br/index.php?curid=54229&oldid=400325) | — |
| Sulphur Geysir | S | [BR 43544/400327](https://www.tibiawiki.com.br/index.php?curid=43544&oldid=400327) | [99839 · 2026-03-10](https://tibia.fandom.com/wiki/Sulphur_Geysir) |
| Sulphur Menace | N | [BR 57782/400328](https://www.tibiawiki.com.br/index.php?curid=57782&oldid=400328) | [99755 · 2023-07-23](https://tibia.fandom.com/wiki/Sulphur_Menace) |
| Symbol Of Fear | N | [BR 48268/400341](https://www.tibiawiki.com.br/index.php?curid=48268&oldid=400341) | [89761 · 2023-07-19](https://tibia.fandom.com/wiki/Symbol_of_Fear) |
| Symbol Of Pain | N | [BR 55275/400343](https://www.tibiawiki.com.br/index.php?curid=55275&oldid=400343) | [96879 · 2026-03-10](https://tibia.fandom.com/wiki/Symbol_of_Pain) |
| Tamru the Black | B | [BR 59884/445313](https://www.tibiawiki.com.br/index.php?curid=59884&oldid=445313) · [retained 408351](https://www.tibiawiki.com.br/index.php?curid=59884&oldid=408351) | [102846 · 2025-10-20](https://tibia.fandom.com/wiki/Tamru_the_Black) |
| Teneshpar | B | [BR 4073/445031](https://www.tibiawiki.com.br/index.php?curid=4073&oldid=445031) · [retained 400354](https://www.tibiawiki.com.br/index.php?curid=4073&oldid=400354) | [48598 · 2026-05-02](https://tibia.fandom.com/wiki/Teneshpar) |
| Thaian's Ghost | B | [BR 48124/445241](https://www.tibiawiki.com.br/index.php?curid=48124&oldid=445241) · [retained 400363](https://www.tibiawiki.com.br/index.php?curid=48124&oldid=400363) | [89749 · 2025-08-01](https://tibia.fandom.com/wiki/Thaian%27s_Ghost) |
| The Bloom | E | [BR 62733/415459](https://www.tibiawiki.com.br/index.php?curid=62733&oldid=415459) | — |
| The Collection Container | N | [BR 58433/400383](https://www.tibiawiki.com.br/index.php?curid=58433&oldid=400383) | [101680 · 2025-07-26](https://tibia.fandom.com/wiki/The_Collection_Container) |
| The Draccoon (Criatura) | E | [BR 61359/409575](https://www.tibiawiki.com.br/index.php?curid=61359&oldid=409575) | — |
| The Fettered Shatterer | B | [BR 40723/445427](https://www.tibiawiki.com.br/index.php?curid=40723&oldid=445427) · [retained 400401](https://www.tibiawiki.com.br/index.php?curid=40723&oldid=400401) | [87852 · 2025-07-26](https://tibia.fandom.com/wiki/The_Fettered_Shatterer) |
| The Flame Of Hope | E | [BR 55438/445032](https://www.tibiawiki.com.br/index.php?curid=55438&oldid=445032) · [retained 400404](https://www.tibiawiki.com.br/index.php?curid=55438&oldid=400404) | — |
| The Great Schnitzel | B | [BR 47794/400408](https://www.tibiawiki.com.br/index.php?curid=47794&oldid=400408) | [90762 · 2024-03-11](https://tibia.fandom.com/wiki/The_Great_Schnitzel) |
| The Hungerer | B | [BR 50863/445341](https://www.tibiawiki.com.br/index.php?curid=50863&oldid=445341) · [retained 400415](https://www.tibiawiki.com.br/index.php?curid=50863&oldid=400415) | [93099 · 2026-02-17](https://tibia.fandom.com/wiki/The_Hungerer) |
| The Manhunter | B | [BR 50861/445342](https://www.tibiawiki.com.br/index.php?curid=50861&oldid=445342) · [retained 424545](https://www.tibiawiki.com.br/index.php?curid=50861&oldid=424545) | [81438 · 2026-02-17](https://tibia.fandom.com/wiki/The_Manhunter) |
| The Mean Masher | B | [BR 50866/445343](https://www.tibiawiki.com.br/index.php?curid=50866&oldid=445343) · [retained 415311](https://www.tibiawiki.com.br/index.php?curid=50866&oldid=415311) | [76603 · 2025-08-27](https://tibia.fandom.com/wiki/The_Mean_Masher) |
| The Mega Magmaoid | B | [BR 51897/445807](https://www.tibiawiki.com.br/index.php?curid=51897&oldid=445807) · [retained 416473](https://www.tibiawiki.com.br/index.php?curid=51897&oldid=416473) | [94728 · 2025-11-08](https://tibia.fandom.com/wiki/The_Mega_Magmaoid) |
| The Moonlight Aster | B | [BR 55663/445802](https://www.tibiawiki.com.br/index.php?curid=55663&oldid=445802) · [retained 400429](https://www.tibiawiki.com.br/index.php?curid=55663&oldid=400429) | [98601 · 2026-05-02](https://tibia.fandom.com/wiki/The_Moonlight_Aster) |
| The Old Whopper | B | [BR 3646/400434](https://www.tibiawiki.com.br/index.php?curid=3646&oldid=400434) | [25966 · 2026-05-02](https://tibia.fandom.com/wiki/The_Old_Whopper) |
| The Rest of Ratha | E | [BR 61370/445569](https://www.tibiawiki.com.br/index.php?curid=61370&oldid=445569) · [retained 409581](https://www.tibiawiki.com.br/index.php?curid=61370&oldid=409581) | — |
| The Ruthless Herald | S | [BR 3429/400446](https://www.tibiawiki.com.br/index.php?curid=3429&oldid=400446) | [15053 · 2022-06-23](https://tibia.fandom.com/wiki/The_Ruthless_Herald) |
| The Winter Bloom | B | [BR 55664/445803](https://www.tibiawiki.com.br/index.php?curid=55664&oldid=445803) · [retained 400464](https://www.tibiawiki.com.br/index.php?curid=55664&oldid=400464) | [98600 · 2026-05-02](https://tibia.fandom.com/wiki/The_Winter_Bloom) |
| Thief | E | [BR 4127/400465](https://www.tibiawiki.com.br/index.php?curid=4127&oldid=400465) | — |
| Thorn Lily | N | [BR 62509/421585](https://www.tibiawiki.com.br/index.php?curid=62509&oldid=421585) | [106944 · 2024-07-01](https://tibia.fandom.com/wiki/Thorn_Lily) |
| Tibia Bug | N | [BR 1619/400472](https://www.tibiawiki.com.br/index.php?curid=1619&oldid=400472) | [13171 · 2022-09-11](https://tibia.fandom.com/wiki/Tibia_Bug) |
| Time Distortion | N | [BR 54217/445618](https://www.tibiawiki.com.br/index.php?curid=54217&oldid=445618) · [retained 400474](https://www.tibiawiki.com.br/index.php?curid=54217&oldid=400474) | [96535 · 2025-07-26](https://tibia.fandom.com/wiki/Time_Distortion) |
| Time Travelling Tourist | N | [BR 53674/445035](https://www.tibiawiki.com.br/index.php?curid=53674&oldid=445035) · [retained 408355](https://www.tibiawiki.com.br/index.php?curid=53674&oldid=408355) | [96086 · 2023-01-08](https://tibia.fandom.com/wiki/Time_Travelling_Tourist) |
| Timedisplaced Anomaly (Banuta) | B | [BR 54255/400478](https://www.tibiawiki.com.br/index.php?curid=54255&oldid=400478) | [96447 · 2022-08-24](https://tibia.fandom.com/wiki/Timedisplaced_Anomaly_%28Banuta%29) |
| Timedisplaced Anomaly (Warzone I) | B | [BR 54253/400479](https://www.tibiawiki.com.br/index.php?curid=54253&oldid=400479) | — |
| Timedisplaced Anomaly (Zao) | B | [BR 54254/400480](https://www.tibiawiki.com.br/index.php?curid=54254&oldid=400480) | — |
| Tin Lizzard of Lyxoph | N | [BR 21598/400482](https://www.tibiawiki.com.br/index.php?curid=21598&oldid=400482) | [58228 · 2026-05-02](https://tibia.fandom.com/wiki/Tin_Lizzard_of_Lyxoph) |
| Titano Dragon | B | [BR 61366/445568](https://www.tibiawiki.com.br/index.php?curid=61366&oldid=445568) · [retained 409583](https://www.tibiawiki.com.br/index.php?curid=61366&oldid=409583) | [104192 · 2026-05-25](https://tibia.fandom.com/wiki/Titano_Dragon) |
| Tjured (Criatura) | B | [BR 21218/400485](https://www.tibiawiki.com.br/index.php?curid=21218&oldid=400485) | [57750 · 2026-03-10](https://tibia.fandom.com/wiki/Tjured_%28Creature%29) |
| Tortoise (Anti-Botter) | N | [BR 5585/400490](https://www.tibiawiki.com.br/index.php?curid=5585&oldid=400490) | [33967 · 2024-11-26](https://tibia.fandom.com/wiki/Tortoise_%28Anti-Botter%29) |
| Toxic Swarm | N | [BR 51991/400492](https://www.tibiawiki.com.br/index.php?curid=51991&oldid=400492) | [99103 · 2025-07-05](https://tibia.fandom.com/wiki/Toxic_Swarm) |
| Toxic Tibia Troll | N | [BR 54227/445627](https://www.tibiawiki.com.br/index.php?curid=54227&oldid=445627) · [retained 400493](https://www.tibiawiki.com.br/index.php?curid=54227&oldid=400493) | [96538 · 2025-07-26](https://tibia.fandom.com/wiki/Toxic_Tibia_Troll) |
| Trollwut | B | [BR 61713/445287](https://www.tibiawiki.com.br/index.php?curid=61713&oldid=445287) · [retained 419896](https://www.tibiawiki.com.br/index.php?curid=61713&oldid=419896) | [104582 · 2026-10-30](https://tibia.fandom.com/wiki/Trollwut) |
| True Frostnight Asura | E | [BR 69963/448367](https://www.tibiawiki.com.br/index.php?curid=69963&oldid=448367) | — |
| Tunnel Devourer | N | [BR 52405/403567](https://www.tibiawiki.com.br/index.php?curid=52405&oldid=403567) | [97103 · 2025-07-05](https://tibia.fandom.com/wiki/Tunnel_Devourer) |
| Tzumrah the Dazzler | B | [BR 36683/412216](https://www.tibiawiki.com.br/index.php?curid=36683&oldid=412216) | [76225 · 2026-05-02](https://tibia.fandom.com/wiki/Tzumrah_the_Dazzler) |
| Ugly Monster (Maze) | B | [BR 48654/400516](https://www.tibiawiki.com.br/index.php?curid=48654&oldid=400516) | — |
| Undead Jester | S | [BR 5908/440797](https://www.tibiawiki.com.br/index.php?curid=5908&oldid=440797) | [20139 · 2026-06-25](https://tibia.fandom.com/wiki/Undead_Jester) |
| Undead Pet of Chayenne | N | [BR 21387/400532](https://www.tibiawiki.com.br/index.php?curid=21387&oldid=400532) | [64253 · 2022-06-27](https://tibia.fandom.com/wiki/Undead_Pet_of_Chayenne) |
| Unexpected | N | [BR 53517/445036](https://www.tibiawiki.com.br/index.php?curid=53517&oldid=445036) · [retained 400535](https://www.tibiawiki.com.br/index.php?curid=53517&oldid=400535) | [96087 · 2022-06-06](https://tibia.fandom.com/wiki/Unexpected) |
| Uninvited | N | [BR 53650/445047](https://www.tibiawiki.com.br/index.php?curid=53650&oldid=445047) · [retained 400537](https://www.tibiawiki.com.br/index.php?curid=53650&oldid=400537) | [96108 · 2022-06-06](https://tibia.fandom.com/wiki/Uninvited) |
| Unlit Bonfire | E | [BR 55440/445038](https://www.tibiawiki.com.br/index.php?curid=55440&oldid=445038) · [retained 400539](https://www.tibiawiki.com.br/index.php?curid=55440&oldid=400539) | — |
| Unsolicited | N | [BR 53521/445039](https://www.tibiawiki.com.br/index.php?curid=53521&oldid=445039) · [retained 400541](https://www.tibiawiki.com.br/index.php?curid=53521&oldid=400541) | [96088 · 2024-11-27](https://tibia.fandom.com/wiki/Unsolicited) |
| Unstable Tunnel | N | [BR 34982/400543](https://www.tibiawiki.com.br/index.php?curid=34982&oldid=400543) | [69486 · 2021-12-05](https://tibia.fandom.com/wiki/Unstable_Tunnel) |
| Unwanted | N | [BR 53519/445040](https://www.tibiawiki.com.br/index.php?curid=53519&oldid=445040) · [retained 400544](https://www.tibiawiki.com.br/index.php?curid=53519&oldid=400544) | [96089 · 2022-06-06](https://tibia.fandom.com/wiki/Unwanted) |
| Used Food Wagon | N | [BR 47821/401398](https://www.tibiawiki.com.br/index.php?curid=47821&oldid=401398) | [92365 · 2022-09-04](https://tibia.fandom.com/wiki/Used_Food_Wagon) |
| Vampiric Heart | N | [BR 65182/427984](https://www.tibiawiki.com.br/index.php?curid=65182&oldid=427984) | [109104 · 2025-07-21](https://tibia.fandom.com/wiki/Vampiric_Heart) |
| Venerable Foam Stalker | S | [BR 56030/400564](https://www.tibiawiki.com.br/index.php?curid=56030&oldid=400564) | [99032 · 2026-03-05](https://tibia.fandom.com/wiki/Venerable_Foam_Stalker) |
| Vengar | B | [BR 61402/445535](https://www.tibiawiki.com.br/index.php?curid=61402&oldid=445535) · [retained 409587](https://www.tibiawiki.com.br/index.php?curid=61402&oldid=409587) | [104360 · 2024-02-17](https://tibia.fandom.com/wiki/Vengar) |
| Vicious Lich | S | [BR 55747/400571](https://www.tibiawiki.com.br/index.php?curid=55747&oldid=400571) | [98808 · 2024-11-17](https://tibia.fandom.com/wiki/Vicious_Lich) |
| Vile Destroyer | S | [BR 55743/400574](https://www.tibiawiki.com.br/index.php?curid=55743&oldid=400574) | [99098 · 2024-07-22](https://tibia.fandom.com/wiki/Vile_Destroyer) |
| Vilear | B | [BR 61405/445538](https://www.tibiawiki.com.br/index.php?curid=61405&oldid=445538) · [retained 409588](https://www.tibiawiki.com.br/index.php?curid=61405&oldid=409588) | [104363 · 2024-10-31](https://tibia.fandom.com/wiki/Vilear) |
| Vortex Spawn | N | [BR 51346/400578](https://www.tibiawiki.com.br/index.php?curid=51346&oldid=400578) | [88546 · 2022-02-25](https://tibia.fandom.com/wiki/Vortex_Spawn) |
| Vulnerable Cocoon | B | [BR 4079/445041](https://www.tibiawiki.com.br/index.php?curid=4079&oldid=445041) · [retained 400580](https://www.tibiawiki.com.br/index.php?curid=4079&oldid=400580) | [48823 · 2022-09-02](https://tibia.fandom.com/wiki/Vulnerable_Cocoon) |
| Wafer Paper Butterfly | N | [BR 62377/440849](https://www.tibiawiki.com.br/index.php?curid=62377&oldid=440849) | [106900 · 2026-06-25](https://tibia.fandom.com/wiki/Wafer_Paper_Butterfly) |
| Wandering Prospector | N | [BR 52752/400585](https://www.tibiawiki.com.br/index.php?curid=52752&oldid=400585) | [89882 · 2025-09-11](https://tibia.fandom.com/wiki/Wandering_Prospector) |
| Wasp (Nostalgia) | N | [BR 23192/445054](https://www.tibiawiki.com.br/index.php?curid=23192&oldid=445054) · [retained 400592](https://www.tibiawiki.com.br/index.php?curid=23192&oldid=400592) | [57787 · 2022-09-02](https://tibia.fandom.com/wiki/Wasp_%28Nostalgia%29) |
| Water Vortex (Criatura) | E | [BR 62218/419250](https://www.tibiawiki.com.br/index.php?curid=62218&oldid=419250) | — |
| Weak Eclipse Knight | N | [BR 3430/400597](https://www.tibiawiki.com.br/index.php?curid=3430&oldid=400597) | [41106 · 2022-03-19](https://tibia.fandom.com/wiki/Weak_Eclipse_Knight) |
| Weak Gloombringer | N | [BR 3431/400598](https://www.tibiawiki.com.br/index.php?curid=3431&oldid=400598) | [41108 · 2022-03-19](https://tibia.fandom.com/wiki/Weak_Gloombringer) |
| Weak Harbinger of Darkness | N | [BR 3432/400599](https://www.tibiawiki.com.br/index.php?curid=3432&oldid=400599) | [41107 · 2022-03-19](https://tibia.fandom.com/wiki/Weak_Harbinger_of_Darkness) |
| Weak Spawn of Despair | N | [BR 3433/400601](https://www.tibiawiki.com.br/index.php?curid=3433&oldid=400601) | [41109 · 2022-03-19](https://tibia.fandom.com/wiki/Weak_Spawn_of_Despair) |
| Wildly Growing Plant | E | [BR 62735/415460](https://www.tibiawiki.com.br/index.php?curid=62735&oldid=415460) | — |
| Wolf (Nostalgia) | N | [BR 23185/445057](https://www.tibiawiki.com.br/index.php?curid=23185&oldid=445057) · [retained 400646](https://www.tibiawiki.com.br/index.php?curid=23185&oldid=400646) | [57784 · 2021-12-05](https://tibia.fandom.com/wiki/Wolf_%28Nostalgia%29) |
| Wounded Cave Draptor | N | [BR 32666/403827](https://www.tibiawiki.com.br/index.php?curid=32666&oldid=403827) | [66610 · 2025-07-26](https://tibia.fandom.com/wiki/Wounded_Cave_Draptor) |
| Yellow Mutagen | N | [BR 58132/400663](https://www.tibiawiki.com.br/index.php?curid=58132&oldid=400663) | [101659 · 2025-07-26](https://tibia.fandom.com/wiki/Yellow_Mutagen) |
| Yellow Toilet Paper Man | B | [BR 21456/400664](https://www.tibiawiki.com.br/index.php?curid=21456&oldid=400664) | [57982 · 2022-06-27](https://tibia.fandom.com/wiki/Yellow_Toilet_Paper_Man) |
| Yellow Woodworm | V | [BR 68782/442787](https://www.tibiawiki.com.br/index.php?curid=68782&oldid=442787) | — |
| Ysbasra (Criatura) | E | [BR 58494/400671](https://www.tibiawiki.com.br/index.php?curid=58494&oldid=400671) | — |
| Zushuka (Mortal) | B | [BR 31072/443851](https://www.tibiawiki.com.br/index.php?curid=31072&oldid=443851) | — |

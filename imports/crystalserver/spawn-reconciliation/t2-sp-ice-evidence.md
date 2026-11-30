# Ice islands, Svargrond, Yalahar, Edron, Liberty Bay, Goroma, Feyrist, Krailos and Feru

## Placement and hunting-place results

- **0 spawn points added, 0 creatures newly spawned.** The pinned main has 88,487 authored points, 1,893 creature definitions and 962 defined creatures with an authored point. That leaves 931 defined creatures globally without an authored point. The lane audit found 170 region-associated names, including 12 with Crystal XML anchors. All 12 have exclusions below.
- **Hunting places completed by this lane: none.** The review matched 139 English hunting-place pages by locality or title and used the signed-off source inventory of existing authored points. Sunken Quarter already has an authored Splasher point. Inky and Sharptooth are held. The seven Demon Forge bosses are also held. [Spawn index](../../../content/world/spawns/index.json) · [Splasher shard](../../../content/world/spawns/spawns-54000-54691.json) · [Held boss records](../../../content/world/spawns/held-bosses.json)
- Feru was interpreted to cover both Ferumbras Citadel and the Ferumbras' Ascension Quest hunting grounds. Regional associations include creatures listed in quest and invasion sections. Those associations establish where to investigate a creature's appearance. [Ferumbras' Ascension Quest spoiler](https://tibia.fandom.com/wiki/Ferumbras%27_Ascension_Quest/Spoiler)

## Creatures left without a static spawn

| Creature | Reason | Evidence |
| --- | --- | --- |
| Inky, Sharptooth | Main classifies both as encounter-bound. The wikis place them in sealed Sunken Quarter rooms and identify them as Mission 7 targets. The 90-second interval comes from the two donors. The held Mission 7 death-credit path remains outside placement scope. | [Crystal XML 176241, 176336](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/world/world-monster.xml#L176240) · [Canary XML 164364, 164459](https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/data-otservbr-global/world/otservbr-monster.xml#L164363) · [BR Inky 445062](https://www.tibiawiki.com.br/index.php?oldid=445062) · [BR Sharptooth 445065](https://www.tibiawiki.com.br/index.php?oldid=445065) · [English quest](https://tibia.fandom.com/wiki/In_Service_of_Yalahar_Quest/Spoiler) · [Quest scope evidence](../../../docs/agents/evidence/quests-3-20261102/in_service_of_yalahar.md#087-zabicie-inky) |
| Annihilon, Golgordan, Hellgorak, Latrivan, Madareth, Ushuriel, Zugurosh | Main holds these Demon Forge points as encounter-bound. The wikis describe quest boss rooms and progression through their portals. The three additional donor Zugurosh points on floor 15 are held as well. | [Crystal XML 137502–137876, 189935–189953](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/world/world-monster.xml#L137502) · [Canary XML 127687–127941, 177856–177874](https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/data-otservbr-global/world/otservbr-monster.xml#L127687) · [BR quest 445826](https://www.tibiawiki.com.br/index.php?oldid=445826) · [English Demon Forge](https://tibia.fandom.com/wiki/Demon_Forge) |
| Blind Monstrosity | Bloody Tusks uses a fixed-motion quest hazard. The donor tile also has provisional layers 50823 and 49426 whose passability was unverified. | [Crystal XML 11195–11197](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/world/world-monster.xml#L11195) · [BR creature 425147](https://www.tibiawiki.com.br/index.php?oldid=425147) · [BR quest 445773](https://www.tibiawiki.com.br/index.php?oldid=445773) · [English creature](https://tibia.fandom.com/wiki/Blind_Monstrosity) |
| Crate | The donor tile contains only provisional layers 50817 and 49426, with no verified walkable ground. The wiki crate pages describe an object and supply no independent identity for the donor's Creature row. | [Crystal XML 11195–11196](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/world/world-monster.xml#L11195) · [BR object 379674](https://www.tibiawiki.com.br/index.php?oldid=379674) · [English object](https://tibia.fandom.com/wiki/Crate) |
| Imp Minion | The quest and English creature page describe a triggered Arbaziloth encounter actor. Both donor tiles have sourced ground, but a repeating world timer would change the encounter behavior. | [Crystal XML 182923, 182957](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/world/world-monster.xml#L182923) · [BR quest 423914](https://www.tibiawiki.com.br/index.php?oldid=423914) · [English creature](https://tibia.fandom.com/wiki/Imp_Minion) · [English quest](https://tibia.fandom.com/wiki/No_Rest_for_the_Wicked_Quest/Spoiler) |
| Crustacea Gigantica, Dire Penguin, Dryad, Ungreez | Canary has XML anchors. The pinned Crystal XML has no points for any of the four. The BR records also mark the first three as invasion creatures and associate Ungreez with a quest. | [Canary XML](https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/data-otservbr-global/world/otservbr-monster.xml) · [BR Crustacea 445904](https://www.tibiawiki.com.br/index.php?oldid=445904) · [BR Dire Penguin 435791](https://www.tibiawiki.com.br/index.php?oldid=435791) · [BR Dryad 445000](https://www.tibiawiki.com.br/index.php?oldid=445000) · [BR Ungreez 445828](https://www.tibiawiki.com.br/index.php?oldid=445828) |

### No point in either pinned XML

The 154 keys below have a region association in the structured wiki captures or the Ferumbras' Ascension spoiler. Both full donor XMLs lack a matching spawn name. Creature definitions, display names and exact source bindings were checked so that an already-authored creature's display name would not be mistaken for a distinct variant. [BR MediaWiki capture manifest](../../tibiawiki/facts/creatures/manifest.json) · [English hunting-place capture](../../tibiawiki/hunting-places/fandom-snapshot-v1.json)

```text
aftershock, anomaly, arctic_faun, arthei, ascending_ferumbras, askarak_lord, askarak_prince,
azerus, bane_of_light, barbaria, big_boss_trolliver, black_vixen, bloodback, boreth,
bretzecutioner, bruise_payne, brutus_bloodbeard, cake_golem, charged_anomaly,
charged_disruption, charger, charging_outburst, chikhaton, cinder_wyrmling, containment_crystal,
containment_machine, count_vlarkorth, court_warlock, crackler, damage_resonance, damned_soul,
dark_druid, dark_knight, dark_paladin, dark_sorcerer, darkfang, deadeye_devious, death_dragon,
deathspawn, depolarized_crackler, destabilized_ferumbras, disgusting_ooze, disruption,
dragon_egg, dreadbeast, dreadful_disruptor, duskbringer, earth_overlord, energy_overlord,
enraged_bookworm, enthralled_demon, eradicator, eruption_of_destruction, esmeralda,
essence_of_darkness, evil_sheep_lord, fahim_the_wise, ferumbras, ferumbras_essence,
ferumbras_mortal_shell, ferumbras_soul_splinter, fire_overlord, flameborn, foreshock, frenzy,
gelidrazah_the_frozen, ghazbaran, gralvalon, grandfather_tridian, greed, grynch_clan_goblin,
hemming, herald_of_gloom, ice_overlord, kerberos, kroazur, lersatio, lethal_lissy, leviathan,
mad_mage, malvaroth, man_in_the_cave, marziel, mazoran, melting_frozen_horror,
merikh_the_slaughterer, morgaroth, morik_the_gladiator, necropharus, night_harpy, ocyakao,
orshabaal, outburst, overcharged_disruption, overseer_osverger, plagirath, rage_of_mazoran,
ragiaz, raxias, razzagorn, realityquake, rift_fragment, rift_invader, ron_the_ripper,
rotworm_queen, rupture, security_golem, shaburak_lord, shaburak_prince, shadow_hound,
shadow_of_boreth, shadow_of_marziel, shadowpelt, shardhead, sharpclaw, shell_drake, shulgrax,
sin_devourer, sir_leonard, sir_leopold, solid_frozen_horror, soul_reaper, soulless_minion,
spectral_scum, stolen_soul, tarbaz, the_armored_voidborn, the_big_bad_one, the_bloodtusk,
the_bloodweb, the_corruptor_of_souls, the_destruction, the_hunger, the_lord_of_the_lice,
the_rage, the_remorseless_corruptor, the_shatterer, the_source_of_corruption,
the_unarmored_voidborn, thul, tormented_ghost, tormentor, twisterror, tyrn, undead_cavebear,
unstable_spark, vladrukh, voidshard, world_devourer, yakchal, yeti, zamulosh,
zarcorix_of_yalahar, zorvorax
```

## Generator integration

The lane produced an evidence file only because all candidates failed the static placement review. The placement generator currently reads a closed shared Crystal delta and pins that capture to its companion receipts. The minimal change for a future lane packet is for `convert_spawns.py` to load and validate `spawn-reconciliation/t2-sp-ice.json` as an independent delta-format input and emit a separate regional shard and an index entry. Reuse its conversion and creature checks and preserve the existing hold and walkability checks. The `crystal_spawn_creatures.py` source pin verified the donor identity. That tool stages Creature bodies, and these candidates already have definitions. [Placement converter](../../../tools/world-bundle-compiler/convert_spawns.py#L240) · [Creature source stage](../../../tools/content-migration/crystal_spawn_creatures.py#L15)

## Verification

The full Crystal XML at `201189f871d23597b82caf88fd611454a2ddefb8` matched the retained delta digest and replayed the checked-in additions and removals. The full Canary XML at `47dfd51f45280a59a1d3e50ba7edd573d7234446` hashed to `ce70ad49af87603a6840c3b1169c69969dbca60a2c3737c8399f0af19f81f542`. The English hunting-place snapshot parsed through `convert_hunting_places.py`. Existing grounds and the selected base map cells were read through `scoped_spawn_ground.py` and the B3 codec. [Crystal delta](../spawn-delta-201189f8.json) · [Crystal removals](../spawn-removals-201189f8.json) · [Ground tool](../../../tools/content-schema/world-authoring/scoped_spawn_ground.py)

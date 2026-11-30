# Items content-gap audit — 2026-11-30

Baseline `c942431e12ecf46eda1b2dbd79df1d809b09b321` on main. Target Tibia 15.30 Global. Audit donors `zimbadev/crystalserver@201189f871d23597b82caf88fd611454a2ddefb8` and `opentibiabr/canary@47dfd51f45280a59a1d3e50ba7edd573d7234446`.

| Domain item or behavior | In-scope total | Implemented | REAL | OUT_OF_SCOPE | NO_SOURCE | CODE_BLOCKED |
|---|---:|---:|---:|---:|---:|---:|
| Item identities with both donor XML records and a pinned client Market flag | 4,623 | 4,623 | 0 | — | — | — |
| Market catalogue and active definition references, Crystal appearance cohort | 5,095 | 5,095 | 0 | — | — | — |
| Forge, portable native items with literal owners and matching donor tiers | 934 | 839 | 95 | — | — | — |
| Imbuement application, matching positive donor policies | 456 | 403 | 53 | — | — | — |
| Timed equip and expiry, reciprocal donor pairs in the timed packet | 36 | 22 | 14 | — | — | — |
| Taming, donor mount table item IDs | 42 | 40 | 2 | — | — | — |
| Imbuement effects with a traced engine blocker | 9 | 0 | 0 | — | — | 9 |
| Retired imbuement source records | — | — | — | 30 | — | — |
| Furniture rotation targets unavailable in either donor and the primary client | — | — | — | — | 3 | — |
| Source-less server definition in the missing imbuement Item proposals | — | — | — | — | 1 | — |

The REAL findings cover **164 distinct item IDs**. The rows above measure distinct eligibility, identity or behavior checks, so an item can occur in multiple denominators. A dash means the cohort carries no measurement for that cell. The domain-wide playable denominator and domain-wide count of all gaps remain unestablished. The census tools enumerate XML conversion, client appearances, identities and selected behavior contracts. Those inventories leave unjoined source and runtime cases. The table gives the verified cohorts and the lists give their adjudicated findings.

Market coverage here means registration in the active listing index. It leaves instance eligibility and availability to their own custody paths. Taming coverage means an active native rule for the source item, with the two verified target-path failures deducted. The Wild Horse donors disagree about the success and failure branches, and the Oteryn rule follows Canary. The imbuement application row measures allowance and slot count. The effect row measures whether a successfully installed family contributes to play.

The Forge projection also surfaced **37** identity-only candidates. They require availability and custody adjudication, including the Mayhem, Remedy and Carving replicas. The raw timed packet includes missing-profile results for lit forms and other special handlers, so the table uses its reciprocal, dual-donor equip subset. The client census's routed scenery, map-only identities, and pickupable candidates by themselves provide no evidence of missed gameplay. Dawnport, later releases, deprecated records and the owner-excluded W14/S17 behavior were outside the target. The retirement ledger gives the explicit exclusions counted above. No broad count is inferred for the excluded scope.

## REAL and CODE_BLOCKED findings

The donor XML columns below identify `data/items/items.xml` at the pinned Crystal and Canary revisions respectively. Forge also uses both donors' `data/items/appearances.dat` and `data/scripts/systems/item_tiers.lua`. The active provider, updates and starter supplement come from `content/spells.manifest.json` and the checked composition in `tools/content-migration/forge_sql_admission.py:40`.
### REAL — Forge

All rows lack the native Forge profile and consequently the corresponding durable admission. The classification and maximum tier are present in the canonical Forge owner and agree with the pinned client appearance flags and both donors' registered tier tables.

| Item | ID | Class / max tier | Donor XML lines (Crystal / Canary) |
|---|---:|---:|---|
| crimson sword | 860 | 1 / 1 | 2959/2942 |
| jester hat | 894 | 2 / 2 | 3067/3050 |
| light mace | 3325 | 4 / 10 | 9175/9154 |
| daramian axe | 3329 | 4 / 10 | 9231/9210 |
| lich staff | 3343 | 4 / 10 | 9469/9448 |
| dragon scale legs | 3363 | 4 / 10 | 9700/9679 |
| golden helmet | 3365 | 4 / 10 | 9717/9696 |
| winged helmet | 3368 | 4 / 10 | 9760/9739 |
| horned helmet | 3390 | 4 / 10 | 10012/9991 |
| ceremonial mask | 3395 | 4 / 10 | 10089/10068 |
| dwarven legs | 3398 | 3 / 3 | 10132/10111 |
| native armor | 3402 | 4 / 10 | 10175/10154 |
| red robe | 3566 | 1 / 1 | 11251/11230 |
| steel axe | 7773 | 1 / 1 | 21066/20985 |
| mage hat | 7992 | 1 / 1 | 21408/21327 |
| warsinger bow | 8026 | 3 / 3 | 21592/21511 |
| Yol's bow | 8028 | 4 / 10 | 21638/21557 |
| Elethriel's elemental bow | 8030 | 4 / 10 | 21674/21593 |
| robe of the ice queen | 8038 | 4 / 10 | 21719/21638 |
| windborn colossus armor | 8055 | 2 / 2 | 21900/21819 |
| master archer's armor | 8060 | 3 / 3 | 21962/21881 |
| ranger legs | 8095 | 1 / 1 | 22343/22257 |
| solar axe | 8097 | 4 / 10 | 22374/22288 |
| epiphany | 8103 | 4 / 10 | 22492/22406 |
| yalahari armor | 8862 | 2 / 2 | 23575/23482 |
| yalahari leg piece | 8863 | 2 / 2 | 23586/23493 |
| yalahari mask | 8864 | 2 / 2 | 23598/23505 |
| crystal boots | 10200 | 4 / 10 | 26626/26497 |
| thorn spitter | 14768 | 3 / 3 | 33073/32879 |
| scorcher | 21348 | 1 / 1 | 42491/42275 |
| chiller | 21350 | 1 / 1 | 42509/42293 |
| Fireheart cuirass | 22518 | 2 / 2 | 44762/44569 |
| fireheart hauberk | 22519 | 2 / 2 | 44775/44582 |
| fireheart platemail | 22520 | 2 / 2 | 44788/44595 |
| earthheart cuirass | 22521 | 2 / 2 | 44801/44608 |
| earthheart hauberk | 22522 | 2 / 2 | 44814/44621 |
| earthheart platemail | 22523 | 2 / 2 | 44827/44634 |
| thunderheart cuirass | 22524 | 2 / 2 | 44840/44647 |
| thunderheart hauberk | 22525 | 2 / 2 | 44853/44660 |
| thunderheart platemail | 22526 | 2 / 2 | 44866/44673 |
| frostheart cuirass | 22527 | 2 / 2 | 44879/44686 |
| frostheart hauberk | 22528 | 2 / 2 | 44892/44699 |
| frostheart platemail | 22529 | 2 / 2 | 44905/44712 |
| firesoul tabard | 22530 | 2 / 2 | 44918/44725 |
| earthsoul tabard | 22531 | 2 / 2 | 44931/44738 |
| thundersoul tabard | 22532 | 2 / 2 | 44944/44751 |
| frostsoul tabard | 22533 | 2 / 2 | 44957/44764 |
| firemind raiment | 22534 | 2 / 2 | 44970/44777 |
| earthmind raiment | 22535 | 2 / 2 | 44983/44790 |
| thundermind raiment | 22536 | 2 / 2 | 44996/44803 |
| frostmind raiment | 22537 | 2 / 2 | 45009/44816 |
| tatty dragon scale legs | 24404 | 1 / 1 | 47653/47464 |
| rusty winged helmet | 24405 | 1 / 1 | 47662/47473 |
| swan feather cloak | 25779 | 2 / 2 | 49255/49065 |
| energy spike sword replica | 25960 | 1 / 1 | 50184/49994 |
| energy cleric mace replica | 25970 | 1 / 1 | 50294/50104 |
| energy war hammer replica | 25974 | 1 / 1 | 50338/50148 |
| hammer of destruction | 27454 | 2 / 2 | 51971/51781 |
| bow of destruction | 27455 | 2 / 2 | 51991/51801 |
| crossbow of destruction | 27456 | 2 / 2 | 52013/51823 |
| wand of destruction | 27457 | 2 / 2 | 52035/51845 |
| rod of destruction | 27458 | 2 / 2 | 52058/51868 |
| golden axe | 29286 | 1 / 1 | 55412/55218 |
| rending inferniarch bow | 49858 | 4 / 10 | 83256/81998 |
| draining inferniarch bow | 49859 | 4 / 10 | 83279/82023 |
| siphoning inferniarch bow | 49860 | 4 / 10 | 83302/82046 |
| rending inferniarch arbalest | 49861 | 4 / 10 | 83325/82070 |
| draining inferniarch arbalest | 49862 | 4 / 10 | 83348/82094 |
| siphoning inferniarch arbalest | 49863 | 4 / 10 | 83371/82117 |
| rending inferniarch wand | 49882 | 4 / 10 | 83795/82566 |
| draining inferniarch wand | 49883 | 4 / 10 | 83822/82593 |
| siphoning inferniarch wand | 49884 | 4 / 10 | 83849/82619 |
| rending inferniarch rod | 49885 | 4 / 10 | 83876/82645 |
| draining inferniarch rod | 49886 | 4 / 10 | 83903/82672 |
| siphoning inferniarch rod | 49887 | 4 / 10 | 83930/82698 |
| light jo staff | 50166 | 1 / 1 | 84741/83364 |
| nunchaku of destruction | 50168 | 2 / 2 | 84781/83407 |
| jo staff | 50171 | 1 / 1 | 84854/83482 |
| merudri nanbando | 50261 | 2 / 2 | 85502/84097 |
| leaf robe | 50277 | 2 / 2 | 85845/84450 |
| magma robe | 50278 | 2 / 2 | 85860/84466 |
| energy robe | 50279 | 2 / 2 | 85875/84482 |
| ice robe | 50280 | 2 / 2 | 85890/84499 |
| yalahari footwraps | 50289 | 2 / 2 | 85905/84515 |
| norcferatu skullguard | 51260 | 4 / 10 | 86292/84612 |
| norcferatu bonehood | 51261 | 4 / 10 | 86317/84641 |
| norcferatu tuskplate | 51262 | 4 / 10 | 86340/84671 |
| norcferatu bloodhide | 51263 | 4 / 10 | 86362/84693 |
| norcferatu bonecloak | 51264 | 4 / 10 | 86383/84722 |
| norcferatu thornwraps | 51265 | 4 / 10 | 86404/84751 |
| norcferatu bloodstrider | 51266 | 4 / 10 | 86425/84772 |
| norcferatu fleshguards | 51267 | 4 / 10 | 86442/84789 |
| norcferatu goretrampers | 51268 | 4 / 10 | 86463/84810 |
| norcferatu fangstompers | 51269 | 4 / 10 | 86478/84831 |
| spirit bind | 51294 | 2 / 2 | 86581/84857 |

### REAL — Imbuement application

The listed donors agree on the positive family policy. A slot-only profile yields an empty offer list. The energetic and lilypad backpacks need portable native admission as well as their shrine policy.

| Item | ID | Missing family or families | Donor XML lines (Crystal / Canary) |
|---|---:|---|---|
| green backpack | 2865 | INCREASE_CAPACITY | 6044/6022 |
| yellow backpack | 2866 | INCREASE_CAPACITY | 6055/6033 |
| purple backpack | 2868 | INCREASE_CAPACITY | 6077/6055 |
| blue backpack | 2869 | INCREASE_CAPACITY | 6088/6066 |
| grey backpack | 2870 | INCREASE_CAPACITY | 6099/6077 |
| golden backpack | 2871 | INCREASE_CAPACITY | 6110/6088 |
| camouflage backpack | 2872 | INCREASE_CAPACITY | 6121/6099 |
| bunnyslippers | 3553 | INCREASE_SPEED, PARALYSIS_REMOVAL | 11133/11112 |
| beach backpack | 5949 | INCREASE_CAPACITY | 16146/16065 |
| brocade backpack | 8860 | INCREASE_CAPACITY | 23556/23463 |
| orange backpack | 9602 | INCREASE_CAPACITY | 25870/25741 |
| moon backpack | 9604 | INCREASE_CAPACITY | 25889/25760 |
| crown backpack | 9605 | INCREASE_CAPACITY | 25900/25771 |
| heart backpack | 10202 | INCREASE_CAPACITY | 26658/26529 |
| expedition backpack | 10324 | INCREASE_CAPACITY | 26997/26868 |
| minotaur backpack | 10327 | INCREASE_CAPACITY | 27027/26898 |
| deepling backpack | 14248 | INCREASE_CAPACITY | 32835/32641 |
| buggy backpack | 14249 | INCREASE_CAPACITY | 32846/32652 |
| anniversary backpack | 14674 | INCREASE_CAPACITY | 32946/32752 |
| mushroom backpack | 16099 | INCREASE_CAPACITY | 34242/34048 |
| crystal backpack | 16100 | INCREASE_CAPACITY | 34253/34059 |
| pannier backpack | 19159 | INCREASE_CAPACITY | 39407/39211 |
| feedbag | 21292 | INCREASE_CAPACITY | 42394/42193 |
| wolf backpack | 22084 | INCREASE_CAPACITY | 44091/43894 |
| energetic backpack | 23525 | INCREASE_CAPACITY | 46718/46529 |
| pillow backpack | 24393 | INCREASE_CAPACITY | 47601/47412 |
| birthday backpack | 24395 | INCREASE_CAPACITY | 47616/47427 |
| gnome sword | 27651 | LIFE_LEECH, MANA_LEECH, CRITICAL_HIT, SKILL_SWORD | 52745/52555 |
| book backpack | 28571 | INCREASE_CAPACITY | 53642/53452 |
| falcon battleaxe | 28724 | LIFE_LEECH, MANA_LEECH, CRITICAL_HIT, SKILL_AXE | 54478/54288 |
| falcon mace | 28725 | LIFE_LEECH, MANA_LEECH, CRITICAL_HIT, SKILL_CLUB | 54501/54311 |
| resizer | 29419 | LIFE_LEECH, MANA_LEECH, CRITICAL_HIT, SKILL_CLUB | 55661/55467 |
| summerblade | 29421 | LIFE_LEECH, MANA_LEECH, CRITICAL_HIT, SKILL_SWORD | 55706/55512 |
| winterblade | 29422 | LIFE_LEECH, MANA_LEECH, CRITICAL_HIT, SKILL_SWORD | 55729/55535 |
| cobra club | 30395 | LIFE_LEECH, MANA_LEECH, CRITICAL_HIT, SKILL_CLUB | 57503/57310 |
| cobra axe | 30396 | LIFE_LEECH, MANA_LEECH, CRITICAL_HIT, SKILL_AXE | 57525/57332 |
| mortal mace | 31580 | LIFE_LEECH, MANA_LEECH, CRITICAL_HIT, SKILL_CLUB | 59298/59101 |
| tagralt blade | 31614 | LIFE_LEECH, MANA_LEECH, CRITICAL_HIT, SKILL_SWORD | 59463/59266 |
| winged backpack | 31625 | INCREASE_CAPACITY | 59554/59356 |
| phantasmal axe | 32616 | LIFE_LEECH, MANA_LEECH, CRITICAL_HIT, SKILL_AXE | 61910/61712 |
| ghost backpack | 32620 | INCREASE_CAPACITY | 61975/61777 |
| lion longsword | 34155 | ELEMENTAL_DAMAGE, LIFE_LEECH, MANA_LEECH, CRITICAL_HIT, SKILL_SWORD | 64894/64692 |
| lion axe | 34253 | LIFE_LEECH, MANA_LEECH, CRITICAL_HIT, SKILL_AXE | 65256/65054 |
| lion hammer | 34254 | LIFE_LEECH, MANA_LEECH, CRITICAL_HIT, SKILL_CLUB | 65279/65077 |
| eldritch claymore | 36657 | LIFE_LEECH, MANA_LEECH, CRITICAL_HIT, SKILL_SWORD | 67576/67369 |
| gilded eldritch claymore | 36658 | LIFE_LEECH, MANA_LEECH, CRITICAL_HIT, SKILL_SWORD | 67599/67392 |
| eldritch warmace | 36659 | LIFE_LEECH, MANA_LEECH, CRITICAL_HIT, SKILL_CLUB | 67623/67416 |
| gilded eldritch warmace | 36660 | LIFE_LEECH, MANA_LEECH, CRITICAL_HIT, SKILL_CLUB | 67646/67439 |
| changing backpack | 37536 | INCREASE_CAPACITY | 70562/70357 |
| green demon slippers | 37610 | INCREASE_SPEED, PARALYSIS_REMOVAL | 70819/70614 |
| naga sword | 39155 | LIFE_LEECH, MANA_LEECH, CRITICAL_HIT, SKILL_SWORD | 71729/71524 |
| naga axe | 39156 | LIFE_LEECH, MANA_LEECH, CRITICAL_HIT, SKILL_AXE | 71752/71547 |
| lilypad backpack | 39754 | INCREASE_CAPACITY | 73700/73494 |

### REAL — Timed equip and expiry

Each base-to-worn pair is reciprocal in both donors. The current server lacks the worn policy or the equip edge needed to start the carried clock.

| Item | Base → worn | Missing | Base XML lines (Crystal / Canary) | Worn XML lines (Crystal / Canary) |
|---|---|---|---|---|
| star ring | 12669 → 12670 | Worn timer profile or equip edge | 30800/30620 | 30813/30633 |
| prismatic ring | 16114 → 16264 | Worn timer profile or equip edge | 34420/34226 | 35051/34857 |
| ring of blue plasma | 23529 → 23530 | Worn timer profile or equip edge | 46779/46590 | 46790/46601 |
| ring of green plasma | 23531 → 23532 | Worn timer profile or equip edge | 46805/46616 | 46816/46627 |
| ring of red plasma | 23533 → 23534 | Worn timer profile or equip edge | 46834/46645 | 46845/46656 |
| collar of blue plasma | 23542 → 23526 | Worn timer profile or equip edge | 46888/46699 | 46729/46540 |
| collar of green plasma | 23543 → 23527 | Worn timer profile or equip edge | 46899/46710 | 46744/46555 |
| collar of red plasma | 23544 → 23528 | Worn timer profile or equip edge | 46910/46721 | 46762/46573 |
| stealth ring | 3049 → 3086 | Missing worn profile and obsolete timed-equip refusal | 6917/6895 | 7326/7305 |
| life ring | 3052 → 3089 | Obsolete timed-equip refusal | 6948/6926 | 7365/7344 |
| ring of healing | 3098 → 3100 | Missing worn profile and obsolete timed-equip refusal | 7468/7447 | 7490/7469 |
| charged arboreal ring | 39186 → 39187 | Base equip edge | 72146/71940 | 72159/71953 |
| ring of orange plasma | 50150 → 50151 | Worn timer profile or equip edge | 84427/83038 | 84438/83049 |
| collar of orange plasma | 50152 → 50153 | Worn timer profile or equip edge | 84455/83065 | 84466/83076 |

### REAL — Taming item use

| Item | ID | Missing donor behavior | Evidence |
|---|---:|---|---|
| Tin key | 12305 | Using the key on the inoperative tin lizzard (12319) should roll the outcome and can break the key. The native rule accepts self-use and guarantees success. | Crystal `data-global/scripts/actions/mounts/mounts.lua:40`, `:234` and `data/items/items.xml:30010`. Canary `data-otservbr-global/scripts/actions/mounts/mounts.lua:19` and `:149`. Oteryn `content/cosmetics/taming-native.json:41`. |
| Golden can of oil | 12801 | Using the oil on the inoperative uniwheel (12800) should roll the outcome and can waste the oil. The native rule accepts self-use and guarantees success. | Crystal `data-global/scripts/actions/mounts/mounts.lua:41`, `:234` and `data/items/items.xml:31157`. Canary `data-otservbr-global/scripts/actions/mounts/mounts.lua:20` and `:149`. Oteryn `content/cosmetics/taming-native.json:322`. |

Both donor item-target branches can fail. Their actual chance comparison differs, so the findings establish the missing target and failure path without selecting a rate.

### CODE_BLOCKED — Installed imbuement effects

| Family | Required engine feature | Evidence |
|---|---|---|
| Featherweight | Apply the worn backpack imbuement's capacity bonus in current carry-capacity derivation and durable item admission. | Crystal `src/creatures/players/player.cpp:3307`, Canary `src/creatures/players/player.cpp:3316` and `imports/canary/imbuements-xml/imbuements.xml:499`. Oteryn's capacity calculation returns base plus Wheel capacity at `crates/gameplay/durability/src/durability/item_transfer.rs:1380`. |
| Swiftness | Feed the equipped imbuement's speed bonus into the derived movement speed on wear, removal and expiry. | Crystal `src/creatures/players/player.cpp:3302`, Canary `src/creatures/players/player.cpp:3311` and `imports/canary/imbuements-xml/imbuements.xml:316`. Oteryn's worn-effect input only maps imbuements in this pass to protection at `crates/gameplay/dispatch/src/gameplay_transport/equipment_effects_owner.rs:137`. The movement-speed read passes an empty imbuement list at `:641`. |
| Chop, Slash, Bash, Precision, Blockade, Epiphany, Punch | Project active installed imbuements into derived axe, sword, club, distance, shielding, magic and fist skills, respectively. | Canary `src/creatures/players/player.cpp:74` and `:13231`, and `imports/canary/imbuements-xml/imbuements.xml:358` onward. The native recipes are in `crates/gameplay/items/src/imbuement_catalogue.rs:319`. The equipped refresh reads installed imbuements and projects defence and offence separately in `crates/gameplay/dispatch/src/gameplay_transport/equipment_effects_owner.rs:797`. The installed-offence switch at `:595` handles critical and leech families. |

Stealth ring, life ring and ring of healing are REAL timed-equip findings. The guard at `crates/gameplay/dispatch/src/gameplay_transport/timed_item_content.rs:14` still rejects these identities even though the engine now supports worn invisibility and regeneration in `crates/gameplay/dispatch/src/gameplay_transport/equipment_effects_owner.rs:223` and `:261`.

### Other dispositions

- **OUT_OF_SCOPE** applies to the withdrawn imbuement source records selected by `RETIRED_SOURCE_ITEM_EXCLUDED` in the refreshed eligibility report. The producing tool gives `WITHDRAWN_BEFORE_TARGET_EXCLUDED` as their target-time disposition.
- **NO_SOURCE** applies to the retained decorative rotation edges verdant bed `26099 → 23397`, cupboard `34276 → 34277`, and Zaoan cabinet `37782 → 37883`. Neither donor nor the pinned client has an appearance for the requested output. See the donors' `data/items/items.xml` at Crystal `:51370`, `:65377`, `:70954` and Canary `:51180`, `:65175`, `:70749`. The audit excludes passive decoration with no donor behavior.
- **NO_SOURCE** applies to the Sailor's Backpack `53192` proposal under the requested pin restriction. The proposal tool reports the item and its reported version `15.32.fc9100`. Neither donor XML has its server definition. Client and later retained Global observations qualify a proposal in the owning tool, with no positive pinned server behavior witness. See `tools/content-schema/imbuement-authoring/samples/missing-item-source-facts.json` and `missing_item_proposals.py:117` in the same directory.

## Random gameplay spot-check

**10/10 held** by static gameplay-path tracing. The selection is a seeded random sample without replacement from the sorted REAL list. The command output and seed are below. For each Forge sample the pinned active provider supplies the typed non-stackable equipment and its equipment slot, but the Forge reader reaches a missing `authoring.forge` and excludes the item from previews and executable quotes. See `crates/gameplay/durability/src/durability/item_forge_live/inventory.rs:28`, `preview.rs:129`, and `actions.rs:94` in the same directory.

| Sampled item | ID | What happens in the gameplay path |
|---|---:|---|
| Earthheart hauberk | 22522 | Forge selection fails at the native Forge owner lookup. Crystal `data/items/items.xml:44814`. |
| Golden can of oil | 12801 | Item use reaches taming at `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/use_item.rs:342`. Exact item-target matching at `crates/gameplay/dispatch/src/gameplay_transport/mount_taming.rs:413` refuses donor target 12800 as `NothingToUse`. Self-use selects the guaranteed-success rule and the writer calls `rule.decide` at `crates/gameplay/durability/src/durability/item_use/mount_taming.rs:258`. |
| Mage hat | 7992 | Forge selection fails through the composed provider, including the starter input. Crystal `data/items/items.xml:21408`. |
| Norcferatu bonehood | 51261 | Forge selection fails at the native Forge owner lookup. Crystal `data/items/items.xml:86317`. |
| Norcferatu thornwraps | 51265 | Forge selection fails at the native Forge owner lookup. Crystal `data/items/items.xml:86404`. |
| Nunchaku of destruction | 50168 | Forge selection fails at the native Forge owner lookup. Crystal `data/items/items.xml:84781`. |
| Epiphany | 8103 | Forge selection fails at the native Forge owner lookup. Crystal `data/items/items.xml:22492`. |
| Collar of orange plasma | 50152 | The worn-definition reader at `crates/gameplay/dispatch/src/gameplay_transport/timed_item_content.rs:59` keeps the base form because the equip edge is absent. The clock reader at `:83` finds neither a base budget nor the equip edge needed to resolve one. Crystal `data/items/items.xml:84455`. |
| Firesoul tabard | 22530 | Forge selection fails at the native Forge owner lookup. Crystal `data/items/items.xml:44918`. |
| Leaf robe | 50277 | Forge selection fails at the native Forge owner lookup. Crystal `data/items/items.xml:85845`. |

## Tools run and numeric evidence

Commands run from the checkout root unless marked otherwise. The startup environment was sourced with `OTERYN_AUTO_START=0`. The non-database preflight returned `"status": "READY"` for the baseline. All supported modes of `start.sh` call PostgreSQL tooling, so startup used the non-database preflight. The working inputs were the exact commit archives in `/tmp/oteryn-items` and a shallow Crystal Git fetch for checks requiring `git show`. All refreshed outputs went to scratch.


- `python3 -B tools/content-census/item_key_references.py` → `item_key_references: PASS {"files": 586, "history_files": 5, "references": 307040}`.
- `python3 -B tools/content-schema/imbuement-authoring/missing_item_proposals.py --check` → `missing Item proposals are stale; run missing_item_proposals.py`. Regenerated to scratch using the same entry point: `python3 -B -c 'from pathlib import Path; import sys; sys.path.insert(0, "tools/content-schema/imbuement-authoring"); import missing_item_proposals as tool; tool.OUTPUT = Path("/tmp/oteryn-items/imbuement-proposals.json"); tool.main()'` → `Active missing Item proposals pass the owning Item validator; canonical content unchanged.`
- From `tools/content-schema/item-authoring`, `python3 -B client_appearance_census.py --crystal-source /tmp/oteryn-items/crystal-base --donor-source /tmp/oteryn-items/crystal-summer --canary-source /tmp/oteryn-items/canary --out /tmp/oteryn-items/client.json` → `{"out": "/tmp/oteryn-items/client.json"}`. `jq -c '{totals,outcome}' /tmp/oteryn-items/client.json` → `{"totals":{"client_appearance_ids":43516,"engine_defined_ids":38796,"undefined_by_range":{"new_15_30":1306,"older":8004},"undefined_ids":9310},"outcome":{"pickupable_candidate":247,"routed":8766,"unclassified":297}}`.
- From the same directory, `python3 -B donor_census.py --donor-source /tmp/oteryn-items/crystal-summer --base-source /tmp/oteryn-items/crystal-base --out /tmp/oteryn-items/donor.json` → `{"totals": {"donor_items_xml_ids": 38568, "base_items_xml_ids": 38157, "new_ids": 412, "new_ids_in_15_30_appearance_range": 244, "new_ids_older_than_15_25": 168}, "out": "/tmp/oteryn-items/donor.json"}`.
- From the same directory, `python3 -B population_census.py --engine crystal --source /tmp/oteryn-items/crystal-base --out /tmp/oteryn-items/population-crystal.json` → `{"outcome": {"blocked": 902, "fully_resolved": 11181, "items": 38157, "not_converted": 4591, "routed_non_item": 21458, "structure_invalid": 25}, "out": "/tmp/oteryn-items/population-crystal.json"}`.
- From `tools/content-schema/item-authoring`, `python3 -B population_census.py --engine canary --source /tmp/oteryn-items/canary --rule-source /tmp/oteryn-items/crystal-base --out /tmp/oteryn-items/population-canary.json` → `{"outcome": {"blocked": 878, "fully_resolved": 10811, "items": 37527, "not_converted": 4817, "routed_non_item": 20996, "structure_invalid": 25}, "out": "/tmp/oteryn-items/population-canary.json"}`.
- Direct Crystal-main substitution into the census CLI failed its hard-coded historical XML digest. The three census APIs were then rerun using the requested Crystal bytes and the existing Crystal-main XML digest constant from `native_item_consumer_facts.py`. `python3 -B /tmp/oteryn-items/replay-censuses.py` returned these summary lines:
  - `Crystal target donor delta: {"totals": {"donor_items_xml_ids": 38577, "base_items_xml_ids": 38157, "new_ids": 421, "new_ids_in_15_30_appearance_range": 248, "new_ids_older_than_15_25": 173}, "outcome": {"resolved": 274, "routed": 147, "unresolved": 0}}`
  - `Target appearances: {"totals": {"client_appearance_ids": 43516, "engine_defined_ids": 38804, "undefined_ids": 9302, "undefined_by_range": {"new_15_30": 1303, "older": 7999}}, "outcome": {"pickupable_candidate": 248, "routed": 8757, "unclassified": 297}}`
  - `Crystal target population: {"blocked": 941, "fully_resolved": 11412, "items": 38577, "not_converted": 4608, "routed_non_item": 21591, "structure_invalid": 25}`
- `python3 -B /tmp/oteryn-items/item-cohorts.py > /tmp/oteryn-items/cohorts.log` produced the projection below. The repository APIs supply identity, appearance, donor XML and literal Lua parsing, accepted Forge ownership and the active provider. The scratch wrapper joins the exact IDs and prints their counts. The raw counts include candidates that were closed or held by adjudication.
  - `Exact key inventory: 34139 active native keys: 10769 shared donor XML plus pinned client market flag: 4623 canonical: 4623`
  - `Crystal Market identity and listing: 5095 active index: 5095`
  - `Dual-donor Forge plus literal owner: 971 implemented: 839 candidates: 132`
  - `Dual-donor exact imbuement controls: 456 implemented: 402 candidates: 54`
  - `Dual-donor timed-equip pairs: 36 profile complete: 23 profile incomplete: 13`
  - `Taming union: 42 native item IDs: 43 shared: 42 uncovered: 0`
  - `House rotation targets in primary client: []`
  - `Proposed items without either donor XML entry: [53192]`
- `python3 -B /tmp/oteryn-items/adjudicate.py` printed the table inputs. The Global Cyclopedia recorded the native slot count for Stoic Iks Cuirass at `docs/reference/content-prep/item-cyclopedia-capture-1/items.jsonl:4893`. The live timed-item guard accounts for the Life Ring adjustment. The Forge portable boundary and taming rules are described above.
  - `Forge total 934 {'IMPLEMENTED': 839, 'REAL': 95}`
  - `Imbuement application total 456 {'IMPLEMENTED': 403, 'REAL': 53}`
  - `Timed equip total 36 {'REAL': 14, 'IMPLEMENTED': 22}`
  - `Taming total 42 {'IMPLEMENTED': 40, 'REAL': 2}`
  - `Forge identity-only candidates: 37`
  - `REAL behaviours: 164 unique item IDs: 164`
  - `Random sample: [('Forge', 22522, 'earthheart hauberk'), ('Taming', 12801, 'golden can of oil'), ('Forge', 7992, 'mage hat'), ('Forge', 51261, 'norcferatu bonehood'), ('Forge', 51265, 'norcferatu thornwraps'), ('Forge', 50168, 'nunchaku of destruction'), ('Forge', 8103, 'epiphany'), ('Timed equip', 50152, 'collar of orange plasma'), ('Forge', 22530, 'firesoul tabard'), ('Forge', 50277, 'leaf robe')]`
- `awk -F '\t' '$3=="held"{held++} END{printf "%d/%d held\n",held,NR}' /tmp/oteryn-items/spot-results.tsv` → `10/10 held`. The input was the tab-separated transcription of the manual results above.
- `rg -o 'oteryn:imbuement\.(featherweight|swiftness|chop|bash|precision|punch|epiphany|blockade|slash)' crates/gameplay/items/src/imbuement_catalogue.rs | sort -u | awk '{a=(a?a", ":"")$0} END {print NR " blocked effect families: " a}'` → `9 blocked effect families: oteryn:imbuement.bash, oteryn:imbuement.blockade, oteryn:imbuement.chop, oteryn:imbuement.epiphany, oteryn:imbuement.featherweight, oteryn:imbuement.precision, oteryn:imbuement.punch, oteryn:imbuement.slash, oteryn:imbuement.swiftness`. This counts the reviewed effect keys once each across their tiers.
- After copying the committed source envelope to scratch, `python3 -B tools/content-schema/imbuement-authoring/eligibility_evidence.py --catalogue /tmp/oteryn-items/eligibility.json` rebuilt the eligibility ledger. `jq -c '{retired:.summary.status_counts.RETIRED_SOURCE_ITEM_EXCLUDED}' /tmp/oteryn-items/eligibility.json` → `{"retired":30}`.
- `python3 -B tools/content-migration/audit_house_decoration_sources.py --crystal /tmp/oteryn-items/crystal-main --canary /tmp/oteryn-items/canary --output /tmp/oteryn-items/house.json` exited successfully. `jq -c '[.unavailable_transforms[]]|group_by([.source,.operation,.target])|{edges:length,observations:map(length)|add}' /tmp/oteryn-items/house.json` → `{"edges":3,"observations":6}`.
- `jq -c '[.proposals[]|{id:.source_client_id,name:.authoring_definition.display_name,version:.source_facts.facts.introduced_version}]' /tmp/oteryn-items/imbuement-proposals.json` → `[{"id":53192,"name":"Sailor's Backpack","version":"15.32.fc9100"}]`.
- `python3 -B tools/content-schema/item-authoring/lower_client_market_crystal_parity_packet.py --donor /tmp/oteryn-items/crystal-main --check` → `{"crystal_market_ids": 5095, "promotions": 205, "exceptions": 0} 81e551114333cecd53b1b7088d7e0f6f14949011bb2a645174361429e82b99e7`. `python3 -B tools/content-migration/build_market_filter_catalogue.py --check` exited successfully without output.
- `python3 -B tools/content-schema/item-authoring/lower_timed_item_packet.py --check` → `{"check": "PASS", "bytes": 76712}`. `jq -c '{counts,report,show_count}' docs/agents/evidence/OTV2-20261003-timed-item-facts-v1.json` included `"fields":271,"items":110`.
- `python3 -B tools/content-schema/item-authoring/lower_item_use_observation_packet.py --check` → `source-only use observation345 fields/139Items`. The packet is an observation ledger.
- `python3 -B tools/content-schema/quest-authoring/test_srvgap2_taming.py` → `OK`. Its existing test checks mount and grant compatibility for the admitted rules.
- `python3 -B tools/content-migration/forge_sql_admission.py --check` exited successfully without output. This checks the SQL admission text read-only.
- `python3 -B tools/content-schema/item-authoring/lower_item_forge289_packet.py --check` → `Forge289:289 source bindings/578 literal Forge fields; Native unchanged`. The sibling `python3 -B tools/content-schema/item-authoring/lower_item_forge3332_packet.py --check` refused to lower the packet with `ValueError: source digest drift: imports/tibiawiki/bindings/items.json`. The current native and SQL Forge projections supplied the gameplay evidence.
- `python3 -B tools/content-migration/imbuement_item_profiles.py --stage-equipment-audit /tmp/oteryn-items/crystal-main/data/items/items.xml --check` exited successfully. The older `--stage-crystal /tmp/oteryn-items/crystal-base/data/items/items.xml --check` reported `Stale imbuement facts`. Its scratch replay produced the same parsed JSON keys and values.
- `python3 -B tools/content-migration/forge_core_profiles.py --crystal /tmp/oteryn-items/crystal-main --check` exited successfully. Adding `--canary /tmp/oteryn-items/canary` returned `FORGE_CORE_PROFILE_DRIFT`. The scratch replay changes only the evidence source list. `python3 -B tools/content-migration/forge_creature_profiles.py --crystal /tmp/oteryn-items/crystal-main --canary /tmp/oteryn-items/canary --check` returned `FORGE_CREATURE_PROFILE_DRIFT` and a scratch replay changed `records`. The audit's Forge item cohort concerns player item operations.
- The standalone profile check loop `for name in enchanting qengine_reward qmech_npcfix2 ranged readable writable; do python3 -B "tools/content-migration/${name}_item_profiles.py" --check; echo "exit=$?"; done` produced `exit=0` for each. `python3 -B tools/content-schema/native-gameplay/build_world_change_item_profiles.py --check` exited successfully.
- The Crystal profile check loop `for name in first_dragon wheel_gem soulpit_echo; do python3 -B "tools/content-migration/${name}_item_profiles.py" --crystal /tmp/oteryn-items/crystal-main --check; echo "exit=$?"; done` produced `exit=0` for each. `python3 -B tools/content-migration/drome_item_profiles.py --crystal /tmp/oteryn-items/crystal-git --check` → `PASS Drome native source profiles=21 source=201189f871d23597b82caf88fd611454a2ddefb8`. The equivalent `task_board_item_profiles.py` check returned `TASK_BOARD_PROFILE_DRIFT`; its scratch capture changed `records`. The `m26_endgame` and `primal` variants refused the Crystal-main input with `M26_ITEM_SOURCE_HASH` and `PRIMAL_ITEM_SOURCE_HASH:data/items/items.xml`.
- Ancillary profile checks for boss rewards, event and seasonal items exited at absent archive members in the reduced donor extraction. The Canary tool and party-rite generators require their own source-directory layout. These input failures establish no gameplay disposition.
- After sparse checkout of the pinned Crystal source inputs, `python3 -B tools/content-schema/native-gameplay/build_gathering_item_profiles.py /tmp/oteryn-items/crystal-git --check`, `python3 -B tools/content-migration/harvest_item_profiles.py /tmp/oteryn-items/crystal-git --check` and `python3 -B tools/content-migration/m41_quest_item_profiles.py /tmp/oteryn-items/crystal-git --check` exited successfully.
- `python3 -B tools/content-schema/native-gameplay/build_hireling_item_profiles.py /tmp/oteryn-items/crystal-git --check` returned `HIRELING_ITEM_PROFILE_DRIFT`. Calling the tool's `build()` with the same source into scratch returned `Hireling scratch refresh changed keys: ['records']`. `python3 -B tools/content-schema/native-gameplay/build_enchanting_item_profiles.py /tmp/oteryn-items/crystal-git --check` returned `ENCHANTING_ITEM_PROFILE_DRIFT`. The scratch `build()` comparison returned `Enchanting scratch refresh changed keys: ['binding_table_sha256']`.

### Scratch replay commands

The following scratch scripts preserve the census calls, output joins and sample selection. The Crystal baseline and summer snapshots are required by the historical command pins. The target replay uses Crystal-main and Canary for source findings.

Save as `/tmp/oteryn-items/replay-censuses.py`.

```python
from pathlib import Path
import json
import sys

sys.path[:0] = ["tools/content-schema/item-authoring", "tools/content-migration"]
import client_appearance_census as client
import donor_census as donor
import engine_items as engine
import population_census as population
from native_item_consumer_facts import XML_SHA

scratch = Path("/tmp/oteryn-items")
main, base, canary = (scratch / slug for slug in ("crystal-main", "crystal-base", "canary"))
main_digests = {"data/items/items.xml": XML_SHA, "data/items/appearances.dat": donor.DONOR_APPEARANCES_SHA256}
doc, _ = donor.build_census(main, base, donor_digests=main_digests)
doc["donor"]["revision"] = "201189f871d23597b82caf88fd611454a2ddefb8"
(scratch / "donor-target.json").write_bytes(donor.census_document_bytes(doc))
print("Crystal target donor delta:", json.dumps({"totals": doc["totals"], "outcome": doc["outcome"]}), flush=True)
appearances = client.load_client_appearances(client.DEFAULT_APPEARANCES)
ids, counts = client.engine_defined_ids(main, main, canary, digests={"crystal": XML_SHA, "donor": XML_SHA})
counts.pop("donor")
doc = client.build_census(appearances, ids, counts)
(scratch / "client-target.json").write_bytes(client.census_document_bytes(doc))
print("Target appearances:", json.dumps({key: doc[key] for key in ["totals", "outcome"]}), flush=True)

config = engine.ENGINES["crystal"]
digests = engine.default_artifact_digests(config["profile"], "crystal")
digests.update(main_digests)
sources = engine.load_engine_sources("crystal", main, digests=digests)
sources["revision"] = "201189f871d23597b82caf88fd611454a2ddefb8"
doc, _ = population.build_census(sources, "crystal")
(scratch / "population-target.json").write_bytes(population.census_document_bytes(doc))
print("Crystal target population:", json.dumps(doc["outcome"]), flush=True)
```

Save as `/tmp/oteryn-items/item-cohorts.py`.

```python
from pathlib import Path
import json
import sys

sys.path[:0] = ["tools/content-schema/item-authoring", "tools/content-migration", "tools/content-census"]
import client_appearance_census as client
import engine_items as engine
from event_item_actions import table
from item_key_references import record_keys
from forge_sql_admission import active_profiles, policy, SLOTS
from forge_item_profiles import owners
from imbuement_item_profiles import FAMILIES, TIERS
scratch = Path("/tmp/oteryn-items")

def read(path):
    return json.loads(Path(path).read_bytes())

keys = record_keys()
active = {row["production_definition"]["production_key"]: row for row in active_profiles()}
donors = {
    label: engine.load_items_xml((scratch / path / "data/items/items.xml").read_text())
    for label,path in (("crystal","crystal-main"),("canary","canary"))
}
appearances = client.load_client_appearances(client.DEFAULT_APPEARANCES)
shared_market = {i for i in donors["crystal"].keys() & donors["canary"].keys() if appearances.get(i,{}).get("flags",{}).get("flags.market")}
def item_key(i):
    return f"oteryn:item.tibia.i{i}"
print("Exact key inventory:",len(keys),"active native keys:",len(active),"shared donor XML plus pinned client market flag:",len(shared_market),"canonical:",sum(item_key(i) in keys for i in shared_market))
for label, path in (("crystal","crystal-main"),("canary","canary")):
    eligible = {i for i in shared_market if donors[label][i]["attrs"].get("imbuementslot", "").isdigit() and 1 <= int(donors[label][i]["attrs"]["imbuementslot"]) <= 3}
    donors[label+"_slots"] = {
        i: {"slot_count": int(donors[label][i]["attrs"]["imbuementslot"]),
            "families": {FAMILIES[r["family"].lower()]: r["max_tier"]
                         for r in donors[label][i]["imbuement_limits"]
                         if r["family"].lower() in FAMILIES and r["max_tier"] in TIERS}}
        for i in eligible
    }

cohort = []
for i, source in sorted(donors["crystal_slots"].items()):
    if source != donors["canary_slots"].get(i) or not source["families"]:
        continue
    row = active.get(item_key(i),{})
    state = (row.get("semantics",{}).get("imbuement") or {}).get("value") or {}
    slot = state.get("slot_count",{}).get("value")
    families = sorted({r["family"] for r in state.get("allowed_family_tiers",{}).get("value",[])})
    materializable = row.get("admission", {}).get("materializable", False)
    implemented = slot == source["slot_count"] and set(source["families"]) <= set(families) and materializable
    cohort.append({"id":i,"name":donors["crystal"][i]["name"],"donor":source, "native_slot":slot,"native_families":families,"materializable":materializable,"implemented":implemented})
print("Dual-donor exact imbuement controls:",len(cohort),"implemented:",sum(row["implemented"] for row in cohort),"candidates:",sum(not row["implemented"] for row in cohort))
(scratch/"imbue-cohort.json").write_text(json.dumps(cohort,indent=2))

runtime = read("content/cosmetics/taming-native.json")
runtime_ids = {int(r["item_key"].rsplit(".i",1)[1]) for r in runtime}
taming = {}
for name,path in (("Crystal","crystal-main/data-global"),("Canary","canary/data-otservbr-global")):
    taming[name],_ = table((scratch/path/"scripts/actions/mounts/mounts.lua").read_text(),"config")
    print(name,"taming rows:",len(taming[name]),"matched:",len(taming[name].keys() & runtime_ids))
union = taming["Canary"] | taming["Crystal"]
(scratch/"taming-cohort.json").write_text(json.dumps([{"id":i,"name":v["NAME"]} for i,v in sorted(union.items())]))
print("Taming union:",len(union),"native item IDs:",len(runtime_ids),"shared:",len(union.keys() & runtime_ids),"uncovered:",len(union.keys() - runtime_ids))
for i, source in sorted(union.items()):
    actual = [r for r in runtime if r["item_key"] == item_key(i)]
    if len(actual)!=1 or "CHANCE" not in source:
        continue
    row = actual[0]
    wanted = (source["CHANCE"],source["BREAK"]=="true",[j[1] for j in source.get("FAIL_MSG",{}).values()])
    got = (row["chance"],row["break_item"],[j["action"] for j in row["failures"]])
    if wanted != got:
        print("Taming rules differ:",i,source["NAME"],wanted,got)

forge_source = {}
for label,path in (("crystal","crystal-main"),("canary","canary")):
    root = scratch/path
    objects=engine.load_appearance_objects((root/"data/items/appearances.dat").read_bytes())
    levels,_=table((root/"data/scripts/systems/item_tiers.lua").read_text(),"itemTierClassifications")
    forge_source[label] = {i:(c,max(levels[c])) for i, row in objects.items()
                           if (c:=row["flags"].get("upgradeclassification.upgrade_classification")) in levels}

accepted_forge = owners(Path("."))
sql_rows, _, _ = policy()
sql_policy = {key:(classification, maximum) for key, _, classification, maximum, _ in sql_rows}
forge = []
for i in sorted(shared_market):
    key=item_key(i)
    flags=appearances[i]["flags"]
    if not flags.get("flags.take") or flags.get("flags.cumulative") or key not in accepted_forge:
        continue
    source=forge_source["crystal"].get(i)
    if not source or source != forge_source["canary"].get(i) or source[0] != flags.get("upgradeclassification.upgrade_classification"):
        continue
    owner=accepted_forge[key]["authoring"]["forge"]
    if source != (owner["classification"],owner["max_tier"]):
        continue
    r=active.get(key,{})
    value=r.get("semantics",{}).get("equipment",{}).get("value") or {}
    native_slots=[p["primary_slot"].get("value") for p in value.get("patterns",{}).get("value",[])]
    forge.append({"id":i, "name":donors["crystal"][i]["name"], "expected":source,
                  "native_forge":r.get("authoring",{}).get("forge"),"native_slots":native_slots,
                  "native_materializable":r.get("admission",{}).get("materializable",False),
                  "implemented":source == sql_policy.get(key)})
(scratch/"forge-cohort.json").write_text(json.dumps(forge,indent=2))
print("Dual-donor Forge plus literal owner:",len(forge),"implemented:",sum(r["implemented"] for r in forge),"candidates:",sum(not r["implemented"] for r in forge))

from lower_client_market_crystal_parity_packet import build as market_packet
market = market_packet((scratch/"crystal-main/data/items/appearances.dat").read_bytes())
index = {key for key, revision in read("tools/content-schema/native-gameplay/item-keys.json")["records"] if revision == "definition-r1"}
print("Crystal Market identity and listing:",len(market["crystal_market_ids"]),"active index:",sum(item_key(i) in index for i in market["crystal_market_ids"]))
print("House rotation targets in primary client:",[i for i in [23397,34277,37883] if i in appearances])
proposal_ids={row["source_client_id"] for row in read(scratch/"imbuement-proposals.json")["proposals"]}
print("Proposed items without either donor XML entry:",sorted(proposal_ids-donors["crystal"].keys()-donors["canary"].keys()))
timed = read("docs/agents/evidence/OTV2-20261003-timed-item-facts-v1.json")
timed_keys={row["item_key"] for row in timed["promotions"]}
physical={k for k in timed_keys if active.get(k,{}).get("admission",{}).get("materializable",False)}
print("Timed packet identities:",len(timed_keys),"native materializable:",len(physical),"without native materialization:",len(timed_keys-physical))
print("Timed packet missing materialization:",sorted(timed_keys-physical))

def active_transform(profile, kind):
    values=(profile.get("semantics",{}).get("use_transform",{}).get("value") or {})
    return next((r["target"].get("value",{}).get("key") for r in values.get("targets",[]) if r["kind"] == kind), None)
timed_equip = []
for row in timed["promotions"]:
    if row["field_path"] != "transform.equip":
        continue
    base, worn = [int(key.rsplit(".i",1)[1]) for key in (row["item_key"], row["typed_value"]["value"])]
    if base not in shared_market or not all(worn in d and str(worn)==d[base]["attrs"].get("transformequipto")
                                             and str(base)==d[worn]["attrs"].get("transformdeequipto")
                                             and d[worn]["attrs"].get("duration") not in (None,"0")
                                             for d in (donors["crystal"],donors["canary"])):
        continue
    base_row=active.get(item_key(base),{})
    worn_row=active.get(item_key(worn),{})
    timer=worn_row.get("semantics",{}).get("temporal",{}).get("value") or {}
    implemented=(active_transform(base_row,"EQUIP") == item_key(worn)
                 and active_transform(worn_row,"DEEQUIP") == item_key(base)
                 and timer.get("duration",{}).get("value",0)>0
                 and timer.get("consumption_mode",{}).get("value") == "AUTHORITATIVE_ACTIVE_TIME_BUDGET")
    timed_equip.append({"id":base,"name":donors["crystal"][base]["name"],"worn":worn,
                        "duration":donors["crystal"][worn]["attrs"]["duration"],"implemented":implemented})
print("Dual-donor timed-equip pairs:",len(timed_equip),"profile complete:",sum(r["implemented"] for r in timed_equip),"profile incomplete:",sum(not r["implemented"] for r in timed_equip))
print("Timed-equip incomplete:", [(r["id"],r["name"],r["worn"]) for r in timed_equip if not r["implemented"]])
(scratch/"timed-equip.json").write_text(json.dumps(timed_equip,indent=2))
```

Save as `/tmp/oteryn-items/adjudicate.py`.

```python
from collections import Counter
from pathlib import Path
import json
import random
import re

root=Path("/tmp/oteryn-items")
def read(filename):
    return json.loads((root/filename).read_bytes())

cohorts={
    "Forge":read("forge-cohort.json"),
    "Imbuement application":read("imbue-cohort.json"),
    "Timed equip":read("timed-equip.json"),
}
# Global Cyclopedia capture confirms that the live slot count matches the native profile.
for r in cohorts["Imbuement application"]:
    if r["id"]==44619:
        r["implemented"]=True
# This Forge cohort covers existing portable gameplay profiles. Identity-only definitions
# need independent availability/custody qualification before counting as Forge gaps.
unqualified_forge=[r for r in cohorts["Forge"] if not r["native_materializable"]]
cohorts["Forge"]=[r for r in cohorts["Forge"] if r["native_materializable"]]
rings={3049,3052,3098}
for r in cohorts["Timed equip"]:
    if r["id"] in rings:
        r["implemented"]=False
taming={12305:"tin key",12801:"golden can of oil"}
cohorts["Taming"]=[dict(r, name=taming.get(r["id"],r["name"]), implemented=r["id"] not in taming)
                   for r in read("taming-cohort.json")]
summary={}
real=[]
for name,rows in cohorts.items():
    classified=Counter()
    for r in rows:
        status=r.get("classification") or ("IMPLEMENTED" if r["implemented"] else "REAL")
        classified[status]+=1
        if status=="REAL":
            real.append((name,r["id"],r["name"]))
    summary[name]=dict(classified)
    print(name, "total",sum(classified.values()),dict(classified))
print("Forge identity-only candidates:",len(unqualified_forge))
print("REAL behaviours:",len(real),"unique item IDs:",len({r[1] for r in real}))
print("Random sample:",random.Random(20261130).sample(sorted(real),10))

line_maps={}
for label in ("crystal-main","canary"):
    lines=(root/label/"data/items/items.xml").read_text().splitlines()
    line_maps[label]={int(m.group(1)):n for n,line in enumerate(lines,1)
                      if (m:=re.search(r'^\s*<item id="(\d+)"',line))}
def lines(i):
    return "/".join(str(line_maps[k].get(i,"range")) for k in ("crystal-main","canary"))

with (root/"finding-tables.md").open("w") as f:
    f.write("### REAL — Forge\n\n")
    f.write("All rows lack the native Forge profile and consequently the corresponding durable admission. The classification and maximum tier are present in the canonical Forge owner and agree with the pinned client appearance flags and both donors' registered tier tables.\n\n")
    f.write("| Item | ID | Class / max tier | Donor XML lines (Crystal / Canary) |\n|---|---:|---:|---|\n")
    for r in cohorts["Forge"]:
        if not r["implemented"]:
            f.write(f'| {r["name"]} | {r["id"]} | {r["expected"][0]} / {r["expected"][1]} | {lines(r["id"])} |\n')
    f.write("\n### REAL — Imbuement application\n\n")
    f.write("The listed donors agree on the positive family policy. A slot-only profile yields an empty offer list. The energetic and lilypad backpacks need portable native admission as well as their shrine policy.\n\n")
    f.write("| Item | ID | Missing family or families | Donor XML lines (Crystal / Canary) |\n|---|---:|---|---|\n")
    for r in cohorts["Imbuement application"]:
        if not r["implemented"]:
            families=", ".join(r["donor"]["families"])
            f.write(f'| {r["name"]} | {r["id"]} | {families} | {lines(r["id"])} |\n')
    f.write("\n### REAL — Timed equip and expiry\n\n")
    f.write("Each base-to-worn pair is reciprocal in both donors. The current server lacks the worn policy or the equip edge needed to start the carried clock.\n\n")
    f.write("| Item | Base → worn | Missing | Base XML lines (Crystal / Canary) | Worn XML lines (Crystal / Canary) |\n|---|---|---|---|---|\n")
    for r in cohorts["Timed equip"]:
        if not r["implemented"] :
            missing=("Obsolete timed-equip refusal" if r["id"]==3052 else
                     "Missing worn profile and obsolete timed-equip refusal" if r["id"] in {3049,3098} else
                     "Base equip edge" if r["id"]==39186 else "Worn timer profile or equip edge")
            f.write(f'| {r["name"]} | {r["id"]} → {r["worn"]} | {missing} | {lines(r["id"])} | {lines(r["worn"])} |\n')
```

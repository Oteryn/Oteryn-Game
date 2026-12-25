# Boss fight rows

File: `content/quests/world-callbacks/boss-fights.json`, `{"schema":1,"callbacks":[ ... ]}`. The quests build script picks it up by itself.
No file or no row: that fight is not offered and the quest guardian stays. A present but wrong row refuses boot.
Draft rows for 32 fights, accepted by the real validator one by one and together: `$S/audit/boss-fights-rows.json`. Copy rows from it; every creature key in it exists. Texts and tiles come from the donor (Crystal `pin`, 201189f8).
Code: `crates/gameplay/quests/src/quest/world_callbacks/boss_room.rs` (format), `crates/gameplay/dispatch/src/gameplay_transport/encounter_phases/boss_room.rs` (run).
The captured lever file (`crystal-lever-candidates.json`) stays as it is: its rooms cannot give quest credit, portals or inner levers.

## Before you add a row
1. `questpc7-heart-destabilizer` answers a use at 32245,31244,14, the Anomaly lever. It must leave that tile first, or boot refuses.
2. The lever tiles of the seals, cults, Brokul and Shargon are from donor `startup/tables/item.lua` and `lever.lua`. Only the World Devourer lever 32272,31373,14 (action id 14332) is assumed: check the map.
3. `selector.appearance` is the object on our map: 8911 mostly, Brokul 2772, Shargon 2773, Azerus globe 8852.
4. Dream Scar: the donor loads another room map each weekday (`globalevents_the_dream_courts.lua`); the tiles 9192 of Maxxenius exist only on his map.
5. Frozen Horror: the dragon egg must heal from fire damage.
6. When a row for a guardian boss is in, the guardian stops by itself; the kill objective keeps giving the quest step.

## Example (seal boss, cooldown at the kill)
```json
{
 "key": "oteryn:quest-callback/boss-fight-plagirath",
 "quest": "oteryn:quest.ferumbras_ascension_quest",
 "trigger": "use",
 "selector": {
  "position": {
   "x": 33229,
   "y": 31499,
   "floor": -13
  },
  "appearance": 8911,
  "unique": null,
  "action": null
 },
 "lever": [
  8911,
  8912
 ],
 "reversible": true,
 "passages": [],
 "teleport": null,
 "storage": [],
 "minimum_level": null,
 "experience": null,
 "monk_reward": null,
 "offerings": [],
 "item_on_target": null,
 "return_on_failure": false,
 "failure_message": null,
 "requirements": null,
 "success_message": null,
 "sources": [
  "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/ferumbras_ascension/actions_plagirath.lua",
  "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/ferumbras_ascension/creaturescripts_bosses_kill.lua"
 ],
 "effects": {
  "encounter": {
   "minimum_level": 0,
   "players": [
    {
     "from": {
      "x": 33229,
      "y": 31500,
      "floor": -13
     },
     "to": {
      "x": 33173,
      "y": 31504,
      "floor": -13
     }
    },
    {
     "from": {
      "x": 33229,
      "y": 31501,
      "floor": -13
     },
     "to": {
      "x": 33173,
      "y": 31504,
      "floor": -13
     }
    },
    {
     "from": {
      "x": 33229,
      "y": 31502,
      "floor": -13
     },
     "to": {
      "x": 33173,
      "y": 31504,
      "floor": -13
     }
    },
    {
     "from": {
      "x": 33229,
      "y": 31503,
      "floor": -13
     },
     "to": {
      "x": 33173,
      "y": 31504,
      "floor": -13
     }
    },
    {
     "from": {
      "x": 33229,
      "y": 31504,
      "floor": -13
     },
     "to": {
      "x": 33173,
      "y": 31504,
      "floor": -13
     }
    }
   ],
   "monsters": [
    {
     "creature": "oteryn:creature.plagirath",
     "position": {
      "x": 33172,
      "y": 31501,
      "floor": -13
     }
    }
   ],
   "room_min": {
    "x": 33159,
    "y": 31491,
    "floor": -13
   },
   "room_max": {
    "x": 33185,
    "y": 31513,
    "floor": -13
   },
   "phase": {
    "boss_room": {
     "exit": {
      "x": 33319,
      "y": 32318,
      "floor": -13
     },
     "limit_ms": 1800000,
     "after_kill_ms": 60000,
     "cooldown_s": 158400,
     "charge": "kill",
     "fight": {
      "boss_key": "oteryn:boss.plagirath",
      "boss": "oteryn:creature.plagirath",
      "win": [
       {
        "creature": "oteryn:creature.plagirath"
       }
      ],
      "portal": {
       "at": {
        "x": 33174,
        "y": 31511,
        "floor": -13
       },
       "to": {
        "x": 33204,
        "y": 31510,
        "floor": -13
       },
       "item": 22761
      },
      "rules": [
       {
        "when": {
         "death": {
          "creature": "oteryn:creature.plagirath"
         }
        },
        "actions": [
         {
          "tell": {
           "text": "You have defeated plagirath. You can challenge this boss again in 1 days and 20 hours."
          }
         }
        ]
       }
      ]
     }
    }
   }
  }
 }
}
```

## Fields
Outer row: the usual callback. `trigger` "use", `lever` [off, on] and `reversible` true (open room: `lever` null, `reversible` false), no `storage`, `offerings`, `item_on_target`.
`effects.encounter`: `minimum_level`; `players` [{from pad, to tile}], 1..16, all or none go in; `monsters` 1..16 at the start, on distinct tiles; `room_min`/`room_max` one floor (`floor` = minus donor z); `phase.boss_room`:

| Field | Meaning |
|---|---|
| exit | tile outside the room where everybody left goes at the end |
| open | true: no pads; whoever is inside uses the object, nobody is moved, the fight always lasts `limit_ms`. Then `players` and `monsters` are empty, and cooldown, gate, annexes, rotation are not allowed |
| limit_ms, after_kill_ms | whole time (up to 1 h); time to leave after the victory |
| cooldown_s, charge | seconds; "entry" = whole team with the teleport, "kill" = everyone who damaged the boss, at its death |
| minimum_players | default 1 |
| gate | {quest, track, minimum}: every member needs this track value |
| annexes | up to 4 more rectangles [min, max], other floors allowed |
| fight | one fight; or `rotation` [{days (0 = Monday), monsters, fight}] that names all 7 days once, with empty `monsters` outside |
| fight.boss_key, boss | cooldown key `oteryn:boss.<name>`; creature shown |
| fight.win | [{creature, deaths = 1, forms = []}], all must be met; the death of any form counts |
| fight.portal | {at, to, item} opens with the victory |
| fight.native | creatures that existing server scripts bring in and that belong to the fight |
| fight.rules | up to 64 of {when, delay_ms, jitter_ms, every_ms (from 1000), times (0 = no end), only_if, actions (1..16)}. With `every_ms` and no `delay_ms` the first run is at once |

`when`: "start"; death{creature,count}; below{creature,percent} once; below_points{creature,health} once; cleared{creatures}; appears{creatures}; lost{creature,percent} each time; hurt{creature} per second; full{creature}; step{creature,item}; used{positions,item} once, after all were used.
`only_if`: alive{creature}; absent{creature}; within{creature,min,max}; deaths{creature,min,max}; health{creature,min,max} in points; on{creature,item}; near{creature,other,tiles}; behind{creature,other,points}; place{min,max}; marked{mark,on}.
Places: {"spots":[..]} all of them; {"area":{min,max}} random free tiles; {"items":{min,max,item}}; {"creature":key}; "here" (tile of the event; not after start, cleared, appears).
`actions`: spawn{creature,at,count,at_most,health,lifetime_ms}; become{from,to,health,here}; remove{creature}; heal and lower{creature,amount[lo,hi]}; match{creature,other}; mark{mark,for_ms}; guard{creature,percent}; hold{creature,still}; strike{at,radius,count,kind,amount,effect}; say{creature,text,yell}; tell{text}; effect{at,effect}; relocate{creature,to}; carry{moves[{min,max,to,item}]}; place and take{at[],item}; swap{at[],from,to,pick}. `health`: "full", "keep" (become only), "saved", {"percent":n}.

## Fights with a draft row
Donor paths are under `data-global/scripts/quests/`. "Credit" is the quest reward or step, which is a separate row of yours. Room data: no row exists on your branch edfc58af for any of these.

| Row `boss-fight-` | Group | Limit / after victory | Cooldown, written at | Credit | Donor |
|---|---|---|---|---|---|
| the-shatterer | waves/spawns, levers inside | 1200 / 120 s | 48 h, entry | no credit row | `ferumbras_ascension/actions_the_shatterer_lever.lua:1-23`; `ferumbras_ascension/actions_the_shatterer_levers.lua:1-129`; `ferumbras_ascension/creaturescripts_the_shatterer_kill.lua:85-105` |
| the-lord-of-the-lice | plain room | 1200 / 60 s | 48 h, entry | no credit row | `ferumbras_ascension/actions_rat_lever.lua:1-23`; `ferumbras_ascension/creaturescripts_bosses_kill.lua:1-150` |
| brokul | plain room | 1200 / 60 s | 20 h, entry | no credit row | `the_secret_library_quest/liquid_death/actions_brokulLever.lua:1-34` |
| tentuglys-head | waves/spawns | 1200 / 60 s | 20 h, entry | missing: mount 175, achievement | `a_pirates_tail_quest/actions_tentugly's_head.lua:1-180`; `a_pirates_tail_quest/creaturescripts_tentugly.lua:1-289` |
| ratmiral-blackwhiskers | waves/spawns | 1200 / 60 s | 20 h, entry | missing: outfits 1371/1372 | `a_pirates_tail_quest/actions_ratmiral_blackwhiskers.lua:1-87`; `a_pirates_tail_quest/creaturescripts_1st_mate_health.lua:1-53`; `a_pirates_tail_quest/creaturescripts_ratmiral_health.lua:1-64` |
| dream-scar | weekday rotation, waves/spawns | 1800 / 60 s | 20 h, entry | missing: BossCount +1 (to 5) for damagers | `the_dream_courts/actions_dreamscar_levers.lua:1-99`; `the_dream_courts/creaturescripts_izcandar.lua:1-77`; `the_dream_courts/globalevents_dream_courts.lua:60-88`; `the_dream_courts/movements_corrupted_nature.lua:1-28`; `the_dream_courts/creaturescripts_dream_courts_death.lua:80-119` |
| ravenous-hunger | phases/forms, waves/spawns | 3600 / 300 s | 20 h, entry | missing: bossesMission | `cults_of_tibia/actions_bosses_levers.lua:1-560`; `cults_of_tibia/creaturescripts_splash.lua:1-19`; `cults_of_tibia/creaturescripts_evaporate.lua:1-55`; `cults_of_tibia/creaturescripts_spawn_boss.lua:7-9` |
| the-false-god | waves/spawns | 3600 / 300 s | 20 h, entry | missing: bossesMission | `cults_of_tibia/actions_bosses_levers.lua:1-560` |
| the-souldespoiler | phases/forms, waves/spawns | 3600 / 300 s | 20 h, entry | missing: bossesMission | `cults_of_tibia/actions_bosses_levers.lua:1-560`; `cults_of_tibia/movements_geyser.lua:1-50`; `cults_of_tibia/creaturescripts_spawn_boss.lua:10-12` |
| the-voidborn | phases/forms, waves/spawns | 3600 / 300 s | 20 h, entry | missing: bossesMission | `cults_of_tibia/actions_bosses_levers.lua:1-560`; `cults_of_tibia/creaturescripts_machine.lua:1-106` |
| the-sandking | waves/spawns | 3600 / 300 s | 20 h, entry | missing: bossesMission | `cults_of_tibia/actions_bosses_levers.lua:1-560`; `cults_of_tibia/creaturescripts_sandking.lua:1-154` |
| plagirath | plain room | 1800 / 60 s | 44 h, kill | kill objective exists | `ferumbras_ascension/actions_plagirath.lua:1-57`; `ferumbras_ascension/creaturescripts_bosses_kill.lua:1-150` |
| ragiaz | plain room | 1800 / 60 s | 44 h, kill | kill objective exists | `ferumbras_ascension/actions_ragiaz.lua:1-59`; `ferumbras_ascension/creaturescripts_bosses_kill.lua:1-150` |
| mazoran | plain room | 1800 / 60 s | 44 h, kill | kill objective exists | `ferumbras_ascension/actions_mazoran.lua:1-57`; `ferumbras_ascension/creaturescripts_bosses_kill.lua:1-150` |
| razzagorn | plain room | 1800 / 60 s | 44 h, kill | kill objective exists | `ferumbras_ascension/actions_razzagorn.lua:1-50`; `ferumbras_ascension/creaturescripts_bosses_kill.lua:1-150` |
| shulgrax | plain room | 1800 / 60 s | 44 h, kill | kill objective exists | `ferumbras_ascension/actions_shulgrax.lua:1-56`; `ferumbras_ascension/creaturescripts_bosses_kill.lua:1-150` |
| tarbaz | plain room | 1800 / 60 s | 44 h, kill | kill objective exists | `ferumbras_ascension/actions_tarbaz.lua:1-49`; `ferumbras_ascension/creaturescripts_bosses_kill.lua:1-150` |
| zamulosh | waves/spawns | 1800 / 60 s | 44 h, kill | kill objective exists | `ferumbras_ascension/actions_zamulosh.lua:1-60`; `ferumbras_ascension/creaturescripts_bosses_kill.lua:1-150` |
| lady-tenebris | waves/spawns | 1800 / 300 s | 20 h, entry | kill objective exists | `forgotten_knowledge/actions_lady_tenebris.lua:1-67` |
| thorn-knight | waves/spawns | 1800 / 300 s | 20 h, entry | kill objective exists | `forgotten_knowledge/actions_the_thorn_knight.lua:1-77`; `forgotten_knowledge/creaturescripts_thorn_knight_death.lua:1-27` |
| zyrtarch | linked bosses | 1800 / 300 s | 20 h, entry | kill objective exists | `forgotten_knowledge/actions_dragonking_zyrtarch.lua:1-86`; `forgotten_knowledge/movements_dragonking_vortex.lua:1-60` |
| time-guardian | plain room | 1800 / 300 s | 20 h, entry | kill objective exists | `forgotten_knowledge/actions_the_time_guardian.lua:1-79` |
| last-lore-keeper | phases/forms, waves/spawns | 1800 / 300 s | 336 h, entry | kill objective exists | `forgotten_knowledge/actions_the_last_lore_keeper.lua:1-93`; `forgotten_knowledge/creaturescripts_bound_astral_power.lua:1-31`; `forgotten_knowledge/creaturescripts_astral_source.lua:1-31` |
| frozen-horror | phases/forms, waves/spawns | 1800 / 300 s | 20 h, entry | no credit row | `forgotten_knowledge/actions_frozen_horror.lua:1-95`; `forgotten_knowledge/creaturescripts_dragon_egg.lua:1-77`; `forgotten_knowledge/creaturescripts_melting_death.lua:1-21` |
| anomaly | waves/spawns | 1200 / 60 s | 20 h, entry | kill objective exists | `heart_of_destruction/actions_anomaly_lever.lua:1-39`; `heart_of_destruction/movements_vortex_anomaly.lua:1-23` |
| eradicator | phases/forms, waves/spawns | 1200 / 60 s | 20 h, entry | kill objective exists | `heart_of_destruction/actions_eradicator_lever.lua:1-45`; `heart_of_destruction/creaturescripts_eradicator_transform.lua:1-40` |
| rupture | waves/spawns | 1200 / 60 s | 20 h, entry | kill objective exists | `heart_of_destruction/actions_rupture_lever.lua:1-41`; `heart_of_destruction/creaturescripts_rupture_heal.lua:1-13`; `heart_of_destruction/creaturescripts_rupture_resonance.lua:1-40` |
| realityquake | phases/forms, waves/spawns | 1200 / 60 s | 20 h, entry | kill objective exists | `heart_of_destruction/actions_realityquake_lever.lua:1-42`; `heart_of_destruction/creaturescripts_foreshock_transform.lua:1-45`; `heart_of_destruction/creaturescripts_aftershock_transform.lua:1-45` |
| world-devourer | waves/spawns | 3600 / 60 s | 168 h, entry | kill objective exists | `heart_of_destruction/actions_final_lever.lua:1-487` |
| sir-baeloc-and-sir-nictros | linked bosses | 1200 / 60 s | 20 h, entry | kill objective exists | `grave_danger/actions_sir_baeloc_sir_nictros_lever.lua:1-72`; `grave_danger/creaturescripts_sirs.lua:1-57` |
| death-priest-shargon | plain room | 3600 / 300 s | 0 h, entry | missing: Mission18 | `dark_trails/actions_lever_death_priest_shargon.lua:1-82` |
| azerus | open room, phases/forms, waves/spawns | 300 / 300 s | 0 h, entry | missing: check quest step of the kill | `in_service_of_yalahar/actions_last_fight.lua:1-108` |

Not in the donor, chosen here: 300 s after the victory for Cults, Forgotten Knowledge and Shargon; Shargon exit 33583,31846,10 and his 1 h limit.

## Already there, no row needed
Krule, Osam, Azaram, Scarlett, King Zelos (phase `grave_danger`), Lloyd, heart crackler: your branch edfc58af. Outburst: its own room.

## No row possible yet
| Boss | Group | What is missing |
|---|---|---|
| Deathstrike, Gnomevil, Abyssador (Versperoth) | open start, entrance by teleporter | a door that checks the personal cooldown and closes for 30 min; parasites that break walls. `bigfoot_burden/actions_warzone1_crystal.lua`, `creaturescripts_parasite.lua`, `movements_versperoth_spawn.lua`, `movements_warzone_boss.lua`, `lib/quests/bigfoot_burden.lua` |
| Baron, Count, Duke | item on object, entrance by teleporter, 10 h at entry | same door; 30 uses of 27509 on geode 27510. `dangerous_depth/actions_using_crystals.lua`, `movements_boss_entrance.lua` |
| Count Vlarkorth | lever plus item on creature | item used on a creature as a trigger. Guardian stays |
| Source of Corruption, Corruptor of Souls | same | item 25774 on the creature |
| Ferumbras Mortal Shell | lever, forms | full fight. Guardian and linked deaths stay |
| Fury, Wrath, Scorn, Spite of the Emperor | sceptre item | `wrath_of_the_emperor/actions_mission10_a_message_of_freedom_sceptre.lua` |
| The Keeper | item on plant, 6th use | `wrath_of_the_emperor/actions_mission03_the_keeper.lua` |
| Ugly Monster | chance on damage to cobra bastion monsters | `grave_danger/cobra_bastion/creaturescripts_ugly_monster.lua` |
| Percht Queen, Last Planegazer | - | the donor has only the monster, no script and no spawn |

Held static bosses (`content/world/spawns/held-bosses.json`): Jaul, Tanjis, Obujos, Gaffir, Guard Captain Quaid, Bibby Bloodbath, Inky, Sharptooth, Energized Raging Mage, Dazed Leaf Golem and Thawing Dragon Lord are ordinary points in the donor's `monster.xml`; no arena script was found for them, only kill credit, drops or respawn helpers. They can become normal spawns (the donor checks Gaffir and Quaid every 15 minutes and puts them back, `grave_danger/globalevents_cobra_minis_*.lua`). Not settled: Zugurosh, Koshei, Snake God Essence, Flaming Orchid (they have our own encounters or quest scripts).

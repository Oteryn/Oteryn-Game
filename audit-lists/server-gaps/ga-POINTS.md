# ga: points
| Point | Verdict | Evidence / slice |
|---|---|---|
| spider_nest: portal and encounter drew different days | TRUE-DONE | P2 |
| spider_nest, chyllfroest, nomads, stampede, oriental trader, fury gates, nightmare isles: no announcement possible | TRUE-DONE (code), TRUE-CONTENT (texts) | P1 |
| chyllfroest / windward_survey / steamship: windows and values in Rust | TRUE-NOT-DONE (pure hard-code move, lowest priority) | world_contributions.rs:188,421 |
| steamship seven working days | WRONG | documented decision in contributions.rs |
| steamship Guide Luke text | TRUE-CONTENT | CONTENT |
| horse_station: a second herd at boot | TRUE-DONE | P4 |
| horse_station: taming programme (world_change_journals.rs:274, mount_taming.rs) | TRUE-NOT-DONE (lane gb/gc, item use) | |
| kingsday: personal mission missing | WRONG | Crystal storages.lua:1888 declares none |
| twisted_waters: deposits remove water; Premium gate | WRONG | Crystal fishing.lua has neither |
| twisted_waters: 1,000-catch exhaustion | WRONG | recorded assumption, docs/architecture/reviews/WORLDCHG-Q.md:391 |
| twisted_waters: Yawno / Guide replies | TRUE-CONTENT | CONTENT |
| their_masters_voice: silent gobbler, plain refusal while exhausted | TRUE-DONE (code), TRUE-CONTENT (texts) | P6 |
| their_masters_voice: `voice_eligible` without a consumer | WRONG | Crystal has only an empty hook |
| their_masters_voice: hour timer, threshold 100 | WRONG | recorded Crystal decision |
| their_masters_voice: quest end, outfit | TRUE-NOT-DONE (quest lane gb) | |
| their_masters_voice: Mad Mage four-hour spawn | TRUE-CONTENT | N has only the daily raid edron.madmage; Crystal also spawns one every four hours at one of seven places. P3 can express it, row in CONTENT |
| deeplings: definition and stage binding | TRUE-CONTENT | loader.rs:315,497 |
| nightmare_isles: completion after the keepsake | TRUE-NOT-DONE (quest lane gb) | native_kill_goals.rs:221 |
| a_piece_of_cake: Cake Conqueror and errand lines | TRUE-DONE (code), TRUE-CONTENT | P7 |
| a_piece_of_cake: World is told nothing about the event | TRUE-DONE (code), TRUE-CONTENT | P8, found by this lane |
| a_piece_of_cake: ten-minute check, hunger, bite cooldown | WRONG | Crystal: immediate phase, 90 s |
| a_piece_of_cake: stages disabled in the quest log | TRUE-NOT-DONE (quest lane gb) | |
| overhunting: NPC bindings | TRUE-NOT-DONE (NPC lane) | npc_command.rs:1187-1194 |
| bored: dialogue | TRUE-NOT-DONE (NPC lane) | |
| bored: once-only exchange | WRONG | recorded approximation |
| bored: Torn Treasures on the weighted exchange | TRUE-NOT-DONE (item lane gc) | weighted_exchange.rs:57-58 |
| bored: Someone's Bored at Giant Spider Wyda | TRUE-NOT-DONE (blocked: neither Crystal nor N spawns her) | CONTENT |
| oriental_trader: Premium gate | WRONG | Crystal yasir.lua has none |
| oriental_trader: 60 s delay at server start | WRONG | not visible to a player |
| oriental_trader: stage bindings | TRUE-CONTENT | |
| kazordoon ore wagons: rows 50245-50254 missing | ALREADY | content/quests/world-callbacks/r4_travel_objects.json |
| kazordoon ore wagons: travel into and out of House 3671 | TRUE-NOT-DONE (house lane) | a House is its own runtime scope; needs prepare_house_entry/commit_house_entry with the invitation check, and quest_callback_matches excludes House tiles |
| the_mutated_pumpkin: raid never repeats from the save | TRUE-DONE (code), TRUE-CONTENT (row) | P3 |
| the_mutated_pumpkin: corpse reward | TRUE-NOT-DONE (item use, gb/gc) | |
| the_mutated_pumpkin: portal, reward room | TRUE-CONTENT | |
| stampede, nomads mechanics | ALREADY | |
| swamp_fever: bag use | TRUE-NOT-DONE (item use, gc) | |
| ice islands: chakoya ambush on the cracks | TRUE-DONE (code), TRUE-CONTENT (rows) | P5 |
| yalahar rats | TRUE-CONTENT | same `effects.ambush` |
| order_of_the_lion: squads, jail, ledger | TRUE-NOT-DONE (quest lane gb) | hero_of_bounac.rs:62-75; squads may reuse `effects.ambush` |
| world passages, Oramond elevator | TRUE-NOT-DONE (quest lane gb) | |
| frosty_percht_sleighs: dates and season rule in Rust (world_event.rs:106-109,156) | TRUE-NOT-DONE (pure hard-code move, lowest priority) | mechanics ALREADY |

## Batch 1 (S/gaps/server-gaps-1.md, base 651e36bea9)

| Point | Verdict | Evidence / slice |
|---|---|---|
| 1 Demon Oak first entry | TRUE-DONE (P11) + content + patch request | phase.rs `disjoint`; `retain_pending_step`. Needs effects.rs ~2126 to allow `carried_inputs` on `StepIn`, then row `enter-first`. Not done: Crystal removes the icon from a returning player who still carries one |
| 11 Demon Oak voices and cries | TRUE-DONE (P12) + content | wave.rs `Wave.cries`, `Wave.lure` |
| 14 Cave Spider removal | TRUE-CONTENT | movement-cave_spider_room.lua:16,57; encounter `return_after_ms`/`return_position` exist |
| 16 Dark Cathedral | TRUE-CONTENT | dark_cathedral_teleports.lua:1-54; rows as Ape City. The entry teleport is unconditional today |
| 16 Ajax hour | WRONG against Crystal | ajax.lua:57-62 leaves the timer unchanged; only Fandom claims a restart |
| 18 announcements | ALREADY (code, first packet P1); texts are content | `warpath`, `spirit_grounds` keys |
| 18 achievement 297 | TRUE-DONE (P14, migration 5306) + content row | account_achievement.rs `Listed` |
| 18 two-minute exit | TRUE-NOT-DONE | no Crystal or Canary script; Fandom answered 403, trigger and target not certain |
| 19 power switch | TRUE-DONE (P13) + content flag | actions_power_switch.lua:9-14 |
| 19 daily reset | ALREADY | reset epoch rebuilds the map projection |
| 19 two rings | TRUE-NOT-DONE | only Fandom; Crystal moves one ring |
| 19 burn lever turning always | TRUE-NOT-DONE | actions_power_burn.lua:9-15; our row is durable, `idle_turn` is refused there |
| 20 winter event | TRUE-NOT-DONE, all parts | no script in either donor; only item names exist |
| 23 variant-recipes.json | TRUE-NOT-DONE | the move needs the content lane, see CONTENT |
| 24 Premium text | TRUE-DONE (P15) | rotating_passage.rs `premium_message` |
| 24 key names | WRONG | recipe key, layer and draw-purpose names are stored or seed the day; not facts |

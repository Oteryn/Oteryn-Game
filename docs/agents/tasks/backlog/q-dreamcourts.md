# BL-q-dreamcourts — The Dream Courts

Crystal `201189f871d23597b82caf88fd611454a2ddefb8`, relative to `data-global/scripts/quests/the_dream_courts/`.
Canary `47dfd51f45280a59a1d3e50ba7edd573d7234446`, relative to `data-otservbr-global/scripts/quests/the_dream_courts_quest/`.
Both are OTS_HYPOTHESIS_ONLY. Retain the Global comparisons in [QCX](../QCX-the-dream-courts.md).

Local paths start at `content/quests/`. W means `world-callbacks/dream-courts.json` and E means `world-callbacks/dream-courts-encounters.json`.
Missing means no executable row. A claim or declared track alone does not implement a step.

| Crystal script | Behaviour | Ours | Remaining need or evidence |
| --- | --- | --- | --- |
| `actions_acid_fishing_rod.lua:1-32` | Fish the acid lake for K'muuh and count it once. | partly W:2662 | 31 shoreline targets share the lake flag. Full rectangle needs ranged item targeting beyond the native one-tile reach. |
| `actions_book_on_table.lua:1-31` | Read the table book after four words and return after the chants. | partly W:7881 | First reading advances Haunted House. Re-entry needs a Faceless death timestamp and a 20-hour check on the same book. |
| `actions_charged_compass.lua:1-39` | Discharge the violet compass at Port Hope and count the ward. | partly W:8350 | Stage three, compass exchange and count are bound. Needs the temporary lit appearance and a consistent reset ID. Crystal writes 29335 but resets 33828 at lines 29–31. |
| `actions_colourful_mushroom.lua:1-13` | Eat the collected mushroom and count a key. | have npc-callbacks/r4_dream_courts.json:6 and W:702 | Selected consumption requires the existing pickup receipt. The separate mushroom stage advances to two and the key count increases once. |
| `actions_container_rewards.lua:1-153` | Collect the bucket, court prize, rod, three words and seven puzzle supplies. | have W:5,48,702,745,1500,7581 | All 14 selectors, shared court claim, distinct word flags and fourth-word award. Canary startup/tables/item.lua:2902-2957 confirms the objects. |
| `actions_door_invisible.lua:1-29` | Reveal with a lit lantern then cross from either side. | partly W:4556 | All six lantern checks share one unlock. Subsequent crossing needs player-relative X displacement by three tiles. |
| `actions_dream_talisman.lua:1-96` | Charge six wards plus the Cathedral ward after Faceless and count each once. | partly W:7965,8019 | All seven placements count once, with Cathedral stage five required. Need 30-second lit forms. Vanys issues the tool and reads the count in npc-callbacks/quest-handoffs.json:56,109. |
| `actions_dreamcatcher_curse.lua:1-78` | Take a mask and transfer another player's curse. | partly E:391 | Phase uses a retained pole. Physical mask creation, pickup and consumption need shared object custody. |
| `actions_dreamscar_levers.lua:1-99` | Select the weekday boss and adds for the five-player lever. | missing | Needs scheduled encounter selection and boss-specific shared counter resets. |
| `actions_golden_axe.lua:1-91` | Mine three crystal colours using the axe. | partly W:4877 | Twelve nodes use a reusable axe and a 1-in-10 draw. A successful roll starts a personal 30-second clock. Shared node rearming needs channel state. |
| `actions_golden_idol.lua:1-65` | Place idols at four altars and unlock Temple on the fourth. | partly W:1543 | Four altars consume idols, count to four and check the other passages. Personal 60-second clocks need shared placement 29300 to also block other players. |
| `actions_key_check.lua:1-40` | Spend two keys at either pillar and touch the onyx to restore Tomb. | partly W:6480,5920 | Both pillars spend two keys. Onyx restores Tomb and checks the other passages. Needs key 29351 in the native provider and the sarcophagus producer. |
| `actions_magical_paint.lua:1-45` | Mix dust with juice, add an egg, paint the picture, inspect and travel. | partly carried-recipes.json:77,92 and W:6141 | Ordered mixes, painting, inspection and both travel directions are authored. Native profiles for 30006 and 29994 are absent. |
| `actions_old_lock.lua:1-32` | Fit the old lock at six keys and finish the sequence. | have W:5865 | Six keys become seven, the questline advances and Keeper of the 7 Keys is granted. |
| `actions_portal_nightmare_beast.lua:1-28` | Check level and five boss victories on the final portal. | have W:5818 | Level 250 and at least five victories gate passage. The separate retry timer is listed under movements_access_teleports. |
| `actions_quest_doors.lua:1-151` | Gate sixteen doors by stage, including reversed Temple, Medusa, lock and toggle. | partly W:828,1299,5865 | Thirteen gated transfers include reversed Temple access. Medusa credits one key. Need transient open forms, side-relative Medusa and lock travel, and the final toggle. At (31983,32000,14) the map has 30041, outside the 30033/30035 pair. |
| `actions_rosebush_use.lua:1-34` | Plant the rosebush once and count a key. | have W:6590 | Reusable rosebush on soil sets stage two and adds one key. |
| `actions_sacrophagus_use.lua:1-79` | Search sarcophagi for a decaying key or spawn a Mummy. | missing | Needs random item versus spawn and a shared reuse timer. |
| `actions_sequence_books.lua:1-67` | Read four books in order, reset on error and enter the arena approach. | have W:159 | Disjoint stages reset on incorrect order. The fourth chant advances both the dialogue and Faceless settlement tracks, resets the sequence and teleports. |
| `actions_sequence_skulls.lua:1-63` | Place three skulls in order while carrying the Anatomy Book. | have W:7624 | All three selected skull debits require book ownership. Only the third increments the key count. |
| `actions_strange_bucket.lua:1-79` | Fill the bucket in stages and apply the disguise to self. | missing | Needs randomized egg use, item decay and timed outfit application. |
| `actions_sun_fruit.lua:1-30` | Harvest sun fruit and regrow the bush. | partly W:7787 | Both bushes yield two per hour per character. Shared regrowth needs 29970. QCX line 18 records two versus the donor draw of two through four. |
| `creaturescripts_dream_courts_death.lua:1-119` | Credit damaging players, start timers, award outfit, replace plants and count summons. | partly native-death-bindings/r4_dream_courts.json:9, native-death-bindings/dream-courts.json:1 and kill-counters/r4_native.json:214,228 | Dream Scar counts damage credit for seven forms. Need death timestamps, the outfit on damaging-player credit, shared Alptramun summon tiers and Plant Attendant respawn. |
| `creaturescripts_faceless_bane.lua:1-65` | Reset Faceless at low health, summon spectres and intercept boss damage. | partly E:198 | Needs three summons per reset and elemental healing hooks for the other bosses. |
| `creaturescripts_izcandar.lua:1-77` | Switch Izcandar forms according to room side. | missing | Needs delayed monster replacement carrying current health. |
| `creaturescripts_nightmare_curse.lua:1-68` | Progress from Spectre to Phantasm and eject the cursed player. | partly E:391 | Timed ejection exists. Needs outfit conditions and repeated sleep cues. |
| `globalevents_dream_courts.lua:1-88` | Pulse Temple earth traps and Maxxenius energy tiles. | missing | Needs periodic, occupant-specific damage based on health or monster identity. |
| `globalevents_the_dream_courts.lua:1-27` | Load the daily arena overlay at startup. | missing | Needs scheduled map overlays. Resolve weekday versus server-save rotation first. |
| `movements_access_teleports.lua:1-120` | Gate nexus, rubble and both boss portals. | partly W:5688,5732,5776,5818 | Nexus and rubble use stage two. The final portal checks level and kills. Need both 20-hour retry clocks and weekday boss selection at the Dream Scar entrance. |
| `movements_corrupted_nature.lua:1-28` | Transform attendants and heal Plagueroot on corrupted terrain. | missing | Needs monster-specific step replacement and random healing. |
| `movements_courts_entrance.lua:1-153` | Route Court, Labyrinth, garden and Dream Scar portals. | have W:6643,6974,7457 | All twenty transfers are bound. Garden uses the planting stage and shared two-minute character clock from the recorded Global comparison. |
| `movements_cracked_tile.lua:1-19` | Damage players stepping on cracked tiles. | missing | Needs random max-health-relative death damage on AID 23106. |
| `movements_faceless_tiles.lua:1-51` | Count tile presses, rearm tiles and expose Faceless. | have E:127 | Existing timed vulnerability circuit. |
| `movements_slime_looktype.lua:1-28` | Cross the slime barrier and restore Cellar. | missing | Needs simultaneous outfit and bucket checks, disguise removal and conditional nexus advancement. |
| `movements_spider_summon.lua:1-31` | Spawn Lucifuga Aranea when carrying bait. | missing | Needs a shared random rearm interval on the spawn tile. |

## Decisions and limits

- Each W locator starts a group of related callbacks. Checked the native position, top-level ordinal and appearance against the decoded B3 placement stack and checked every landing cell. The table book is the retained 29954 at (33619,32518,15). The reverse painting pair faces the donor landing at (32114,32014,13).
- The portal and death rules share a separate Dream Scar quest key, following the existing supplies convention. The generated parent death binding already owns the main quest and the loader refuses a second document for it (`crates/gameplay/quests/src/quest/source_deaths.rs:361-380`). Crystal counts wins, including repeats, through a pre-kill value of five. It does not track five distinct species.
- The mushroom's carried-use registration uses Vanys as the quest contact and the item name as feedback. There are no speech keywords. QCX line 18 supplies the garden gate, two-minute delay and Medusa tool requirement where the Lua is permissive. The rosebush and ointment are not debited without a donor debit.
- The world resolves temporary forms from its palette or registered movement definitions (`crates/gameplay/world/src/map/facts/quest_callbacks.rs:3026-3055`, `assembly.rs:66-150` in the same directory). Missing appearances include 29300, 29335, 29337, 29970 and door forms 1661, 1699, 5123, 5132, 5288, 20451, 30046 and 30048. Gated doors transfer to the source square without a shared transform.
- Full lake expansion exceeded the 2560 runtime callback limit (`crates/gameplay/quests/src/quest/world_callbacks.rs`, MAX_RUNTIME_CALLBACKS). A ranged rectangle selector would avoid one binding per water tile. The current targets border ground 15040. Other lanes share the registry limit.

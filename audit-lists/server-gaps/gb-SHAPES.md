# New fields of lane gb

Every field is optional and absent by default, so today's content loads as before and no hash of a definition changes.

| Slice | Where | Field | Type and limits | Example |
|---|---|---|---|---|
| 1 | NPC offer rows (dispatch-core npc_command/reward_callbacks.rs) | `requires_actor_conditions` | list of the condition names of reward rows | `"requires_actor_conditions": ["poison"]` |
| 1 | same | `reply_count` | `{track, target?}`; `$count` and `$missing` in the reply | `"reply_count": {"track": "...", "target": 5}` |
| 1 | same | `reply_remaining` | `{track, seconds}`; `$remaining` in the reply | `"reply_remaining": {"track": "...", "seconds": 72000}` |
| 1 | greeting rows | several rows for one word, if their stages do not overlap | | markwin.lua:52-80 |
| 2 | reward rows with `carried_item` | `reply`, `magic_effects`, `failure_reply` are shown | not new, now used | actions_documents.lua |
| 2 | `content/services/trade/exchanges.json`, a recipe | `missing` | text | `"missing": "You don't have these items."` (uzgod.lua:71-73) |
| 2 | `greeting_encounter` | up to 9 creatures (was 8) | | markwin.lua |
| 3 | quest script | `on.reward` also for NPC talk and carried items | reward row key | `{"on": {"reward": "oteryn:quest-reward/..."}}` |
| 3 | quest script check | `zone_locked` | `{}` | `{"check": {"zone_locked": {}}, "not": true}` (the_queen_of_the_banshees.lua:137) |
| 4 | quest script check | `premium` | `{}`; not with worn, credited, missed, exchanged, banked | `{"check": {"premium": {}}, "message": "You need a premium account."}` |
| 4 | quest script check | `vocation` | `{any_of: [...]}`: none, druid, elder_druid, sorcerer, master_sorcerer, knight, elite_knight, paladin, royal_paladin, monk, exalted_monk | `{"check": {"vocation": {"any_of": ["paladin", "royal_paladin"]}}}` |
| 4 | actor conditions | `poison` | next to the names known today | cobra.lua:48 |
| 5 | quest script `on.tool` | `fluid` | 1 to 20, the item must hold it | `{"items": ["oteryn:item.tibia.i2874"], "targets": [1], "fluid": 5}` (fluids.lua:156; take the content number of blood) |
| 5 | quest callback | `offerings` together with `item_reward` | only a row that pays once | actions_brain.lua:3-11 |
| 6 | quest script | `on.banked` | `{npc, balance: "raised" or "lowered"}` | `{"on": {"banked": {"npc": "oteryn:npc.adrian", "balance": "raised"}}}` (adrian.lua:64-90) |
| 7 | reward row with `carried_item` and `carried_target` | `give` may be null | at least one storage that is not `preserve`; needs migration 5307 | actions_Ointment.lua:3-22 |

# Batch 1
| Slice | Where | New | Rule | Example |
|---|---|---|---|---|
| 9 | npc_rules guard `equipped` | `slot`: `armor`, `legs`, `feet` | next to `head`, `necklace`; also in the rules of an NPC that gives or takes items | `{"kind":"equipped","slot":"armor","item":"oteryn:item.tibia.i3562"}` (santiago.lua:145) |
| 8 + patch 10 | authored binding `task_board_use` | `"programme": {"purchase": {"offer": N}}` | N is a mount or outfit offer of the shop; `completes` allowed; an offer already owned counts | three purchases of Feral Trappers |

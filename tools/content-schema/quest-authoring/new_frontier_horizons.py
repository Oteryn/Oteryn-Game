"""The New Frontier Mission 9 and 10 NPC writers widen observed track bounds.

The definition's source progress lists only the action and creature-event writes: the
questline ends at 27 (action_outfit.lua) and the magic carpet door is only compared. The
pinned donor NPCs write the remaining values, which the authored binding
(content/quests/authored-bindings/the-new-frontier.json) executes:
opentibiabr/canary@47dfd51f45280a59a1d3e50ba7edd573d7234446
data-otservbr-global/npc/chrak.lua:79 (questline 27 -> 28) and
data-otservbr-global/npc/ongulf.lua:247-249 (questline 28 -> 29, MagicCarpetDoor 1);
zimbadev/crystalserver@201189f871d23597b82caf88fd611454a2ddefb8 data-global/npc/chrak.lua:77
and data-global/npc/ongulf.lua:245-247 write the same values.
Crystal at the same commit, data-global/npc/chrak.lua:82-87, grants ArenaDoor 1
when the player accepts the battle at questline 24.
"""

QUEST = 'oteryn:quest.the_new_frontier_quest'
PREFIX = 'oteryn:quest-progress/quest/u8_54/the_new_frontier/'
# (track suffix, observed maximum, donor maximum)
RAISED = (
    ('mission09/arena_door', 0, 1),
    ('mission10/magic_carpet_door', 0, 1),
    ('questline', 27, 29),
)


def raise_bounds(quests):
    owners = [q for q in quests if q['quest'] == QUEST]
    if len(owners) != 1:
        raise ValueError('NEW_FRONTIER_HORIZONS_QUEST_OWNER')
    for suffix, observed, donor in RAISED:
        tracks = [t for t in owners[0]['tracks'] if t['key'] == PREFIX + suffix]
        if len(tracks) != 1:
            raise ValueError('NEW_FRONTIER_HORIZONS_TRACK:' + suffix)
        track = tracks[0]
        if (track['initial'], track['min'], track['max'], track['bounds_basis']) != (
                0, 0, observed, 'observed_values'):
            raise ValueError('NEW_FRONTIER_HORIZONS_OBSERVED_BOUNDS_CHANGED:' + suffix)
        track['max'] = donor
        track['bounds_basis'] = 'observed_values_and_donor_npc_writes'

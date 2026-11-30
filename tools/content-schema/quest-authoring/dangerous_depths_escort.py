"""Lower Crystal's startup ground selectors and Dangerous Depths escort rules."""
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
REV = '201189f871d23597b82caf88fd611454a2ddefb8'
QUEST = 'oteryn:quest.dangerous_depths_quest'
PREFIX = 'oteryn:quest-progress/quest/u11_50/dangerous_depths/gnomes/'
TRANSITION = 'oteryn:quest-transition/quest/u11_50/dangerous_depths/gnomes/'

# Crystal startup/tables/item.lua:3527-3551 sets the action on each tile's ground.
START = ((33983, 32206), (33983, 32207), (33983, 32208), (33983, 32209),
         (33990, 32195), (33991, 32195), (33992, 32195))
FINISH = tuple((33863, y) for y in range(32175, 32183))


def position(x, y):
    return dict(x=x, y=y, floor=-14)


def write(path, data):
    (ROOT / path).write_text(json.dumps(data, indent=2) + '\n')


def main():
    script = f'crystal:{REV}:data-global/scripts/quests/dangerous_depth/'
    assignments = f'crystal:{REV}:data-global/startup/tables/item.lua'
    write('content/quests/world-callbacks/dangerous-depths-start.json', dict(
        schema=1, callbacks=[
            dict(key=f'oteryn:quest-callback/dangerous-depths/ordnance-{x}-{y}',
                 quest=QUEST, trigger='step_in',
                 selector=dict(position=position(x, y), ordinal=0, appearance=15047),
                 lever=None, reversible=False, passages=[], teleport=None, offerings=[],
                 item_on_target=None, return_on_failure=False, failure_message=None,
                 requires_world_admission=True,
                 storage=[dict(track=PREFIX+'ordnance', minimum=1, maximum=1, set=2)],
                 success_message='You started an escort, get everyone to safety!',
                 sources=[assignments+':3527-3538', script+'movements_gnome_ordnance.lua:3-16'])
            for x, y in START]))
    write('content/quests/world-callbacks/dangerous-depths-escort.json', dict(
        schema=1, escorts=[
            dict(creature='oteryn:creature.'+creature, action=57242, appearance=15047,
                 positions=[position(x, y) for x, y in FINISH],
                 transition=TRANSITION+counter+'/movement_1',
                 stage_track=PREFIX+'ordnance', stage=2, radius=5, effect=3,
                 notice='Your escort has end.',
                 sources=[assignments+':3539-3551', script+'movements_gnomes_ordnance_end.lua:3-65'])
            for creature, counter in (('gnome_pack_crawler', 'crawlers_count'),
                                      ('lost_gnome', 'gnomes_count'))]))


if __name__ == '__main__':
    main()

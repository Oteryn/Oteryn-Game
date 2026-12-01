"""Generate the probing tool bindings from the pinned Crystal survey rules."""
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
QUEST = 'oteryn:quest.oramond_quest'
MISSION = 'oteryn:quest-progress/quest/u10_50/oramond_quest/probing/mission'
TARGET = 'oteryn:quest-progress/oramond/survey-target'
SOURCE = ('crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/'
          'scripts/quests/oramond/probing/actions_mono_detector_strange_probing_device.lua')


def area(x1, y1, x2, y2, floor):
    return dict(min=dict(x=x1, y=y1, floor=floor), max=dict(x=x2, y=y2, floor=floor))


def callback(role, item, line):
    return dict(
        key=f'oteryn:quest-callback/oramond/survey-{role}', quest=QUEST, trigger='use',
        selector=dict(position=None, unique=None, action=None, appearance=item),
        lever=None, reversible=False, requires_world_admission=True, passages=[], teleport=None,
        storage=[
            dict(track=MISSION, minimum=1, maximum=1, set=2 if role == 'probe' else 1),
            dict(track=TARGET, minimum=0, maximum=1 << 36, set=0),
        ],
        track_initials={TARGET: 0},
        effects=dict(survey=dict(
            role=role, item=f'oteryn:item.tibia.i{item}', target_track=TARGET, radius=15,
            areas=[area(33612, 31867, 33679, 31983, -10), area(33607, 31905, 33664, 31953, -11)],
        )),
        offerings=[], return_on_failure=False, failure_message=None,
        sources=[f'{SOURCE}:{line}'],
    )


if __name__ == '__main__':
    path = ROOT / 'content/quests/world-callbacks/oramond-survey.json'
    document = dict(schema=1, callbacks=[callback('detector', 21192, 37), callback('probe', 21208, 77)])
    path.write_text(json.dumps(document, indent=2) + '\n')

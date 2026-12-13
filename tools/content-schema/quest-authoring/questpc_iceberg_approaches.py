"""Bind the retained iceberg surveys and the timed raid route."""
QUEST = 'oteryn:quest.authored.chakoya_iceberg_mini_world_change'
REFERENCE = 'iceberg-approach:port-hope'
ADAPTATION = ('Make the iceberg route a fixed personal expedition rather than '
              'dependent on a mini-world spawn.')


def resolve(root, quest, stage, reference, *, definition):
    recipe = definition.get('recipe', {})
    first = recipe.get('stages', [{}])[0]
    if ((quest, stage, reference) != (QUEST, 's1', REFERENCE)
            or definition['identity']['key'] != QUEST
            or recipe.get('repeat', {}).get('kind') != 'once'
            or ADAPTATION not in recipe.get('adaptations', [])
            or (first.get('key'), first.get('kind'), first.get('count'), first.get('objective'))
            != ('s1', 'explore', 1, 'Reach the iceberg north of Port Hope')):
        raise ValueError('Not the chosen personal iceberg expedition')
    source = 'https://tibia.fandom.com/index.php?curid=76213&oldid=887139'
    if not any(r.get('url') == source and r.get('content_sha256') ==
               '002b68c1746f89bbb19af0d2be47bc61ab81022b65f1941c5615d95c4cb070a5'
               for r in recipe.get('source_refs', [])):
        raise ValueError('Pinned personal iceberg source changed')
    from questpc_area_approaches import resolve as area_approach
    result = area_approach(root, 'area-approach:oteryn:area.hunting_place.chakoya_iceberg')
    from questpc_native_anchors import NativeAnchors
    # The Area marker retains the ice-and-snow edge, not an arbitrary coast tile.
    NativeAnchors(root).require(dict(x=32623, y=32584, floor=-7), [799, 7152])
    return result[0], result[1], [*result[2], source]


RAID = 'raid:porthope.chakoya_iceberg'
TRACK = 'oteryn:quest-progress/authored/chakoya_iceberg_mini_world_change/'
PREFIX = 'oteryn:quest-callback/q115/chakoya-iceberg/'
SOURCES = ['https://www.tibiawiki.com.br/index.php?curid=36564&oldid=442219',
           'https://tibia.fandom.com/index.php?curid=76213&oldid=887139',
           'content/world/placements/region-z06-x127-y127.b3',
           'content/world/placements/region-z07-x127-y127.b3']


def route(root):
    import hashlib
    import json
    from questpc_native_anchors import NativeAnchors
    native = NativeAnchors(root)
    shard = root / 'content/quests/definitions/quests-00200-00299.json'
    [recipe] = [row['definition']['recipe'] for row in json.loads(shard.read_bytes())['records']
                if row['definition']['identity']['key'] == QUEST]
    sources = [*SOURCES, 'canonical:' + shard.relative_to(root).as_posix()
               + ':sha256:' + hashlib.sha256(shard.read_bytes()).hexdigest()]
    stages = recipe['stages']
    if [(s['key'], s['kind'], s['count']) for s in stages] != [
            ('s1', 'explore', 1), ('s2', 'kill', 3), ('s3', 'explore', 1), ('s4', 'complete', 1)]:
        raise ValueError('The iceberg patrol stage graph changed')
    [reward] = recipe['reward_intents']
    if reward['kind'] != 'experience':
        raise ValueError('The iceberg patrol reward changed')

    def checked(x, y, floor, ground):
        at = dict(x=x, y=y, floor=floor)
        native.validate(at, ground)
        return at, ground

    # Exact clear placements beside the existing coastal survey and northern alcove.
    entrance = checked(32621, 32586, -7, 6585)
    landing = checked(32620, 32556, -6, 799)
    coast = checked(32622, 32586, -7, 6582)

    def callback(key, tile, *, teleport=None, storage=(), **options):
        at, appearance = tile
        return dict(key=PREFIX + key, quest=QUEST, trigger='step_in',
                    selector=dict(position=at, unique=None, action=None, appearance=appearance,
                                  native=dict(position=at, ordinal=0, appearance=appearance)),
                    lever=None, reversible=False, passages=[], teleport=teleport,
                    storage=list(storage), offerings=[], return_on_failure=teleport is not None,
                    failure_message=None, sources=sources, **options)

    def state(suffix, minimum, maximum, value, **options):
        return dict(track=TRACK + suffix, minimum=minimum, maximum=maximum, set=value, **options)

    def guarded(key, tile, storage, **options):
        return callback(key, tile, storage=storage, requires_world_admission=True,
                        admission={'premium': recipe['requirements']['premium']}, **options)

    return [
        guarded('s2/crossing', entrance, [state('s1', 1, 1, 1, preserve=True),
                                       state('raid-admitted', 0, 1, 1)],
                teleport=landing[0], world_change=RAID, track_initials={TRACK + 'raid-admitted': 0}),
        callback('s4/return', landing, teleport=coast[0]),
        guarded('s4/record-patrol', coast,
                [state('s3', 1, 1, 1, preserve=True), state('s4', 0, 0, 1)],
                completes=True, experience=reward['count'], track_initials={TRACK + 's4': 0}),
    ]


def death_objectives(root):
    import json
    catalogue = json.loads((root / 'content/encounters/raids/catalogue.json').read_bytes())
    raid = next(row for row in catalogue['records'] if row['key'] == RAID and row['active'])
    [variant] = raid['variants']
    creatures = sorted({entry['creature'] for wave in variant['waves'] for entry in wave['entries']})
    return dict(schema=1, sources=[*SOURCES, 'content/encounters/raids/catalogue.json'],
                objectives=[dict(transition='oteryn:quest-transition/native-kills/chakoya-iceberg/'
                                            + creature.split('.')[-1],
                                 creature=creature, quest=QUEST, track=TRACK + 's2',
                                 gate=TRACK + 'raid-admitted', maximum=3, world_change=RAID)
                            for creature in creatures])

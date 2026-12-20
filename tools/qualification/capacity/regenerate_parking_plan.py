"""Regenerate the exact pinned static lane plan, not a runtime traversal witness."""
import argparse
from hashlib import sha256
import json
from pathlib import Path
import re
import subprocess
import sys
import types

GAME = 'ca4a171c35e4e3715a3048a95e7ea4a5ac605b92'
WORLD = '400534beb7fde4cf8ae9593ed2a5e90c4909fc2d701a226247ccbdae623dbf3e'
EXPECTED = '3db623fb5a7fb6bb260f21786e3ce19c8dbb0d035db2695fdef7701ef5ecf4f2'
CODEC = '1a917bf5ff5fbc793582feb7f4709508c5b9be8d'
BLOBS = ('0fca16207199973dfb2650bd973e4172c067d887', 'c4beb97150f40e34d6f4b440c7b5a6c43db1c85b')
REGIONS = json.loads('[{"items":92007,"path":"content/world/placements/region-z07-x127-y126.b3","sha256":"32f787d0400a876b3382cee79a19901c4193f65df19037657aaa385f34df3af3","tiles":65536},{"items":84113,"path":"content/world/placements/region-z07-x127-y127.b3","sha256":"3064d09e9a97fff6c4f01ea6277b48f75ef3778de12422877b2fa45b160e035b","tiles":65536}]')
GROUND = {3,94,212,275,506,3289,3292,3298,3299,3300,3302,3303,3304,3409,3410,3411,3412,3413,3414,3415,3416,3417,3418,3419,3420,3421,3422,3423,3424,3449,3453,3454,3455,3456,3457,3458,3459,3461,3462,3478,3708,7116,7117,7118,7119,7120,7121,7122,7123,7193,7195,11471,11472,11473}
OVERLAY = {148,151,152,153,154,155,156,157,158,159,211,404,3135,3136,3425,3426,3427,3428,3429,3430,3431,3432,3433,3434,3435,3436,3438,3439,3441,3442,3443,3444,3447,3451,3452,3464,3467,3475,3497,3498,3499,3500,3501,3502,3542,3543,3544,3545,3546,3547,3548,3549,3550,3551,3552,3553,3632,4277,4279,4283,4284,4324,4325,4727,4728,4807,4808,4809,4810,4811,4812,4813,4814,4815,4816,4819,5443,5444,5446,5448,5449,5450,5451,5452,6639,6641,6642,6703,6704,7129,7130,7132,7134,7135,7136,7137,7138,7140,8773,8775,8776,9335,9352,10154,10155,10156,10157,10160,10161,10162,10163,10164,10165,10166,11537,11965,12668,12669,12675,12676,12936,13371,13372,13373,13379,13380,13381,16040,16043}
DIR = ((0, -1, 'N'), (1, 0, 'E'), (0, 1, 'S'), (-1, 0, 'W'))
OPPOSITE = dict(zip('NESW', 'SWNE'))

def require(ok, label):
    if not ok: raise ValueError(label)

def neighbors(tile):
    x, y = tile
    return [((x+dx,y+dy), c) for dx,dy,c in DIR]

def plan(cells, start):
    occupied = set()
    rows = []
    for _ in range(250):
        queue, prev, dist = [start], {start: None}, {start: 0}
        for p in queue:
            for n,c in neighbors(p):
                if n in cells and n not in occupied and n not in prev:
                    prev[n], dist[n] = (p,c), dist[p]+1
                    queue.append(n)
        found = None
        for p in reversed(queue):
            if not cells[p] or dist[p] < 12:
                continue
            for n,c in neighbors(p):
                if n in prev and cells[n] and dist[n] >= 12:
                    found = (n,p,OPPOSITE[c]) if prev[p][0] == n else (p,n,c)
                    break
            if found:
                break
        require(found, 'insufficient reachable candidates')
        a,b,step = found
        moves, p = [], a
        while prev[p]:
            require(p != b, 'route crosses own alternate')
            p,c = prev[p]
            moves.append(c)
        occupied.update((a,b))
        rows.append(dict(a=a,b=b,approach=''.join(reversed(moves)),step=step))
    return rows

def produce(src, candidate):
    def git(repo,*args):
        return subprocess.check_output(['git', '-C',str(repo),*args])
    def blob(repo, oid):
        value = git(repo, 'cat-file', 'blob', oid)
        import hashlib
        require(hashlib.sha1(b'blob '+str(len(value)).encode()+b'\x00'+value).hexdigest()==oid,
                'wrong Git object')
        return value
    require(git(src,'rev-parse',GAME+'^{commit}').decode().strip() == GAME, 'wrong Game source')
    pin = git(src,'show',GAME+':content/world/pins/oteryn.json')
    require(WORLD.encode() in pin, 'wrong world source pin')
    r = git(candidate,'show','acb09df7e6d3034add3df26df2cd759247f96161:tools/dev-client/examples/capacity_driver.rs').decode()
    def positions(s):
        return [(int(x),int(y)) for x,y in re.findall(r'ActorPosition\s*\{\s*x:\s*(\d+),\s*y:\s*(\d+),\s*floor:\s*7\s*\}', s)]
    spawn = positions(r.split('const NEWHAVEN_SPAWN:',1)[1].split(';',1)[0])[0]
    entry_src = r.split('const NEWHAVEN_ENTRY:',1)[1].split('fn ',1)[0]
    a = positions(entry_src)
    require(len(a)==5 and list(re.findall(r'StepDirection::(East|South)',entry_src))==['East','East','East','South','East'], 'wrong historical entry')
    portal=(a[-2][0]+1,a[-2][1])
    start=a[-1]
    codec = types.ModuleType('world_region_codec')
    exec(compile(blob(src, CODEC), 'world_region_codec.py', 'exec'), codec.__dict__)
    cells={}
    for i,reg in enumerate(REGIONS):
        oid=git(src,'rev-parse',GAME+':'+reg['path']).decode().strip()
        require(oid == BLOBS[i], 'wrong region Git object')
        raw=blob(src,oid)
        require(sha256(raw).hexdigest()==reg['sha256'], 'wrong region digest')
        z,rx,ry,sectors=codec.decode_region(raw)
        require((z,rx,ry)==(7,127,126+i), 'wrong region identity')
        tiles=[t for _,ts in sectors for t in ts]
        require(len(tiles)==reg['tiles'] and sum(len(t[-1]) for t in tiles)==reg['items'],'wrong region counts')
        for x,y,flags,house,zones,items in tiles:
            if not (spawn[0]-22 <= x <= spawn[0]+100 and spawn[1]-108 <= y <= spawn[1]+9):
                continue
            if not items or items[0][0] not in GROUND or any(k not in OVERLAY for k,*_ in items[1:]):
                continue
            require(house==0 and not zones and flags in (0,1), 'unexpected candidate flags')
            cells[x,y] = len(items)==1
    require(len(cells)==3170,'wrong candidate graph cardinality')
    rows=plan(cells,start)
    ends={p for row in rows for p in (row['a'],row['b'])}
    xs,ys=zip(*ends)
    result=dict(schema='oteryn-capacity-newhaven-source-candidate/v1',game_map_source=GAME,world_bundle_digest=WORLD,
                floor=7,regions=REGIONS,entry=dict(start=spawn, steps='EEESE',authored_portal=portal,expected_landing=start),
                proof='static source candidate only; not a current runtime collision or traversal witness',
                validation=dict(lanes=len(rows),uniqueEndPoints=len(ends),aggregateApproachSteps=sum(len(row['approach']) for row in rows),
                                endpointBounds=(min(xs),min(ys),max(xs),max(ys))),
                lanes=rows)
    raw=json.dumps(result,separators=(',',':'),ensure_ascii=False).encode()
    require(sha256(raw).hexdigest()==EXPECTED, 'generated manifest digest mismatch')
    return raw

def main():
    parser=argparse.ArgumentParser()
    parser.add_argument('source_checkout', type=Path)
    parser.add_argument('candidate_checkout', type=Path)
    parser.add_argument('private_output', type=Path)
    args=parser.parse_args()
    import os
    with os.fdopen(os.open(args.private_output, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600),'wb') as out:
        out.write(produce(args.source_checkout,args.candidate_checkout))
    print('verified static plan SHA256 '+EXPECTED)

if __name__=='__main__': main()

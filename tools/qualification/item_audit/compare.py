"""Compare every carried Item definition with Crystal's table (crystal_items.tsv).

Usage: python3 -I compare.py [differences.json] [-v]
Prints each kind of difference with its count and first examples (`-v`: all of them) as
(id, name, ours, crystal). A difference is a question for the content owner, not a defect by
itself: some Items follow a newer Tibia version than the donor.
"""
import collections, glob, json, re, sys
from pathlib import Path

HERE=Path(__file__).resolve().parent; ROOT=HERE.parents[2]
tsv=(HERE/"crystal_items.tsv").read_text(encoding="utf-8")
C={}
for l in tsv.split("\n"):
    if not l or l[0]=="#": continue
    p=l.split("\t"); C[int(p[0])]=(p[1],p[2],dict(x.split("=",1) for x in p[3:]))
def kn(x):
    while isinstance(x,dict) and x.get('state')=='KNOWN' and 'value' in x: x=x['value']
    return None if isinstance(x,dict) and 'state' in x and 'value' not in x else x
O={}
for f in glob.glob(str(ROOT)+"/content/items/definitions/items-*.json"):
    for r in json.load(open(f))["records"]:
        if "semantics" in r.get("definition",{}):
            d=r["definition"]; k=d["identity"]["key"]; m=re.fullmatch(r"oteryn:item\.tibia\.i(\d+)",k)
            if m: O[int(m[1])]=d
pick=[i for i,d in O.items() if kn((kn(d["semantics"].get("physical")) or {}).get("pickupable")) is True]
print("ours",len(O),"pickup",len(pick),"crystal",len(C),"pickup not in crystal",len([i for i in pick if i not in C]))
bad=collections.defaultdict(list)
SK={"skillsword":"SKILL_SWORD","skillaxe":"SKILL_AXE","skillclub":"SKILL_CLUB","skilldist":"SKILL_DISTANCE","skillfist":"SKILL_FIST","skillshield":"SKILL_SHIELD","magiclevelpoints":"MAGIC_LEVEL_POINTS","speed":"SPEED"}
AB={"physical":"PHYSICAL","fire":"FIRE","energy":"ENERGY","ice":"ICE","earth":"EARTH","poison":"EARTH","death":"DEATH","holy":"HOLY"}
for i in pick:
    if i not in C: continue
    n,use,a=C[i]; s=O[i]["semantics"]; g=lambda k: kn(s.get(k)) or {}
    def cmp(name,ours,ref):
        if (ours or 0)!=(ref or 0): bad[name].append((i,n,ours,ref))
    if "materializable" in O[i] and not O[i]["materializable"]: bad["not-materializable"].append((i,n))
    nm=kn(g("presentation").get("name")); 
    if (nm or "").lower()!=n.lower(): bad["name"].append((i,nm,n))
    I=lambda k:int(float(a.get(k,0) or 0))
    cmp("weight",kn(g("physical").get("weight")),I("weight"))
    w=g("weapon")
    cmp("attack",kn(w.get("attack")) if w else 0,I("attack")); cmp("defense",kn(w.get("defense")) if w else 0,I("defense")); cmp("extradef",kn(w.get("extra_defense")) if w else 0,I("extradef"))
    cmp("armor",kn(g("protection").get("armor")) if g("protection") else 0,I("armor"))
    cmp("container",kn(g("container").get("capacity")) if g("container") else 0,I("containersize"))
    mods={m["kind"]:kn(m["parameter"]) for m in (kn(g("skill_modifiers").get("modifiers")) or [])} if g("skill_modifiers") else {}
    for x,y in SK.items():
        v=mods.get(y); v=v.get("value") if isinstance(v,dict) else v
        cmp(x,v,I(x))
    res=collections.Counter()
    for r in (kn(g("protection").get("resistances")) or []) if g("protection") else []:
        p=kn(r["percent"]); 
        if p: res[r["kind"]]+=p["numerator"]/p["denominator"]
    ref=collections.Counter()
    for k,v in a.items():
        m=re.fullmatch(r"absorbpercent(\w+)",k)
        if m and m[1] in AB: ref[AB[m[1]]]+=int(v)
        elif m and m[1] in("all","allelements","elements"): bad["absorb-all?"].append((i,n,k,v))
    for k in set(AB.values()): cmp("absorb-"+k,res[k],ref[k])
    eq=[kn(p["primary_slot"]) for p in (kn(g("equipment").get("patterns")) or [])] if g("equipment") else []
    if a.get("weapontype") and a["weapontype"] not in ("ammunition","none") and not eq: bad["weapon-without-slot"].append((i,n,a["weapontype"]))
    if a.get("slottype") and not eq: bad["slottype-without-slot"].append((i,n,a["slottype"]))
    if I("armor") and not eq: bad["armor-without-slot"].append((i,n))
for k,v in sorted(bad.items()): print(k,len(v),v if "-v" in sys.argv else v[:7])
for path in sys.argv[1:]:
    if path!="-v": json.dump(bad,open(path,"w"))
print("use action pickup",sum(C[i][1]=="action" for i in pick if i in C),"runes",sum(C[i][1]=="rune" for i in pick if i in C))

import json,sys
Q='data-global/scripts/quests/'; REV='201189f871d23597b82caf88fd611454a2ddefb8'
def p(x,y,z): return {"x":x,"y":y,"floor":-z}
def P(t): return p(*t)
def c(n): return 'oteryn:creature.'+n
def R(when,*acts,delay=0,jitter=0,every=None,times=0,if_=()):
    r={"when":when}
    if delay: r["delay_ms"]=delay
    if jitter: r["jitter_ms"]=jitter
    if every: r["every_ms"]=every
    if times: r["times"]=times
    if if_: r["only_if"]=list(if_)
    r["actions"]=list(acts); return r
# triggers
def death(n,count=1): return {"death":{"creature":c(n),**({"count":count} if count>1 else {})}}
def below(n,pc): return {"below":{"creature":c(n),"percent":pc}}
def points(n,h): return {"below_points":{"creature":c(n),"health":h}}
def hurt(n): return {"hurt":{"creature":c(n)}}
def full(n): return {"full":{"creature":c(n)}}
def step(n,i): return {"step":{"creature":c(n),"item":i}}
def appears(*n): return {"appears":{"creatures":[c(x) for x in n]}}
def cleared(*n): return {"cleared":{"creatures":[c(x) for x in n]}}
def used(i,*at): return {"used":{"positions":[P(a) for a in at],"item":i}}
# conditions
def alive(n): return {"alive":{"creature":c(n)}}
def absent(n): return {"absent":{"creature":c(n)}}
def within(n,a,b): return {"within":{"creature":c(n),"min":P(a),"max":P(b)}}
def place_in(a,b): return {"place":{"min":P(a),"max":P(b)}}
def deaths(n,lo,hi=65535): return {"deaths":{"creature":c(n),"min":lo,"max":hi}}
def health(n,lo,hi): return {"health":{"creature":c(n),"min":lo,"max":hi}}
def on(n,i): return {"on":{"creature":c(n),"item":i}}
def marked(m,o=True): return {"marked":{"mark":m,"on":o}}
def near(a,b,t): return {"near":{"creature":c(a),"other":c(b),"tiles":t}}
def behind(a,b,t): return {"behind":{"creature":c(a),"other":c(b),"points":t}}
# places
def spots(*a): return {"spots":[P(x) for x in a]}
def area(a,b): return {"area":{"min":P(a),"max":P(b)}}
def items(a,b,i): return {"items":{"min":P(a),"max":P(b),"item":i}}
def at(n): return {"creature":c(n)}
# actions
def spawn(n,where,count=1,**k): return {"spawn":{"creature":c(n),"at":where,**({"count":count} if count>1 else {}),**k}}
def become(a,b,h="full",here=False): return {"become":{"from":c(a),"to":c(b),"health":h,**({"here":True} if here else {})}}
def remove(n): return {"remove":{"creature":c(n)}}
def heal(n,lo,hi): return {"heal":{"creature":c(n),"amount":[lo,hi]}}
def lower(n,lo,hi): return {"lower":{"creature":c(n),"amount":[lo,hi]}}
def mark(m,ms=3600000): return {"mark":{"mark":m,"for_ms":ms}}
def hold(n,s=True): return {"hold":{"creature":c(n),"still":s}}
def say(n,t,y=False): return {"say":{"creature":c(n),"text":t,**({"yell":True} if y else {})}}
def tell(t): return {"tell":{"text":t}}
def fx(where,e): return {"effect":{"at":where,"effect":e}}
def move(n,to): return {"relocate":{"creature":c(n),"to":P(to)}}
def carry(*m): return {"carry":{"moves":[{"min":P(a),"max":P(b),"to":P(t),**({"item":i[0]} if i else {})} for a,b,t,*i in m]}}
def place(i,*a): return {"place":{"at":[P(x) for x in a],"item":i}}
def take(i,*a): return {"take":{"at":[P(x) for x in a],"item":i}}
def swap(a,b,*t,pick=0): return {"swap":{"at":[P(x) for x in t],"from":a,"to":b,**({"pick":pick} if pick else {})}}
def strike(where,kind,lo,hi,e=0,radius=0,count=1): return {"strike":{"at":where,"radius":radius,"count":count,"kind":kind,"amount":[lo,hi],"effect":e}}
def fight(key,boss,win=None,portal=None,native=(),rules=()):
    f={"boss_key":"oteryn:boss."+key,"boss":c(boss),"win":win or [{"creature":c(boss)}]}
    if portal: f["portal"]={"at":P(portal[0]),"to":P(portal[1]),"item":portal[2]}
    if native: f["native"]=[c(n) for n in native]
    if rules: f["rules"]=list(rules)
    return f
def win(n,forms=(),d=1): return {"creature":c(n),**({"deaths":d} if d>1 else {}),**({"forms":[c(f) for f in forms]} if forms else {})}
rows=[]
def row(key,quest,lever,pads,room,mons,exit_,limit,after,cd,src,fight=None,level=0,charge="entry",mini=1,gate=None,annex=(),rotation=None,look=(8911,8912)):
    r={"exit":P(exit_),"limit_ms":limit,"after_kill_ms":after,"cooldown_s":cd}
    if charge!="entry": r["charge"]=charge
    if mini>1: r["minimum_players"]=mini
    if gate: r["gate"]=gate
    if annex: r["annexes"]=[[P(a),P(b)] for a,b in annex]
    if rotation: r["rotation"]=rotation
    else: r["fight"]=fight
    rows.append({"key":"oteryn:quest-callback/boss-fight-"+key,"quest":"oteryn:quest."+quest,"trigger":"use",
     "selector":{"position":P(lever),"appearance":look[0] if look else 8852,"unique":None,"action":None},"lever":list(look) if look else None,"reversible":bool(look),
     "passages":[],"teleport":None,"storage":[],"minimum_level":None,"experience":None,"monk_reward":None,"offerings":[],
     "item_on_target":None,"return_on_failure":False,"failure_message":None,"requirements":None,"success_message":None,
     "sources":[f"crystal:{REV}:{Q}{s}" for s in src],
     "effects":{"encounter":{"minimum_level":level,"players":[{"from":P(a),"to":P(b)} for a,b in pads],
       "monsters":[{"creature":c(n),"position":P(q)} for n,q in mons],"room_min":P(room[0]),"room_max":P(room[1]),"phase":{"boss_room":r}}}})
def line(x,y,z,to,dx=0,dy=1,n=5): return [((x+dx*i,y+dy*i,z),to) for i in range(n)]
H=3600000; M20=1200000; M30=1800000
again=lambda b:"You have defeated %s. You can challenge this boss again in 1 days and 20 hours."%b
FA='ferumbras_ascension/'
# --- A
L=[(33385,32410,14),(33403,32391,14),(33430,32418,14),(33410,32441,14)]
row('the-shatterer','ferumbras_ascension_quest',(33402,32465,13),line(33403,32465,13,(33398,32414,14),1,0),((33377,32390,14),(33446,32447,14)),
 [('the_shatterer',(33406,32418,14))],(33319,32318,13),M20,120000,172800,[FA+'actions_the_shatterer_lever.lua',FA+'actions_the_shatterer_levers.lua',FA+'creaturescripts_the_shatterer_kill.lua:85-105'],
 fight('the_shatterer','the_shatterer',portal=((33393,32438,14),(33436,32443,15),22761),rules=[
  R(used(8911,L[0]),swap(8911,8912,L[0]),tell("CLICK"),spawn('fury',"here",8)),
  R(used(8911,L[1]),swap(8911,8912,L[1]),tell("CLICK"),spawn('destroyer',"here",7)),
  R(used(8911,L[2]),swap(8911,8912,L[2]),tell("CLICK")),
  R(used(8911,L[3]),swap(8911,8912,L[3]),tell("CLICK")),
  R(used(8911,*L),move('the_shatterer',(33400,32415,14)),fx(spots((33400,32415,14)),11)),
  R(death('the_shatterer'),tell(again('the shatterer')))]))
row('the-lord-of-the-lice','ferumbras_ascension_quest',(33202,31475,11),[((x,31475,11),(33215,31470,12)) for x in (33201,33197,33198,33199,33200)],
 ((33187,31429,12),(33242,31487,12)),[('the_lord_of_the_lice',(33220,31460,12))],(33319,32318,13),M20,60000,172800,[FA+'actions_rat_lever.lua',FA+'creaturescripts_bosses_kill.lua'],
 fight('the_lord_of_the_lice','the_lord_of_the_lice',portal=((33226,31478,12),(33237,31477,13),22761),rules=[R(death('the_lord_of_the_lice'),tell(again('the lord of the lice')))]))
row('brokul','the_secret_library_quest',(33522,31464,15),[((x,31465,15),(33484,31446,15)) for x in (33522,33520,33521,33523,33524)],
 ((33472,31427,15),(33496,31450,15)),[('brokul',(33483,31437,15))],(33528,31464,14),M20,60000,72000,['the_secret_library_quest/liquid_death/actions_brokulLever.lua:1-34'],
 fight('brokul','brokul'),mini=5,gate={"quest":"oteryn:quest.the_secret_library_quest","track":"oteryn:quest-progress/quest/u11_80/the_secret_library/liquid_death/questline","minimum":6},look=(2772,2773))
# Tentugly: lines (start, tiles, item, final, from, to) ; visual finals
def seg(a,b):
    (x,y,z),(X,Y,_)=a,b; n=max(abs(X-x),abs(Y-y)); return [(x+(X-x)*i//max(n,1),y+(Y-y)*i//max(n,1),z) for i in range(n+1)]
T=[('tentacle',(33722,31180,7),seg((33723,31180,7),(33725,31180,7)),35126,('swap',(33726,31180,7),35119,35120)),
('tentacle2',(33723,31185,7),seg((33723,31186,7),(33723,31189,7)),35112,('swap',(33723,31191,7),35109,35110)),
('tentacle3',(33727,31183,7),seg((33727,31184,7),(33727,31185,7)),35112,('swap',(33727,31186,7),35109,35110)),
('tentacle4',(33730,31180,7),seg((33731,31180,7),(33735,31180,7)),35126,('swap',(33736,31180,7),35119,35120)),
('tentacle5',(33718,31181,7),seg((33718,31180,7),(33718,31178,7)),35112,('take',(33718,31177,7),35510)),
('tentacle6',(33714,31181,6),seg((33714,31180,6),(33714,31178,6)),35112,('take',(33714,31177,6),35510)),
('tentacle7',(33726,31183,6),seg((33726,31182,6),(33726,31178,6)),35112,('take',(33726,31177,6),35510)),
('tentacle8',(33718,31186,6),seg((33718,31187,6),(33718,31190,6)),35112,('swap',(33718,31191,6),35109,35110)),
('tentacle9',(33715,31185,6),seg((33714,31185,6),(33712,31185,6)),35126,('take',(33711,31185,6),35511)),
('tentacle10',(33716,31180,6),seg((33716,31181,6),(33716,31182,6)),35112,('swap',(33716,31183,6),35109,35110))]
allt=lambda i:[t for x in T if x[3]==i for t in x[2]]
fin=lambda k,i:[x[4][1] for x in T if x[4][0]==k and x[4][2]==i]
rules=[R(below('tentugly_s_head',80),move('tentugly_s_head',(33723,31166,7)),fx(at('tentugly_s_head'),11),
  place(35126,*allt(35126)),place(35112,*allt(35112),(33723,31190,7)),swap(35120,35119,*fin('swap',35119)),swap(35110,35109,*fin('swap',35109)),
  place(35510,*fin('take',35510)),place(35511,*fin('take',35511)),fx(spots(*[x[1] for x in T]),12),delay=100),
 R(below('tentugly_s_head',80),*[spawn(x[0],spots(x[1])) for x in T],delay=100)]
for n,_,tiles,it,f in T:
    for k,t in enumerate(tiles,1):
        rules.append(R(death(n),take(it,t),spawn(n,spots(t)),fx(spots(t),12),if_=[deaths(n,k,k)]))
    k=len(tiles)+1; a=[swap(f[2],f[3],f[1])] if f[0]=='swap' else [take(f[2],f[1])]
    if n=='tentacle2': a.append(take(35112,(33723,31190,7)))
    rules.append(R(death(n),*a,if_=[deaths(n,k,k)]))
rules.append(R(cleared(*[x[0] for x in T]),move('tentugly_s_head',(33722,31182,7)),fx(spots((33722,31182,7)),11),if_=[deaths(x[0],len(x[2])+1) for x in T]))
row('tentuglys-head','a_pirates_tail',(33791,31391,6),line(33792,31391,6,(33722,31186,7),1,0),((33705,31176,7),(33736,31191,7)),
 [('tentugly_s_head',(33722,31182,7))],(33799,31356,7),M20,60000,72000,["a_pirates_tail/actions_tentugly's_head.lua",'a_pirates_tail/creaturescripts_tentugly.lua'],
 fight('tentugly_s_head','tentugly_s_head',rules=rules),level=150,annex=[((33705,31176,6),(33736,31191,6)),((33723,31166,7),(33723,31166,7))])
CH=[(33909,31349,14),(33905,31355,14),(33901,31346,14),(33907,31374,15),(33900,31369,15),(33904,31364,15),(33894,31364,15),(33902,31354,15),(33910,31354,15),(33912,31348,15),(33899,31345,15)]
row('ratmiral-blackwhiskers','a_pirates_tail',(33892,31388,15),line(33893,31388,15,(33903,31374,15),1,0),((33887,31342,15),(33921,31375,15)),
 [('ratmiral_blackwhiskers',(33917,31350,13)),('mister_catkiller',(33904,31351,15)),('1st_mate_ratticus',(33907,31351,14)),('rateye_ric',(33903,31367,15)),('weak_spot',(33902,31363,15))]+[('smelly_cheese',q) for q in CH],
 (33891,31197,7),M20,60000,72000,['a_pirates_tail/actions_ratmiral_blackwhiskers.lua','a_pirates_tail/creaturescripts_1st_mate_health.lua','a_pirates_tail/creaturescripts_ratmiral_health.lua'],
 fight('ratmiral_blackwhiskers','ratmiral_blackwhiskers',rules=[
  R("start",hold('ratmiral_blackwhiskers'),spawn('smelly_cheese',spots((33906,31345,15)))),
  R(points('1st_mate_ratticus',25000),say('1st_mate_ratticus',"RATREAT!")),
  R(points('1st_mate_ratticus',25000),move('1st_mate_ratticus',(33917,31350,13)),hold('1st_mate_ratticus'),hold('ratmiral_blackwhiskers',False),move('ratmiral_blackwhiskers',(33904,31349,14)),fx(spots((33904,31349,14)),11),delay=500),
  R(points('mister_catkiller',25000),say('mister_catkiller',"RATREAT!")),
  R(points('mister_catkiller',25000),move('mister_catkiller',(33891,31352,13)),hold('mister_catkiller'),place(5542,(33902,31347,15)),tell("A rope ladder has been dropped!"),delay=500),
  R(points('ratmiral_blackwhiskers',110000),say('ratmiral_blackwhiskers',"JOIN ME, MY CREW!")),
  R(points('ratmiral_blackwhiskers',110000),hold('1st_mate_ratticus',False),move('1st_mate_ratticus',(33905,31351,14)),hold('mister_catkiller',False),move('mister_catkiller',(33903,31350,14)),spawn('rateye_ric',spots((33905,31350,14))),delay=500),
  R(death('weak_spot'),tell("The weak spot of the gates crashes!"))]),
 level=150,annex=[((33887,31342,14),(33921,31375,14)),((33887,31342,13),(33921,31375,13))])
# --- Dream Scar
DS=lambda n,q:(n,(*q,14))
def day(days,f,mons): return {"days":days,"monsters":[{"creature":c(n),"position":P(q)} for n,q in mons],"fight":f}
B=(32208,32048,14); lo,hi=(32200,32041,14),(32217,32055,14)
W=[(32200,32046),(32200,32050),(32202,32049),(32202,32051),(32205,32043),(32200,32050),(32205,32048),(32205,32055),(32206,32051),(32206,32040),(32207,32043),(32207,32048),(32208,32051),(32209,32048),(32209,32055),(32210,32051),(32211,32042),(32211,32044),(32211,32046),(32214,32043),(32214,32049),(32213,32052)]
Wr=[]; [Wr.append(w) for w in W if w not in Wr]
win_side=((32208,32040,14),(32216,32055,14)); sum_side=((32199,32039,14),(32207,32055,14))
IB,IS,IW='izcandar_the_banished','izcandar_champion_of_summer','izcandar_champion_of_winter'
iz=fight(IB,IB,win=[win(IB,(IS,IW))],rules=[
 R(appears(IB),become(IB,IW,"keep"),delay=10000,jitter=10000,every=2000,if_=[within(IB,*win_side)]),
 R(appears(IB),become(IB,IS,"keep"),delay=10000,jitter=10000,every=2000,if_=[within(IB,*sum_side)]),
 R("start",become(IS,IB,"keep"),every=1000,if_=[within(IS,*win_side)]),
 R("start",become(IW,IB,"keep"),every=1000,if_=[within(IW,*sum_side)])])
izm=[(IB,B)]+[('the_heat_of_summer',(x,y,14)) for x,y in((32204,32053),(32201,32047),(32204,32043))]+[('the_cold_of_winter',(x,y,14)) for x,y in((32211,32042),(32214,32048),(32210,32053))]
mx=fight('maxxenius','maxxenius',rules=[R("start",strike(items(lo,hi,9192),"energy",200,600,12),every=3000),
 R("start",lower('maxxenius',1111,3333),every=3000,if_=[on('maxxenius',9192)])])
rot=[day([0],fight('alptramun','alptramun',rules=[R("start",spawn('unpleasant_dream',spots(B)),spawn('unpleasant_dream',spots(B)))]),[('alptramun',B)]),
 day([1,4],iz,izm),
 day([2],fight('malofur_mangrinder','malofur_mangrinder',rules=[R("start",spawn('whirling_blades',spots(*[(x,y,14) for x,y in Wr])),spawn('whirling_blades',spots((32200,32050,14))))]),[('malofur_mangrinder',B)]),
 day([3,6],mx,[('maxxenius',B)]+[('generator',(x,y,14)) for x,y in((32205,32048),(32210,32045),(32210,32051))]),
 day([5],fight('plagueroot','plagueroot',rules=[R(death('plant_abomination'),spawn('plant_attendant',"here")),
   R(step('plant_attendant',28951),become('plant_attendant','plant_abomination',"full",True),tell("The vile energy changes the attendant horribly!")),
   R(step('plagueroot',28951),heal('plagueroot',7000,10000))]),[('plagueroot',B)]+[('plant_attendant',(x,y,14)) for x,y in((32204,32047),(32212,32043),(32212,32050))])]
row('dream-scar','the_dream_courts_quest',(32208,32020,13),line(32208,32021,13,(32207,32041,14)),((32199,32039,14),(32229,32055,14)),[],(32210,32035,13),M30,60000,72000,
 ['the_dream_courts/actions_dreamscar_levers.lua','the_dream_courts/creaturescripts_izcandar.lua','the_dream_courts/globalevents_dream_courts.lua:60-88','the_dream_courts/movements_corrupted_nature.lua','the_dream_courts/creaturescripts_dream_courts_death.lua:80-119'],level=250,rotation=rot)
# --- Cults of Tibia
CT='cults_of_tibia/'; CL=CT+'actions_bosses_levers.lua'
def cult(key,lever,x,y,z,to,room,mons,exit_,src,f): row(key,'cults_of_tibia_quest',lever,line(x,y,z,to),room,mons,exit_,H,300000,72000,[CL]+[CT+s for s in src],f)
sp='liquor_spirit'; ev=health(sp,1,4199)
cult('ravenous-hunger',(33138,31952,15),33138,31953,15,(33161,31959,15),((33151,31942,15),(33176,31966,15)),[('wine_cask',(33162,31945,15))],(33121,31951,15),['creaturescripts_splash.lua','creaturescripts_evaporate.lua','creaturescripts_spawn_boss.lua:7-9'],
 fight('ravenous_hunger','ravenous_hunger',rules=[R("start",spawn('leiden',spots((33162,31950,15)),health={"percent":50})),
  R(hurt('wine_cask'),say('wine_cask',"SPLASH!",True),heal('wine_cask',30000,30000),spawn(sp,spots((33160,31945,15))),delay=100,if_=[health('wine_cask',1,25499)]),
  R(hurt(sp),lower('leiden',3000,6000),if_=[ev,near('leiden',sp,3)]),
  R(hurt(sp),heal('ravenous_hunger',3000,6000),if_=[ev,near('ravenous_hunger',sp,3)]),
  R(hurt(sp),become('leiden','ravenous_hunger'),if_=[ev,health('leiden',1,1)]),
  R(hurt(sp),tell("The liquor spirit evaporates!"),fx(at(sp),33),remove(sp),if_=[ev]),
  R(death('leiden'),spawn('ravenous_hunger',"here"))]))
idol=[(x,31910,15) for x in range(33158,33169,2)]+[(x,31921,15) for x in range(33158,33169,2)]
cult('the-false-god',(33162,31892,15),33162,31893,15,(33169,31915,15),((33152,31908,15),(33175,31923,15)),[('the_false_god',(33159,31914,15))],(33181,31894,15),[],
 fight('the_false_god','the_false_god',rules=[R("start",place(25300,*idol))]+[R("start",take(25300,t),spawn('minotaur_idol',spots(t)),delay=15000*(i+1)) for i,t in enumerate(idol)]
  +[R("start",spawn('sphere_of_wrath',area((33158,31912,15),(33169,31919,15))),delay=195000,every=15000,times=4)]))
G=[(33132,31917),(33135,31919),(33135,31923),(33128,31922),(33128,31918),(33124,31920),(33124,31925),(33131,31927),(33135,31926),(33128,31929),(33133,31930),(33127,31933)]; G=[(x,y,15) for x,y in G]
D_,K='the_sinister_hermit_dirty','the_sinister_hermit'
cult('the-souldespoiler',(33127,31891,15),33127,31892,15,(33130,31919,15),((33119,31913,15),(33142,31936,15)),[(D_,(33131,31925,15))],(33109,31887,15),['movements_geyser.lua','creaturescripts_spawn_boss.lua:10-12'],
 fight('the_souldespoiler','the_souldespoiler',rules=[R("start",swap(25510,25509,*G),swap(25509,25510,*G,pick=1),delay=13000,every=9000),
  R(step(D_,25510),swap(25510,25509,*G),become(D_,K,"keep")),R(appears(K),become(K,D_,"keep"),delay=4000),R(death(K),spawn('the_souldespoiler',"here"))]))
CR=[(33133,31856,15),(33140,31856,15),(33140,31863,15),(33133,31863,15)]
b1=[(x,y,15) for y in(31856,31863) for x in range(33134,33140)]; b2=[(x,y,15) for x in(33140,33133) for y in range(31857,31863)]
V,A,CC='voidshard','the_armored_voidborn','containment_crystal'; hit=health(CC,12001,12999)
cult('the-voidborn',(33164,31858,15),33164,31859,15,(33137,31867,15),((33123,31846,15),(33149,31871,15)),[(A,(33135,31859,15)),('containment_machine',(33133,31864,15))]+[('security_golem',(x,y,15)) for x,y in((33131,31855),(33142,31855),(33141,31863),(33132,31863))],(33179,31840,15),['creaturescripts_machine.lua'],
 fight('the_armored_voidborn','the_unarmored_voidborn',rules=[R("start",place(7805,*CR),place(6116,*b1),place(6117,*b2)),
  R(death('containment_machine'),take(7805,*CR),take(6116,*b1),take(6117,*b2),spawn(CC,spots(*CR))),
  R(hurt(CC),spawn(V,at(A)),spawn(V,at(A)),if_=[hit,absent(V)]),
  R(hurt(CC),become(A,'the_unarmored_voidborn'),if_=[hit,health(A,1,7000)]),
  R(hurt(CC),lower(A,7000,7000),if_=[hit]),
  R(death(CC),place(7809,CR[0]),if_=[place_in(CR[0],CR[0])]),R(death(CC),place(7809,CR[1]),if_=[place_in(CR[1],CR[1])]),
  R(death(CC),place(7809,CR[2]),if_=[place_in(CR[2],CR[2])]),R(death(CC),place(7809,CR[3]),if_=[place_in(CR[3],CR[3])]),
  R(death(A),spawn('the_unarmored_voidborn',"here"))]))
F_,SK,SV,SB='the_sandking_fake','the_sandking','sand_vortex','sand_brood'
van="THE SANDKING VANISHES INTO THE SAND AND HIS BROOD EMERGES!"; ret="THE BROOD RETREATS AND THE SANDKING REMERGES TO PROTECT HIS OFFSPRING!"
back=[remove(SV),spawn(F_,spots((33099,31859,15))),tell(ret)]; gone=[absent(SB),absent(F_)]
def bk(m,*cond): return R(appears(SV),*back,mark(m),delay=50000,every=5000,if_=gone+list(cond))
cult('the-sandking',(33507,32227,10),33507,32228,10,(33099,31864,15),((33087,31848,15),(33109,31871,15)),[(F_,(33099,31858,15))],(33459,32269,10),['creaturescripts_sandking.lua'],
 fight('the_sandking','the_sandking',rules=[
  R(hurt(F_),tell(van),remove(F_),spawn(SV,spots((33095,31854,15),(33102,31854,15),(33095,31864,15),(33102,31864,15))),if_=[health(F_,1,47499),marked('s4',False)]),
  R(appears(SV),spawn(SB,area((33092,31853,15),(33105,31865,15))),every=5000,times=10),
  bk('s4',marked('s3'),marked('s4',False)),bk('s3',marked('s2'),marked('s3',False)),bk('s2',marked('s2',False)),
  R(hurt(F_),tell(van),remove(F_),spawn(F_,spots((33097,31857,15),(33099,31856,15),(33102,31857,15)),health={"percent":50}),mark('s5'),if_=[health(F_,1,24999),marked('s4'),marked('s5',False)]),
  R(death(F_),remove(F_),spawn(SK,spots((33099,31859,15)),health={"percent":50}),if_=[marked('s5'),absent(SK)])]))
# --- Ferumbras Ascension seals: the kill pays
def seal(key,lever,pads,room,mons,tp,to,rules=(),name=None):
    b=mons[0][0]
    row(key,'ferumbras_ascension_quest',lever,pads,room,mons,(33319,32318,13),M30,60000,158400,[FA+'actions_%s.lua'%key,FA+'creaturescripts_bosses_kill.lua'],
     fight(b,b,portal=(tp,to,22761),rules=[R(death(b),tell(again(b)))]+list(rules)),charge="kill")
seal('plagirath',(33229,31499,13),line(33229,31500,13,(33173,31504,13)),((33159,31491,13),(33185,31513,13)),[('plagirath',(33172,31501,13))],(33174,31511,13),(33204,31510,13))
seal('ragiaz',(33455,32356,13),line(33456,32356,13,(33482,32339,13)),((33472,32323,13),(33493,32347,13)),[('ragiaz',(33481,32334,13))]+[('death_dragon',(x,y,13)) for x,y in((33476,32331),(33476,32340),(33487,32340),(33488,32331))],(33482,32345,13),(33466,32392,13))
seal('mazoran',(33593,32643,14),line(33593,32644,14,(33585,32693,14)),((33572,32679,14),(33599,32701,14)),[('mazoran',(33584,32689,14))],(33585,32699,14),(33614,32679,15))
seal('razzagorn',(33385,32455,14),line(33386,32455,14,(33419,32467,14),1,0),((33408,32454,14),(33440,32480,14)),[('razzagorn',(33422,32467,14))],(33413,32467,14),(33357,32440,13))
seal('shulgrax',(33434,32784,13),line(33434,32785,13,(33485,32790,13)),((33473,32776,13),(33496,32798,13)),[('shulgrax',(33485,32786,13))],(33486,32796,13),(33459,32820,14))
seal('tarbaz',(33418,32848,11),line(33418,32849,11,(33459,32848,11)),((33446,32833,11),(33515,32875,11)),[('tarbaz',(33459,32844,11))],(33460,32853,11),(33427,32852,13))
Z=spots((33642,32756,11),(33644,32756,11))
seal('zamulosh',(33680,32740,11),line(33680,32741,11,(33644,32760,11)),((33634,32749,11),(33654,32765,11)),[('zamulosh',(33643,32756,11))],(33644,32764,11),(33678,32758,13),[R("start",*[spawn('zamulosh3',Z)]*3)])
rows[-2]["effects"]["encounter"]["phase"]["boss_room"]["annexes"]=[[p(33446,32833,12),p(33515,32875,12)]]
# --- Forgotten Knowledge
FK='forgotten_knowledge/'
def fk(key,lever,pads,room,mons,exit_,src,f,cd=72000,annex=()): row(key,'forgotten_knowledge_quest',lever,pads,room,mons,exit_,M30,300000,cd,[FK+s for s in src],f,annex=annex)
fk('lady-tenebris',(32902,31622,14),line(32902,31623,14,(32911,31603,14)),((32902,31589,14),(32924,31610,14)),[('lady_tenebris',(32912,31599,14))],(32919,31639,14),['actions_lady_tenebris.lua'],
 fight('lady_tenebris','lady_tenebris',rules=[R("start",spawn('shadow_tentacle',area((32909,31596,14),(32914,31601,14)),6))]))
fk('thorn-knight',(32657,32876,14),line(32657,32877,14,(32624,32886,14)),((32613,32869,14),(32636,32892,14)),[('mounted_thorn_knight',(32624,32880,14))],(32678,32888,14),['actions_the_thorn_knight.lua','creaturescripts_thorn_knight_death.lua'],
 fight('the_enraged_thorn_knight','the_enraged_thorn_knight',native=['the_shielded_thorn_knight','the_enraged_thorn_knight','thorn_steed','possessed_tree','unbound_blightwalker','unbound_demon','unbound_demon_outcast','unbound_defiler'],
  rules=[R("start",spawn('possessed_tree',area((32619,32877,14),(32629,32884,14)),6)),R(death('mounted_thorn_knight'),tell("The thorn knight unmounts!"))]))
ZY,SO='dragonking_zyrtarch','soul_of_dragonking_zyrtarch'; f10=((33348,31172,10),(33368,31190,10)); f11=((33348,31172,11),(33368,31190,11))
up=[carry((*f11,(33358,31183,10))),move(SO,(33359,31182,12)),{"match":{"creature":c(ZY),"other":c(SO)}},move(ZY,(33358,31183,10))]
fk('zyrtarch',(33391,31177,10),line(33391,31178,10,(33359,31186,10)),f10,[(ZY,(33357,31182,10)),(SO,(33359,31182,12))]+[('soulcatcher',(x,y,10)) for x,y in((33352,31187),(33363,31187),(33353,31176),(33363,31176))],(33407,31172,10),['actions_dragonking_zyrtarch.lua','movements_dragonking_vortex.lua'],
 fight('soul_of_dragonking_zyrtarch',SO,native=['corrupted_soul'],rules=[R("start",carry((*f10,(33357,31183,11),23728)),every=1000),
  R(step(ZY,23728),move(ZY,(33359,31182,12)),move(SO,(33358,31183,11))),R(step(ZY,23728),*up,delay=30000,if_=[alive(SO)])]),annex=[f11,((33348,31172,12),(33368,31190,12))])
TG=['the_time_guardian','the_blazing_time_guardian','the_freezing_time_guardian']
fk('time-guardian',(33010,31659,14),line(33010,31660,14,(32977,31667,14)),((32967,31654,14),(32989,31677,14)),[(TG[0],(32977,31662,14)),(TG[2],(32975,31664,13)),(TG[1],(32980,31664,13))],(32870,32724,14),['actions_the_time_guardian.lua'],
 fight(TG[0],TG[0],win=[win(TG[0],TG[1:])]),annex=[((32967,31654,13),(32989,31677,13))])
BP,SR,DI,SG,AG,LK='bound_astral_power','the_astral_source','the_distorted_astral_source','a_shielded_astral_glyph','an_astral_glyph','the_last_lore_keeper'
CO=[(31975,32856,15),(31975,32839,15),(31995,32839,15),(31995,32856,15)]
cl=lambda v,l,h:max(l,min(h,v))
box=lambda q:((cl(q[0]-7,31968,32004),cl(q[1]-7,32821,32865),15),(cl(q[0]+7,31968,32004),cl(q[1]+7,32821,32865),15))
lk=[R("start",tell("The Astral Glyph begins to draw upon bound astral power to expel you from the room!"))]
for i,q in enumerate(CO): lk.append(R(death(BP),spawn(BP,spots(CO[(i+1)%4])),mark('power',60000),tell("The destruction of the power source gained you more time until the glyph is powered up!"),if_=[place_in(*box(q))]))
ev1=dict(every=1000)
lk+=[R("start",tell("Your damage distorted the source and prevents the Glyph to draw on its power."),become(SR,DI),become(SG,AG,"keep"),tell("Without the power of the source the Glyph loses its protection!"),if_=[marked('power'),health(SR,1,8250)],**ev1),
 R("start",heal(SR,10000,10000),if_=[marked('power',False),alive(SR)],**ev1),
 R("start",heal(DI,10000,10000),if_=[health(DI,1,40000)],**ev1),
 R("start",become(AG,SG,"keep"),tell("Drawing upon the power of the source, the Glyph becomes shielded again!"),if_=[marked('power',False),health(DI,40001,10000000),alive(AG)],**ev1),
 R("start",become(SG,AG,"keep"),tell("Without the power of the source the Glyph loses its protection!"),if_=[marked('power'),alive(DI),alive(SG)],**ev1),
 R(death(AG),spawn(LK,"here"))]
row('last-lore-keeper','forgotten_knowledge_quest',(32019,32843,14),[((x,y,14),(31985,32851,14)) for x,y in [(32019,32844)]+[(x,y) for y in range(32844,32849) for x in (32018,32019,32020) if (x,y)!=(32019,32844)]],
 ((31968,32821,14),(32004,32865,14)),[(SG,(31986,32840,14)),(BP,CO[0]),(SR,(31987,32839,14))],(32035,32859,14),M30,300000,1209600,[FK+'actions_the_last_lore_keeper.lua',FK+'creaturescripts_bound_astral_power.lua',FK+'creaturescripts_astral_source.lua'],
 fight(LK,LK,rules=lk),annex=[((31968,32821,15),(32004,32865,15))])
SH,MH,EG='solid_frozen_horror','melting_frozen_horror','dragon_egg'; ep=(32269,31084,14)
fk('frozen-horror',(32302,31087,14),line(32302,31088,14,(32271,31097,14)),((32264,31070,14),(32284,31104,14)),[(SH,(32269,31091,14)),('icicle',(32266,31084,14)),('icicle',(32272,31084,14)),(EG,ep)],(32319,31091,14),['actions_frozen_horror.lua','creaturescripts_dragon_egg.lua','creaturescripts_melting_death.lua'],
 fight(MH,MH,rules=[R(full(EG),tell("The egg sends out a fiery eruption!\n Weakening the frozen horror significantly!"),lower(EG,4500,4500),become(SH,MH,"saved")),
  R(full(EG),become(MH,SH,"keep"),delay=20000),R(death(EG),spawn(EG,spots(ep),health={"percent":1})),R(death(MH),remove(EG),spawn('baby_dragon',spots(ep)))]))
# --- Heart of Destruction
HD='heart_of_destruction/'; SPK='spark_of_destruction'
def hod(key,lever,x,to,room,mons,sparks,exit_,vortex,src,f):
    f["rules"].insert(0,R("start",swap(23482,23483,(*vortex,14)),*([spawn(SPK,spots(*[(a,b,14) for a,b in sparks]))])))
    row(key,'heart_of_destruction_quest',lever,line(x,lever[1]+1,14,(*to,14)),(( *room[0],14),(*room[1],14)),mons,exit_,M20,60000,72000,[HD+s for s in src],f)
AR=((32258,31237),(32284,31262)); r3=lambda r:((*r[0],14),(*r[1],14))
hod('anomaly',(32245,31244,14),32245,(32271,31257),AR,[('anomaly',(32271,31249,14))],[(32267,31253),(32274,31255),(32274,31249),(32267,31249)],(32104,31329,12),(32261,31250),['actions_anomaly_lever.lua','movements_vortex_anomaly.lua'],
 fight('anomaly','anomaly',native=['charged_anomaly','anomaly',SPK],rules=[R(step('charged_anomaly',22894),lower('charged_anomaly',6000,6000)),R("start",strike(items(*r3(AR),22894),"undefined",100,100),every=1000)]))
E4=[(32304,31282,14),(32305,31287,14),(32312,31287,14),(32314,31282,14)]
hod('eradicator',(32334,31283,14),32334,(32309,31290),((32297,31272),(32321,31296)),[('eradicator',(32309,31283,14))],[q[:2] for q in E4],(32218,31375,11),(32318,31284),['actions_eradicator_lever.lua','creaturescripts_eradicator_transform.lua'],
 fight('eradicator','eradicator',win=[win('eradicator',['eradicator2'])],rules=[R("start",become('eradicator','eradicator2',"keep"),spawn(SPK,spots(*E4)),delay=74000,every=83000),R("start",become('eradicator2','eradicator',"keep"),delay=83000,every=83000)]))
R4=[(32331,31254,14),(32338,31254,14),(32330,31250,14),(32338,31250,14)]; DR='damage_resonance'
hod('rupture',(32309,31247,14),32309,(32335,31257),((32324,31239),(32347,31263)),[('rupture',(32332,31250,14))],[q[:2] for q in R4],(32088,31321,13),(32326,31250),['actions_rupture_lever.lua','creaturescripts_rupture_heal.lua','creaturescripts_rupture_resonance.lua'],
 fight('rupture','rupture',rules=[R(hurt('rupture'),heal('rupture',5000,10000),if_=[alive(DR)])]+[R("start",spawn(SPK,spots(*R4)),spawn(DR,spots((32332,31250,14))),every=1000,if_=[absent(DR),deaths(DR,k,k),health('rupture',1,h)]) for k,h in enumerate((232000,174000,116000,72500,29000))]))
Q4=[(32203,31246,14),(32205,31251,14),(32210,31251,14),(32212,31246,14)]; FS,AF='foreshock','aftershock'; qb=(32208,31248,14)
qr=[]
for a,b in((FS,AF),(AF,FS)):
    for pc in(80,60,40,20,10): qr.append(R(below(a,pc),become(a,b,"saved"),move(b,qb),spawn(SPK,spots(*Q4)),if_=[deaths(b,0,0)]))
qr+=[R(death(FS),spawn(AF,spots(qb),health="saved"),spawn(SPK,spots(*Q4))),R(death(AF),spawn('realityquake',"here"),spawn(SPK,spots(*Q4)))]
hod('realityquake',(32182,31243,14),32182,(32208,31256),((32197,31236),(32220,31260)),[(FS,qb)],[q[:2] for q in Q4],(32230,31358,11),(32199,31248),['actions_realityquake_lever.lua','creaturescripts_foreshock_transform.lua','creaturescripts_aftershock_transform.lua'],fight('realityquake','realityquake',rules=qr))
RH,RD,RR=((32233,31360,14),(32256,31384,14)),((32260,31304,14),(32283,31328,14)),((32288,31360,14),(32311,31384,14))
WD,three='world_devourer',[('the_hunger',(32244,31372,14)),('the_destruction',(32271,31316,14)),('the_rage',(32299,31372,14))]
S4=[(32268,31341,14),(32275,31342,14),(32269,31352,14),(32277,31351,14)]
row('world-devourer','heart_of_destruction_quest',(32272,31373,14),[((x,y,14),t) for y in range(31374,31379) for x,t in ((32272,(32271,31325,14)),(32271,(32244,31381,14)),(32273,(32299,31381,14)))],
 ((32260,31336,14),(32283,31360,14)),three,(32208,31372,14),H,60000,604800,[HD+'actions_final_lever.lua'],
 fight(WD,WD,rules=[R("start",carry((*RH,(32271,31357,14)),(*RD,(32272,31357,14)),(*RR,(32273,31357,14))),tell("With the Rage, Hunger and Destruction gone, you're sucked into the heart of destruction!! THE WORLD DEVOURER AWAITS YOU!"),spawn(WD,spots((32271,31347,14))),spawn(SPK,spots(*S4)),delay=30000,every=30000,if_=[absent(n) for n,_ in three]+[absent(WD),deaths(WD,0,0)]),
  R("start",tell("A polarity shift moves you into another part of the heart of destruction."),carry((*RH,(32299,31372,14)),(*RD,(32244,31372,14)),(*RR,(32271,31316,14))),
    move('the_hunger',(32244,31369,14)),move('the_destruction',(32271,31313,14)),move('the_rage',(32299,31369,14)),*[spawn(n,spots(q),at_most=1) for n,q in three],delay=30000,every=30000,if_=[absent(WD),deaths(WD,0,0)]),
  R(appears(WD),spawn(SPK,spots(*S4),at_most=4),delay=10000,every=10000,if_=[alive(WD)])]),annex=[RH,RD,RR])
# --- Grave Danger pair
N,BA='sir_nictros','sir_baeloc'
row('sir-baeloc-and-sir-nictros','grave_danger_quest',(33423,31413,13),line(33424,31413,13,(33423,31448,13),1,0),((33414,31426,13),(33433,31449,13)),[(N,(33427,31428,13)),(BA,(33422,31428,13))],(33290,32474,9),M20,60000,72000,
 ['grave_danger/actions_sir_baeloc_sir_nictros_lever.lua','grave_danger/creaturescripts_sirs.lua'],
 fight(N,N,win=[win(N),win(BA)],rules=[
  R("start",say(BA,"Ah look my Brother! Challengers! After all this time finally a chance to prove our skills!")),R("start",move(N,(33427,31436,13)),delay=5000),
  R("start",say(N,"Indeed! It has been a while! As the elder one I request the right of the first battle!"),delay=6000),
  R("start",say(BA,"Oh, man! You always get the fun!"),move(N,(33426,31437,13)),delay=12000),
  R(points(N,89999),say(N,"Now it's your chance for entertainment, dear brother!"),move(N,(33427,31428,13)),move(BA,(33423,31437,13))),
  R(points(BA,89999),say(BA,"Join me in battle, my brother. Let's share the fun!"),move(N,(33424,31437,13)))]
  +[R(points(BA,89999),heal(a,18000,18000),fx(at(a),13),say(a,"My brother's strength flows into me!"),delay=2000,every=2000,if_=[behind(a,b,15)]) for a,b in((N,BA),(BA,N))]),level=250)
# --- Shargon
row('death-priest-shargon','dark_trails_quest',(33582,31844,10),line(33583,31844,10,(33486,32120,9),1,0),((33477,32101,9),(33497,32121,9)),[('death_priest_shargon',(33487,32108,9))]+[('greater_death_minion',(x,y,9)) for x,y in((33482,32105),(33484,32105),(33484,32107),(33481,32109),(33482,32111),(33488,32106),(33490,32106),(33492,32109),(33492,32112),(33490,32112))],
 (33583,31846,10),H,300000,0,['dark_trails/actions_lever_death_priest_shargon.lua'],fight('death_priest_shargon','death_priest_shargon',portal=((33487,32101,9),(33489,32088,9),1949)),mini=5,look=(2773,2772))
# --- Azerus, an open room
W=[(32779,31166,10),(32787,31166,10),(32782,31162,10),(32784,31162,10),(32782,31170,10),(32784,31170,10)]
row('azerus','in_service_of_yalahar_quest',(32783,31166,10),[],((32773,31156,10),(32793,31176,10)),[],(32783,31180,10),300000,300000,0,['in_service_of_yalahar/actions_last_fight.lua:1-108'],
 fight('azerus','azerus',rules=[R("start",fx(spots((32779,31161,10),(32787,31171,10)),50))]
  +[R("start",spawn(n,spots(*W)),fx(spots(*W),11),delay=i*60000) for i,n in enumerate(('rift_worm','rift_scythe','rift_brood','war_golem'))]
  +[R("start",spawn('azerus2',spots((32783,31167,10))),delay=18000),
    R("start",become('azerus2','azerus'),say('azerus',"No! I am losing my energy!"),delay=180000)]),look=None)
rows[-1]["effects"]["encounter"]["phase"]["boss_room"]["open"]=True
json.dump({"schema":1,"callbacks":rows},open(sys.argv[1],'w'),ensure_ascii=False,indent=1)
print(len(rows),max(len(json.dumps(r)) for r in rows))

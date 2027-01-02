"""Selected fixed Otherworld expedition and native learning reward."""
import hashlib
import json

from quest_native_witness import source_shard_digest

QUEST='oteryn:quest.heart_of_destruction_quest'
TRACK='oteryn:quest-progress/questpc7/heart/programme'
PASSAGES='oteryn:quest-progress/questpc7/heart/passages'
DATA={'bosses': [{'name': 'anomaly', 'center': [32271, 31249, -14], 'arrival': [32271, 31252, -14], 'exit': [32270, 31252, -14], 'exit_appearance': 22893}, {'name': 'rupture', 'center': [32332, 31250, -14], 'arrival': [32332, 31253, -14], 'exit': [32331, 31253, -14], 'exit_appearance': 22893}, {'name': 'realityquake', 'center': [32208, 31248, -14], 'arrival': [32208, 31251, -14], 'exit': [32207, 31251, -14], 'exit_appearance': 22893}, {'name': 'eradicator', 'center': [32309, 31283, -14], 'arrival': [32309, 31286, -14], 'exit': [32308, 31286, -14], 'exit_appearance': 22893}, {'name': 'outburst', 'center': [32234, 31284, -14], 'arrival': [32234, 31287, -14], 'exit': [32234, 31286, -14], 'exit_appearance': 22893}, {'name': 'world_devourer', 'center': [32271, 31347, -14], 'arrival': [32271, 31350, -14], 'exit': [32270, 31350, -14], 'exit_appearance': 23098}], 'entry': {'position': [33026, 31367, -8], 'appearance': 10228}, 'yana_approach': {'position': [32201, 32304, -6], 'appearance': 8309}, 'destabilizer': {'position': [32245, 31244, -14], 'appearance': 8911, 'arrival': [32244, 31244, -14], 'source': 'content/world/placements/region-z14-x125-y122.b3', 'sha256': '7428566700a7797e6b7192751f44a0964e148c53844be8480f32ab8242314367'}}

def pos(p):return {'x':p[0],'y':p[1],'floor':p[2]}

# Crackler room (Crystal actions_cracklers_lever.lua). The lever is bound by position: the
# donor's action id 14326 is in neither our map facts nor the donor map.
CRACKLER_LEVER=(32079,31312,-13)
CRACKLER_PLAYERS=[(32079,y,-13) for y in range(31313,31318)]
CRACKLER_MONSTERS=[(32200,31322),(32202,31327),(32199,31330),(32201,31334),(32207,31335),(32211,31334),(32215,31332),(32208,31327),(32207,31323),(32213,31323)]
CRACKLER_PAD_SETS=[[(32197,31322),(32202,31328),(32208,31324),(32210,31334)],
    [(32202,31325),(32201,31334),(32215,31332),(32208,31320)],
    [(32199,31329),(32207,31335),(32208,31327),(32213,31322)],
    [(32203,31319),(32205,31325),(32212,31330),(32219,31328)]]
def crackler_encounter():
    arrival=(32219,31325,-14)
    return {'minimum_level':0,'players':[{'from':pos(p),'to':pos(arrival)} for p in CRACKLER_PLAYERS],
        'monsters':[{'creature':'oteryn:creature.crackler','position':pos((x,y,-14))} for x,y in CRACKLER_MONSTERS],
        'room_min':pos((32192,31311,-14)),'room_max':pos((32225,31343,-14)),
        'phase':{'crackler_vortex':{'exit':pos((32078,31320,-13)),'limit_ms':900000,'minimum_players':4,'rotation_ms':10000,
            'pad_sets':[[pos((x,y,-14)) for x,y in tiles] for tiles in CRACKLER_PAD_SETS],
            'pad_active_item':23471,'pad_idle_item':23051,'polarized_creature':'oteryn:creature.depolarized_crackler',
            'kills':10,'transition':'oteryn:quest-transition/heart-destruction/crackler-charges'}}}
def counter(i):return 'oteryn:quest-progress/questpc7/heart/boss_'+str(i)
def state(key,lo,hi,value,preserve=False):
    row={'track':key,'minimum':lo,'maximum':hi,'set':value}
    if preserve:row['preserve']=True
    return row

def build(root,inputs,pin):
    path='content/quests/definitions/quests-00100-00199.json';raw=(root/path).read_bytes()
    index,definition=next((i,r['definition']) for i,r in enumerate(json.loads(raw)['records']) if r['definition']['identity']['key']==QUEST)
    recipe=definition['oteryn_recipe']['payload']['recipe']
    if [(s['kind'],s['count']) for s in recipe['stages']] != [('explore',1),('use',1)]+[('kill',1)]*6+[('talk',1),('complete',1)]:raise ValueError('QUESTPC7_HEART_RECIPE_DRIFT')
    canonical=f'canonical:{path}:1#/records/{index}/definition:sha256:{source_shard_digest(raw)}'
    def sources(p):
        region=f'content/world/placements/region-z{-p[2]:02}-x{p[0]//256}-y{p[1]//256}.b3'
        return [canonical,region+':1:sha256:'+hashlib.sha256((root/region).read_bytes()).hexdigest(),
            f'crystal:{pin}:data-global/scripts/quests/heart_of_destruction/actions_anomaly_lever.lua:1-39:sha256:b552a05e52be2c70c107ea0a1034710c081f3ac03ebfff98a8f957478abbc831']
    def cb(name,trigger,p,appearance,storage,message,target):
        return {'key':'oteryn:quest-callback/questpc7-heart-'+name,'quest':QUEST,'trigger':trigger,
            'selector':{'position':pos(p),'appearance':appearance,'unique':None,'action':None},
            'lever':None,'reversible':False,'passages':[],'teleport':pos(target),'storage':storage,
            'minimum_level':None,'experience':None,'monk_reward':None,'offerings':[],
            'item_on_target':None,'return_on_failure':False,'failure_message':None,
            'requirements':{'min_level':150,'premium':True,'completed_quests':[]},
            'success_message':message,'sources':sources(p)}
    entry=DATA['entry'];device=DATA['destabilizer'];bosses=DATA['bosses']
    worlds=[cb('entry','step_in',entry['position'],entry['appearance'],[state(TRACK,-1,-1,0)],'You enter the Otherworld expedition through the Zao breach.',device['arrival'])]
    row=cb('destabilizer','use',device['position'],device['appearance'],[state(TRACK,0,0,1),state(PASSAGES,-1,-1,0),state(counter(0),-1,-1,0)],'The Destruction Destabilizer secures the expedition route.',bosses[0]['arrival'])
    row['lever']=[8911,8912];worlds.append(row)
    for i,b in enumerate(bosses):
        storage=[state(TRACK,1,1,2 if i==5 else 1,i!=5),state(PASSAGES,i,i,i+1),state(counter(i),1,1,1,True)]
        if i<5:storage.append(state(counter(i+1),-1,-1,0))
        worlds.append(cb('passage-'+str(i),'step_in',b['exit'],b['exit_appearance'],storage,'The breach boss is defeated. The expedition continues.',DATA['yana_approach']['position'] if i==5 else bosses[i+1]['arrival']))
    # The lever carries no quest storage, level or Premium gate in the donor.
    row=cb('crackler-lever','use',CRACKLER_LEVER,8911,[],None,CRACKLER_LEVER)
    row.update(lever=[8911,8912],reversible=True,teleport=None,requirements=None,effects={'encounter':crackler_encounter()})
    row['sources']=row['sources'][:2]+[
        'crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/heart_of_destruction/actions_cracklers_lever.lua:1-207:sha256:ed49ca564b42f746f73a2de879af8138e266de2ba7e9216b2d28a3be48a4dd3c']
    worlds.append(row)
    objectives=[]
    for i,b in enumerate(bosses):
        center=b['center'];objectives.append({'key':'oteryn:quest-death/questpc7-heart-'+b['name'],'quest':QUEST,'creature':'oteryn:creature.'+b['name'],'stage':PASSAGES,'stage_value':i,'counter':counter(i),'required':1,'minimum':pos((center[0]-8,center[1]-8,center[2])),'maximum':pos((center[0]+8,center[1]+8,center[2])),'guardian':{'position':pos(center),'respawn_ms':60000},'sources':sources(center)})
    rupture = next(row for row in objectives if row['creature'] == 'oteryn:creature.rupture')
    def spawn(creature, x, y):
        return {'creature': 'oteryn:creature.' + creature, 'position': pos((x, y, -14))}
    rupture['guardian']['linked_waves'] = {
        'thresholds': [80, 60, 40, 25, 10],
        'companions': [spawn('spark_of_destruction', x, y)
                       for x, y in [(32331, 31254), (32338, 31254), (32330, 31250), (32338, 31250)]],
        'gate': spawn('damage_resonance', 32332, 31250),
        'heal': [4000, 4000],
    }
    source_root = 'crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/heart_of_destruction/'
    rupture['sources'].extend([
        'https://tibia.fandom.com/wiki/Heart_of_Destruction_Quest/Spoiler#Rupture_(Zao)',
        source_root + 'creaturescripts_rupture_resonance.lua:1-40:sha256:1b56eafa677fc7a5503214bbe5cb99e5a342b496c6f555efd225bfc8ab32b1ae',
        source_root + 'creaturescripts_rupture_heal.lua:3-13:sha256:93a333558e110b20234d961a18f351b38ca9d15a24bf57a8c0d6ba9785b3dbe5',
    ])
    source='data-global/npc/yana.lua'
    reward={'key':'oteryn:quest-reward/questpc7-heart-yana','quest':QUEST,'npc':'oteryn:npc.yana','keywords':['worth'],'topic':0,'next_topic':0,'storage':[state(TRACK,2,2,3),state(PASSAGES,6,6,6,True)],'take':[],'give':{'item':'oteryn:item.tibia.i22721','count':5,'contents':[]},'outfit':None,'achievement':'oteryn:achievement/ender_of_the_end','completes':True,'reply':['I see, you disrupted the Heart of Destruction, defeated the World Devourer and bought our world some time. You are truly worthy. ...','You receive five Gold Tokens and learn Powerful Strike, Void, Vampirism and Epiphany.'],'requirements':{'min_level':150,'premium':True,'completed_quests':[]},'sources':[canonical,f'crystal:{pin}:{source}:185-187:sha256:'+hashlib.sha256(inputs[source]).hexdigest()]}
    reward['sources'].extend([
        'https://tibia.fandom.com/wiki/Heart_of_Destruction_Quest/Spoiler#Reward_room',
        'https://tibia.fandom.com/wiki/Yana/Transcripts (npc-offers/r4_heart_of_destruction.json)',
    ])
    return worlds,objectives,[reward]

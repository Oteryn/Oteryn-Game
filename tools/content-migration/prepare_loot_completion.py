"""Apply revision-pinned loot proposals to independent copies of changed bundles.

No network, source evaluator, Git mutation or native identity allocation. The packet
is evidence input; exact unchanged input index and four-file bundle digests guard
all replacements. Unrelated stats, attacks, mechanics and dependency data survive.
"""
from __future__ import annotations
import argparse, copy, hashlib, json, re, sys
from fractions import Fraction
from collections import Counter,defaultdict
from pathlib import Path

def read(path): return json.loads(Path(path).read_text())
def sha(path): return hashlib.sha256(Path(path).read_bytes()).hexdigest()
def digest(directory):
 h=hashlib.sha256()
 for name in ('monster.json','dependencies.json','catalog.json','manifest.json'):
  data=(directory/name).read_bytes();h.update(f'{name}\0{len(data)}\0'.encode()+data)
 return h.hexdigest()
def percent(ppm): return ppm/10000

def apply_loot_updates(monster,catalog,manifest,proposals):
 """Pure checked data mutation, preserving all non-loot monster content."""
 monster,catalog,manifest=copy.deepcopy(monster),copy.deepcopy(catalog),copy.deepcopy(manifest)
 sources=manifest['sources'];rows=manifest['entries'];changed=[];flags=['WIKI_LOOT_ESTIMATE']
 def source_index(source):
  if source not in sources:sources.append(copy.deepcopy(source))
  return sources.index(source)
 def wiki_row(p,index,field,destination,resolution):
  rows.append({'source_index':source_index(p['wiki_source']),'source_file':p['wiki_source']['title'],'source_line':p['wiki_line'],'source_field':field,'kind':'field','status':'mapped','destination':destination,'resolution':resolution})
 for p in proposals:
  if type(p['times']) is not int or type(p['kills']) is not int or not 0 < p['times'] <= p['kills']:
   raise ValueError('Wiki observed drop count/kills are invalid')
  share=len(p.get('probability_share_ids',[1])); denominator=p['kills']*share
  if share<1:raise ValueError('empty probability share')
  quotient,remainder=divmod(p['times']*1000000,denominator)
  expected_ppm=quotient+int(2*remainder>denominator or (2*remainder==denominator and quotient%2==1))
  if Fraction(str(p['after']['probability_percent']))*10000!=expected_ppm or expected_ppm<1:
   raise ValueError('proposal probability is not exact half-even 1ppm source estimate')
  if not 1<=p['after']['min_count']<=p['after']['max_count']:
   raise ValueError('invalid observed count range')
  if p['kind']=='REPLACE_SUPPORTED_WIKI_ESTIMATE':
   index=p['entry_index'];entries=monster['loot']['entries']
   if entries[index]!=p['before']:raise ValueError(f"{p['monster']}: current loot differs from checked before entry {index}")
   if p['before']['item']!=p['after']['item']:raise ValueError('replacement cannot change exact Item reference')
   source=next((r for r in rows if r.get('source_field')==p['source_field'] and r.get('destination')==f'/monster/loot/entries/{index}' and r.get('status')=='mapped'),None)
   if source is None:raise ValueError('source declaration pairing is absent')
   entries[index]=copy.deepcopy(p['after'])
   source['resolution']+=f" Existing donor probability/count retained in completion ledger; adopted pinned Wiki estimate {p['times']} drops/{p['kills']} kills, {p['version']}, revision {p['wiki_source']['revision_id']}; rounded half-even to 1ppm."
   for field in ('probability_percent','min_count','max_count'):
    if p['before'][field]!=p['after'][field]:
     wiki_row(p,index,'Loot2.'+p['wiki_item']+('.amount' if field!='probability_percent' else ''),f'/monster/loot/entries/{index}/{field}',f"Pinned source {p['times']} observed drops/{p['kills']} kills; amount {p['after']['min_count']}-{p['after']['max_count']}; prior donor value {p['before'][field]}; estimate rounded half-even to 1ppm.")
  elif p['kind']=='ADD_SUPPORTED_WIKI_OBSERVATION':
   if 'loot' not in monster:
    identity=monster['creature']['identity']; key=identity['key'].replace('creature/','loot/',1)
    if key==identity['key']:raise ValueError('cannot derive established source-scoped loot key')
    monster['loot']={'identity':{'key':key,'revision':identity['revision']},'algorithm':'IndependentBernoulli','entries':[]}
    monster['creature']['loot']={'family':'Loot',**monster['loot']['identity']}
   entries=monster['loot']['entries']
   if any(e['item']==p['after']['item'] for e in entries):raise ValueError('addition duplicates an existing exact Item reference')
   index=len(entries);entries.append(copy.deepcopy(p['after']))
   ref=p['after']['item']
   if ref not in catalog['definitions']:catalog['definitions'].append(copy.deepcopy(ref))
   evidence=p.get('item_page_evidence') or {}
   for page in [evidence,*evidence.get('variants',[])]:
    if all(k in page for k in ('page_title','page_id','cut_revision_id','cut_content_sha256')):
     source_index({'kind':'mediawiki','api':'https://tibia.fandom.com/api.php','title':page['page_title'],'page_id':page['page_id'],'revision_id':page['cut_revision_id'],'content_sha256':page['cut_content_sha256']})
   if p['classification']=='LOW_CONFIDENCE_WIKI_ADDITION':flags.append('LOW_CONFIDENCE_WIKI_LOOT')
   number=ref['key'].rsplit('/',1)[1]
   wiki_row(p,index,'Loot2.'+p['wiki_item']+('#'+number if len(p['probability_share_ids'])>1 else ''),f'/monster/loot/entries/{index}',f"Pinned Wiki observation: {p['times']} drops/{p['kills']} kills in version {p['version']}, exact accepted ItemID {number}; {len(p['probability_share_ids'])} explicitly resolved source variant(s), equal probability share; rounded half-even to 1ppm. {p['classification']}. Full original evidence retained in completion packet.")
  else:raise ValueError('unknown patch kind')
  changed.append(p)
 entries=monster['loot']['entries'];order=sorted(range(len(entries)),key=lambda n:entries[n]['probability_percent']);moved={old:new for new,old in enumerate(order)};entries[:]=[entries[i] for i in order]
 for row in rows:
  match=re.fullmatch(r'/monster/loot/entries/(\d+)(/.*)?',row.get('destination',''))
  if match:row['destination']=f'/monster/loot/entries/{moved[int(match[1])]}{match[2] or ""}'
 return monster,catalog,manifest,sorted(set(flags))

def prepare(baseline,index_path,packet_path,output):
 baseline,index_path,packet_path,output=map(Path,(baseline,index_path,packet_path,output))
 packet=read(packet_path);index=read(index_path)
 if sha(index_path)!=packet['baseline_index_sha256']:raise ValueError('baseline index differs from checked packet')
 by_name={r['monster']:r for r in index['monsters']};grouped=defaultdict(list)
 for p in packet['proposals']:grouped[p['monster']].append(p)
 if output.exists() and any(output.iterdir()):raise ValueError('output must be fresh to avoid mixing candidate evidence')
 output.mkdir(parents=True,exist_ok=True);changed=[]
 for slug,proposals in sorted(grouped.items()):
  source=baseline/slug
  if digest(source)!=by_name[slug]['sha256']:raise ValueError(slug+': baseline bundle digest differs')
  original={name:read(source/name) for name in ('monster.json','dependencies.json','catalog.json','manifest.json')}
  m,c,f,flags=apply_loot_updates(original['monster.json'],original['catalog.json'],original['manifest.json'],proposals)
  out=output/slug;out.mkdir()
  for name,data in [('monster.json',m),('dependencies.json',original['dependencies.json']),('catalog.json',c),('manifest.json',f)]:
   (out/name).write_text(json.dumps(data,indent=2,ensure_ascii=False)+'\n')
  if original['monster.json']['creature']['stats']!=m['creature']['stats']:raise ValueError('unrelated stats changed')
  if original['dependencies.json']!=read(out/'dependencies.json'):raise ValueError('unrelated dependencies changed')
  by_name[slug]['sha256']=digest(out)
  by_name[slug]['completion_flags']=sorted(set(by_name[slug].get('completion_flags',[])+flags))
  changed.append({'monster':slug,'completion_flags':flags,'before_entries':len(original['monster.json'].get('loot',{}).get('entries',[])),'after_entries':len(m['loot']['entries']),'bundle_sha256':digest(out)})
 return index,{'schema':'OTERYN_CHECKED_LOOT_COMPLETION_RESULT/v1','packet_sha256':sha(packet_path),'index_input_sha256':sha(index_path),'changed_monsters':len(changed),'proposal_counts':dict(Counter(p['kind'] for p in packet['proposals'])),'changed':changed,'preserved_unrelated_stats_and_dependencies':True,'runtime_verified':False}


def apply_world(root, packet, check=False):
    """Generate only the creature Loot bindings and canonical Loot shards."""
    loot_root = root / 'content/loot'
    index_path = loot_root / 'index.json'
    index = read(index_path)
    loot_shards = {root / name: read(root / name) for name in index['shards']}
    creature_shards = {path: read(path) for path in sorted((root / 'content/creatures/definitions').glob('creatures-*.json'))}
    items = {entry['definition']['identity']['key']: entry['definition']['identity']
             for path in sorted((root / 'content/items/definitions').glob('items-*.json'))
             for entry in read(path)['records']}

    def definitions(shards):
        result = {}
        for path, shard in shards.items():
            for record in shard['records']:
                definition = record['definition']
                key = definition['identity']['key']
                if key in result:
                    raise ValueError(f'Duplicate definition {key}')
                result[key] = (path, definition)
        return result

    creatures = definitions(creature_shards)
    tables = definitions(loot_shards)
    if len(tables) != index['record_count']:
        raise ValueError('Loot shard count disagrees with the family index')
    changed, new_tables = _complete_world_loot(packet, creatures, tables, items, check)

    def validate_entries(entries):
        for row in entries:
            item = row['item']
            if items.get(item['key']) != item:
                raise ValueError(f"Loot names undefined exact Item {item['key']}@{item['revision']}")
            yield 1
            yield from validate_entries(row.get('children', []))

    all_tables = [table for _, table in tables.values()] + [record['definition'] for record in new_tables]
    rolls = sum(count for table in all_tables for count in validate_entries(table['entries']))
    output = {path: (creature_shards if path in creature_shards else loot_shards)[path] for path in changed}
    superseded = None
    if new_tables:
        superseded = root / index['shards'][-1]
        shard = loot_shards[superseded]
        shard['records'].extend(new_tables)
        start, count = shard['shard']['start'], len(shard['records'])
        if count > index['shard_size']:
            raise ValueError('Completion exceeds the final Loot shard capacity')
        end = start + count - 1
        shard['shard'].update(count=count, end=end)
        path = loot_root / f'loot-{start:05d}-{end:05d}.json'
        if path.exists():
            raise ValueError(f'New Loot shard already exists: {path}')
        index['shards'][-1] = path.relative_to(root).as_posix()
        index['record_count'] = len(all_tables)
        output.pop(superseded, None)
        output.update({path: shard, index_path: index})
    for path, document in sorted(output.items()):
        path.write_text(json.dumps(document, ensure_ascii=False, sort_keys=True, separators=(',', ':')) + '\n')
    if superseded is not None:
        superseded.unlink()
    return dict(completed=len(packet['completed']), added_rolls=sum(len(row['entries']) for row in packet['completed'].values()),
                resolved_item_references=rolls, canonical_loot_tables=len(all_tables), check=check)


def _complete_world_loot(packet, creatures, tables, items, check):
    excluded = [key for keys in packet['excluded'].values() for key in keys]
    if (packet['schema'] != 'OTERYN_T2_LOOT_COMPLETION/v1'
            or packet['completed_count'] != len(packet['completed'])
            or packet['excluded_count'] != len(excluded)
            or packet['candidate_count'] != len(excluded) + len(packet['completed'])
            or len(set(excluded)) != len(excluded) or set(excluded) & packet['completed'].keys()):
        raise ValueError('Invalid world loot completion packet')
    loot_owners = Counter(creature['loot']['key'] for _, creature in creatures.values() if creature['loot'])
    changed = set()
    new_tables = []
    for key, completion in sorted(packet['completed'].items()):
        creature_path, creature = creatures[key]
        before = completion['before_ref']
        target = before or dict(family='Loot', key=key.replace(':creature.', ':loot.creature.', 1),
                                revision=creature['identity']['revision'])
        if target['key'] == key or creature['loot'] != (target if check else before):
            raise ValueError(f'Creature Loot binding differs from packet for {key}')
        if loot_owners[target['key']] != int(bool(before) or check):
            raise ValueError(f'Loot table is shared or already referenced for {key}')
        additions = []
        for row in completion['entries']:
            item_key = f"oteryn:item.tibia.i{row['item_id']}"
            if item_key not in items:
                raise ValueError(f'{key} names undefined {item_key}')
            if row['en_item']['value'] != row['item_id']:
                raise ValueError(f'Wiki Item identity differs for {key}: {item_key}')
            if not (1 <= row['min_count'] <= row['max_count'] <= 65535 and 1 <= row['probability_ppm'] <= 1000000):
                raise ValueError(f'Invalid Loot roll for {key}: {item_key}')
            for donor in row['donors']:
                if (donor['item_id'], donor['min_count'], donor['max_count'], donor['denominator'], donor['chance'] * 10) != (
                        row['item_id'], row['min_count'], row['max_count'], 100000, row['probability_ppm']):
                    raise ValueError(f'Donor values disagree for {key}: {item_key}')
            if not row['donors']:
                raise ValueError(f'Missing source for {key}: {item_key}')
            additions.append(dict(item=items[item_key], min_count=row['min_count'], max_count=row['max_count'],
                                  probability_ppm=row['probability_ppm']))
        if not additions:
            raise ValueError(f'Empty completion for {key}')
        if before or check:
            path, table = tables[target['key']]
            if table['identity'] != target or table['algorithm'] != 'IndependentBernoulliPpm':
                raise ValueError(f'Unsupported Loot table for {key}')
            prior = table['entries'][:completion['before_count']] if check else table['entries']
            prior_table = {**table, 'entries': prior} if before else None
        else:
            if target['key'] in tables:
                raise ValueError(f'New Loot identity already exists for {key}')
            table = dict(identity=target, kind='Loot', algorithm='IndependentBernoulliPpm', entries=[])
            prior, prior_table = [], None
        digest = hashlib.sha256(json.dumps(prior_table, sort_keys=True).encode()).hexdigest()
        if digest != completion['before_digest'] or len(prior) != completion['before_count']:
            raise ValueError(f'Existing Loot differs from packet for {key}')
        keys = [row['item']['key'] for row in additions]
        if len(set(keys)) != len(keys) or set(keys).intersection(row['item']['key'] for row in prior):
            raise ValueError(f'Completion repeats a Loot item for {key}')
        if check:
            if table['entries'] != prior + additions:
                raise ValueError(f'Generated Loot missing or different for {key}')
        else:
            table['entries'] = prior + additions
            if before:
                changed.add(path)
            else:
                new_tables.append({'definition': table})
                creature['loot'] = target
                changed.add(creature_path)
    return changed, new_tables


def replay_world_loot(records, item_records, packet):
    """Replay the source-reviewed overlay on in-memory WorldProject definitions."""
    creatures, tables = {}, {}
    for record in records:
        identity = record['identity']
        family = identity['family']
        if family in ('Creature', 'Loot'):
            family_records = creatures if family == 'Creature' else tables
            key = identity['key']
            if key in family_records:
                raise ValueError(f'Duplicate definition {key}')
            family_records[key] = (None, record)
    items = {record['identity']['key']: record['identity'] for record in item_records}
    _, new_tables = _complete_world_loot(packet, creatures, tables, items, check=False)
    records.extend(row['definition'] for row in new_tables)


def main():
 if sys.argv[1:2] == ['world']:
  parser = argparse.ArgumentParser(description='Generate or check the source-reviewed canonical Loot changes.')
  parser.add_argument('--root', type=Path, required=True)
  parser.add_argument('--packet', type=Path, required=True)
  parser.add_argument('--check', action='store_true')
  args = parser.parse_args(sys.argv[2:])
  print(json.dumps(apply_world(args.root, read(args.packet), args.check)))
  return
 p=argparse.ArgumentParser(description=__doc__)
 for field in ('baseline','index','packet','output'):p.add_argument('--'+field,type=Path,required=True)
 args=p.parse_args();index,result=prepare(args.baseline,args.index,args.packet,args.output)
 (args.output.parent/'loot-patched-index.json').write_text(json.dumps(index,indent=2,ensure_ascii=False)+'\n')
 (args.output.parent/'loot-applied-receipt.json').write_text(json.dumps(result,indent=2,ensure_ascii=False)+'\n')
 print(json.dumps({k:v for k,v in result.items() if k!='changed'}))
if __name__=='__main__':main()

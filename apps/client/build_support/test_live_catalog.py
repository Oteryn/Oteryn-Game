"""Regression test for OTUI import and editor publication without a client."""
import json
from pathlib import Path
import tempfile
from watch_otui import run, publish

with tempfile.TemporaryDirectory() as d:
    live = Path(d)
    source = live/'modules/game_quickloot/quickloot.otui'
    source.parent.mkdir(parents=True)
    source.write_text('NewMainWindow\n  id: main\n  size: 744 488\n  Panel\n    id: list\n    size: 278 240\n    @onClick: custom()\n')
    sheet = live/'widget-styles.json'
    sheet.write_text('{"exit.panel":{"width":422}}')
    run(live,live,True)
    result = json.loads(sheet.read_bytes())
    assert result['window.quick_loot']==dict(width=744,height=488)
    assert result['quick_loot.left']['width']==278
    assert result['exit.panel']['width']==422
    catalog=json.loads((live/'otui-catalog.json').read_bytes())
    entry=catalog['game_quickloot/quickloot.otui']
    assert len(entry['nodes'])==2 and entry['unbound']==1
    assert entry['nodes'][1]['rect']==[None,None,278,240]
    assert entry['nodes'][1]['props']['@onClick']=='custom()'
    old=sheet.read_bytes()
    sheet.write_bytes(b'{}')
    try:
        publish(sheet,old,b'bad')
    except RuntimeError:
        pass
    else:
        raise AssertionError('overwrote a concurrent edit')
    assert sheet.read_bytes()==b'{}'
print('PASS editor catalogue, dimensions, inert events, manual overrides and write conflicts')

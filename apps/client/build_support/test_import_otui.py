"""Run from apps/client with Python 3.9+ and rustc on PATH."""
import tempfile,os,subprocess,json
from pathlib import Path
src=Path('build_support/otui.rs').resolve()
with tempfile.TemporaryDirectory() as d:
    w=Path(d)
    entry=w/'emit.rs'
    entry.write_text('#[path=r"'+src.as_posix()+'"] mod otui; fn main(){otui::emit().unwrap()}')
    exe=w/'emit.exe'
    subprocess.run(['rustc','--edition','2024',str(entry),'-o',str(exe)],check=True)
    env=dict(os.environ,OUT_DIR=d)
    env.pop('OTERYN_OTUI_ROOT',None)
    def run():
        subprocess.run([str(exe)],env=env,stdout=subprocess.DEVNULL,check=True)
        return (w/'sidebar.rs').read_text()
    default=run()
    import import_otui as importer
    sample={}
    for name,source in {
        "data/styles/mini.otui":"MiniWindow < UIWindow\n  width: 184\n  UIWidget\n    id: miniwindowScrollBar\n    step: 17",
        "game_battle/battle.otui":"MiniWindow\n  id: battleWindow\n  height: 141"
    }.items():
        sample[name]={"nodes":importer.parse(source)[0]}
    importer.resolve(sample)
    layout,links,missed=importer.bind(sample,"MiniWindow\n  id: battleWindow\n  size: 1 1\n  UIWidget\n    id: miniwindowScrollBar\n    step: 1")
    assert not missed and "size: 184 141" in layout and "step: 17" in layout
    assert len(links[0]["origins"])==2 and links[1]["file"]=="data/styles/mini.otui"
    root=w/'test'
    env['OTERYN_OTUI_ROOT']=str(root)
    file=root/'modules/game_console/console.otui'
    file.parent.mkdir(parents=True)
    file.write_text('ConsoleTabBarButton < UIButton\n  size: 96 18\n')
    assert run()==default
    file.write_text('ConsoleTabBarButton < UIButton\n  size: 118 18\n')
    assert run()!=default
    file.write_text('BaseTab < UIButton\n  size: $defaultTab\n  $hover:\n    opacity: 1\nConsoleTabBarButton < BaseTab\n  @onClick: |\n    bad: never_execute()\n')
    styles=root/'data/styles'
    styles.mkdir(parents=True)
    (styles/'vars.otui').write_text('&defaultTab: 118 18\n')
    assert run()!=default
    nodes=json.loads((w/'otui-import/catalog.json').read_text(encoding="utf8"))['game_console/console.otui']['nodes']
    assert nodes[-1]['effective']['size']=='118 18'
    assert nodes[-1]['conditions']==[{'when':'$hover','props':{'opacity':'1'}}]
    assert 'bad' not in nodes[-1]['effective']
    file.write_text('ConsoleTabBarButton < UIButton\n  size: 96 18\n  color: #777777\n  $hover !disabled:\n    color: #abcdefff\n  $checked:\n    text-offset: 1 -1\n')
    assert run()!=default
    probe=w/'check.rs'
    probe.write_text('include!("otui-import/captions.rs"); fn main(){let t=TAB_CAPTIONS.unwrap(); assert_eq!(t[1].0,[171,205,239,255]); assert_eq!(t[5].1,[1,-1]); assert_eq!(t[9].0,[119,119,119,255]);}')
    subprocess.run(['rustc','--edition','2024',str(probe),'-o',str(w/'check.exe')],check=True)
    subprocess.run([str(w/'check.exe')],check=True)
    file.write_text('ConsoleTabBarButton < UIButton\n  size: 96 18\nConsoleTabBarButton < UIButton\n  size: 70 18\n')
    assert subprocess.run([str(exe)],env=env,capture_output=True).returncode!=0
    base='ConsoleTabBarButton < UIButton\n  size: 96 18\nPanel\n  id: consolePanel\n'
    entries=[("toggleChat","toggleChat()"),("channelsButton","g_game.requestChannels()"),
             ("ignoreButton","onClickIgnoreButton()"),("sayModeButton","sayModeChange()"),
             ("closeChannelButton","removeCurrentTab()")]
    def controls(rows):
        return base+''.join(f'  Button\n    id: {key}\n    @onClick: {callback}\n' for key,callback in rows)
    file.write_text(controls(entries))
    generated=run()
    assert 'Some(&[("toggleChat","Toggle"),("channelsButton","Channels")' in generated
    assert len(json.loads((w/'otui-import/report.json').read_text())['native_clicks'])==5
    anchored=controls(entries)
    for k,right in [('channelsButton','closeChannelButton'),('closeChannelButton','ignoreButton'),('ignoreButton','outside')]:
        anchored=anchored.replace('id: '+k+'\n','id: '+k+'\n    anchors.right: '+right+'.left\n')
    file.write_text(anchored)
    assert 'Some(["channelsButton","closeChannelButton","ignoreButton"])' in run()
    file.write_text(anchored.replace('outside.left','channelsButton.left'))
    assert 'CONSOLE_ORDER: Option<[&str;3]> = None' in run()
    for invalid in [controls(entries[:-1]),controls(entries+entries[:1]),
                    controls(entries).replace('toggleChat()', 'unrecognized()'),
                    controls(entries).replace('toggleChat()', 'toggleChat()\n    @onClick: toggleChat()')]:
        file.write_text(invalid)
        assert run()==default
    print("PASS OTUI geometry, conditions, reordered clicks, incomplete, duplicate, unknown callbacks")

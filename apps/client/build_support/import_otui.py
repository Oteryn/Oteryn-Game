"""Import OTUI declarations. No Lua evaluation or texture extraction."""
import argparse
import json
from pathlib import Path
import re

def parse(source):
    nodes, stack, warnings = [], [], []
    block = None
    for line, raw in enumerate(source.splitlines(),1):
        text = raw.strip()
        if not text or text.startswith(("//","#","-- ")):
            continue
        indent = len(raw)-len(raw.lstrip())
        if block is not None and indent > block:
            continue
        block = None
        while stack and stack[-1]["indent"] >= indent:
            stack.pop()
        parent = stack[-1] if stack else None
        if parent and parent["kind"].startswith("@"):
            continue
        key, colon, val = text.partition(":")
        if not parent and key.startswith("&") and colon and val.strip():
            nodes.append(dict(kind=key,name=key,indent=indent,line=line,path=[],
                              parent=None,index=len(nodes),props={"value":val.strip()},lines={"value":line}))
            continue
        if colon and val.strip() and parent:
            if val.strip() in {"|", "|-", "|+", ">"}:
                block = indent
            key = key.strip()
            if key in parent["props"]:
                warnings.append([line,"repeated attribute",key])
            parent["props"][key] = val.strip()
            parent["lines"][key] = line
            continue
        kind = key.strip() if colon else text
        if not re.fullmatch(r"[!\w$@. -]+(?:\s*<\s*[\w.]+)?",kind):
            warnings.append([line,"unresolved",kind[:80]])
        name = kind.split(" < ")[0]
        path = parent["path"]+[parent["props"].get("id",parent["name"])] if parent else []
        node = dict(kind=kind,name=name,indent=indent,line=line,path=path,
                    parent=parent["index"] if parent else None,index=len(nodes),props={},lines={})
        if parent and kind.startswith("$"):
            parent.setdefault("states",[]).append(dict(when=kind,props=node["props"]))
        nodes.append(node)
        stack.append(node)
    for n in nodes:
        n["path"].append(n["props"].get("id",n["name"]))
    return nodes,warnings

BINDINGS = {
    "cooldownWindow":"game_cooldown/cooldown",
    "SpellGroupIcon":"game_cooldown/cooldown",
    "mainmappanel":"game_minimap/minimap",
    "mainhealthmanapanel":"game_healthinfo/healthinfo",
    "maininventorypanel":"game_inventory/inventory",
    "mainoptionspanel":"game_mainpanel/mainoptionspanel",
    "ContainerWindow":"game_containers/container",
    "battleWindow":"game_battle/battle",
    "skillsWindow":"game_skills/skills",
    "vipWindow":"game_viplist/viplist",
    "analyserSelector":"game_analyser/analyser",
    "consolePanel":"game_console/console",
    "unjustifiedPoints":"game_unjustifiedpoints/unjustifiedpoints",
}
ALIASES = {"analyserSelector":"analyserMiniWindow", "channelTab":"ConsoleTabBarButton",
           "channelArrow":"prevChannelButton", "channelTool":"closeChannelButton"}
for row in """quickLoot game_quickloot/quickloot main
rewardWall game_rewardwall/game_rewardwall rewardWallWindow
ruleViolation game_ruleviolation/ruleviolation ruleViolationWindow
stash game_stash/game_stash stashWindow
channels game_console/channelswindow channelsWindow
communication game_console/communicationwindow communicationWindow
wheel game_wheel/wheel wheelWindow
store game_store/game_store StoreWindow
cyclopedia game_cyclopedia/game_cyclopedia MainWindow
market game_market/t_market marketWindow
highscores game_highscore/game_highscore highscoresWindow
proficiency game_proficiency/proficiency weaponProficiencyWindow
imbuing game_imbuing/new_design/t_imbui imbuingWindow
prey game_prey/prey preyWindow
impactTarget game_analyser/styles/dpshpsTarget dspHpsWindow
lootTarget game_analyser/styles/lootTarget setLootTarget
supplyTarget game_analyser/styles/lootTarget setLootTarget
xpTarget game_analyser/styles/xpTarget setXpTarget
dropTarget game_analyser/styles/dropTarget window
analyserWindow game_analyser/styles/hunting huntingAnalyserMiniWindow
outfit data/styles/40-outfitwindow OutfitWindow""".splitlines():
    local, file, name = row.split()
    BINDINGS[local] = file
    ALIASES[local] = name

ALIASES.update(skillsWindow="skillWindow",unjustifiedPoints="unjustifiedPointsWindow")

def resolve(catalog):
    """Expand unambiguous style chains, keeping conditional properties separate."""
    globals_ = {}
    definitions = {}
    for file, module in catalog.items():
        local = {}
        for node in module["nodes"]:
            if node["parent"] is None and " < " in node["kind"]:
                local.setdefault(node["name"], []).append((file,node))
                if file.startswith("data/styles/"):
                    definitions.setdefault(node["name"], []).append((file,node))
            if node["parent"] is None and node["kind"].startswith("&"):
                globals_[node["kind"][1:]] = node["props"]["value"]
        module["_local"] = local

    for file,module in catalog.items():
        for n in module["nodes"]:
            props,states,origin,seen = {},[],{},set()
            chain = []
            key, node = file,n
            while (key,node["index"]) not in seen:
                seen.add((key,node["index"]))
                chain.append((key,node))
                base = node["kind"].split(" < ")[-1]
                matches = catalog[key]["_local"].get(base, definitions.get(base,[]))
                if len(matches)!=1:
                    break
                key,node = matches[0]
            for key,node in reversed(chain):
                props.update(node["props"])
                origin.update({k:(key,v) for k,v in node["lines"].items()})
                states.extend(node.get("states",[]))
            aliases = globals_ | {k[1:]:v for k,v in props.items() if k.startswith("&")}
            for k,v in props.items():
                visited=set()
                while v.startswith("$") and v[1:] in aliases and v not in visited:
                    visited.add(v)
                    v=aliases[v[1:]]
                props[k]=v
            n["bases"] = [(f,b["path"]) for f,b in chain[1:]]
            n["effective"]=props
            n["origin"]=origin
            n["conditions"]=states
    for module in catalog.values():
        del module["_local"]

def bind(catalog,template):
    nodes,warnings = parse(template)
    if warnings:
        raise ValueError(warnings)
    lines = template.splitlines(keepends=True)
    links,skipped = [],[]
    for n in nodes:
        path = n["path"]
        if path[0] not in BINDINGS:
            continue
        file = BINDINGS[path[0]]+".otui"
        source = catalog.get(file,{}).get("nodes",[])
        remote = [ALIASES.get(p,p) if i==0 or path[0]=="consolePanel" else p for i,p in enumerate(path)]
        if remote[-1]=="ConsoleTabBarButton":
            remote=remote[-1:]
        # Local children override the nearest inherited definition.
        if path==["battleWindow","filterSpacer"]:
            remote[-1]="Panel"
        if path[0]=="analyserWindow":
            remote[1:] = {("titleBar",):["miniwindowHeader"],
                          ("titleBar","menuButton"):["contextMenuButton"]
                          }.get(tuple(path[1:]),remote[1:])
        # Graph and target bar belong to Impact, not the hunting summary.
        if path in (["analyserWindow","graph"], ["analyserWindow","gauge"]):
            file = "game_analyser/styles/impact.otui"
            source = catalog.get(file,{}).get("nodes",[])
            remote = ["impactAnalyserMiniWindow", "contentsPanel",
                      "graphDpsPanel" if path[-1]=="graph" else "dpsBG"]
        candidates = [s for s in source if s["path"]==remote]
        if not candidates and len(remote)>1:
            parents = [s for s in source if s["path"]==remote[:1]]
            if len(parents)==1:
                for base_file,base_path in parents[0]["bases"]:
                    candidates = [s for s in catalog[base_file]["nodes"]
                                  if s["path"]==base_path+remote[1:]]
                    if candidates:
                        break
        for k,line in n["lines"].items():
            if k not in {"width","height","size","margin","margin-top","margin-bottom",
                         "margin-left","margin-right","cell-size","cell-spacing","num-columns","step"}:
                continue
            if len(candidates)!=1:
                skipped.append((file,path,k))
                continue
            src=candidates[0]
            props=src["effective"]
            keys=["width","height"] if k=="size" and k not in props else [k]
            val=" ".join(props.get(key,"") for key in keys)
            if k in ("width","height") and k not in props and "size" in props:
                pair=props["size"].split()
                if len(pair)==2:
                    val=pair[int(k=="height")]
                    keys=["size"]
            if not re.fullmatch(r"-?\d+(?: +-?\d+){0,3}",val):
                skipped.append((file,path,k))
                continue
            lines[line-1]=lines[line-1].split(":",1)[0]+": "+val+"\n"
            source_file,source_line=src["origin"][keys[0]]
            links.append(dict(file=source_file,source_line=source_line,target_line=line,
                              widget=path,prop=k,old=n["props"][k],value=val,origins=[src["origin"][key] for key in keys]))
    return "".join(lines),links,skipped

def caption_table(catalog):
    # Bits are hover, pressed, checked, disabled, on. No Lua evaluation.
    flags = {"hover":1, "pressed":2, "checked":4, "disabled":8, "on":16}
    tables={}
    for file,name in [("data/styles/10-buttons.otui","Button"),
                      ("game_console/console.otui","ConsoleTabBarButton")]:
        matches=[n for n in catalog.get(file,{}).get("nodes",[])
                 if n["parent"] is None and n["name"]==name and " < " in n["kind"]]
        if len(matches)!=1:
            continue
        node=matches[0]
        if "color" not in node["effective"]:
            continue
        rows=[]
        for mask in range(32):
            props=node["effective"].copy()
            for rule in node["conditions"]:
                tokens=rule["when"][1:].split()
                if tokens and all(t.lstrip("!") in flags and
                    bool(mask & flags[t.lstrip("!")]) != t.startswith("!") for t in tokens):
                    props.update(rule["props"])
            color=props["color"].strip("'\"")
            offset=props.get("text-offset","0 0").split()
            if not re.fullmatch(r"#[a-fA-F0-9]{6}(?:[a-fA-F0-9]{2})?",color) or len(offset)!=2:
                break
            rgba=bytes.fromhex(color[1:].ljust(8,"f"))
            opacity=float(props.get("opacity","1"))
            x,y=map(int,offset)
            if not (0<=opacity<=1 and -128<=x<=127 and -128<=y<=127):
                raise ValueError(f"{name} invalid caption style")
            rows.append([*rgba[:3],round(rgba[3]*opacity),x,y])
        if len(rows)==32:
            tables[name]=rows
    return tables

def caption_rust(tables):
    out=[]
    for name,const in [("Button","BUTTON"),("ConsoleTabBarButton","TAB")]:
        rows=tables.get(name)
        value="None" if not rows else "Some(["+",".join(
            f"([{r},{g},{b},{a}],[{x},{y}])" for r,g,b,a,x,y in rows)+"])"
        out.append(f"pub const {const}_CAPTIONS: Option<[([u8;4],[i8;2]);32]> = {value};")
    return "\n".join(out)+"\n"

# Only literal, known callbacks on known widget paths become native actions.
# No user-supplied expression or identifier is interpolated into Rust source.
CONSOLE = {
    "closeChannelButton": ("removeCurrentTab()", "Close"),
    "channelsButton": ("g_game.requestChannels()", "Channels"),
    "ignoreButton": ("onClickIgnoreButton()", "Ignore"),
    "sayModeButton": ("sayModeChange()", "SayMode"),
    "toggleChat": ("toggleChat()", "Toggle"),
}
FILTERS = "hidePlayers hideKnights hidePaladins hideDruids hideSorcerers hideMonks hideSummons hideNPCs hideMonsters hideSkulls hideParty hideMembersOwnGuild".split()

def console_order(catalog):
    # Follow the horizontal sibling chain. External neighbours end the strip.
    ids = ("closeChannelButton", "channelsButton", "ignoreButton")
    nodes = catalog.get("game_console/console.otui", {}).get("nodes", [])
    peers = [n for n in nodes if n["path"][:-1]==["consolePanel"] and n["path"][-1] in ids]
    if len(peers)!=3:
        return None
    following = {}
    for n in peers:
        right = n["effective"].get("anchors.right","")
        if not right.endswith(".left"):
            return None
        following[n["path"][-1]] = right[:-5]
    start=set(ids)-set(following.values())
    if len(start)!=1:
        return None
    order=[]
    key=start.pop()
    while key in following and key not in order:
        order.append(key)
        key=following[key]
    return order if len(order)==3 and key not in ids else None

def clicks(catalog):
    targets = {
        "CONSOLE": ("game_console/console.otui",
                    {("consolePanel", k):v for k,v in CONSOLE.items()}),
        "BATTLE": ("game_battle/battle.otui",
                   {("battleWindow","filterPanel",k):("modules.game_battle.onFilterButtonClick(self)", "Filter") for k in FILTERS}),
    }
    for kind,file,lo,hi in [("BAR","actionbar","LeftSliders","RightSliders"),
                            ("SIDE","sideactionbar","TopSliders","BottomSliders")]:
        targets[kind] = ("game_actionbar/otui/"+file+".otui",
                         {(lo if k in ("prev","first") else hi,k):
                          ("modules.game_actionbar.moveActionButtons(self)",k.title())
                          for k in ("prev","first","next","last")})
    routes,code=[],[]
    for group,(file,known) in targets.items():
        module=catalog.get(file,{"nodes":[],"warnings":[]})
        found={}
        duplicate=False
        for n in module["nodes"]:
            path=tuple(n["path"])
            if path not in known:
                continue
            if path in found:
                duplicate=True
            found[path]=n
        valid = not duplicate and found.keys()==known.keys() and all(
            n["props"].get("@onClick")==known[path][0] for path,n in found.items())
        if any(w[1]=="repeated attribute" and w[2] in ("id","@onClick") for w in module["warnings"]):
            valid=False
        value="None"
        if valid:
            pairs=[]
            for path,n in found.items():
                verb=known[path][1]
                routes.append([file,n["lines"]["@onClick"],path[-1],verb])
                pairs.append(f'("{path[-1]}","{verb}")')
            value="Some(&["+",".join(pairs)+"])"
        code.append(f"pub const {group}_CLICKS: Option<&[(&str,&str)]> = {value};")
    order=console_order(catalog)
    value="Some(["+",".join(json.dumps(k) for k in order)+"])" if order else "None"
    code.append(f"pub const CONSOLE_ORDER: Option<[&str;3]> = {value};")
    return routes,"\n".join(code)+"\n"

def messagebox(root):
    """Import the MIT UIMessageBox declaration, preserving its child tree.
    The original adds buttons through Lua. Bind only known native commands.
    """
    source=root/"data/styles/30-messageboxes.otui"
    if not source.is_file():
        return None
    lines=source.read_text(encoding="utf-8-sig").splitlines()
    start=lines.index("MessageBoxWindow < UIMessageBox")
    end=next((i for i in range(start+1,len(lines)) if lines[i] and not lines[i][0].isspace()),len(lines))
    body="\n".join(lines[start:end]).rstrip()
    nodes,errors=parse(body)
    children=[node["props"].get("id") for node in nodes if node["parent"]==0]
    if errors or not children or children[-1]!="holder" or not {"title","content","messageBoxSeparator"}.issubset(children):
        raise ValueError("Unsupported OTUI message box hierarchy")
    prefix="// Based on OTClient 4.2 data/styles/30-messageboxes.otui (MIT, OTCLIENT-LICENSE.txt)\n"
    slots="".join(f"    QtButton\n      id: {key}\n      width: {width}\n"
                  for key,width in [("cancel",80),("logout",90),("exit",100)])
    return prefix+body+"\n\n    // Native action bindings replace dynamic Lua callbacks.\n"+slots

def compass_layout(source, catalog, anchors):
    """Match complete, literal compass bindings to native minimap targets."""
    file = "game_minimap/minimap.otui"
    module = catalog.get(file, {})
    if module.get("warnings"):
        return {}
    rows = {r["index"]: r["rect"] for r in anchors.get(file, [])}
    names = dict(zip(("north","north-east","east","south-east","south","south-west","west","north-west"),
                     ("N","NE","E","SE","S","SW","W","NW")))
    lines = source.splitlines()
    result = {}
    for node in module.get("nodes", []):
        path = node["path"]
        if path[:2] != ["mainmappanel","rosePanel"]:
            continue
        rect = rows.get(node["index"])
        if path == ["mainmappanel","rosePanel","ambients","Button"]:
            if node["props"].get("@onClick") != "resetMap()":
                return {}
            name = "centre"
            parent = rows.get(node["parent"])
            if not parent or None in parent or not rect or None in rect:
                return {}
            rect = [parent[0]+rect[0], parent[1]+rect[1], *rect[2:]]
        elif path == ["mainmappanel","rosePanel","Button"]:
            if node["props"].get("@onClick") != "|":
                return {}
            start = node["lines"]["@onClick"]
            depth = len(lines[start-1]) - len(lines[start-1].lstrip())
            body = []
            for line in lines[start:]:
                if not line.strip():
                    continue
                if len(line) - len(line.lstrip()) <= depth:
                    break
                body.append(line.strip())
            match = re.fullmatch(r"onClickRoseButton\('([a-z-]+)'\)", " ".join(body))
            if not match or match[1] not in names:
                return {}
            name = names[match[1]]
        else:
            continue
        key = "Rose " + name
        if key in result or not rect or not all(type(v) is int for v in rect):
            return {}
        x,y,w,h = rect
        if x < 0 or y < 0 or w <= 0 or h <= 0 or x+w > 43 or y+h > 43:
            return {}
        result[key] = dict(left=x, top=y, width=w, height=h)
    return result if len(result) == 9 else {}


def equipment_layout(anchors):
    """Infer spacing only when all ten slots fit the expanded Bevy grid."""
    columns = (("amulet", "sword", "ring"), ("helmet", "armor", "legs", "boots"),
               ("backpack", "shield", "tools"))
    slots = {}
    for row in anchors.get("game_inventory/inventory.otui", []):
        path = row["path"]
        if len(path) != 3 or path[:2] != ["maininventorypanel", "onPanel"]:
            continue
        if path[2] in slots:
            return {}
        slots[path[2]] = row["rect"]
    for column in columns:
        for name in column:
            rect = slots.get(name)
            if not rect or rect[2:] != [34, 34] or None in rect:
                return {}
    x, y = slots["amulet"][0], slots["helmet"][1]
    dx = slots["helmet"][0] - x
    dy = slots["armor"][1] - y
    if not (34 <= dx <= 37 and 34 <= dy <= 37):
        return {}
    for i, column in enumerate(columns):
        top = y if i == 1 else y + 12 + dy - 34
        for j, name in enumerate(column):
            if slots[name][:2] != [x + i * dx, top + j * dy]:
                return {}
    return {"equipment.row": {"column_gap": dx - 34, "width": 34 + 2 * dx},
            "equipment.column": {"row_gap": dy - 34}}


def native_layout(anchors):
    """Match full OTUI paths. Unknown or ambiguous nodes retain native defaults."""
    sheet = {}
    def metric(group, child, axis, default=None):
        root=ALIASES.get(group, group)
        hits=[row["rect"][axis] for row in anchors.get(BINDINGS[group]+".otui", [])
              if row["path"]==([root, child] if child else [root])]
        return hits[0] if len(hits)==1 and isinstance(hits[0],int) and 1<=hits[0]<=4096 else default
    # Import the outer height only. The sidebar owns width and handles zoom.
    for group, target in (("skillsWindow","Skills"), ("vipWindow","VIP"),
                          ("battleWindow","Battle List"), ("ContainerWindow","Containers"),
                          ("analyserSelector","Analytics Selector")):
        height = metric(group,None,3)
        if height is not None:
            sheet[target]={"height":height}
    widths=[metric("quickLoot", k, 2, d) for k,d in zip(("list","filters","search"),(255,140,265))]
    for key,width in zip(("left","middle","right"),widths):
        sheet["quick_loot."+key]={"width":width}
    channels=[metric("channels","channelList",3,146),metric("channels","openPrivateChannelWith",3,16),
              metric("channels","buttonCancel",2,64)]
    sheet["openPrivateChannelWith"]={"height":channels[1]}
    sheet["channels.list_frame"]={"height":channels[0]}
    for group in ("quickLoot","rewardWall","stash","wheel","store","cyclopedia","market",
                  "highscores","proficiency","imbuing","outfit","prey","channels","ruleViolation"):
        w,h=metric(group,None,2),metric(group,None,3)
        if not w or not h: continue
        key={"quickLoot":"quick_loot","rewardWall":"reward_wall"}.get(group,group)
        targets={"channels":["channelsWindow"],"ruleViolation":["ruleViolationWindow"],
                 "cyclopedia":["window."+k for k in ("bestiary","cyclopedia","cyclopedia_items","cyclopedia_map","houses")]}
        for name in targets.get(group,["window."+key]):
            sheet[name]={"width":w,"height":h}
    code="pub const CHANNEL_SIZES:[f32;3]=["+",".join(str(x)+"." for x in channels)+"];"
    return code,sheet

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("root",type=Path)
    p.add_argument("--template",type=Path,default=Path(__file__).resolve().parents[1]/"src/bevy_shell/game_ui/sidebar.otui")
    p.add_argument("--out",type=Path,required=True)
    args=p.parse_args()
    catalog={}
    compass_source=""
    actions=[]
    for base in ["modules","data/styles"]:
        for f in sorted((args.root/base).rglob("*.otui")):
            name=f.relative_to(args.root/"modules" if base=="modules" else args.root).as_posix()
            # Some OTUI files have legacy encoded comments. Keep widget data strict.
            raw = f.read_bytes()
            try:
                source = raw.decode("utf-8-sig")
            except UnicodeDecodeError:
                source = b"".join(
                    b"\n" if line.lstrip().startswith(b"//") else line
                    for line in raw.splitlines(keepends=True)
                ).decode("utf-8-sig")
            if name == "game_minimap/minimap.otui":
                compass_source=source
            nodes,warnings=parse(source)
            catalog[name]=dict(nodes=nodes,warnings=warnings)
            for node in nodes:
                for k,v in node["props"].items():
                    if k.startswith("@"):
                        actions.append([name,node["lines"][k],k,v])
                if node["kind"].startswith("@"):
                    actions.append([name,node["line"],node["kind"],"multiline"])
    if not catalog:
        raise SystemExit("No OTUI input")
    resolve(catalog)
    out,links,skipped=bind(catalog,args.template.read_text(encoding="utf-8-sig"))
    from otui_anchors import resolve_anchors
    anchors, solved = resolve_anchors(catalog)
    code,sheet=native_layout(anchors)
    # The template has no window whose size is in the JSON files only.
    if not links and not any(name.startswith("window.") for name in sheet):
        raise SystemExit("No matching OTUI properties")
    args.out.mkdir(exist_ok=True,parents=True)
    box=messagebox(args.root)
    if box:
        (args.out/"messagebox.otui").write_bytes(box.encode("utf8"))
        license_path=args.root/"LICENSE"
        if license_path.is_file():
            (args.out/"OTCLIENT-LICENSE.txt").write_bytes(license_path.read_bytes())
    tables=caption_table(catalog)
    (args.out/"captions.rs").write_text(caption_rust(tables),encoding="utf8")
    routes,source=clicks(catalog)
    (args.out/"clicks.rs").write_text(source,encoding="utf8")
    bound={(r[0],r[1]) for r in routes}
    actions=[a for a in actions if (a[0],a[1]) not in bound]
    report=dict(clicks=len(routes),caption_styles=list(tables),files=len(catalog), nodes=sum(len(m["nodes"]) for m in catalog.values()),
                unresolved=sum(len(m["warnings"]) for m in catalog.values()),
                linked=len(links),changed=sum(i["value"]!=i["old"] for i in links),
                skipped=len(skipped),events_to_review=len(actions))
    report["anchors"] = solved
    # The live inspector retains all nodes, including condition and event records.
    inspector={}
    for file,module in catalog.items():
        by_index={r["index"]:r["rect"] for r in anchors[file]}
        inspector[file]=dict(nodes=[dict(n,rect=by_index.get(n["index"])) for n in module["nodes"]],
                             warnings=module["warnings"],bound=sum(r[0]==file for r in routes),
                             unbound=sum(a[0]==file for a in actions))
    (args.out/"otui-catalog.json").write_bytes(json.dumps(inspector,ensure_ascii=False,separators=(",",":")).encode())
    equipment = equipment_layout(anchors)
    sheet.update(equipment)
    report["equipment_targets"] = len(equipment)
    from battle_grid import imported_grid
    source = catalog.get(BINDINGS["battleWindow"] + ".otui", {}).get("nodes", [])
    baseline, _ = parse(args.template.read_text(encoding="utf-8-sig"))
    filters = imported_grid(source, baseline)
    sheet.update(filters)
    report["battle_grid_targets"] = len(filters)
    compass=compass_layout(compass_source,catalog,anchors)
    sheet.update(compass)
    report["compass_targets"]=len(compass)
    (args.out/"layout.rs").write_text(code,encoding="utf8")
    (args.out/"widget-styles.json").write_text(json.dumps(sheet,indent=2),encoding="utf8")
    (args.out/"anchors.json").write_text(json.dumps(anchors, ensure_ascii=False),encoding="utf8")
    print(report)
    for name,value in [("catalog",catalog),("report",dict(summary=report,bindings=links,native_clicks=routes,
                    unmapped=skipped,events_to_review=actions,
                    files_without_geometry_bindings=sorted(set(catalog)-{i["file"] for i in links})))]:
        (args.out/(name+".json")).write_text(json.dumps(value,ensure_ascii=False,indent=2),encoding="utf8")
    (args.out/"sidebar.otui").write_text(out,encoding="utf8")
if __name__=="__main__":
    main()

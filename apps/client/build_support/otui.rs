//! Compile the OTUI subset consumed by the Bevy sidebar. No Lua evaluation.
use std::collections::BTreeMap;
#[path = "otui_tree.rs"]
mod tree;
use tree::{Props, Widget, parse};
impl Widget {
    fn inherit(&mut self, styles: &BTreeMap<String, (String, Props)>) -> Result<(), String> {
        let mut kind = &self.kind;
        let mut depth = 0;
        while let Some((parent, props)) = styles.get(kind) {
            depth += 1;
            if depth > styles.len() {
                return Err(format!("OTUI style cycle at {kind}"));
            }
            for (key, val) in props {
                self.props.entry(key.clone()).or_insert_with(|| val.clone());
            }
            kind = parent;
        }
        for c in &mut self.children {
            c.inherit(styles)?;
        }
        Ok(())
    }
    fn get(&self, key: &str) -> Result<&str, String> {
        self.props
            .get(key)
            .map(String::as_str)
            .ok_or_else(|| format!("OTUI {} missing {key}", self.kind))
    }
    fn px(&self, key: &str) -> Result<i32, String> {
        self.get(key)?
            .parse::<i32>()
            .map_err(|_| format!("OTUI expected integer {key}"))
    }
    fn size(&self, key: &str) -> Result<(i32, i32), String> {
        let (w, h) = self
            .get(key)?
            .split_once(' ')
            .ok_or_else(|| format!("OTUI invalid {key}"))?;
        match (w.parse(), h.parse()) {
            (Ok(w), Ok(h)) if w > 0 && h > 0 => Ok((w, h)),
            _ => Err(format!("OTUI invalid {key}")),
        }
    }
    fn horizontal(&self, width: i32) -> Result<BTreeMap<String, (i32, i32)>, String> {
        self.axis(width, true)
    }
    fn vertical(&self, height: i32) -> Result<BTreeMap<String, (i32, i32)>, String> {
        self.axis(height, false)
    }
    // Resolve each axis independently, including forward references. A cycle on
    // either axis cannot silently leave the affected Bevy controls at the origin.
    fn axis(&self, length: i32, horizontal: bool) -> Result<BTreeMap<String, (i32, i32)>, String> {
        let (start, end, center, extent) = if horizontal {
            ("left", "right", "horizontalCenter", "width")
        } else {
            ("top", "bottom", "verticalCenter", "height")
        };
        let mut rects = BTreeMap::from([("parent".to_owned(), (0, length))]);
        let mut pending = BTreeMap::new();
        for (i, w) in self.children.iter().enumerate() {
            if ![start, end, center, "fill", "centerIn"]
                .iter()
                .any(|side| w.props.contains_key(&format!("anchors.{side}")))
            {
                continue;
            }
            let id = w.get("id")?;
            if id == "parent" || pending.insert(id, (i, w)).is_some() {
                return Err(format!("OTUI duplicate widget {id}"));
            }
        }
        while !pending.is_empty() {
            let mut ready = Vec::new();
            for (&id, &(i, w)) in &pending {
                let mut wait = false;
                let mut edge = |side: &str| -> Result<Option<i32>, String> {
                    let anchor = w.props.get(&format!("anchors.{side}"));
                    let (target, key) = if let Some(spec) = anchor {
                        spec.split_once('.')
                            .ok_or_else(|| format!("OTUI invalid anchor {spec}"))?
                    } else if let Some(target) = w.props.get(if side == center {
                        "anchors.centerIn"
                    } else {
                        "anchors.fill"
                    }) {
                        (target.as_str(), side)
                    } else {
                        return Ok(None);
                    };
                    let target = match target {
                        "prev" | "next" => {
                            let index = if target == "prev" {
                                i.checked_sub(1)
                            } else {
                                Some(i + 1)
                            };
                            index
                                .and_then(|k| self.children.get(k))
                                .ok_or_else(|| format!("OTUI {id} has no {target}"))?
                                .get("id")?
                        }
                        name => name,
                    };
                    let Some(&(lo, hi)) = rects.get(target) else {
                        wait = true;
                        return Ok(None);
                    };
                    if key == start {
                        Ok(Some(lo))
                    } else if key == end {
                        Ok(Some(hi))
                    } else if key == center {
                        Ok(Some(lo + (hi - lo) / 2))
                    } else {
                        Err(format!("OTUI invalid {extent} anchor {key}"))
                    }
                };
                let (a, b, c) = (edge(start)?, edge(end)?, edge(center)?);
                if wait {
                    continue;
                }
                let margin = |side: &str| -> Result<i32, String> {
                    let key = format!("margin-{side}");
                    if w.props.contains_key(&key) {
                        w.px(&key)
                    } else if w.props.contains_key("margin") {
                        w.px("margin")
                    } else {
                        Ok(0)
                    }
                };
                let (m, n) = (margin(start)?, margin(end)?);
                let size = || {
                    if w.props.contains_key("size") {
                        let (x, y) = w.size("size")?;
                        Ok(if horizontal { x } else { y })
                    } else {
                        w.px(extent)
                    }
                };
                let pair = match (a, b, c) {
                    (Some(l), Some(r), None) => (l + m, r - n),
                    (Some(l), None, None) => (l + m, l + m + size()?),
                    (None, Some(r), None) => (r - n - size()?, r - n),
                    (None, None, Some(mid)) => {
                        let s = size()?;
                        let l = mid - s / 2 + m - n;
                        (l, l + s)
                    }
                    _ => return Err(format!("OTUI conflicting anchors {id}")),
                };
                if pair.0 >= pair.1 {
                    return Err(format!("OTUI invalid {extent} of {id}"));
                }
                rects.insert(id.to_owned(), pair);
                ready.push(id);
            }
            if ready.is_empty() {
                return Err(format!(
                    "OTUI cyclic or missing {extent} anchors {:?}",
                    pending.keys()
                ));
            }
            for id in ready {
                pending.remove(id);
            }
        }
        Ok(rects)
    }
}

const CYCLO: &str = include_str!("../src/bevy_shell/game_ui/cyclopedia_strip.otui");

// Only named SelectWindow routes are supported. Never execute arbitrary Lua.
fn subject_routes(source: &str, cell: (i32, i32)) -> Result<String, String> {
    let tree = parse(source)?;
    let strip = tree.child("MainWindow")?.child("buttonSelection")?;
    let mut ids = vec![];
    let mut active = None;
    let mut span = 0;
    for b in &strip.children {
        let id = b.get("id")?;
        if !matches!(
            id,
            "items"
                | "bestiary"
                | "charms"
                | "map"
                | "houses"
                | "character"
                | "bosstiary"
                | "bossSlot"
                | "magicalArchives"
        ) || ids.contains(&id)
            || b.kind != "UIButton"
            || b.get("@onClick")? != format!(r#"SelectWindow("{id}")"#)
            || b.get("anchors.left")?
                != if ids.is_empty() {
                    "parent.left"
                } else {
                    "prev.right"
                }
            || b.px("margin-left")? != 1
            || b.child("$!on")?.size("size")? != cell
            || b.child("$pressed")?.size("size")? != cell
        {
            return Err(format!("invalid Cyclopedia route {id}"));
        }
        let size = b.child("$on")?.size("size")?;
        if size.1 != cell.1 || active.replace(size.0).is_some_and(|prev| prev != size.0) {
            return Err("invalid selected size".into());
        }
        ids.push(id);
        span += cell.0 + 1;
    }
    let selected = active.ok_or("empty Cyclopedia")?;
    if ids.len() != 9 || span + selected - cell.0 > strip.size("size")?.0 {
        return Err("invalid Cyclopedia row".into());
    }
    Ok(format!(
        "pub const CYCLO_ROUTES:[&str;9]={ids:?};\n pub const CYCLO_SELECTED:f32={selected}.0;\n"
    ))
}

fn compile(source: &str) -> Result<String, String> {
    let mut doc = parse(source)?;
    let mut styles = BTreeMap::new();
    for w in &doc.children {
        if let Some((name, base)) = w.kind.split_once(" < ")
            && styles
                .insert(name.to_owned(), (base.to_owned(), w.props.clone()))
                .is_some()
        {
            return Err(format!("OTUI duplicate style {name}"));
        }
    }
    doc.inherit(&styles)?;
    let map = doc.child("mainmappanel")?;
    let border = map.child("minimapBorder")?;
    let (mw, mh) = border.size("size")?;
    let bounds = map.horizontal(176)?;
    let rose = map.child("rosePanel")?.size("size")?.0;
    let vitals = doc.child("mainhealthmanapanel")?;
    let rows = vitals.vertical(vitals.px("height")?)?;
    let mid = |(a, b): (i32, i32)| a + (b - a) / 2;
    let health_mid = mid(rows["health"]);
    let mana_mid = mid(rows["mana"]);
    let map_y = map.vertical(map.px("height")?)?;
    let hp = vitals.child("health")?;
    let (x, y) = vitals.horizontal(176)?["health"];
    let (l, r) = hp.horizontal(y - x)?["total"];
    let (iw, ih) = hp.child("icon")?.size("size")?;
    let inv = doc.child("maininventorypanel")?;
    let on = inv.child("onPanel")?;
    let toolbar = doc.child("mainoptionspanel")?.child("onPanel")?;
    let tool_x = toolbar.horizontal(176)?;
    let tool_y = toolbar.vertical(4096)?;
    let (sw, sh) = toolbar.child("store")?.size("size")?;
    let grid = toolbar.child("options")?.child("layout")?;
    if grid.get("type")? != "grid" {
        return Err("OTUI options require grid".into());
    }
    let strip = doc.child("cyclopediaNavigation")?;
    let strip_h = strip.px("height")?;
    let cell = strip.child("subjectButton")?;
    let (cell_w, cell_h) = cell.size("size")?;
    let (glyph_w, glyph_h) = cell.child("subjectGlyph")?.size("size")?;
    if glyph_w <= 0
        || glyph_h <= 0
        || glyph_w > cell_w - 2
        || glyph_h > cell_h - 2
        || cell_h + 2 != strip_h
    {
        return Err("OTUI Cyclopedia icon does not fit its strip".into());
    }
    let boss = doc.child("bossWindow")?;
    let (boss_w, boss_h) = boss.size("size")?;
    let (card_w, card_h) = boss.child("bossCard")?.size("size")?;
    if 4 * card_w + 15 > boss_w - 26 || 2 * card_h + 5 > boss_h {
        return Err("OTUI boss grid exceeds the window".into());
    }
    let analyser = doc.child("analyserWindow")?;
    let bar = analyser.child("titleBar")?;
    let (icon, icon_h) = bar.child("menuButton")?.size("size")?;
    if icon != icon_h || icon > bar.px("height")? {
        return Err("OTUI invalid analyser header icon".into());
    }
    let wall = doc.child("rewardWall")?;
    let rewards = wall.child("dailyRewardsPanel")?;
    let (reward_inner, _) = rewards.size("size")?;
    let reward = rewards.child("reward1")?;
    let (reward_pitch, reward_height) = reward.size("size")?;
    let (reward_cell, _) = reward.child("rewardButton1")?.size("size")?;
    let (reward_width, _) = wall.size("size")?;
    if reward_inner > reward_width || reward_cell > reward_pitch || reward_height <= 18 {
        return Err("OTUI invalid reward wall dimensions".into());
    }
    let (graph_w, graph_h) = analyser.child("graph")?.size("size")?;
    let battle = doc.child("battleWindow")?;
    let filter = battle.child("filterPanel")?;
    let cells = filter.child("layout")?;
    let columns = cells.px("num-columns")?;
    let gap = cells.px("cell-spacing")?;
    let (button, h) = cells.size("cell-size")?;
    if !(1..=16).contains(&columns)
        || button != h
        || columns * button + (columns - 1) * gap != filter.px("width")?
    {
        return Err("OTUI inconsistent battle grid".into());
    }
    let selector = doc.child("analyserSelector")?;
    let contents = selector.child("contentsPanel")?;
    let [top, _, _, left]: [i32; 4] = contents
        .get("margin")?
        .split_whitespace()
        .map(str::parse)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "invalid selector margin")?
        .try_into()
        .map_err(|_| "expected four selector margins")?;
    let (width, height) = contents.child("huntingButton")?.size("size")?;
    if top < 15 || left < 4 || width <= 0 || height <= 0 {
        return Err("invalid selector content geometry".into());
    }
    let scroll_x = battle.horizontal(176)?["miniwindowScrollBar"];
    let scroll_y = battle.vertical(battle.px("height")?)?["miniwindowScrollBar"];
    let mut out = subject_routes(CYCLO, (cell_w, cell_h))?;
    let cd = doc.child("cooldownWindow")?;
    let groups = cd.child("contentsPanel2")?;
    let glyph = doc.child("SpellGroupIcon")?;
    let (gw, gh) = glyph.size("size")?;
    let console = doc.child("consolePanel")?;
    let (tab_width, tab_height) = console.child("channelTab")?.size("size")?;
    let input = console.child("consoleTextEdit")?;
    let square = |id| {
        let (w, h) = console.child(id)?.size("size")?;
        if w != h {
            return Err(format!("OTUI expected square {id}"));
        }
        Ok(w)
    };
    for (name, value) in [
        ("CD_HEIGHT", cd.size("size")?.1),
        (
            "CD_LEFT",
            groups.px("margin-left")? + groups.child("groupIconAttack")?.px("margin-left")?,
        ),
        (
            "CD_GAP",
            groups.child("groupIconHealing")?.px("margin-left")?,
        ),
        ("CD_TOP", glyph.px("margin-top")?),
        ("CD_WIDTH", gw),
        ("CD_ICON_HEIGHT", gh),
        ("CHAT_TAB_WIDTH", tab_width),
        ("CHAT_TAB_HEIGHT", tab_height),
        ("CHAT_TOOL_SIZE", square("channelTool")?),
        ("CHAT_TAB_BUTTON", square("channelArrow")?),
        ("CHAT_INPUT_HEIGHT", input.px("height")?),
        ("CHAT_INPUT_BOTTOM", input.px("margin-bottom")?),
        ("SELECTOR_H", selector.px("height")?),
        ("SELECTOR_X", left),
        ("SELECTOR_Y", top),
        ("SELECTOR_BUTTON_W", width),
        ("SELECTOR_BUTTON_H", height),
        ("ANALYSER_H", analyser.px("height")?),
        ("CYCLO_STRIP_H", strip_h),
        ("CYCLO_CELL_W", cell_w),
        ("CYCLO_CELL_H", cell_h),
        ("CYCLO_GLYPH_W", glyph_w),
        ("BOSS_CARD_W", card_w),
        ("BOSS_CARD_H", card_h),
        ("REPORT_HEADER", bar.px("height")?),
        ("REPORT_ICON", icon),
        ("REWARD_PADDING", (reward_width - reward_inner) / 2),
        ("REWARD_CELL", reward_cell),
        ("REWARD_GAP", reward_pitch - reward_cell),
        ("REWARD_TIER", (reward_height - 18) / 2),
        ("GRAPH_W", graph_w),
        ("GRAPH_H", graph_h),
        ("GAUGE_H", analyser.child("gauge")?.px("height")?),
        ("BATTLE_H", battle.px("height")?),
        ("SKILLS_H", doc.child("skillsWindow")?.px("height")?),
        ("VIP_H", doc.child("vipWindow")?.px("height")?),
        ("FILTER_TOP", filter.px("margin-top")?),
        ("FILTER_SPACER", battle.child("filterSpacer")?.px("height")?),
        (
            "FILTER_SEPARATOR",
            battle.child("HorizontalSeparator")?.px("height")?,
        ),
        (
            "BATTLE_TOP",
            battle.child("contentsPanel")?.px("margin-top")?,
        ),
        (
            "BATTLE_FIRST",
            battle
                .child("contentsPanel")?
                .child("battlePanel")?
                .px("margin-top")?,
        ),
        ("FILTER_W", filter.px("width")?),
        ("FILTER_H", filter.px("height")?),
        ("FILTER_CELL", button),
        ("FILTER_GAP", gap),
        (
            "SCROLL_STEP",
            battle.child("miniwindowScrollBar")?.px("step")?,
        ),
        ("SCROLL_W", scroll_x.1 - scroll_x.0),
        ("SCROLL_RIGHT", 176 - scroll_x.1),
        ("SCROLL_TOP", scroll_y.0),
        ("SCROLL_BOTTOM", battle.px("height")? - scroll_y.1),
        ("MAP_W", mw),
        ("ROSE_GAP", map_y["zoomOut"].0 - map_y["rosePanel"].1),
        ("TRACK_H", map_y["fullMap"].1 - map_y["zoomOut"].0),
        ("VITAL_TOP", health_mid - 6),
        ("VITAL_GAP", mana_mid - health_mid - 12),
        ("BAR_LEFT", l - iw),
        ("BAR_RIGHT", y - x - r - hp.child("text")?.px("width")?),
        ("STORE_LEFT", tool_x["store"].0),
        (
            "STORE_TOP",
            doc.child("mainoptionspanel")?.px("height")? - sh,
        ),
        ("GRID_TOP", tool_y["options"].0 - tool_y["store"].1),
        ("MAP_H", mh),
        ("MAP_TOP", border.px("margin-top")?),
        ("MAP_LEFT", border.px("margin-left")?),
        ("MAP_BORDER", border.child("minimap")?.px("margin")?),
        ("ROSE", rose),
        ("MAP_GAP", bounds["rosePanel"].0 - bounds["minimapBorder"].1),
        ("ZOOM_STEP", map.child("zoomIn")?.px("margin-bottom")?),
        ("HP_W", r - l),
        ("HP_H", hp.child("total")?.px("height")?),
        ("ICON_W", iw),
        ("ICON_H", ih),
        ("VALUE_W", hp.child("text")?.px("width")?),
        ("VITAL_H", vitals.px("height")?),
        ("INVENTORY", inv.px("height")?),
        ("SMALL", inv.child("$!on")?.px("height")?),
        ("COMBAT", on.child("standPosture")?.size("size")?.0),
        ("COMBAT_GAP", on.child("followPosture")?.px("margin-top")?),
        ("STORE_W", sw),
        ("STORE_H", sh),
        ("MENU_W", toolbar.child("resizer")?.size("size")?.0),
        ("CELL", grid.size("cell-size")?.0),
        ("GAP", grid.px("cell-spacing")?),
    ] {
        if !(0..=4096).contains(&value) {
            return Err(format!("OTUI invalid {name}"));
        }
        out.push_str(&format!("pub const {name}: f32 = {value}.0;\n"));
    }
    for (id, name) in [("zoomIn", "IN"), ("zoomOut", "OUT"), ("fullMap", "MAP")] {
        let button = map.child(id)?;
        let (w, h) = button.size("size")?;
        let action = match button.get("@onClick")? {
            "zoomIn()" => "Some(crate::play::MinimapNavigation::ZoomIn)",
            "zoomOut()" => "Some(crate::play::MinimapNavigation::ZoomOut)",
            "openCyclopediaMap()" => "None",
            other => return Err(format!("OTUI unsupported action {other}")),
        };
        out.push_str(&format!("pub(super) const {name}_BUTTON: (Option<crate::play::MinimapNavigation>,f32,f32) = ({action},{w}.0,{h}.0);\n"));
    }
    for id in [
        "quickLoot",
        "rewardWall",
        "ruleViolation",
        "stash",
        "channels",
        "communication",
        "wheel",
        "store",
        "cyclopedia",
        "market",
        "highscores",
        "proficiency",
        "imbuing",
        "impactTarget",
        "lootTarget",
        "supplyTarget",
        "xpTarget",
        "dropTarget",
        "unjustifiedPoints",
        "outfit",
        "prey",
    ] {
        let (w, h) = doc.child(id)?.size("size")?;
        let key = id.to_ascii_uppercase();
        out.push_str(&format!("pub const {key}: [f32;2] = [{w}.0, {h}.0];\n"));
    }
    Ok(out)
}

fn action_layout(source: &str, side: bool) -> Result<String, String> {
    let doc = parse(source)?;
    let (slot, lo, hi, margin) = if side {
        (
            "SideActionButton < UIButton",
            "TopSliders < Panel",
            "BottomSliders < Panel",
            "margin-top",
        )
    } else {
        (
            "ActionButton < UIButton",
            "LeftSliders < Panel",
            "RightSliders < Panel",
            "margin-left",
        )
    };
    let slot = doc.child(slot)?;
    let (size, h) = slot.size("size")?;
    let gap = slot.px(margin)?;
    let item = slot.child("item")?;
    let padding = item.px("padding")?;
    let hotkey = slot.child("hotkeyLabel")?;
    let caption = slot.child("parameterText")?;
    let overlay = slot.child("cooldown")?;
    if item.get("anchors.fill")? != "parent"
        || overlay.get("anchors.fill")? != "parent"
        || hotkey.get("anchors.top")? != "parent.top"
        || hotkey.get("anchors.right")? != "parent.right"
        || caption.get("anchors.bottom")? != "parent.bottom"
        || size != h
        || size + gap != 36
        || padding < 0
        || 2 * padding >= size
    {
        return Err("unsupported action slot geometry for OTClient's 36px scroll step".into());
    }
    let offsets: Vec<i32> = hotkey
        .get("text-offset")?
        .split_whitespace()
        .map(str::parse)
        .collect::<Result<_, _>>()
        .map_err(|_| "invalid hotkey offset")?;
    let [dx, dy] = offsets.as_slice() else {
        return Err("expected x,y hotkey offset".into());
    };
    let color = overlay.get("background")?.trim_start_matches('#');
    if color.len() != 8 {
        return Err("expected action progress RGBA".into());
    }
    let rgba = u32::from_str_radix(color, 16)
        .map_err(|_| "invalid action progress color")?
        .to_be_bytes();
    let arrow = doc.child(lo)?.child("prev")?.size("size")?;
    for (group, key) in [(lo, "prev"), (lo, "first"), (hi, "next"), (hi, "last")] {
        if arrow.0 != arrow.1 || doc.child(group)?.child(key)?.size("size")? != arrow {
            return Err("expected equal action scroll buttons".into());
        }
    }
    let mut out = String::new();
    for (name, value) in [
        ("SLOT_SIZE", size),
        ("SLOT_GAP", gap),
        ("SCROLL_SIZE", arrow.0),
        ("ICON_SIZE", size - 2 * padding),
        ("HOTKEY_RIGHT", hotkey.px("margin-right")? - dx),
        ("HOTKEY_TOP", *dy),
        ("PARAM_LEFT", caption.px("margin-left")?),
        ("PARAM_BOTTOM", caption.px("margin-bottom")?),
        ("PARAM_RIGHT", caption.px("margin-right")?),
    ] {
        out.push_str(&format!("pub const {name}: f32 = {value}.0;\n"));
    }
    out.push_str(&format!("pub const PROGRESS: [u8;4] = {rgba:?};\n"));
    Ok(out)
}

fn action_styles() -> Result<String, String> {
    let mut output = String::new();
    for (side, file) in [(false, "actionbar.otui"), (true, "sideactionbar.otui")] {
        let local = std::path::Path::new("../../apps/client/build_support/otclient").join(file);
        let path = std::env::var_os("OTERYN_OTUI_ROOT")
            .map(|r| {
                std::path::PathBuf::from(r)
                    .join("modules/game_actionbar/otui")
                    .join(file)
            })
            .filter(|p| p.is_file())
            .unwrap_or(local);
        println!("cargo:rerun-if-changed={}", path.display());
        let src = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let result = action_layout(src.trim_start_matches('\u{feff}'), side)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if side && output != result {
            return Err("action bar axes use different slot metrics".into());
        }
        output = result;
    }
    Ok(format!("pub mod action_style {{\n{output}}}\n"))
}

pub fn emit() -> Result<(), String> {
    let path = "../../apps/client/src/bevy_shell/game_ui/sidebar.otui";
    println!("cargo:rerun-if-changed={path}");
    println!(
        "cargo:rerun-if-changed=../../apps/client/src/bevy_shell/game_ui/cyclopedia_strip.otui"
    );
    println!("cargo:rerun-if-changed=../../apps/client/build_support/otui.rs");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").ok_or("missing OUT_DIR")?);
    println!("cargo:rerun-if-env-changed=OTERYN_OTUI_ROOT");
    let source_path = if let Some(root) = std::env::var_os("OTERYN_OTUI_ROOT") {
        let root = std::path::PathBuf::from(root);
        let importer = "../../apps/client/build_support/import_otui.py";
        let target = out.join("otui-import");
        println!("cargo:rerun-if-changed={importer}");
        println!("cargo:rerun-if-changed=../../apps/client/build_support/otui_anchors.py");
        for dir in ["modules", "data/styles"] {
            println!("cargo:rerun-if-changed={}", root.join(dir).display());
        }
        let process = std::process::Command::new(if cfg!(windows) { "python" } else { "python3" })
            .arg(importer)
            .arg(root)
            .arg("--out")
            .arg(&target)
            .output()
            .map_err(|e| format!("OTUI importer: {e}"))?;
        if !process.status.success() {
            return Err(format!(
                "OTUI import failed: {}",
                String::from_utf8_lossy(&process.stderr)
            ));
        }
        target.join("sidebar.otui")
    } else {
        std::path::PathBuf::from(path)
    };
    let source = std::fs::read_to_string(source_path).map_err(|e| e.to_string())?;
    let mut generated = compile(&source)?;
    if std::env::var_os("OTERYN_OTUI_ROOT").is_some() {
        generated.push_str(
            &std::fs::read_to_string(out.join("otui-import/layout.rs"))
                .map_err(|e| e.to_string())?,
        );
    } else {
        generated.push_str("pub const LOOT_COLUMNS:[f32;3]=[255.,140.,265.];pub const CHANNEL_SIZES:[f32;3]=[146.,16.,64.];");
    }
    generated.push_str(&action_styles()?);
    if std::env::var_os("OTERYN_OTUI_ROOT").is_some() {
        generated.push_str(
            &std::fs::read_to_string(out.join("otui-import/captions.rs"))
                .map_err(|e| e.to_string())?,
        );
    } else {
        for name in ["BUTTON", "TAB"] {
            generated.push_str(&format!(
                "pub const {name}_CAPTIONS: Option<[([u8;4],[i8;2]);32]> = None;\n"
            ));
        }
    }
    if std::env::var_os("OTERYN_OTUI_ROOT").is_some() {
        generated.push_str(
            &std::fs::read_to_string(out.join("otui-import/clicks.rs"))
                .map_err(|e| e.to_string())?,
        );
    } else {
        for name in ["CONSOLE", "BATTLE", "BAR", "SIDE"] {
            generated.push_str(&format!(
                "pub const {name}_CLICKS: Option<&[(&str,&str)]> = None;\n"
            ));
        }
    }
    if std::env::var_os("OTERYN_OTUI_ROOT").is_none() {
        generated.push_str("pub const CONSOLE_ORDER: Option<[&str;3]> = None;\n");
    }
    std::fs::write(out.join("sidebar.rs"), generated).map_err(|e| e.to_string())
}
#[cfg(test)]
mod tests {
    use super::*;
    const LAYOUT: &str = include_str!("../src/bevy_shell/game_ui/sidebar.otui");
    #[test]
    fn console_controls_follow_layout() {
        let larger = LAYOUT.replace("size: 96 18", "size: 118 18");
        assert_ne!(compile(LAYOUT).unwrap(), compile(&larger).unwrap());
        assert!(compile(&LAYOUT.replace("id: channelTool", "id: channelArrow")).is_err());
    }
    #[test]
    fn checks_route_and_selected_state() {
        assert!(subject_routes(&CYCLO.replacen("SelectWindow", "execute", 1), (34, 34)).is_err());
        assert!(subject_routes(&CYCLO.replacen("200 34", "201 34", 1), (34, 34)).is_err());
        assert!(
            subject_routes(CYCLO, (34, 34))
                .unwrap()
                .contains("CYCLO_SELECTED:f32=200.0")
        );
    }
    #[test]
    fn validates_cyclopedia_strip() -> Result<(), String> {
        let out = compile(LAYOUT)?;
        assert!(out.contains("CYCLO_CELL_W: f32 = 34.0"));
        assert!(
            compile(&LAYOUT.replace("\r\n", "\n").replace(
                "id: subjectGlyph\n      size: 28 28",
                "id: subjectGlyph\n      size: 33 28"
            ))
            .is_err()
        );
        Ok(())
    }
    #[test]
    fn resolves_anchors_states_and_inheritance() -> Result<(), String> {
        let out = compile(LAYOUT)?;
        assert!(out.contains("HP_W: f32 = 90.0"));
        assert!(out.contains("SMALL: f32 = 62.0"));
        assert!(out.contains("ZoomOut),20.0,20.0"));
        assert!(out.contains("SELECTOR_H: f32 = 237.0"));
        assert!(out.contains("UNJUSTIFIEDPOINTS: [f32;2] = [192.0, 80.0]"));
        let changed = compile(&LAYOUT.replace("width: 44", "width: 48"))?;
        assert!(changed.contains("HP_W: f32 = 86.0"));
        Ok(())
    }
    #[test]
    fn resolves_forward_siblings_fill_centers_and_cycles() -> Result<(), String> {
        let src = "Root\n  Box\n    id: a\n    anchors.top: next.bottom\n    height: 6\n  Box\n    id: b\n    anchors.centerIn: parent\n    size: 12 10\n  Box\n    id: c\n    anchors.fill: prev\n    margin: 1";
        let doc = parse(src)?;
        let root = doc.child("Root")?;
        assert_eq!(root.vertical(40)?["a"], (25, 31));
        assert_eq!(root.horizontal(60)?["c"], (25, 35));
        assert!(
            parse(&src.replace("anchors.centerIn: parent", "anchors.top: a.bottom"))?
                .child("Root")?
                .vertical(40)
                .is_err()
        );
        assert!(compile(LAYOUT)?.contains("ROSE_GAP: f32 = 4.0"));
        Ok(())
    }
    #[test]
    fn validates_battle_grid_and_inherited_scrollbar() -> Result<(), String> {
        let out = compile(LAYOUT)?;
        assert!(out.contains("BATTLE_H: f32 = 166.0"));
        assert!(out.contains("SCROLL_STEP: f32 = 14.0"));
        assert!(out.contains("SCROLL_W: f32 = 12.0"));
        assert!(compile(&LAYOUT.replace("num-columns: 6", "num-columns: 7")).is_err());
        Ok(())
    }
    #[test]
    fn rejects_unknown_commands_and_cycles() {
        assert!(compile(&LAYOUT.replace("zoomIn()", "execute()")).is_err());
        assert!(
            compile(&LAYOUT.replace("MapControl < Button", "MapControl < MapControl")).is_err()
        );
        assert!(compile(&LAYOUT.replace("icon.right", "bad.right")).is_err());
    }
}

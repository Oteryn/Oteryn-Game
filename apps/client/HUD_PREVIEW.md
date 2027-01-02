# Bevy client UI handoff

The development HUD runs the real Bevy widget systems with a local mailbox and a separate, profile-free owner. It does not authenticate, transmit game commands or simulate a server response. A blank world and fixture statistics are intentional. Never infer that combat, login or account actions passed from an offline capture.

## What to edit

- `src/bevy_shell/hud_preview.rs` and `owner.rs` select the offline layout and fixture settings. Keep fixtures out of session data.
- `src/bevy_shell/game_ui/sidebar.otui` is the fallback sidebar. `build_support/otui.rs` selects bundled inputs or the optional local OTUI source at build time. `import_otui.py` imports the widget catalogue, layout, supported styles and action routes. `otui_anchors.py` resolves geometry. Parsing a node does not implement its callback.
- `build_support/otclient/` contains MIT sources and adapters for the action bar, battle filters, hotkeys and chat. See its README for regeneration checks. Keep upstream attribution and compare generated tables before changing Rust behavior.
- `game_ui/hud/local_icons.rs` under the Bevy shell loads optional local PNG groups at startup. Controls use horizontal state pairs, combat uses vertical pairs and battle filters use individual images. A missing or invalid file falls back for that group. Check warnings. Do not commit the local skin directory.
- `src/bevy_shell/render_settings.rs` computes Bevy UiScale from logical window dimensions and saved zoom. Keep font sizes, icon boxes, padding and hit targets in UI units. Never multiply a pointer by monitor DPI twice. World coordinates and texture source rectangles stay in their own units.

## Reproduce on Windows

Run PowerShell from the repository root with Rust, Python 3 and Pillow. Set $otc to a local OTClient 4.2 directory containing modules and data/styles. Set $uiAssets to the existing Oteryn ui-assets directory (including the packaged fonts), separate from the optional icon root. Run the local development executable from the Cargo target directory. Do not mix it with an installed release manifest. Use a fresh scratch directory outside the checkout.

```powershell
$tools = Join-Path $PWD 'apps/client/build_support'
$live = Join-Path $env:TEMP ('oteryn-hud-' + [guid]::NewGuid())
$env:OTERYN_UI_ASSETS = (Resolve-Path $uiAssets).Path
$env:OTERYN_ASSET_DIR = "$PWD"
$env:OTERYN_OTUI_ROOT = "$otc"
$env:OTERYN_UI_ICON_ROOT = Join-Path $otc 'data/images'
python -B "$tools/import_otui.py" "$otc" --out "$live"
python -B "$tools/audit_otui.py" "$live"
cargo build --release -p oteryn-client --features live-ui --bin oteryn-client
if ($LASTEXITCODE) { throw 'Build failed' }
$exe = Join-Path (cargo metadata --no-deps --format-version 1 | ConvertFrom-Json).target_directory 'release/oteryn-client.exe'
$env:OTERYN_LIVE_SIDEBAR = Join-Path $live 'sidebar.otui'
$env:OTERYN_PREVIEW_SCALE = '100'
$p = Start-Process $exe -WorkingDirectory $live -ArgumentList '--hud-preview' -PassThru
Push-Location $live
$p.Id | Set-Content hud.pid -Encoding ascii
python -B "$tools/fit_hud.py"
python -B "$tools/capture_hud.py" $p.Id captures
Pop-Location
```

Save the source reference as a client-area PNG without title bar, same language, theme, zoom and open panels. For comparisons use actual crop coordinates from the current capture. Example for the 1270 x 1205 fixture with classic bars, 100% zoom and 176 px right dock:

```powershell
python -B "$tools/capture_hud.py" $p.Id "$live/captures" --region "$ref/battle.png" 1094 489 --region "$ref/inventory.png" 1094 161 --watch
```

Open captures/index.html locally. Each comparison shows reference, Bevy and absolute difference. Check mean RGB error and inspect edges and baselines visually. A shifted origin alone can dominate the score. Different content and translated labels are not equivalent fixtures.

## Iterate without rebuilding

F10 opens the live inspector. Select a widget and check its source file, line, geometry and binding status. Change the live sidebar or supported style overrides in the scratch directory. For source edits, run `python -B "$tools/watch_otui.py" "$otc" "$live"` in another terminal. It watches modules and data/styles. Existing widget-styles.json entries win over generated values, so start with an empty JSON object for source-driven iteration. Stop the watcher before editing that JSON directly. The watcher refreshes styles and catalogue only. Copy verified changes back to versioned inputs. Rust behavior, generated code and new callbacks require a rebuild. Restart to reload PNGs.

Repeat at 1280 x 720, 1920 x 1080 and 2560 x 1440. Check bottom chat, toolbar, unclipped glyphs and both states of a filter. Collapse and restore Battle List by clicking its scaled header control. Recheck after returning to the baseline. Record the commit, backend, resolution, zoom and reference revision with each result. Keep captures, local profiles, scratch files and credentials out of Git.

## Edit the whole interface in one file while the client runs

One checked-in file, `crates/client-kit/src/bevy_shell/ui/ui.json`, holds the configuration of the interface. It is compiled into every build. A client built with `--features live-ui` also reads it again within a moment after you save, with no restart.

| Section | Holds |
| --- | --- |
| `sizes` | the default and the smallest size of every window, by window id |
| `look` | the look and the arrangement of a part by its node name, see below |
| `windows` | the structure of some windows, see the next section |
| `icons` | the picture of every icon, see *Replace an icon* |

1. Build once: `cargo build --release -p oteryn-client --features live-ui --bin oteryn-client`.
2. Set `OTERYN_UI_DIR` to a folder of your own, outside any checkout, for example `$env:OTERYN_UI_DIR = 'D:\oteryn-ui'`. At its start the client writes the compiled `ui.json` there when it is missing. It never overwrites one that exists. A valid `window_sizes.json`, `widget_defaults.json` or `windows.json` that an older client left in the folder becomes its section of the new file; the old file stays and is not read again.
3. Start the client (or the preview), open the window, edit `ui.json` in that folder and save. F10 and `live_nodes.py list` show node names. A part without a rule takes one as soon as its name has an entry; a part without a name needs one in Rust.
4. To make the edits the default, copy the changed lines or the whole file back to the path above and commit it. Until then only your client shows them.

After an update of the client, your file still holds the values of the older build, and every one of them wins over a new default. Compare it with the repository and keep only your own lines: a section, rule, field, window or icon that is missing has the compiled value. Or delete the file to get the new one at the next start. A section `windows` with a mistake, such as a window without a slot of the new build, is refused as a whole, with the reason in the log.

Without `OTERYN_UI_DIR` the client follows the checked-in file of the checkout that built it, or of the one that `OTERYN_ASSET_DIR` names. With `OTERYN_LIVE_SIDEBAR` the look comes from `widget-styles.json` next to that sidebar, and the F10 editor saves there. When `OTERYN_UI_DIR` is set too, both use the section `look` of `ui.json` instead; a save changes only the edited rules and keeps every other byte.

The fields of a rule in `look`:

| Field | Meaning |
| --- | --- |
| `left`, `top`, `right`, `bottom` | the place of a part with an absolute position |
| `width`, `height`, `min_*`, `max_*` | the size |
| `padding`, `margin`, `border` | the sides in the order top, right, bottom, left; a margin may be negative |
| `row_gap`, `column_gap` | the room between the parts inside |
| `font_size`, `text_rgb`, `background`, `border_color` | the text and the colours; the last two have four numbers, with the opacity |
| `position` | `absolute` (at `left`, `top`, `right`, `bottom`, out of the flow) or `relative` |
| `flow` | how the parts inside stand: `row`, `column`, `row_reverse` or `column_reverse` |
| `justify` | their place along the flow: `start`, `center`, `end`, `stretch`, `space_between`, `space_around` or `space_evenly`; `flex_start` and `flex_end` follow the direction of `flow` |
| `align`, `align_self` | the place across the flow, of the parts inside or of this part: `start`, `center`, `end`, `baseline` or `stretch` |
| `wrap` | `true` puts parts that do not fit on a new line |
| `align_content` | the place of the lines of a part that wraps, with the words of `justify` |
| `grow` | the share of the free room that the part takes, 0 to 16 |
| `shrink` | the share of the missing room that the part gives up; 0 keeps its size |
| `basis` | the size before `grow` and `shrink` |
| `overflow` | what happens to parts that stand out: `visible`, `clip` or `scroll`, and `clip_x`, `clip_y`, `scroll_x`, `scroll_y` for one direction |
| `order` | the place among the parts beside it, a whole number; a part without it counts as 0, and equal ones keep their order |
| `hidden` | `true` hides the part until the rule is gone |

A size, a place, a gap or a side is a number of pixels (`12`), a share of the part around it (`"50%"`) or `"auto"`.

To move a button, set its place inside its parent, or its place among its neighbours. In `look`:

```json
"manage_shortcuts.hide": {"order": -1},
"manage_shortcuts.show": {"position": "absolute", "left": 20, "top": 8}
```

A hidden part that the game closes meanwhile may be open when the rule goes; open and close it once. `order` also changes which of two overlapping parts is in front.

### Replace an icon

The icons need the folder of original pictures, see `OTERYN_LOCAL_ART` in *Checking action bar controls*. A line of `icons` has the name of the picture in the code at the left and the file to draw at the right, both relative to that folder. By default they are the same:

```json
"images/button-skills-up.png": "mine/skills.png",
"images/icon-locked.png": "",
"slot/control-store": "images/icon-tibiastore.png"
```

- The file must be a `.png` inside the folder. One of another size is brought to the size of the original, each pixel from the nearest one. `""` gives the built-in look.
- `slot/<key>` is an icon that has no picture of the original client; `""` keeps the built-in one. A file there is drawn in the slot. This also works for the key of any other sidebar icon, over its picture.
- Put the file into the folder first and then name it. A file that is absent or damaged is reported, and the icon keeps what it has. A file whose content changed under the same name is read at the next start.
- Icons and pictures that are shown change at once. A window or part that was built without a picture shows a new one after it is opened again. The parts that the client builds once take it after a restart: the shared skin of frames, buttons and check boxes when it had no picture before, the strips of the minimap, the arrows of the action bar when one was missing, and the colours that are taken from a picture, such as those of the scroll bars.

### Rules of the file

Parts that are alike share one rule, also when each has a name of its own: in Rust they carry `sheet::styled_as("rule", ..)`, so `options.field` styles every text field of the options and `quick_loot.list` both lists of Quick Loot. A rule for one of those own names has no effect. A text has its size in Rust; give its rule a `font_size` to change it. Rules that a part only reads when it is built, such as `stash.tooltip`, show an edit after the file is copied back and built.

A mistake in one section (an unknown field, a value out of range) leaves that section at its last valid content, and the others still follow the file. A mistake in the JSON itself, or an unknown section, changes nothing at all. The log has the reason. Removing a rule from the file gives the compiled look back. A window follows `sizes` while it has the default size; a size the player chose stays and only grows to a larger minimum ("Reset window layout" gives the default back).

Still compiled: behaviour, sizes as a share of the parent, two-tone edges, the values from `sidebar.otui` and every field that the running game changes itself, such as a tracker's height. Do not add a rule for such a field: the next change by the game replaces it. `hidden` is the exception, it holds against the game. A test compares the names in Rust with the file, so a renamed part fails there.

## Edit a shader while the client runs

1. Build with `--features live-ui` and set `OTERYN_UI_DIR`, as for `ui.json`. At its start the client writes every shader of its own that is missing to `shaders` in that folder, for example `shaders/outline.wgsl`, the outline of what is under the pointer. It never overwrites one that exists.
2. Edit the file and save. The picture follows within a moment, without a restart or a build. Keep the inputs of the fragment function and the bindings: Rust relies on them.
3. A mistake in the WGSL hides what the shader draws until the file is right again. An edit that no longer fits the Rust side gives the built-in shader back. The log has the reason in both cases.
4. To make an edit the default, copy the file over the one in `crates/client-kit/src/bevy_shell` and commit it. After an update of the client, delete your file to get the new one. A new shader takes one line in the list of `live_shaders.rs`.

## Edit the structure of a window

The section `windows` of `ui.json` holds the parts of a window, their order and how they share the room. Sizes, spacing and colours of a named part stay in `look`, whose rules also win over the arrangement given here.

| Window | Actions | Slots | An edit shows |
| --- | --- | --- | --- |
| `analytics_selector` | one for each analyser, such as `loot` | none | at once |
| `manage_shortcuts` (Manage Buttons) | `show`, `hide`, `up`, `down`, `reset`, `close` | `available`, `displayed` | at once, also in the open window, which keeps its scroll positions |
| `satellite_map` | `close`, `zoom_in`, `zoom_out`, `floor_up`, `floor_down` | `title`, `map` | at once, also in the open window |
| `skills` | none | the rows by name with their `.value` and `.bar`; `skills` holds the trained skills | at once |
| `skills_row` (one trained skill) | none | `label`, `value`, `bar` | at once |
| `side_panel` (upper part of the right side bar) | none | `minimap`, `vitals`, `equipment`, `toolbar` | after a restart, without a build |
| `vip` (VIP list) | none | `list` with `groups` and `consent`, `message` | at once |
| `vip_row` (one contact) | none | `icon`, `icon_text`, `name`, `menu` | at once |

A part is an object. Every field is optional:

| Field | Meaning |
| --- | --- |
| `kind` | `box` (the default), `scroll`, `label`, `button`, `picture` or `place` |
| `name` | the node name; the look sheet takes the rule of this name |
| `slot` | the key by which Rust finds the part, to fill or change it. A `place` has a slot and nothing else: it is no node, Rust hangs its own nodes there |
| `small` | `true` gives a label the small letters |
| `action` | what a button does; every button needs one |
| `text`, `pl` | a text of the language catalogue; `pl` is the Polish text and allows a text that is not in the catalogue. A button has either a text or parts |
| `art` | the art key of a picture, which also needs `width` and `height` in pixels |
| `frame` | `dialog`, `window` or `inset`, for a box or a scroll area |
| `flow` | `row` (the default) or `column` |
| `justify`, `align` | `center` or `end`, also `space_between` for `justify` and `start` for `align` |
| `grow`, `fixed`, `wrap`, `clip`, `floating` | `true` takes the remaining room, never shrinks, wraps, cuts off, or stands at the `left` and `top` of the look sheet |
| `width`, `height`, `max_width`, `max_height` | pixels such as `90`, or a share such as `"85%"` |
| `children` | the parts inside, in order |

Each action needs at least one button and each slot stands in the window once. You can move, regroup and restyle them and add labels, pictures and boxes. An unknown action, slot, art key, text or field, or a missing slot or action, makes the file invalid: a test fails, and a `live-ui` client keeps the last valid windows and logs the reason. So a file cannot give a button a behaviour that Rust did not offer.

To move another window here, add a `Plan` in `window_tree/plans.rs`, its tree in the file, and a function that maps the action names in the code of that window. A repeated row is a plan of its own, and the code builds its tree once for each row. Nodes that only the code can build go to a `place` with `Built::put`, without nodes when they are not shown now. `window_tree::fill` builds the parts in a node that exists already; then only the `children` of the tree count. A widget that is built once at the start rebuilds itself in `PreUpdate` when `window_tree::edits` changes. Add the window to `window_tree/tests/windows.rs`. The title bars of docked widgets, lists with game data and all windows that are not in the table still have their structure in Rust.

## Read and change nodes of the running client

A developer build with the `dev-tools` feature answers Bevy Remote Protocol requests about its interface when it starts with OTERYN_DEV_REMOTE=1. It listens on 127.0.0.1 port 15702 only. It works in the preview and on the game screen of a signed-in client. It refuses everything on the login and character screens. Never put the feature into a build for players.

```powershell
$env:OTERYN_DEV_REMOTE = '1'   # before starting the client
python -B "$tools/live_nodes.py" list Skills
python -B "$tools/live_nodes.py" show Skills
python -B "$tools/live_nodes.py" set Skills width 220px
python -B "$tools/live_nodes.py" set Skills background "#40302080"
```

`list` prints entity number, Name, size in physical pixels and text. A target is an exact Name (every node with it) or an entity number. Fields are those of Node (`width`, `padding.left`, `padding` for all sides, `display`), and `background`, `border_color`, `text`, `text_color`, `font_size` and `visibility`. Values are `12px`, `50%`, `auto`, `#rrggbb`, `#rrggbbaa`, JSON or a word such as `None`. A change lasts until the client writes that field again or rebuilds the window, and nothing is saved: copy a value that looks right into the source or the preset. The components that can be read or changed are listed in `src/bevy_shell/dev_tools/nodes.rs`. Do not add a type with typed text or account data there.

## Native PNG without replacing the running preview

To verify recent Rust changes, use the ignored library test with the same asset and sidebar environment as the preview. From the repository root in PowerShell, choose a new absolute PNG path in an existing directory.

```powershell
$env:OTERYN_HUD_TEST_PNG = Join-Path $env:TEMP ("hud-" + [guid]::NewGuid() + ".png")
$env:OTERYN_PREVIEW_SCALE = "122"
cargo test --locked -p oteryn-client --features live-ui --lib -- --ignored --test-threads=1 offline_hud_png --nocapture
```

This compiles the library test harness and opens a separate offline window on an interactive desktop. It leaves the game executable alone. The fixture uses the regular preview owner with no login. It waits for the HUD frame asset, text layout and GPU readback, then exits. The capture must contain bright pixels and red pixels. These checks reject blank frames and do not establish visual parity. Compare matching dimensions, language, panel state and scale using build_support/compare_otui.py. To retest only asset changes, invoke the same test executable with the arguments following the double dash and a fresh output path.

## Checking typography and zoom

Use the F10 text controls at fixed viewport size. Compare Skills, the chat input, channel names and action hotkeys after at least three frames. Module font size is the base size plus the F10 delta, then multiplied by the module zoom. The independent chat and action bar zoom levels remain unchanged. The Skills rows reserve a five-unit gap and reduce horizontal glyph width only when a column runs out of space.

Try 100%, 122%, 150% and 200% UI scale. In Skills, check the gap between XP Gain Rate and 200.00% and verify that long Polish captions fit. Close F10 without saving and compare the same crops to the initial capture. Keep the pointer outside the regions under test to avoid hover differences.

## Checking action bar controls

OTERYN_LOCAL_ART may name a folder of the player's own interface pictures (PNG files at their original relative names and sizes). Skins, icons and cursors found there replace the built-in ones for this run; a missing file or another size keeps the built-in look. The section `icons` of `ui.json` lists every one of these pictures and can name another file for it (*Replace an icon*). The cursors need the system cursor option off. Do not copy these pictures into the repository.

The local game/actionbar folder under OTERYN_UI_ICON_ROOT is optional. The arrow-left, arrow-right, arrow-up and arrow-down PNG files and their double-arrow counterparts are one set. Each 17 by 51 sheet contains three stacked frames for normal, pressed and disabled states. If any direction is missing there and in the folder of OTERYN_LOCAL_ART, the preview keeps the text arrows for all orientations. The 8 by 12 locked.png and unlocked.png files are a separate pair.

Start at the first slot and check that the previous and first controls are disabled. Move one slot, jump to the end and return to the start. Check the same sequence on a vertical bar. Toggle the lock twice to preserve the original state. Empty slots are expected without assigned actions. The numbers are key bindings and do not supply item or spell artwork.

## Checking console icons

The optional local icon directory supplies ui/console_buttons.png for the channel list, close and ignore buttons. The tab arrows use ui/console_flash_left.png and ui/console_flash_right.png. The voice selector switches to local art only when console_say.png, console_yell.png and console_whisper.png are all present under ui/. The preview retains the existing controls and text when a sheet is missing or has unexpected dimensions.

Check the pressed and released states, unread arrows and all three voice modes. The extra server-message and split buttons retain their own symbols. The offline channel picker can open and cancel without a session.

## Checking the minimap offline

The optional local icon directory is read at startup. The compass uses automap/timedisplay_scroll.png (124 by 31) and the floor control uses automap/automap_indicator_maplayers.png (224 by 67). These files stay outside the repository. If the floor strip is missing, the separate arrows and slider remain available. Click the upper and lower halves of the strip to change camera floor. Click the centre of the compass to follow the player again.

The day strip follows the last world minute reported by the server. With no clock, only the offline preview uses a sample offset of 100 pixels. During normal play the strip stays hidden until the first clock update. The two visible portions must occupy exactly 31 logical pixels across midnight. Run the minimap library tests with live-ui to check both display paths.

## Live preset for an already running HUD

Use the sidebar path from the running process, for example $env:OTERYN_LIVE_SIDEBAR. Keep the preset next to the development sidebar and use a scratch copy of the bundled example.

```powershell
$preset = Join-Path $live 'hud-preset.json'
if (!(Test-Path $preset)) { Copy-Item "$tools/hud-preset.json" $preset }
python -B "$tools/live_preset.py" $preset $env:OTERYN_LIVE_SIDEBAR --watch
```

To import window sizes while editing a preset, run this single watcher instead of the command above. Stop any previous watcher writing to the same directory first.

```powershell
python -B "$tools/live_preset.py" $preset $env:OTERYN_LIVE_SIDEBAR --otui-root $env:OTERYN_OTUI_ROOT --watch
```

The optional root points to a local OTUI tree containing modules and data/styles. The watcher imports geometry in a temporary directory after changes. It never writes to the source tree. Use an empty JSON object for the initial widget-styles.json to follow all imported geometry. Existing manual properties override imported values and preset rules have highest priority. Removing a preset property reveals the underlying value. The watcher only publishes styles and the sidebar grid. For the F10 catalog use the separate import procedure in build_support/OTUI.md. Avoid concurrent writers.

For builds with absolute widget offsets, the importer also writes nine minimap compass rectangles. The centre is behind the eight direction targets. Only a complete set of literal direction handlers with in-bounds geometry is accepted. A changed or ambiguous handler leaves the native defaults in place. The editor supports left and top offsets in logical units on absolutely positioned widgets. Older clients reject sheets with these two fields. Keep their watcher on the previous version until the binary is updated.

The imported dock heights are template defaults. A resized reference screenshot can differ from these defaults. Use a preset rule to reproduce a particular saved layout. The dock owns the column width even when the input template includes a width.

Edit hud-preset.json and save. This updates the five-column options grid and named Bevy widgets through the existing file watchers. Grid values are cell size and gap in logical pixels. Style names are exact Bevy Name strings. Padding order is top, right, bottom, left. Each rule can target several widgets. Width, height, padding, row_gap, column_gap, background RGBA and text_rgb are supported where the corresponding components exist. For docked Skills, VIP, Battle List, Containers and Analytics Selector, the dock reads height directly on each update. This requires a live-ui binary with dock height support. Add the following object to the rules array to match the shorter Skills view at 122% scale.

```json
{"names":["Skills"],"style":{"height":348}}
```

The value includes the 15-unit header and 4-unit resize handle. At scale 1.22 and normal zoom this gives about 425 physical pixels. Content is clamped to 38?600 logical units. Minimise and floating window sizes take precedence. Remove the height rule to return to the underlying layout or resize by dragging. The rule itself does not change saved preferences. Older builds reset the frame to automatic height every update, so use the lower resize handle there. Other layout-owned dimensions may still be overwritten by their controlling system.

The offline toolbar starts with eight actions. Copy build_support/preview-toolbar.json next to the active sidebar and edit the ordered list to change the preview without rebuilding. Only unique native action IDs are accepted. Manage Buttons changes the current session until the file changes or the preview restarts. Authenticated profiles never read this file.

Use only one writer at a time. Stop watch_otui.py before starting this tool. In watch mode F10 can save the options grid and typography. A grid change updates the grid pair in the preset, preserving all named rules. Let the watcher finish before editing the preset again. Other external sidebar edits still require restarting the watcher. Invalid presets retain the last good layout. External edits stop the writer. On exit the last layout stays on disk. Save the original two files before experimenting if you need to restore them after exiting. On named nine-slice frames the background rule replaces the centre tile only. For example, prey.details uses [73,73,73,255]. Remove the background rule to restore the previous centre even after restarting the watcher. The hidden .<sidebar filename>.live-state.json file records the prior baseline and output. A file edited while the watcher was stopped becomes its new baseline. Keep this scratch file out of Git. The preset does not reload image files, fonts, callbacks or Rust code. Validate changes by capturing the same restored window before and after the edit, then undo and compare the RGB buffers. Run python -B "$tools/test_live_preset.py" for the preset tests.

### Docked Battle List

With a live-ui binary containing the named filter nodes, add
`"battle_grid": [20, 2, 0]` to hud-preset.json. Values are cell size, gap and
extra top padding in logical pixels. Each row fits six columns. The offline fixture models an OTClient session
without GameVocationMonk. The filter for that vocation is skipped before
packing the grid, so summons ends the first row and NPCs starts the second.
Connected sessions retain all twelve filters. This is a preview assumption,
not a protocol feature check. Use matching feature sets when comparing captures.
With --otui-root, the importer also reads the square cell size, spacing and
nonnegative top margin delta against the template from game_battle/battle.otui.
The manual battle_grid preset wins over these imported values.
With a local icon directory, each filter uses the image dimensions in logical
pixels, centred within the button and capped at its inner bounds. The icon
ignores pointer picking. The enclosing button owns focus, tooltip and activation.
Check at OTERYN_PREVIEW_SCALE 100, 122 and 130 with the same window size.
The fixture accepts 90 through 130 and otherwise defaults to 122.
The preset writes battle.filters, battle.filters.row and battle.filters.button.
Explicit rules take priority. Remove battle_grid to restore the baseline.
The standalone menu is unaffected. Editing filterPanel margin-top in the
sidebar file alone still affects only the compiled defaults.

### Expanded equipment grid

The importer checks all ten 34 by 34 slots under maininventorypanel/onPanel
before deriving equipment.row width and column_gap and equipment.column row_gap.
The 106 by 142 layout uses a two-unit gap.
To adjust the shade behind the icons while retaining the sidebar texture, use
`{"names":["equipment.backdrop"],"style":{"background":[0,0,0,160]}}`.
The last channel controls opacity. Remove this rule to restore the native tint. Backpack cells retain their own gap.
To check that the renderer reads these values, use a temporary preset rule
`{"names":["equipment.column"],"style":{"row_gap":3}}` at 100% scale.
The helmet should stay fixed and the boots should move down three pixels.
Remove the rule after the check. For the battle panel, try battle_grid [20, 2, 7]
and verify both filter rows move down seven pixels. Use the same sidebar path,
adjacent styles, toolbar file, language and viewport for each pair of captures.
Changing the sidebar directory without copying its siblings can change other panels.
Compare the full RGB frames to detect unintended changes elsewhere.

### Reference dock preset

The sample hud-preset.json targets the offline 1270 by 1205 reference at 122 percent.
Heights are logical units, so the same profile also works at 100 percent.
Pass `--preview-height 1205` to live_preset.py alongside `--watch` to fit
the expanded dock to the fixed-height offline window. The watcher reads the
percentage from hud.scale beside the sidebar and uses 122 for missing or
invalid values. It reduces Imbuements first, then other expanded panels down
to minimum heights. Smaller windows can still require scrolling. This option
does not read the desktop or resize the application. When testing a different
window height, supply the actual client area height. The preset is unchanged.
The first dock has Skills, Quest Tracker, Prey Tracker, Imbuements and VIP.
The second dock starts with the minimap. Keep its native padding and the toolbar
padding intact. The dock contributes two units of their eight-unit left inset.
Leave chat and action bar frame centres textured. For comparison with the
reference, keep trackers expanded and use the same language and panel states.
These are offline overrides. Remove the tracker height rules before testing
collapsed tracker windows or using another profile.

With --otui-root the watcher imports panel geometry before applying these rules.
In hud_gallery.py the refresh checkbox reloads the generated page every three
seconds, including updated counters and newly captured panels. A capture process
must still write the images and the report. Record the test executable revision
separately from the source branch when reusing an existing binary.

### Offline toolbar and native window audit (no compilation)

From apps/client run `python -B build_support/preview_pages.py` to enumerate
the current Rust toolbar registry. For a running offline preview use
`python -B build_support/preview_pages.py --dir PROFILE --page 2`.
PROFILE is the folder containing sidebar-preview.otui. Change pages while
the preview runs. Restore the original toolbar with --dir PROFILE --restore.
Restart the preview after restore if the file did not previously exist.
The fixed controls remain separate. Actions include toggles and shortcuts,
so the registry size is not the number of independent windows.

For reproducible native captures on Windows, use an existing client **test**
executable containing the ignored offline_hud_png test, Python with Pillow,
and the same asset environment as your offline preview. Set OTERYN_ASSET_DIR
to the checkout root and OTERYN_UI_ICON_ROOT to your local icon directory.
The Vulkan path uses WGPU_BACKEND=vulkan. Run from apps/client.

    python -B build_support/offline_panel.py TEST_EXE PROFILE rank.png highscores
    python -B build_support/offline_panel.py TEST_EXE PROFILE audit-folder all
    python -B build_support/hud_regions.py rank.png REFERENCES PROFILE/widget-styles.json game_highscore rank-gallery --at 286 308

The sweep launches a fresh offline process per action, reading style files
from PROFILE into a temporary directory each time. It targets only that
process's HUD offline window at 1270x1205 and 100 percent, waits for the GPU
preprocessing log line, then clicks the first toolbar slot. Use --delay in
seconds to tune post-initialization timing. Choose new output paths. Inspect
index.html, results.jsonl and the individual logs. Bounds exclude the slot.
No change may mean missed input or missing session state. A changed frame
does not prove an action works. Check the actual title and controls before
comparing. This does not simulate a server, build Rust or run login.

REFERENCES contains local, unscaled PNG crops named by hud_regions.DIALOGS.
Supply the actual top-left coordinates for odd sizes or displaced windows.
The default assumes a centred crop rounded down. Check dimensions against
widget-styles.json. Compare with the same language, scale and panel state.
Keep captures, logs, local graphics and reports outside the repository.

If a large dialog obscures the native snapshot marker for 12 seconds after
input, Pillow 11.2.1 or later can capture the matching Windows HWND directly.
The sweep labels this source in results.jsonl and the gallery. The wrapper
then stops its own test process. This fallback is not a passing native test.

### Standard Windows build and a clean HUD check

From the repository root run `cargo build --locked --release -p oteryn-client --bin oteryn-client`.
The regular build embeds the interface configuration in
`../../crates/client-kit/src/bevy_shell/ui/ui.json`, the Manrope fallback
font, a neutral frame and pixel glyphs. It does not need the live-ui feature,
preview-toolbar.json, a watcher or an external icon directory. Existing
preferences including explicit themes and user-resized panels still apply.
New profiles use Classic.

A standard target/release or target/debug tree can use the checkout's
apps/client/installer/ui-assets. For a custom target directory or a portable
install, package that ui-assets folder beside the executable. An existing
but incomplete directory is an error. World data and login configuration
are separate from the HUD.

For a reproducible check, clear OTERYN_UI_ASSETS, OTERYN_UI_ICON_ROOT and
OTERYN_LIVE_SIDEBAR in the test process and pass --preferences with a new
file path. Never overwrite an existing profile. Compare the same resolution,
language, UI scale, character data and open panels. To promote editor changes,
review the generated widget-styles.json, copy only the intended widget rules
into the section `look` of ui.json and run the bundled_styles_apply test on the
standard build. Keep personal paths, local artwork and profile state out of Git.

## Developer tools and regression checks

The normal client loads bundled widget defaults. Use Cargo feature
`dev-tools` only for local development. Set OTERYN_LIVE_SIDEBAR to an absolute
sidebar.otui path as above, then press F10 for the live editor. Cycle
visible named nodes, drag absolute widgets, resize and adjust colours.
Save to widget-styles.json or revert. Ctrl+Shift+F9 toggles the inspector.
The optional OTERYN_DEV_REMOTE=1 switch exposes only aggregate UI counts
and window dimensions via JSON-RPC method oteryn/ui on 127.0.0.1 port
15702. Leave it unset outside local diagnostics.

From apps/client/build_support, run the following against your own matching
captures and diagnostic exports. Replace the sample rectangles with physical
pixels (left top width height) for that layout. Repeat --icon and --panel
for additional icons and panel headers. Use --offline instead of --map
when the world area is intentionally empty.

    python visual_regression.py approved.png current.png --map 200 200 400 300 --icon 20 20 16 16 --panel 20 60 160 18
    python perf_regression.py baseline.zip candidate.zip --tolerance-pct 5

Map contrast is a heuristic. Inspect failures against the original frames.
Record the same play scenario after warm-up with matching graphics settings.
Missing optional GPU and allocation counters do not establish parity.

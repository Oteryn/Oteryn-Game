# Importing local OTUI layouts

From apps/client on Windows with Python 3.9+ on PATH, set the path to your OTClient checkout, then build normally.

```powershell
$env:OTERYN_OTUI_ROOT = (Resolve-Path 'D:/path/to/otclient').Path
cargo build --release -p oteryn-client --features live-ui --bin oteryn-client
python build_support/test_import_otui.py
Remove-Item Env:OTERYN_OTUI_ROOT
```

Without the variable Cargo uses the checked-in sidebar.otui. No external checkout or Python is required for that build. Cargo watches modules and data/styles when import is enabled. It writes generated files below OUT_DIR/otui-import and compiles the result through the existing Rust validator. It does not update the checked-in template.

To inspect the import without building the game, run

```powershell
python build_support/import_otui.py $env:OTERYN_OTUI_ROOT --out "$env:TEMP/otui-audit"
```

* report.json tracks every imported geometry field by source and target line, skipped candidates and event names. Inspect changed and skipped before using another version. A partial input tree can override individual modules. Unmatched properties keep the local values. Empty imports fail.
* catalog.json contains parsed nodes, effective properties from unambiguous style chains, global aliases, condition declarations and warnings. Review repeated keys. The last value wins.
* sidebar.otui is the merged input to the Rust compiler. Only fields consumed by the Bevy widgets can affect rendering. Adding a binding requires a target in the template, a mapping in BINDINGS and a Rust consumer.
* The importer never executes Lua or imports textures. It resolves a subset of state styles, matches known native callbacks, and writes anchor rectangles into anchors.json. Unknown coordinates are null. A solved rectangle alone does not install a widget or an event handler.
* layout.rs provides the channel list, input and button metrics at build time. An absent OTUI tree uses native defaults. Quick Loot columns are rules of the look sheet, and the importer writes them only to the live sheet.

## Window sizes and the look sheet

Window sizes come from `window_layout/window_sizes.json` and other numbers and colours from `toolbar/widget_defaults.json`, both below `crates/client-kit/src/bevy_shell/ui/`. An imported OTUI tree no longer changes the compiled window sizes. The structure of some windows comes from `window_tree/windows.json` in the same folder; an imported OTUI tree does not change it. See *Edit window sizes, spacing and colours while the client runs* in `../HUD_PREVIEW.md`.

### What sidebar.otui is still for

`src/bevy_shell/game_ui/sidebar.otui` holds only geometry that the client needs at build time: numbers that other numbers are computed from (the minimap, the vitals, the inventory, the store button and the menu grid, the heights of the docked widgets, the scrollbar, the analyser graph, the reward and boss grids, the chat tabs, the cooldown icons), the three minimap buttons with their actions, and the window sizes that some crates still read (the test checks that they agree with `window_sizes.json`). The build script checks that this geometry fits together. It is also the template of the importer.

A plain size, gap, place or colour does not belong there. Put it in `widget_defaults.json` under the name of its node, where a live-ui build shows an edit at once. `no_look_value_is_also_a_build_constant` in `crates/client-kit/src/bevy_shell/game_ui/otui.rs` lists every constant that may exist, so a new one is a deliberate choice.

## Live window preview

Start the live-ui build with OTERYN_LIVE_SIDEBAR set to an absolute path. Its directory needs a widget-styles.json containing an object (use {} to begin). In a second terminal run

```powershell
python build_support/watch_otui.py $env:OTERYN_OTUI_ROOT (Split-Path $env:OTERYN_LIVE_SIDEBAR)
```

This projects supported window sizes, Quick Loot columns and chat list/input heights. Manual properties present at start take priority. Ctrl+C restores the original file if it is still owned by the watcher. External edits stop publication on the next import. Window previews leave persisted sizes alone. Use --once in a scratch directory to keep the generated sheet. Editing messagebox.otui next to the sidebar controls the exit dialog separately. Invalid input keeps the last working preview. F10 edits the sidebar subset. Use audit_otui.py for the static binding report.

The importer also emits otui-catalog.json. Copy this file beside the live sidebar for the F10 inspector, or use watch_otui.py to publish it automatically. All parsed nodes, effective properties, conditions, source lines, warning records and available anchor rectangles are retained. The inspector counts only imported event routes. A question mark denotes an unresolved coordinate. Script strings are never evaluated.

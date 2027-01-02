# OTClient 4.2 logic in Bevy

Source files and excerpts under this directory originate from the MIT OTClient 4.2 checkout. Retain LICENSE with the port. No graphics are bundled here.

Use Python 3.10+ with lupa.lua54 and rustc on PATH from apps/client.

    python build_support/otclient/refresh.py --root <otclient-4.2> --check

Omit --check to regenerate the checked-in outputs after changing a reviewed source excerpt. The adapters run locally, without a game session. The client embeds the generated results and needs neither Python nor a Lua process at runtime.

| Module | Original code | Consumer |
|---|---|---|
| Action bar | modules/game_actionbar/logics/ActionBarOptions.lua | actions/arrows.rs indexes actionbar.table by count, visible width, start and direction |
| Key labels | HotkeyShortcuts and translateDisplayHotkey | actions/projection.rs uses hotkeys/labels.rs |
| Chat | SayModes, sayModeChange and the local send branch of sendMessage | chat/widgets.rs and submission.rs use console/speech.rs |
| Battle | onBattleButtonMouseRelease | hud/battle.rs uses battle/release.table, retaining live target checks |
| Geometry | modules/game_actionbar/otui/actionbar.otui and sideactionbar.otui | build_support/otui.rs validates both source files during Cargo builds |

The transitions cover bounded inputs only. The adapters supply a widget model for those inputs. The original game connection, UI event loop, graphics and live state are outside their scope. Unsupported OTUI callbacks remain in the import report. Do not execute arbitrary callback strings.

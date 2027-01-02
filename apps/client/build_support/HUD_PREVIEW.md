# Offline HUD
Build the Windows client with --features live-ui. Set OTERYN_LIVE_SIDEBAR to the absolute editor sidebar path for F10. Launch oteryn-client.exe --hud-preview. This mode uses a new owner with no saved character, login or session. UI actions are drained locally. Empty list states and missing server responses are expected. The game window starts at 1270 x 1205 physical pixels.

With the preview restored, run the following in a terminal with Python 3 and Pillow. Use the actual preview process ID and reference coordinates in physical client pixels.

    python build_support/capture_hud.py PID preview
    python build_support/capture_hud.py PID preview --region reference/battle.png X Y

The output includes hud.png and, for each supplied panel, bevy.png, diff.png and comparison.png. The latter shows reference, client and absolute difference from left to right. There is no scaling. Compare the same UI scale, language, panel configuration and data before interpreting pixel counts.

The generated index.html shows the raw pixels at 1x, 2x and 3x. Use --watch to refresh the capture every three seconds. Stop it with Ctrl+C. Each --region uses a different reference filename. Keep the window restored, and re-check coordinates after resizing or moving a panel. Only use the preview process ID. There is no log-in flow and no command forwarding. F10 opens the editor. Close the preview with Alt+F4.

### Empty map regression check

Use an unmodified offline PNG with no overlays on the map. Pass the top-left
corner and tile size in physical pixels. For the 1270 x 1205 reference layout
at 122% the command is

    python build_support/check_hud_map.py preview/hud.png 228 269 40

For a preview that shows the red player marker, append --player. This
requires one solid centred marker. Missing, damaged and off-centre markers
fail validation. Select this mode before comparing renderer outputs, so
a missing player cannot be mistaken for an empty map.

The check covers 15 by 11 tiles. It exits with status 1 for any extra non-black
pixel and prints the affected bounds (right and bottom exclusive). Adjust
the origin and tile size after resizing or moving docks. Do not use this
check on gameplay captures, which contain world graphics.

### Classic fallback controls

The six neutral controls live in installer/ui-assets/images. To verify the
checked-in PNGs from apps/client, run

    node build_support/classic_controls.mjs

Use Node 22 or newer and pass --write to regenerate only those six files.
This is an authoring tool. The client and installer do not need Node.
The shader-independent one-pixel bevels support the existing nine-slice
insets. The checked and unchecked boxes share the same bounds.

For an isolated preview, copy the controls into a separate copy of the
preview asset tree, preserve all other artwork, and set OTERYN_UI_ASSETS
to that directory before starting --hud-preview. This requires reloading
the image assets at startup. The live widget preset still controls the
centre fill of named frames in clients supporting FrameFill.

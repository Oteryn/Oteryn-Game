# Offline HUD
Build the Windows client with --features live-ui. Set OTERYN_LIVE_SIDEBAR to the absolute editor sidebar path for F10. Launch oteryn-client.exe --hud-preview. This mode uses a new owner with no saved character, login or session. UI actions are drained locally. Empty list states and missing server responses are expected. The game window starts at 1270 x 1205 physical pixels.

With the preview restored, run the following in a terminal with Python 3 and Pillow. Use the actual preview process ID and reference coordinates in physical client pixels.

    python build_support/capture_hud.py PID preview
    python build_support/capture_hud.py PID preview --region reference/battle.png X Y

The output includes hud.png and, for each supplied panel, bevy.png, diff.png and comparison.png. The latter shows reference, client and absolute difference from left to right. There is no scaling. Compare the same UI scale, language, panel configuration and data before interpreting pixel counts.

The generated index.html shows the raw pixels at 1x, 2x and 3x. Use --watch to refresh the capture every three seconds. Stop it with Ctrl+C. Each --region uses a different reference filename. Keep the window restored, and re-check coordinates after resizing or moving a panel. Only use the preview process ID. There is no log-in flow and no command forwarding. F10 opens the editor. Close the preview with Alt+F4.

"""Capture an existing offline Bevy test binary on Windows. No builds or login."""
import argparse
from preview_pages import registry
import ctypes
from ctypes import wintypes as W
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time


def find_window(pid):
    user = ctypes.windll.user32
    hits = []

    @ctypes.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)
    def inspect(hwnd, _):
        owner = W.DWORD()
        user.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
        if owner.value == pid and user.IsWindowVisible(hwnd):
            title = ctypes.create_unicode_buffer(256)
            user.GetWindowTextW(hwnd, title, len(title))
            if title.value == "Oteryn | HUD offline":
                hits.append(hwnd)
        return True

    user.EnumWindows(inspect, 0)
    return hits[0] if len(hits) == 1 else None


def activate(process, delay, logpath):
    deadline = time.monotonic() + 40
    user = ctypes.windll.user32
    while process.poll() is None and time.monotonic() < deadline:
        hwnd = find_window(process.pid)
        if hwnd and b'GPU preprocessing' in logpath.read_bytes():
            break
        time.sleep(.025)
    else:
        raise RuntimeError("Offline window or GPU startup marker missing")
    time.sleep(delay)
    rect = W.RECT()
    user.GetClientRect(hwnd, ctypes.byref(rect))
    if (rect.right, rect.bottom) != (1270, 1205):
        raise RuntimeError("Expected 1270x1205 offline fixture at 100%")
    point = (364 << 16) | 1112
    for msg, flags in [(0x200, 0), (0x201, 1), (0x202, 0)]:
        if process.poll() is not None or find_window(process.pid) != hwnd:
            raise RuntimeError("Offline preview closed before input")
        if not user.PostMessageW(hwnd, msg, flags, point):
            raise ctypes.WinError()
        time.sleep(.13)


def prepare(profile, root, action):
    """Isolate live controls, retaining the native fixture's asset lookup."""
    if not profile.is_dir():
        raise ValueError(f"Missing profile directory: {profile}")
    for name in ('sidebar.otui', 'sidebar-preview.otui', 'widget-styles.json', 'otui-catalog.json'):
        source = profile / name
        if source.is_file():
            shutil.copyfile(source, root / name)
    sidebar = root / 'sidebar.otui'
    if not sidebar.exists() and (root / 'sidebar-preview.otui').is_file():
        sidebar = root / 'sidebar-preview.otui'
    (root / 'preview-toolbar.json').write_text(json.dumps([action or 'highscores']), encoding='utf8')
    env = dict(os.environ, OTERYN_LIVE_SIDEBAR=str(sidebar),
               OTERYN_HUD_TEST_PNG=str(root / 'frame.png'), OTERYN_PREVIEW_SCALE='100',
               OTERYN_NATIVE_REMEMBERED_DEVICES_ENABLED='false')
    for assets in (profile / 'ui-assets', profile / 'hud-preview/ui-assets'):
        if assets.is_dir():
            env.setdefault('OTERYN_UI_ASSETS', str(assets))
            break
    return env


def capture(exe, profile, target, action, delay):
    if (action is not None and action not in registry()) or not 0 <= delay <= 5:
        raise ValueError("Choose a native toolbar action and a delay between 0 and 5 seconds")
    if target.exists() or target.suffix != '.png':
        raise ValueError("Provide a new PNG path")
    target.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        env = prepare(profile, root, action)
        with target.with_suffix('.log').open('xb') as log:
            with subprocess.Popen([exe, '--ignored', '--test-threads=1',
                                   'offline_hud_png', '--nocapture'],
                                  cwd=Path(__file__).resolve().parents[1], env=env,
                                  stdout=log, stderr=log) as process:
                try:
                    if action:
                        activate(process, delay, Path(log.name))
                    try:
                        result = process.wait(timeout=12)
                    except subprocess.TimeoutExpired:
                        # Some large modals obscure the snapshot readiness marker.
                        from PIL import ImageGrab
                        hwnd = find_window(process.pid)
                        if not hwnd or process.poll() is not None:
                            raise RuntimeError("Lost offline window")
                        image = ImageGrab.grab(window=hwnd)
                        if (image.size != (1270, 1205) or find_window(process.pid) != hwnd
                                or image.convert("L").getextrema()[1] < 60):
                            raise RuntimeError("Invalid offline window capture")
                        image.save(target)
                        return "window (native capture timed out)"
                    if result:
                        raise RuntimeError("Offline capture failed. Check log.")
                finally:
                    if process.poll() is None:
                        process.kill()
        shutil.copyfile(root / 'frame.png', target)
        return 'native'


def changes(baseline, frame):
    from PIL import Image, ImageChops
    with Image.open(baseline) as a, Image.open(frame) as b:
        if a.size != b.size or a.size != (1270, 1205):
            raise ValueError("Unexpected capture dimensions")
        diff = ImageChops.difference(a.convert("RGB"), b.convert("RGB"))
        # Ignore the single-slot launcher icon and its hover state.
        diff.paste((0, 0, 0), (1094, 350, 1128, 382))
        return diff.getbbox()


def index(folder, rows):
    from html import escape
    parts = ['<!doctype html><meta charset=utf-8><title>HUD offline</title>',
             '<style>body{background:#222;color:white;font:16px system-ui}a{color:wheat}'
             'article{display:inline-grid;width:310px;margin:6px}img{width:100%}</style>',
             '<h1>Oteryn | HUD offline</h1><a href="baseline.png">Baseline</a>',
             '<p>Changed pixels can indicate a toggle, placeholder or error. Verify each capture.</p>']
    for row in rows:
        key = escape(row['action'])
        parts.append(f"<article>{key} {escape(row.get('source') or '')}")
        if 'error' in row:
            parts.append(escape(row['error']))
        else:
            status = str(row['changed_bounds'] or 'No visible change')
            parts.append(f'<a href="{key}.png"><img loading="lazy" src="{key}.png" alt="{key}">{status}</a>')
        parts.append('</article>')
    (folder / 'index.html').write_text(''.join(parts), encoding='utf8')


def sweep(exe, profile, folder, actions, delay):
    folder.mkdir(parents=True, exist_ok=False)
    base = folder / 'baseline.png'
    capture(exe, profile, base, None, delay)
    failures, rows = [], []
    with (folder / 'results.jsonl').open('x') as out:
        for action in actions:
            target = folder / (action + '.png')
            row = dict(action=action)
            try:
                row['source'] = capture(exe, profile, target, action, delay)
                row['changed_bounds'] = changes(base, target)
            except (OSError, RuntimeError, ValueError, subprocess.TimeoutExpired) as exc:
                row['error'] = str(exc)
                failures.append(action)
            print(json.dumps(row), file=out, flush=True)
            rows.append(row)
            index(folder, rows)
            print(row, flush=True)
    if failures:
        raise RuntimeError(f"Capture failed for {failures}")


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('exe', type=Path)
    parser.add_argument('profile', type=Path)
    parser.add_argument('target', type=Path, help='New PNG for one action or new directory for all')
    parser.add_argument('action', choices=registry() + ['all', 'baseline'])
    parser.add_argument('--delay', type=float, default=.85)
    args = parser.parse_args()
    ctypes.windll.user32.SetProcessDPIAware()
    params = args.exe.resolve(), args.profile.resolve(), args.target.resolve()
    if args.action == 'all':
        sweep(*params, registry(), args.delay)
    else:
        print(capture(*params, None if args.action == 'baseline' else args.action, args.delay))

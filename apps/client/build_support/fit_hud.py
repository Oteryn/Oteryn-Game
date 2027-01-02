"""Normalize the developer preview after Windows' initial DPI constraints."""
import ctypes as c
from ctypes import wintypes as W
from pathlib import Path
import time
u=c.windll.user32
u.SetProcessDPIAware()
pid=int(Path("hud.pid").read_text())
hits=[]
@c.WINFUNCTYPE(c.c_int,W.HWND,W.LPARAM)
def check(h,_):
    p=W.DWORD()
    u.GetWindowThreadProcessId(h,c.byref(p))
    if p.value==pid and u.IsWindowVisible(h):
        title=c.create_unicode_buffer(256)
        u.GetWindowTextW(h,title,256)
        if title.value=="Oteryn | HUD offline":
            hits.append(h)
    return 1
for _ in range(60):
    u.EnumWindows(check,0)
    if hits:
        h=hits[0]
        if u.IsIconic(h):
            raise SystemExit("Restore HUD preview before measuring")
        r=W.RECT()
        u.GetClientRect(h,c.byref(r))
        if (r.right,r.bottom)==(1270,1205):
            break
        u.SetWindowPos(h,0,0,0,1270,1205,0x16)
        hits.clear()
    time.sleep(.25)
else:
    raise SystemExit("Cannot set offline HUD to 1270 x 1205")

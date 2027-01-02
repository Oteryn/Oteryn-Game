"""Capture the offline Bevy client area. Windows, Python 3 and Pillow."""
import argparse
import time
from hud_gallery import render
import ctypes as c
from ctypes import wintypes as W
from pathlib import Path
from PIL import Image, ImageChops, ImageStat

def capture(pid):
    u=c.windll.user32
    u.SetProcessDPIAware()
    handles=[]
    @c.WINFUNCTYPE(c.c_int,W.HWND,W.LPARAM)
    def visit(h,_):
        p=W.DWORD()
        u.GetWindowThreadProcessId(h,c.byref(p))
        if p.value==pid and u.IsWindowVisible(h) and not u.IsIconic(h):
            r=W.RECT()
            u.GetClientRect(h,c.byref(r))
            if r.right>=640 and r.bottom>=480:
                handles.append((h,r.right,r.bottom))
        return 1
    u.EnumWindows(visit,0)
    if len(handles)!=1:
        raise RuntimeError("Need one visible, restored HUD preview window")
    h,w,l=handles[0]
    g=c.windll.gdi32
    dc=u.GetDC(h)
    mem=g.CreateCompatibleDC(dc)
    bm=g.CreateCompatibleBitmap(dc,w,l)
    old=g.SelectObject(mem,bm)
    try:
        if not u.PrintWindow(h,mem,3):
            raise RuntimeError("Window capture failed")
        buf=c.create_string_buffer(w*l*4)
        if g.GetBitmapBits(bm,len(buf),buf)!=len(buf):
            raise RuntimeError("Short bitmap read")
        im=Image.frombytes("RGB",(w,l),buf.raw,"raw","BGRX")
        if not im.getbbox():
            raise RuntimeError("Black capture")
        return im
    finally:
        g.SelectObject(mem,old)
        g.DeleteObject(bm)
        g.DeleteDC(mem)
        u.ReleaseDC(h,dc)

def compare(im,ref,folder,x,y):
    w,h=ref.size
    if x<0 or y<0 or x+w>im.width or y+h>im.height:
        raise ValueError("Reference region exceeds client bounds")
    actual=im.crop((x,y,x+w,y+h))
    diff=ImageChops.difference(actual,ref)
    r,g,b=diff.split()
    count=w*h-ImageChops.lighter(r,ImageChops.lighter(g,b)).histogram()[0]
    print(folder.name, w,h,"different",count,"of",w*h,"mean abs RGB",ImageStat.Stat(diff).mean)
    folder.mkdir(exist_ok=True,parents=True)
    actual.save(folder/"bevy.png")
    diff.save(folder/"diff.png")
    triplet=Image.new("RGB",(3*w,h))
    for i,img in enumerate((ref,actual,diff)):
        triplet.paste(img,(i*w,0))
    triplet.save(folder/"comparison.png")

if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("pid",type=int)
    p.add_argument("out",type=Path)
    p.add_argument("--region",nargs=3,action="append",default=[],metavar=("REFERENCE","X","Y"))
    p.add_argument("--watch",action="store_true",help="Repeat until the offline client is closed or Ctrl+C")
    args=p.parse_args()
    args.out.mkdir(exist_ok=True,parents=True)
    try:
        while True:
            try:
                im=capture(args.pid)
            except RuntimeError as err:
                if not args.watch:
                    raise
                print(err)
                break
            im.save(args.out/"hud.png")
            print("HUD",im.size,flush=True)
            for file,x,y in args.region:
                ref=Path(file)
                compare(im,Image.open(ref).convert("RGB"),args.out/ref.stem,int(x),int(y))
            render(args.out)
            if not args.watch:
                break
            time.sleep(3)
    except KeyboardInterrupt:
        pass

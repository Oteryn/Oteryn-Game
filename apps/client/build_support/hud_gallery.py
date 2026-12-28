"""Local comparison viewer for the native HUD. Keeps the reference images local."""
import argparse
from pathlib import Path
from html import escape
from PIL import Image, ImageChops

def render(out):
    parts = ['''<!doctype html><html lang="pl"><meta charset="utf-8">
<title>Oteryn | HUD offline</title>
<style>
body{background:#1e1e1e;color:#eee;font:15px system-ui;margin:24px auto;max-width:1280px}
header{position:sticky;top:0;z-index:5;background:#1e1e1e;padding:12px 0}
h1{font-size:21px;display:inline;margin-right:28px}h2{font-size:17px}
input{vertical-align:middle}small{color:#ddd}a{color:#f3cd84}figure{display:inline-grid;margin:0 12px 15px 0;vertical-align:top}img{image-rendering:pixelated;background:#111;max-width:none}section{border-top:1px solid #494949;padding:8px;overflow:auto}
</style><header><h1>Oteryn / HUD offline</h1>
<label>Powiększenie <select id="scale"><option>1</option><option>2</option><option>3</option></select> ×</label>
&nbsp; <label><input id="auto" type="checkbox"> Odświeżaj co 3 s</label>
&nbsp; <a href="hud.png">Pełny zrzut Bevy</a></header>
<p>Porównanie w pikselach obszaru gry. Różnice obejmują też tekst, wybrane filtry, stan danych i położenie wycinka.</p>''']
    for p in sorted(out.glob('*/comparison.png')):
        im=Image.open(p).convert("RGB")
        w,h=im.width//3,im.height
        ref=im.crop((0,0,w,h))
        ref.save(p.with_name("reference.png"))
        diff=Image.open(p.with_name("diff.png")).convert("RGB")
        r,g,b=diff.split()
        hist=ImageChops.lighter(r,ImageChops.lighter(g,b)).histogram()
        parts.append(f'<section><h2>{escape(p.parent.name)} · {w} × {h}</h2><p>{w*h-hist[0]} z {w*h} pikseli różni się. {sum(hist[9:])} ma różnicę większą niż 8 w co najmniej jednym kanale RGB.</p>')
        for name,label in [('reference','OTClient offline'),('bevy','Oteryn Bevy'),('diff','Różnica bezwzględna')]:
            parts.append(f'<figure><figcaption>{label}</figcaption><img data-w="{w}" src="{escape(p.parent.name)}/{name}.png" alt="{label}"></figure>')
        parts.append('</section>')
    parts.append('''<section><h2>Cały interfejs</h2><img src="hud.png" alt="HUD"></section>
<script>
const scale=document.querySelector('#scale'),auto=document.querySelector('#auto')
function zoom(){for(const img of document.querySelectorAll('[data-w]'))img.width=Number(img.dataset.w)*Number(scale.value)}
scale.onchange=zoom
setInterval(()=>{if(auto.checked)for(const img of document.images)img.src=img.src.split('?')[0]+'?'+Date.now()},3000)
</script></html>''')
    (out/'index.html').write_text(''.join(parts),encoding='utf8')

if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument('out',type=Path)
    render(p.parse_args().out)

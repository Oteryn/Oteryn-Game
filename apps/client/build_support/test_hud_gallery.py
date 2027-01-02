"""Offline gallery refresh tests. Node is optional for the viewer script check."""
import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

from PIL import Image
from hud_gallery import render


class Gallery(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)

    def panel(self, name, delta):
        folder = self.root / name
        folder.mkdir(exist_ok=True)
        Image.new("RGB", (6, 2)).save(folder / "comparison.png")
        Image.new("RGB", (2, 2), (delta, 0, 0)).save(folder / "diff.png")

    def page(self):
        render(self.root)
        return (self.root / "index.html").read_text(encoding="utf8")

    def test_new_frame_updates_metrics_entries_and_urls(self):
        self.panel("prey", 0)
        first = self.page()
        self.panel("prey", 11)
        self.panel("skills", 1)
        second = self.page()
        self.assertIn("0 z 4", first)
        self.assertNotIn("skills/", first)
        self.assertIn("4 z 4", second)
        self.assertIn("skills/bevy.png?v=", second)
        versions = lambda s: set(re.findall(r'src="[^"]+\?v=(\d+)"', s))
        self.assertEqual(len(versions(second)), 1)
        self.assertNotEqual(versions(first), versions(second))
        self.assertEqual(second.count("?v="), 7)

    @unittest.skipUnless(shutil.which("node"), "requires Node for JavaScript")
    def test_watch_replaces_document_and_restores_view(self):
        script = self.page().split("<script>")[1].split("</script>")[0]
        harness = r"""
const assert=require("node:assert/strict")
function open(href){
  const level={value:"1"}, box={}, panel={scrollLeft:0}, img={dataset:{w:"20"}}
  let next, tick, load
  const window={scrollY:0,scrollTo:(_,y)=>window.scrollY=y,addEventListener:(_,f)=>load=f}
  const document={querySelector:s=>s==="#scale"?level:box,querySelectorAll:s=>s==="section"?[panel]:[img]}
  const location={href,replace:url=>next=url}
  function setInterval(f,ms){assert.equal(ms,3000);tick=f}
  {SCRIPT}
  if(load)load()
  return {window,level,box,panel,img,refresh:()=>{tick();return next}}
}
const first=open("file:///C:/test/index.html")
assert.equal(first.refresh(),undefined)
first.box.checked=true
first.level.value="3"
first.window.scrollY=321
first.panel.scrollLeft=40
const url=first.refresh()
assert.match(url,/index.html\?watch=1/)
const second=open(url)
assert.equal(second.box.checked,true)
assert.equal(second.img.width,60)
assert.equal(second.window.scrollY,321)
assert.equal(second.panel.scrollLeft,40)
second.box.checked=false
assert.equal(second.refresh(),undefined)
"""
        subprocess.run(["node", "-e", harness.replace("SCRIPT", script)], check=True)

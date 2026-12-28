# SPDX-License-Identifier: MIT
"""Usage: python3 glyphcheck.py path/to/a/font/directory
Requires freetype-py, fonttools and unicodedata2==17.0.0.
"""
import sys
import freetype
import unicodedata2 as u
from fontTools.unicodedata import script
from pathlib import Path
assert u.unidata_version=='17.0.0'
intended={k for k in range(0x110000) if u.category(chr(k)).startswith('L') and script(chr(k)) not in ('Zinh','Zyyy','Zzzz')}
remaining=intended.copy()
failed=[]
root=Path(sys.argv[1])
def priority(p):
 s=str(p)
 if 'NodaliaArco-Regular' in s:return 0
 if 'NodaliaArcoMono-Regular'in s:return 1
 if 'Noto' in s:return 2
 if 'UniHieroglyphica'in s or 'Plangothic' in s:return 3
 if 'unifont' in s:return 4
 return 5
for path in sorted([p for p in root.rglob('*') if p.suffix.lower() in ('.ttf','.ttc','.otf') and 'Preview' not in p.name],key=lambda p:(priority(p),p.name)):
 before=len(remaining)
 for index in range(freetype.Face(str(path)).num_faces):
  face=freetype.Face(str(path),index=index)
  face.set_pixel_sizes(0,40)
  for k,idx in face.get_chars():
   if k not in remaining or not idx:continue
   try:
    face.load_glyph(idx, freetype.FT_LOAD_RENDER|freetype.FT_LOAD_NO_HINTING)
    bmp=face.glyph.bitmap
    if not bmp.width or not bmp.rows or not any(bmp.buffer):failed.append((k,path.name));continue
   except freetype.FT_Exception:failed.append((k,path.name));continue
   remaining.remove(k)
 if len(remaining)!=before:print(path.name,before-len(remaining),len(remaining),flush=True)
print('Unicode',u.unidata_version,'scripts',len({script(chr(k))for k in intended}),'letters',len(intended),'empty or rejected attempts',len(failed),'unresolved',len(remaining))
print([(hex(k),u.name(chr(k),'')) for k in sorted(remaining)[:18]])
assert not remaining

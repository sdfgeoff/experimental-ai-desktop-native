"""Build original Liberation Sans curves and conservative 16-band masks for UI text."""
from pathlib import Path
import json,struct
import numpy as np
from fontTools.ttLib import TTFont
from fontTools.pens.basePen import BasePen
out=Path(__file__).resolve().parents[1]/"assets/text"
font=TTFont('/usr/share/fonts/liberation/LiberationSans-Regular.ttf');gs=font.getGlyphSet();em=font['head'].unitsPerEm
class Pen(BasePen):
 def __init__(self):super().__init__(gs);self.curves=[];self.p=None;self.start=None
 def _moveTo(self,p):self.p=p;self.start=p
 def _lineTo(self,p):self.curves.append([self.p,p,p]);self.p=p
 def _qCurveToOne(self,c,p):self.curves.append([self.p,c,p]);self.p=p
 def _closePath(self):
  if self.p!=self.start:self._lineTo(self.start)
 def _endPath(self):pass
chars=list(json.loads((out.parent/'font.json').read_text())['glyphs']);arr=np.zeros((len(chars),256,4),np.float16);meta={};band_bytes=bytearray()
for row,ch in enumerate(chars):
 name=font.getBestCmap().get(ord(ch),font.getBestCmap()[ord('?')]);p=Pen();
 if ch!='\u00ad':gs[name].draw(p)
 assert len(p.curves)<=128
 for i,curve in enumerate(p.curves):
  a,b,c=np.array(curve)/em;arr[row,2*i]=[*a,*b];arr[row,2*i+1,:2]=c
 segments=[np.array([arr[row,2*i,:2],arr[row,2*i,2:],arr[row,2*i+1,:2]],float) for i in range(len(p.curves))]
 if segments:
  points=np.concatenate(segments);lo=points.min(axis=0);hi=points.max(axis=0)
 else:lo=np.zeros(2);hi=np.ones(2)
 extent=np.maximum(hi-lo,1e-6);band_bytes.extend(struct.pack('<4f',*lo,*extent))
 for band in range(16):
  b0=lo[1]+extent[1]*band/16;b1=lo[1]+extent[1]*(band+1)/16;mask=0
  for i,seg in enumerate(segments):
   if seg[:,1].min()==seg[:,1].max():continue
   if seg[:,1].max()>=b0-1e-6 and seg[:,1].min()<=b1+1e-6:mask|=1<<i
  band_bytes.extend(struct.pack('<4I',*((mask>>(32*j))&0xffffffff for j in range(4))))
 meta[ch]={'row':row,'count':len(p.curves),'advance':0 if ch=='\u00ad' else font['hmtx'][name][0]/em,'bounds':[*lo,*hi]}
arr.tofile(out/'curves.f16');(out/'bands.bin').write_bytes(band_bytes);(out/'glyphs.json').write_text(json.dumps(meta))
print(len(meta),'glyphs; max edges',max(g['count'] for g in meta.values()))

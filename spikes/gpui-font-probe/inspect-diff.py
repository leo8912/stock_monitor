from pathlib import Path
import numpy as np
from PIL import Image
root=Path(__file__).resolve().parent
arr={m:np.asarray(Image.open(root/f"window-{m}.png").convert("RGB"),dtype=np.int16) for m in ("default","grayscale","subpixel")}
def report(a,b,name):
    d=np.abs(arr[a]-arr[b]); mask=d.max(axis=2)>0; mask[752:800,40:235]=False
    print("==",name,"total",int(mask.sum()))
    ys,xs=np.nonzero(mask)
    print("bbox",[int(xs.min()),int(ys.min()),int(xs.max())+1,int(ys.max())+1] if len(xs) else None)
    if not len(xs): return
    # ten-pixel horizontal bands with most diffs
    yh=np.bincount(ys,minlength=mask.shape[0]); xh=np.bincount(xs,minlength=mask.shape[1])
    print("y bands(20px):", [(y,int(yh[y:y+20].sum())) for y in range(0,mask.shape[0],20) if yh[y:y+20].sum()>0])
    print("x bands(100px):", [(x,int(xh[x:x+100].sum())) for x in range(0,mask.shape[1],100) if xh[x:x+100].sum()>0])
    # sample a few diff pixels and values
    picks=[(int(xs[len(xs)*k//10]),int(ys[len(xs)*k//10])) for k in range(10)]
    for x,y in picks[:6]: print(" sample",x,y,"a=",arr[a][y,x].tolist(),"b=",arr[b][y,x].tolist(),"d=",d[y,x].tolist())
for a,b in [("default","subpixel"),("default","grayscale"),("grayscale","subpixel")]: report(a,b,a+" vs "+b)
# compare against a freshly re-captured default still present? no; check whether default matches subpixel in main content x>=340,y>=45
for a,b in [("default","subpixel"),("default","grayscale"),("grayscale","subpixel")]:
    d=np.abs(arr[a]-arr[b]); m=d.max(axis=2)>0; m[752:800,40:235]=False
    print("region",a,b,{ "titlebar y<50":int(m[:50,:].sum()), "sidebar y>=50 x<335":int(m[50:, :335].sum()), "main y>=50 x>=335":int(m[50:,335:].sum()), "edges x<12 or x>=1356":int(m[:, :12].sum()+m[:,1356:].sum()) })

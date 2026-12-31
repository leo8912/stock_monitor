# -*- coding: utf-8 -*-
from PIL import Image
import shutil, os
repo=r'D:\code\easyquotation-rs'; assets=os.path.join(repo,'assets')
src=r'D:\code\stock\stock_monitor\resources\icon.ico'
# 1) 替换托盘/打包用 ICO
shutil.copy2(src, os.path.join(assets,'app_icon.ico'))
# 2) 生成窗口图标 RGBA：用 ICO 的 48x48 放大到 64x64（IconData 直接嵌入）
im=Image.open(src)
im=max(im.ico.sizes(), key=lambda s: s[0])
ico_img=Image.open(src).ico.getimage(ico_img_size) if False else None
# 正确取最大帧
icon=Image.open(src)
big=max(icon.ico.sizes())
frame=icon.ico.getimage(big).convert('RGBA')
frame=frame.resize((64,64), Image.LANCZOS)
with open(os.path.join(assets,'app_icon_64.rgba'),'wb') as f: f.write(frame.tobytes())
frame.save(os.path.join(assets,'app_icon_64.png'))
print('ICO', os.path.getsize(os.path.join(assets,'app_icon.ico')), 'RGBA', 64*64*4, 'FRAME', big)

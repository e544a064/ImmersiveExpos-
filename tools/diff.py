"""Compare a desktop screenshot with the overlay's first animation frame.

Alignment check: any window that is not reproduced at exactly its original
position/size shows up as a bright shape in the difference mask.
"""
import sys
from PIL import Image, ImageChops

a = Image.open(sys.argv[1]).convert("RGB")
b = Image.open(sys.argv[2]).convert("RGB")
diff = ImageChops.difference(a, b)
w, h = diff.size

# Ignore our own chrome: left strip, header band, bottom taskbar.
left, top, bottom = 320, 62, 1395
crop = diff.crop((left, top, w, bottom))
px = crop.load()
cw, ch = crop.size
count = 0
first = None
for y in range(ch):
    for x in range(cw):
        r, g, bb = px[x, y]
        if max(r, g, bb) > 14:
            count += 1
            if first is None:
                first = (x + left, y + top)
print(f"{w}x{h}: {count} differing pixels in the content area "
      f"({100.0 * count / (cw * ch):.3f}%), first={first}")

mask = Image.new("RGB", (w, h), (0, 0, 0))
mp = mask.load()
for y in range(top, bottom):
    for x in range(left, w):
        r, g, bb = diff.getpixel((x, y))
        v = min(255, max(r, g, bb) * 8)
        mp[x, y] = (v, v, v)
mask.save(sys.argv[3])

# RBeaver app icon

Beaver in a gear holding a database cylinder: RBeaver's own mark, supplied by the owner (2026-12-22).
Not DBeaver's logo; never use DBeaver's artwork here.

| File | Use |
|------|-----|
| `source/rbeaver-icon-original.png` | Original 2048×2048 artwork as supplied (has a watermark sparkle in the bottom-right corner, so don't ship it). |
| `png/rbeaver-1024.png` | **Master**: cropped to the artwork (watermark excluded), transparent, centred with ~4% padding. |
| `png/rbeaver-{512,256,128,64,48,32,16}.png` | Lanczos downscales of the master. |
| `rbeaver.ico` | Windows icon (16/32/48/64/256). |

The 16 px size is just an orange gear; a simplified small-size version would read better.

Regenerate from the original (ImageMagick 7):

```sh
SRC=source/rbeaver-icon-original.png
BOX=$(magick $SRC -alpha extract -fill black -draw "rectangle 1860,1860 2047,2047" -threshold 3% -format '%@' info:)
magick $SRC -crop "$BOX" +repage -background none -gravity center -resize 1640x1640 -extent 1708x1708 -resize 1024x1024 png/rbeaver-1024.png
for n in 512 256 128 64 48 32 16; do magick png/rbeaver-1024.png -filter Lanczos -resize ${n}x${n} -strip png/rbeaver-$n.png; done
magick png/rbeaver-{16,32,48,64,256}.png rbeaver.ico
```

Icon colours are brand colours, not UI theme tokens. The rule against hard-coded hex values
applies to widget code, not to icon artwork.

#!/usr/bin/env python3
# 수학 기호(U+2200~22FF)는 메뉴의 √ 체크 표시 때문에 넣었다.
# 사용: pip install fonttools && python3 tools/subset_font.py <D2Coding-Regular.ttf> crates/app/assets/fonts/BaramCanMono-Regular.ttf
# 원본 Regular 는 baram-term 의 D2Coding-Ver1.3.2-20180524-all.ttc 0번 글꼴 (TTCollection(...).fonts[0].save(...)).
# D2Coding Regular → 영문·기호 + 현대 한글 11,172자. OFL 예약 이름 때문에 글꼴 이름을 바꾼다.
import sys
from fontTools import subset
from fontTools.ttLib import TTFont
src, dst = sys.argv[1], sys.argv[2]
NEW = "BaramCanMono"
uni = [*range(0x20,0x7F), *range(0xA0,0x100), *range(0x2000,0x2070), *range(0x2190,0x2200), *range(0x2200,0x2300),
       *range(0x2500,0x25A0), *range(0x25A0,0x2600), *range(0x3000,0x3040), *range(0x3130,0x3190), *range(0xAC00,0xD7A4)]
f = TTFont(src)
opt = subset.Options(); opt.name_IDs = ['*']; opt.name_languages = ['*']; opt.notdef_outline = True
s = subset.Subsetter(opt); s.populate(unicodes=uni); s.subset(f)
for r in f['name'].names:
    if r.nameID in (1, 3, 4, 6, 16, 17, 21, 22):
        t = r.toUnicode()
        r.string = t.replace("D2Coding", NEW).replace("D2코딩", NEW)
f.save(dst)
g = TTFont(dst)
print({r.nameID: r.toUnicode() for r in g['name'].names if r.nameID in (0,1,4,6) and r.langID in (0x409,0x412)})
print("glyphs", len(g.getGlyphOrder()), "hangul", sum(1 for c in g.getBestCmap() if 0xAC00<=c<=0xD7A3))

"""生成内置的界面字体：思源黑体（Noto Sans SC）常规字重，只保留 GB2312 常用字。

用法：python tools/build_font.py <NotoSansSC-VF.ttf>    （需要 pip install fonttools）
"""
import sys
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

OUT = Path(__file__).resolve().parent.parent / "assets" / "NotoSansSC-Regular-subset.ttf"

chars = set(range(0x20, 0x7F)) | set(range(0xA0, 0x180)) | set(range(0x2000, 0x2070))
chars |= set(range(0x3000, 0x3030)) | set(range(0xFF00, 0xFFF0)) | {ord("→")}
for high in range(0xA1, 0xF8):
    for low in range(0xA1, 0xFF):
        try:
            chars |= {ord(c) for c in bytes([high, low]).decode("gb2312")}
        except UnicodeDecodeError:
            pass
# 弯引号和省略号在中文字体里占一整格，去掉后会改用 egui 自带的窄字形。
chars -= {ord(c) for c in "‘’“”…"}

font = TTFont(sys.argv[1])
options = subset.Options(hinting=False, layout_features=["kern"], name_IDs=["*"])
subsetter = subset.Subsetter(options)
subsetter.populate(unicodes=chars)
subsetter.subset(font)
instantiateVariableFont(font, {"wght": 400}, inplace=True)
font.save(OUT)
print(OUT, OUT.stat().st_size)

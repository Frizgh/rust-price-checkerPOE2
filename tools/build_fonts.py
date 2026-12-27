#!/usr/bin/env python3
"""Собирает урезанные шрифты для окна: только нужные буквы, без подсказок для экрана.
Нужен fonttools (pip install fonttools) и исходные файлы:
  AlegreyaSC-Medium.ttf   https://github.com/google/fonts/tree/main/ofl/alegreyasc
  Lato-Regular, Lato-Bold https://www.latofonts.com
Запуск: build_fonts.py папка_с_исходниками data/
Все три под SIL Open Font License 1.1: текст в data/OFL.txt. Урезанные версии по её условиям носят другое имя."""
import os
import sys

from fontTools import subset
from fontTools.ttLib import TTFont

LATIN = list(range(0x20, 0x7F)) + [0xA0, 0xAB, 0xBB, 0xB7, 0xD7, 0xF6, 0xE9, 0xFC, 0xE4, 0x2013, 0x2014, 0x2018, 0x2019, 0x201C, 0x201D, 0x2026, 0x2022, 0xB1, 0xB0]
SIGNS = [0x2248, 0x2192, 0x2190, 0x2212, 0x2260, 0x2264, 0x2265, 0x2009, 0x202F]
CYRILLIC = [0x401, 0x451] + list(range(0x410, 0x450)) + [0x2116]


def straight_digits(f):
    """Цифры в рост букв: в шрифтах «капителью» по умолчанию стоят старинные, пляшущие по высоте."""
    table, swap = f["GSUB"].table, {}
    for rec in table.FeatureList.FeatureRecord:
        if rec.FeatureTag == "lnum":
            for i in rec.Feature.LookupListIndex:
                for st in table.LookupList.Lookup[i].SubTable:
                    swap.update(getattr(getattr(st, "ExtSubTable", st), "mapping", {}))
    for t in f["cmap"].tables:
        for ch in range(0x30, 0x3A):
            if t.cmap.get(ch) in swap:
                t.cmap[ch] = swap[t.cmap[ch]]


def make(src, out, name, letters, digits=False, zoom=1.0):
    f = TTFont(src)
    if digits:
        straight_digits(f)
    o = subset.Options()
    o.layout_features, o.hinting, o.notdef_outline, o.name_IDs = ["kern"], False, True, [0, 1, 2, 13, 14]
    o.drop_tables += ["DSIG"]
    s = subset.Subsetter(o)
    s.populate(unicodes=letters)
    s.subset(f)
    f["head"].unitsPerEm = round(f["head"].unitsPerEm / zoom)
    for r in list(f["name"].names):
        if r.nameID == 1:
            f["name"].setName(name, 1, r.platformID, r.platEncID, r.langID)
    for i in (2, 3, 4, 6):
        f["name"].removeNames(nameID=i)
    f.flavor = None
    f.save(out)
    print(out, os.path.getsize(out), "байт")


if __name__ == "__main__":
    a, b = sys.argv[1], sys.argv[2]
    make(f"{a}/AlegreyaSC-Medium.ttf", f"{b}/caps.ttf", "PriceCheck Caps", LATIN, digits=True, zoom=1.028)
    for src, out in (("Lato-Regular", "lato"), ("Lato-Bold", "lato-bold")):
        if os.path.exists(f"{a}/{src}.ttf"):
            make(f"{a}/{src}.ttf", f"{b}/{out}.ttf", "PriceCheck Sans", LATIN + SIGNS + CYRILLIC)

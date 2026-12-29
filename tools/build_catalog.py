"""从解包后的游戏文件生成 data/catalog.json。

用法: python tools/build_catalog.py <UAssetGUI 导出的 json 目录> <repak 解包目录>
json 目录需要包含 OSB_*, OC_*, ID_*, IDAT_* 以及 INV_<职业>（BP_<职业>Inventory）。
步骤见 README。
"""
import glob
import json
import os
import struct
import sys

SRC, EXT = sys.argv[1], sys.argv[2]
OUT = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "data", "catalog.json")
DWARVES = ["Driller", "Engineer", "Gunner", "Scout"]
KINDS = {"SCAT_OC_Clean": "clean", "SCAT_OC_Balanced": "balanced", "SCAT_OC_Unstable": "unstable"}


def load(name):
    with open(os.path.join(SRC, name + ".json"), encoding="utf-8-sig") as f:
        return json.load(f)


def locres(lang):
    """读取 UE 的 locres（版本 3），返回 {key: 文本}。"""
    path = os.path.join(EXT, "FSD", "Content", "Localization", "Game", lang, "Game.locres")
    d = open(path, "rb").read()
    assert d[16] == 3, "未知的 locres 版本"

    def string(o):
        n = struct.unpack_from("<i", d, o)[0]
        if n >= 0:
            return d[o + 4 : o + 3 + n].decode("utf8", "replace") if n else "", o + 4 + n
        return d[o + 4 : o + 2 - 2 * n].decode("utf-16le"), o + 4 - 2 * n

    o = struct.unpack_from("<q", d, 17)[0]
    count, o = struct.unpack_from("<i", d, o)[0], o + 4
    strings = []
    for _ in range(count):
        s, o = string(o)
        o += 4  # 引用计数
        strings.append(s)
    o = 29
    spaces, o = struct.unpack_from("<i", d, o)[0], o + 4
    out = {}
    for _ in range(spaces):
        _, o = string(o + 4)
        keys, o = struct.unpack_from("<i", d, o)[0], o + 4
        for _ in range(keys):
            key, o = string(o + 4)
            out[key] = strings[struct.unpack_from("<i", d, o + 4)[0]]
            o += 8
    return out


ZH, EN = locres("zh-CN"), locres("en")


def object_name(asset, index):
    return asset["Imports"][-index - 1]["ObjectName"] if index < 0 else asset["Exports"][index - 1]["ObjectName"]


def props(export):
    data = export.get("Data")
    return {p["Name"].lower(): p for p in data} if isinstance(data, list) else {}


def save_id(export):
    """按存档里的字节顺序返回 SaveGameID。"""
    raw = bytes.fromhex(props(export)["savegameid"]["Value"][0]["Value"].strip("{}").replace("-", ""))
    return b"".join(raw[i : i + 4][::-1] for i in range(0, 16, 4)).hex()


def names(asset, export_name=None):
    for e in asset["Exports"]:
        p = props(e).get("name")
        if (export_name is None or e["ObjectName"] == export_name) and p and "Text" in p["$type"]:
            en = EN.get(p["Value"]) or p.get("CultureInvariantString")
            return {"zh": ZH.get(p["Value"]) or en, "en": en}
    raise KeyError(export_name)


# ID_* 指向武器类 WPN_X_C；IDAT_* 是显示数据，通过文件所在目录关联。
idat_by_dir = {}
for root, _, files in os.walk(os.path.join(EXT, "FSD", "Content", "WeaponsNTools")):
    for f in files:
        if f.startswith("IDAT_") and f.endswith(".uasset"):
            idat_by_dir.setdefault(root, []).append(f[:-7])
id_dir = {}
for root, _, files in os.walk(os.path.join(EXT, "FSD", "Content", "WeaponsNTools")):
    for f in files:
        if f.startswith("ID_") and f.endswith(".uasset"):
            id_dir[f[:-7]] = root

banks = {}
for path in glob.glob(os.path.join(SRC, "OSB_*.json")):
    asset = load(os.path.basename(path)[:-5])
    exports = asset["Exports"]
    item, ocs = set(), []
    for e in exports:
        if not e["ObjectName"].startswith("SCE_"):
            continue
        p = props(e)
        inner = props(exports[p["item"]["Value"] - 1])
        item.add(object_name(asset, inner["owningitem"]["Value"]))
        oc = object_name(asset, inner["overclock"]["Value"])
        ocs.append({"id": save_id(e), **names(load(oc), oc), "kind": KINDS[object_name(asset, p["category"]["Value"])]})
    assert len(item) == 1, path
    banks[item.pop()] = ocs

weapons = []
for dwarf in DWARVES:
    inv = load("INV_" + dwarf)
    slots = {k: v for e in inv["Exports"] for k, v in props(e).items()}
    for slot in ("primaryweapons", "secondaryweapons"):
        for i, ref in enumerate(slots[slot]["Value"]):
            item = object_name(inv, ref["Value"])
            idats = idat_by_dir[id_dir[item]]
            assert len(idats) == 1, (item, idats)
            weapons.append(
                {
                    "id": save_id(load(item)["Exports"][0]),
                    **names(load(idats[0])),
                    "dwarf": dwarf.lower(),
                    "starter": i == 0,  # 列表第一把是职业自带武器
                    "overclocks": sorted(banks.pop(item), key=lambda o: (list(KINDS.values()).index(o["kind"]), o["en"])),
                }
            )
assert not banks, banks.keys()
ids = [o["id"] for w in weapons for o in w["overclocks"]]
assert len(ids) == len(set(ids))
with open(OUT, "w", encoding="utf8", newline="\n") as f:
    json.dump(weapons, f, ensure_ascii=False, indent=1)
    f.write("\n")
print(f"{len(weapons)} 把武器, {len(ids)} 个超频 -> {OUT}")

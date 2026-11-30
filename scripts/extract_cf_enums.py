#!/usr/bin/env python3
"""从 参照实现 源码提取 CurseForge/Modrinth 分类枚举 + 中文标签 + 加载器枚举。

产出（两份同源数据，保证 Rust/TS 字面一致）：
  scripts/out/cf_enums.json  —— 中间 JSON
用法：python3 scripts/extract_cf_enums.py
"""
import json
import re
import sys
from pathlib import Path

参照实现 = Path("/tmp/zl2/ZalithLauncher/src/main/java/com/movtery/zalithlauncher")
MODELS = 参照实现 / "game/download/addon/platform/curseforge/models"
STRINGS = Path("/tmp/zl2/ZalithLauncher/src/main/res/values-zh-rCN/strings.xml")

def load_strings() -> dict[str, str]:
    text = STRINGS.read_text(encoding="utf-8")
    out = {}
    for m in re.finditer(r'<string name="([^"]+)"[^>]*>(.*?)</string>', text, re.S):
        out[m.group(1)] = re.sub(r"\s+", "", m.group(2)).replace("\\'", "'").replace('\\"', '"')
    return out

def parse_enum(path: Path, enum_name: str) -> list[tuple[str, str, str]]:
    """返回 [(ENTRY, code/describe, displayNameRes)]。"""
    text = path.read_text(encoding="utf-8")
    m = re.search(rf"enum class {enum_name}\b.*?{{(.*?)\n}}", text, re.S)
    if not m:
        raise SystemExit(f"enum {enum_name} not found in {path}")
    body = m.group(1)
    entries = []
    # 每个条目：ENTRY { ... describe/code ... getDisplayName(): Int = R.string.xxx }
    for em in re.finditer(r"(\w+)\s*\(?[^{]*\)?\s*\{(.*?)\}", body, re.S):
        name, inner = em.group(1), em.group(2)
        if name in ("ANY", "ALL") or name.islower():
            pass
        code = None
        cm = re.search(r'describe\(\): String = "(\d+)"', inner) or re.search(
            r'(?:classID|code)\s*=\s*(\d+)', inner
        )
        if cm:
            code = cm.group(1)
        dm = re.search(r"R\.string\.(\w+)", inner)
        label_res = dm.group(1) if dm else None
        entries.append((name, code, label_res))
    return entries

def main():
    strings = load_strings()
    groups = {
        "mod": ("CurseForgeModCategory", MODELS / "_CurseForgeCategories.kt"),
        "modpack": ("CurseForgeModpackCategory", MODELS / "_CurseForgeCategories.kt"),
        "resourcepack": ("CurseForgeResourcePackCategory", MODELS / "_CurseForgeCategories.kt"),
        "shaderpack": ("CurseForgeShaderCategory", MODELS / "_CurseForgeCategories.kt"),
        "saves": ("CurseForgeSavesCategory", MODELS / "_CurseForgeCategories.kt"),
    }
    # 实际枚举名探测
    cat_text = (MODELS / "_CurseForgeCategories.kt").read_text(encoding="utf-8")
    found = re.findall(r"enum class (CurseForge\w+Category)", cat_text)
    print("enums found:", found, file=sys.stderr)

    data = {"categories": {}, "loaders": {}, "classids": {}, "features": {}}
    names = {}
    for i, key in enumerate(["mod", "modpack", "resourcepack", "saves", "shaderpack"]):
        ename = found[i] if i < len(found) else None
        if not ename:
            continue
        entries = parse_enum(MODELS / "_CurseForgeCategories.kt", ename)
        lst = []
        for name, code, res in entries:
            zh = strings.get(res or "", "")
            if not zh:
                zh = name.title()
            lst.append({"id": code, "label": zh, "en": name})
        data["categories"][key] = lst

    # 加载器（CF ModLoader：参照实现 curseForgeModLoaderFilters 同款四项 + 构造码）
    ml_text = (MODELS / "_CurseForgeModLoader.kt").read_text(encoding="utf-8")
    for m in re.finditer(r"(\w+)\((\d+),\s*\"(\w+)\"\)", ml_text):
        name, code, api = m.group(1), m.group(2), m.group(3)
        if name in ("FORGE", "FABRIC", "NEOFORGE", "QUILT"):
            data["loaders"][name.lower()] = {"code": int(code), "api": api}

    # classId 映射（CurseForgeClassID）
    cl = (MODELS / "CurseForgeClassID.kt").read_text(encoding="utf-8")
    for m in re.finditer(r"(\w+)\((\d+),\s*\"([\w-]+)\"\)", cl):
        data["classids"][m.group(1).lower()] = {
            "id": int(m.group(2)), "slug": m.group(3)
        }

    # ModrinthFeatures（模组分区的补充分类 facet）
    mf = 参照实现 / "game/download/addon/platform/modrinth/models/ModrinthFeatures.kt"
    if mf.exists():
        text = mf.read_text(encoding="utf-8")
        for em in re.finditer(r"(\w+)\s*\{\s*override fun facetValue\(\): String = \"([\w-]+)\"", text):
            zh = strings.get(f"download_addon_features_{em.group(2).replace('-','_')}", "")
            data["features"][em.group(2)] = zh or em.group(1)

    out = Path("/home/z/my-project/scripts/out")
    out.mkdir(parents=True, exist_ok=True)
    (out / "cf_enums.json").write_text(json.dumps(data, ensure_ascii=False, indent=1))
    print("categories:", {k: len(v) for k, v in data["categories"].items()})
    print("loaders:", data["loaders"])
    print("classids:", data["classids"])
    print("features:", data["features"])

if __name__ == "__main__":
    main()

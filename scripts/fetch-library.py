"""Downloads the free (CC0) scanned materials and furniture used by room designs.

    python scripts/fetch-library.py

Writes frontend/public/library/{materials,models} and index.json. Files that are
already there are kept. Needs Pillow and numpy. Sources: polyhaven.com and
ambientcg.com (both CC0).

Colour maps are divided by their own average colour, so in 3D the result is
"chosen colour x grain": a wall painted #7d8b76 really comes out as #7d8b76.
"""
import concurrent.futures as cf
import io
import json
import pathlib
import urllib.request
import zipfile

import numpy as np
from PIL import Image

OUT = pathlib.Path(__file__).resolve().parent.parent / "frontend" / "public" / "library"
AGENT = {"User-Agent": "asset-fetcher/1.0"}

# our name: (source, resolution, metres per repeat or None = as published, keep hue)
# "acg:" = ambientcg.com, the rest polyhaven.com. Both CC0.
MATERIALS = {
    "walnut": ("walnut_veneer", "1k", None, True),
    "oak": ("oak_veneer_01", "1k", None, True),
    "teak": ("teak_veneer", "1k", 1.6, True),
    "herringbone": ("herringbone_parquet", "2k", None, True),
    "planks": ("laminate_floor_02", "2k", None, True),
    "marble_white": ("acg:Marble012", "2K", 2.4, False),
    "marble_beige": ("acg:Marble020", "2K", 2.4, False),
    "marble_black": ("acg:Marble016", "2K", 2.4, False),
    "travertine": ("acg:Travertine009", "1K", 1.8, True),
    "granite": ("acg:Granite002A", "1K", 1.0, False),
    "texture_paint": ("clay_plaster", "1k", None, False),
    "brick": ("painted_brick", "1k", None, False),
    "stone": ("stone_wall_04", "1k", None, False),
    "wallpaper": ("acg:Wallpaper001A", "1K", 1.0, False),
    "grasscloth": ("hessian_230", "1k", None, False),
    "linen": ("acg:Fabric066", "1K", 0.5, False),
    "weave": ("acg:Fabric061", "1K", 0.3, False),
    "boucle": ("acg:Fabric084", "1K", 0.45, False),
    "velvet": ("acg:Fabric023", "1K", 0.6, False),
    "leather": ("leather_white", "1k", None, False),
    "rug": ("acg:Carpet016", "1K", 0.6, False),
}

# grain runs across the picture; turned so that it runs up like the others
TURNED = {"teak"}

MODELS = [
    "sofa_02", "sofa_03", "Sofa_01", "modern_arm_chair_01", "mid_century_lounge_chair", "ArmChair_01",
    "modern_coffee_table_01", "modern_coffee_table_02", "coffee_table_round_01", "industrial_coffee_table",
    "side_table_01", "modern_wooden_cabinet", "potted_plant_01", "potted_plant_02", "potted_plant_04",
    "modern_ceiling_lamp_01", "Chandelier_02", "ceramic_vase_01", "ceramic_vase_02", "throw_pillows_01",
    "hanging_picture_frame_01", "hanging_picture_frame_02", "dining_chair_02",
]


def get(url: str) -> bytes:
    with urllib.request.urlopen(urllib.request.Request(url, headers=AGENT), timeout=60) as r:
        return r.read()


def files(asset: str) -> dict:
    return json.loads(get(f"https://api.polyhaven.com/files/{asset}"))


def info(asset: str) -> dict:
    return json.loads(get(f"https://api.polyhaven.com/info/{asset}"))


def neutral(raw: bytes, keep_hue: bool) -> tuple[Image.Image, str]:
    """Colour map without its overall colour, plus that colour as #rrggbb."""
    a = np.asarray(Image.open(io.BytesIO(raw)).convert("RGB")).astype(np.float32) / 255
    lin = a ** 2.2
    mean = lin.reshape(-1, 3).mean(0)
    detail = lin / mean
    if not keep_hue:
        detail = np.repeat((lin @ [0.2126, 0.7152, 0.0722] / (mean @ [0.2126, 0.7152, 0.0722]))[..., None], 3, 2)
    # 1/1.6 leaves room for highlights; the renderer multiplies it back
    out = np.clip(detail / 1.6, 0, 1) ** (1 / 2.2)
    rgb = (mean ** (1 / 2.2) * 255).round().astype(int)
    return Image.fromarray((out * 255).astype(np.uint8)), "#%02x%02x%02x" % tuple(rgb)


def maps(source: str, res: str) -> tuple[dict[str, bytes], float]:
    """Colour, normal and roughness pictures, and the metres they cover."""
    if source.startswith("acg:"):
        z = zipfile.ZipFile(io.BytesIO(get(f"https://ambientcg.com/get?file={source[4:]}_{res}-JPG.zip")))
        ends = {"color": "_Color.jpg", "normal": "_NormalGL.jpg", "rough": "_Roughness.jpg"}
        return {k: z.read(n) for k, e in ends.items() for n in z.namelist() if n.endswith(e)}, 1.0
    f = files(source)
    ends = {"color": ("Diffuse", "diffuse", "Color"), "normal": ("nor_gl",), "rough": ("Rough", "rough")}
    found = {k: next((f[x][res]["jpg"]["url"] for x in xs if x in f), None) for k, xs in ends.items()}
    return {k: get(u) for k, u in found.items() if u}, (info(source).get("dimensions") or [1000])[0] / 1000


def upright(k: str, img: Image.Image) -> Image.Image:
    """Quarter turn; a normal map's directions turn with it."""
    a = np.rot90(np.asarray(img))
    return Image.fromarray(np.stack([255 - a[..., 1], a[..., 0], a[..., 2]], 2) if k == "normal" else a.copy())


def material(name: str) -> tuple[str, dict]:
    source, res, metres, keep_hue = MATERIALS[name]
    d = OUT / "materials" / name
    meta = d / "meta.json"
    if meta.exists() and json.loads(meta.read_text())["source"] == source:
        return name, json.loads(meta.read_text())
    d.mkdir(parents=True, exist_ok=True)
    got, published = maps(source, res)
    img, colour = neutral(got["color"], keep_hue)
    turn = name in TURNED
    (upright("color", img) if turn else img).save(d / "color.jpg", quality=88)
    for k in ("normal", "rough"):
        if k in got:
            img = Image.open(io.BytesIO(got[k])).convert("RGB")
            (upright(k, img) if turn else img).save(d / f"{k}.jpg", quality=88)
    m = {"source": source, "metres": metres or round(published, 3), "color": colour, "normal": "normal" in got, "rough": "rough" in got}
    meta.write_text(json.dumps(m))
    return name, m


def model(asset: str) -> tuple[str, dict | None]:
    d = OUT / "models" / asset
    main = d / f"{asset}.gltf"
    if not main.exists():
        offered = files(asset)
        if "gltf" not in offered:
            print(f"skipped {asset}: only offered as {', '.join(offered)}")
            return asset, None
        g = offered["gltf"]["1k"]["gltf"]
        for rel, inc in g["include"].items():
            p = (d / rel).resolve()
            if d.resolve() not in p.parents:
                raise ValueError(f"{asset}: unexpected path {rel}")
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_bytes(get(inc["url"]))
        main.write_bytes(get(g["url"]))
    doc = json.loads(main.read_text())
    lo, hi = np.full(3, np.inf), np.full(3, -np.inf)
    for m in doc["meshes"]:
        for prim in m["primitives"]:
            a = doc["accessors"][prim["attributes"]["POSITION"]]
            lo, hi = np.minimum(lo, a["min"]), np.maximum(hi, a["max"])
    tris = sum(doc["accessors"][p["indices"]]["count"] // 3 for m in doc["meshes"] for p in m["primitives"] if "indices" in p)
    return asset, {"size": [round(float(v), 3) for v in hi - lo], "triangles": tris, "parts": [n.get("name") for n in doc["nodes"]]}


if __name__ == "__main__":
    with cf.ThreadPoolExecutor(8) as ex:
        mats = dict(ex.map(material, MATERIALS))
        mods = {k: v for k, v in ex.map(model, MODELS) if v}
    (OUT / "index.json").write_text(json.dumps({"materials": mats, "models": mods}, indent=1))
    total = sum(p.stat().st_size for p in OUT.rglob("*") if p.is_file())
    print(f"{len(mats)} materials, {len(mods)} models, {total / 1e6:.0f} MB")
    for k, v in mats.items():
        print("  ", k, v)
    for k, v in mods.items():
        print("  ", k, v)

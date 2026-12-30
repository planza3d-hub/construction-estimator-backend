"""Measures how well photos usually fit each sentence, into words.fit.json.

Some sentences fit every photo a little better than others ("a shaker kitchen"); only what
fits clearly better than usual counts. Run after words.py, with a wall of a few thousand photos:
  python tools/fit.py ../../data/files/trends/wall.json
"""
import base64, json, pathlib, sys
import numpy as np

here = pathlib.Path(__file__).parent.parent
words = json.loads((here / "words.json").read_text("utf8"))
rows = np.frombuffer((here / "words.bin").read_bytes(), "<f4").reshape(-1, 512)
wall = json.loads(pathlib.Path(sys.argv[1]).read_text("utf8"))
looks = [l for l in wall["looks"] if l["id"] in wall["eyes"]]
eyes = np.stack([np.frombuffer(base64.b64decode(wall["eyes"][l["id"]]), np.int8) for l in looks]).astype(np.float32)
eyes /= np.linalg.norm(eyes, axis=1, keepdims=True)
inside = np.array([l["rooms"][0] not in ("front", "balcony", "parking") for l in looks])
best, at = {}, 0
for group, m in words.items():
    for name, sentences in m.items():
        best[group, name] = (eyes @ rows[at : at + len(sentences)].T).max(1)
        at += len(sentences)
out = {}
note = lambda key, v: out.__setitem__(key, [round(float(v.mean()), 5), round(float(max(v.std(), 0.008)), 5)])
for name in words["part"]:
    note(f"part/{name}", (best["part", name] - best["plain", name])[inside])
for room in words["room"].keys() | {"floor", "ceiling", "paint"}:
    mine = np.array([room in l["rooms"] for l in looks])
    for kind in words[room]:
        note(f"{room}/{kind}", best[room, kind][mine])
for group in ("style", "material", "element"):
    for name in words[group]:
        note(f"{group}/{name}", best[group, name])
(here / "words.fit.json").write_text(json.dumps(dict(sorted(out.items())), indent=0) + "\n", "utf8", newline="\n")
print(len(looks), "photos,", len(out), "names")

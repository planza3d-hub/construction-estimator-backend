"""Paints the stone-look wall sheet (cloudy, polished) used by room designs.

    python scripts/paint-stone-sheet.py

Writes frontend/public/library/materials/stone_sheet. Our own picture, without
seams, stored like the scanned ones: pattern divided by its average colour.
"""
import json
import pathlib

import numpy as np
from PIL import Image

OUT = pathlib.Path(__file__).resolve().parent.parent / "frontend" / "public" / "library" / "materials" / "stone_sheet"
N = 2048
rng = np.random.default_rng(21)


def noise(power: float, low: float = 1, high: float = N) -> np.ndarray:
    """Seamless noise, -1..1 for most points; `low` and `high` in waves per picture."""
    fx, fy = np.meshgrid(np.fft.fftfreq(N) * N, np.fft.rfftfreq(N) * N, indexing="ij")
    f = np.hypot(fx, fy)
    f[0, 0] = 1
    amp = f**-power * (f >= low) * np.exp(-((f / high) ** 2))
    a = np.fft.irfft2(np.fft.rfft2(rng.standard_normal((N, N))) * amp, s=(N, N))
    return a / (a.std() * 2)


def moved(a: np.ndarray, dx: np.ndarray, dy: np.ndarray) -> np.ndarray:
    y, x = np.mgrid[0:N, 0:N]
    return a[(y + dy).astype(int) % N, (x + dx).astype(int) % N]


def step(a: np.ndarray, lo: float, hi: float) -> np.ndarray:
    t = np.clip((a - lo) / (hi - lo), 0, 1)
    return t * t * (3 - 2 * t)


wx, wy = noise(1.8, 3) * 70, noise(1.8, 3) * 70
cloud = moved(noise(1.75, 4), wx, wy)
patch = moved(noise(1.5, 5), wy, wx)
grain = noise(0.75, 40, 700)
# worn edges: the grain decides where a dark patch ends
dark = step(patch + grain * 0.42, 0.0, 1.0)
pale = step(cloud + grain * 0.2, -0.1, 0.9)
fleck = step(grain, 0.75, 1.25) * step(patch, -0.5, 0.5)

base, brown, white, spot = (np.array(c, np.float32) for c in ([190, 178, 168], [146, 128, 116], [218, 211, 204], [122, 104, 93]))
rgb = base + (white - base) * pale[..., None] * 0.95
rgb += (brown - rgb) * dark[..., None] * 0.72
rgb += (spot - rgb) * fleck[..., None] * 0.35
rgb *= 1 + 0.045 * moved(noise(1.15, 6, 300), wx, wy)[..., None]
lin = np.clip(rgb / 255 + grain[..., None] * 0.014, 0, 1) ** 2.2
mean = lin.reshape(-1, 3).mean(0)
OUT.mkdir(parents=True, exist_ok=True)
Image.fromarray((np.clip(lin / mean / 1.6, 0, 1) ** (1 / 2.2) * 255).astype(np.uint8)).save(OUT / "color.jpg", quality=86)
# a flat polished sheet
Image.new("RGB", (16, 16), (128, 128, 255)).save(OUT / "normal.jpg", quality=95)
Image.new("RGB", (16, 16), (255, 255, 255)).save(OUT / "rough.jpg", quality=95)
colour = "#%02x%02x%02x" % tuple((mean ** (1 / 2.2) * 255).round().astype(int))
(OUT / "meta.json").write_text(json.dumps({"source": "painted by scripts/paint-stone-sheet.py", "metres": 3.0, "color": colour, "normal": True, "rough": True}))
print(colour)

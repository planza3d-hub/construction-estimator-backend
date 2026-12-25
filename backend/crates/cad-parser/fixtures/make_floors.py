# Generates fixtures/floors_mm.dxf and fixtures/floors_1to100.pdf
# (requires: pip install ezdxf matplotlib).
#
# One file, three drawings, drawn the way many Indian offices draw them:
#   - walls as closed outlines on layer "wl" (230 mm outer, 115 mm inner);
#   - a decoy layer "wall" holding wardrobe hanger symbols (not walls);
#   - doors beside corners (the wall stops one door-width short), door blocks
#     with swings on layer "Door"; window blocks "W1" in outer-wall gaps;
#   - GROUND FLOOR PLAN (Living + Bed room), FIRST FLOOR PLAN (Hall, Bed room,
#     Toilet), and a FURNITURE LAYOUT copy of the ground floor.
# The PDF is the same drawing plotted at 1:100 on paper, without layers,
# with dimension texts (as a plotted CAD sheet has).
import ezdxf
import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt

T, t = 230.0, 115.0
walls_by_plan = {}


def plan(ox, oy, first=False):
    """Wall rectangles (x0, y0, x1, y1) for one plan at offset ox, oy."""
    r = []

    def h(x0, x1, y, th):  # horizontal wall piece, centre-line y
        r.append((ox + x0, oy + y - th / 2, ox + x1, oy + y + th / 2))

    def v(x, y0, y1, th):
        r.append((ox + x - th / 2, oy + y0, ox + x + th / 2, oy + y1))

    # outer box, centre-line 0..9000 x 0..7000
    if first:
        h(-T / 2, 9000 + T / 2, 0, T)
    else:
        h(-T / 2, 1500, 0, T)  # main door gap 1500..2500
        h(2500, 9000 + T / 2, 0, T)
    h(-T / 2, 5500, 7000, T)  # window gap 5500..7000
    h(7000, 9000 + T / 2, 7000, T)
    v(0, -T / 2, 7000 + T / 2, T)
    v(9000, -T / 2, 7000 + T / 2, T)
    # internal wall x=4500 stops 900 short of the bottom wall: a door beside the corner
    v(4500, T / 2 + 900, 7000, t)
    if first:
        # toilet / bedroom wall y=3500, door beside the corner at x 4557..5457
        h(4500 + t / 2 + 900, 9000, 3500, t)
    return r


def door(msp, at, rot, size):
    msp.add_blockref(f"DOOR-{size}", at, dxfattribs={"layer": "Door", "rotation": rot})


doc = ezdxf.new("R2013", units=4)
msp = doc.modelspace()
for name in ["wl", "wall", "Door", "WINDOW", "TEXT"]:
    doc.layers.add(name)
for size in (900, 1000, 750):
    b = doc.blocks.new(f"DOOR-{size}")
    b.add_line((0, 0), (0, size))
    b.add_arc((0, 0), size, 0, 90)
w = doc.blocks.new("W1")
w.add_line((0, 0), (1500, 0))
w.add_line((0, 60), (1500, 60))

pdf_lines, pdf_texts = [], []
drawings = [(0, 0, False, "GROUND FLOOR PLAN"), (14000, 0, True, "FIRST FLOOR PLAN"), (0, -14000, False, "FURNITURE LAYOUT")]
for ox, oy, first, title in drawings:
    for x0, y0, x1, y1 in plan(ox, oy, first):
        pts = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
        msp.add_lwpolyline(pts, close=True, dxfattribs={"layer": "wl"})
        pdf_lines.append(pts + [pts[0]])
    if not first:
        door(msp, (ox + 1500, oy + T / 2), 0, 1000)
    door(msp, (ox + 4500 - t / 2, oy + T / 2), 0, 900)
    if first:
        door(msp, (ox + 4500 + t / 2, oy + 3500 - t / 2), 0, 900)
    msp.add_blockref("W1", (ox + 5500, oy + 7000 - 30), dxfattribs={"layer": "WINDOW"})
    # hanger symbols in the bedroom wardrobe, on the decoy layer "wall"
    for k in range(40):
        x = ox + 6000 + k * 25
        msp.add_line((x, oy + 6300), (x, oy + 6800), dxfattribs={"layer": "wall"})
        pdf_lines.append([(x, oy + 6300), (x, oy + 6800)])
    # door swings for the PDF (quarter circles)
    labels = [("LIVING", 2200, 3500), ("BED ROOM", 6700, 3500)] if not first else [("HALL", 2200, 3500), ("BED ROOM", 6700, 5200), ("TOILET", 6700, 1700)]
    labels += [(title, 3000, -1500)]
    for s, x, y in labels:
        msp.add_text(s, dxfattribs={"layer": "TEXT", "height": 250 if s != title else 400}).set_placement((ox + x, oy + y))
        pdf_texts.append((s, ox + x, oy + y, 250 if s != title else 400))
    # overall dimensions (for the PDF scale): a dimension line with its text
    for (a, b, txt, tx, ty) in [((-T / 2, -900), (9000 + T / 2, -900), "9230", 4200, -850), ((-900, -T / 2), (-900, 7000 + T / 2), "7230", -1800, 3500)]:
        pdf_lines.append([(ox + a[0], oy + a[1]), (ox + b[0], oy + b[1])])
        pdf_texts.append((txt, ox + tx, oy + ty, 200))
    pdf_lines.append([(ox + 300, oy + 7800), (ox + 3300, oy + 7800)])
    pdf_texts.append(("3000", ox + 1600, oy + 7850, 200))

doc.saveas("floors_mm.dxf")

# PDF at 1:100: 1 mm of building = 0.01 mm of paper = 0.02835 pt
mm_to_in = 1 / 25.4 / 100
matplotlib.rcParams["pdf.fonttype"] = 42
xs = [p[0] for l in pdf_lines for p in l]
ys = [p[1] for l in pdf_lines for p in l]
x0, x1, y0, y1 = min(xs) - 2500, max(xs) + 500, min(ys) - 2500, max(ys) + 1500
fig = plt.figure(figsize=((x1 - x0) * mm_to_in, (y1 - y0) * mm_to_in))
ax = fig.add_axes((0, 0, 1, 1))
ax.set_xlim(x0, x1)
ax.set_ylim(y0, y1)
ax.axis("off")
for l in pdf_lines:
    ax.plot([p[0] for p in l], [p[1] for p in l], color="black", lw=0.3)
from matplotlib.patches import Arc

for ox, oy, first, _ in drawings:
    swings = [(ox + 1500, oy + T / 2, 1000), (ox + 4500 - t / 2, oy + T / 2, 900)] if not first else [(ox + 4500 - t / 2, oy + T / 2, 900), (ox + 4500 + t / 2, oy + 3500 - t / 2, 900)]
    for cx, cy, r in swings:
        # a true arc: written to the PDF as Bézier curves, as CAD plots do
        ax.add_patch(Arc((cx, cy), 2 * r, 2 * r, theta1=0, theta2=90, lw=0.2))
for s, x, y, hgt in pdf_texts:
    ax.text(x, y, s, fontsize=hgt * mm_to_in * 72, va="baseline")
ax.text(x0 + 500, y0 + 500, "SCALE 1:100", fontsize=8)
fig.savefig("floors_1to100.pdf")
print("ok")

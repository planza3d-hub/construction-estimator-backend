# Generates fixtures/two_rooms_mm.dxf (requires: pip install ezdxf).
# 8 m x 5 m, two rooms split by a 115 mm wall that meets the outer walls at
# their midpoints; 230 mm outer walls; doors D1, D2 and window W1.
import ezdxf
doc = ezdxf.new("R2013", units=4)  # 4 = millimetres
msp = doc.modelspace()
for name in ["A-WALL", "A-DOOR", "A-GLAZ", "A-ANNO-TEXT"]:
    doc.layers.add(name)
L = lambda a, b: msp.add_line(a, b, dxfattribs={"layer": "A-WALL"})
# Outer faces (230 mm external walls, centre-line box 0..8000 x 0..5000)
# bottom outer face with door gap x 1500..2500
L((-115, -115), (1500, -115)); L((2500, -115), (8115, -115))
L((8115, -115), (8115, 5115))
# top outer face with window gap x 5500..7000
L((8115, 5115), (7000, 5115)); L((5500, 5115), (-115, 5115))
L((-115, 5115), (-115, -115))
# bottom inner faces
L((115, 115), (1500, 115)); L((2500, 115), (3942.5, 115)); L((4057.5, 115), (7885, 115))
L((1500, -115), (1500, 115)); L((2500, -115), (2500, 115))           # door jambs
# top inner faces
L((7885, 4885), (7000, 4885)); L((5500, 4885), (4057.5, 4885)); L((3942.5, 4885), (115, 4885))
L((5500, 4885), (5500, 5115)); L((7000, 4885), (7000, 5115))         # window jambs
# side inner faces
L((115, 4885), (115, 115)); L((7885, 115), (7885, 4885))
# 115 mm internal wall at x = 4000 with a door gap y 2000..2900
L((3942.5, 115), (3942.5, 2000)); L((3942.5, 2900), (3942.5, 4885))
L((4057.5, 115), (4057.5, 2000)); L((4057.5, 2900), (4057.5, 4885))
L((3942.5, 2000), (4057.5, 2000)); L((3942.5, 2900), (4057.5, 2900))
# door blocks
d = doc.blocks.new("DOOR-1000"); d.add_line((0, 0), (0, 1000)); d.add_arc((0, 0), 1000, 0, 90)
d9 = doc.blocks.new("DOOR-900"); d9.add_line((0, 0), (0, 900)); d9.add_arc((0, 0), 900, 0, 90)
msp.add_blockref("DOOR-1000", (1500, 115), dxfattribs={"layer": "A-DOOR"})
msp.add_blockref("DOOR-900", (4057.5, 2000), dxfattribs={"layer": "A-DOOR", "rotation": 90})
w = doc.blocks.new("WIN-1500"); w.add_line((0, 0), (1500, 0)); w.add_line((0, 115), (1500, 115))
msp.add_blockref("WIN-1500", (5500, 5000), dxfattribs={"layer": "A-GLAZ"})
for txt, x, y in [("LIVING ROOM", 2000, 2500), ("BED ROOM", 6000, 2500), ("D1", 2000, -500), ("D2", 4300, 2450), ("W1", 6250, 5500)]:
    msp.add_text(txt, dxfattribs={"layer": "A-ANNO-TEXT", "height": 200}).set_placement((x, y))
doc.saveas("two_rooms_mm.dxf")
print("ok")

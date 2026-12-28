import sys
import ezdxf

path = sys.argv[1]
doc = ezdxf.readfile(path)
msp = doc.modelspace()
for e in msp:
    if e.dxf.layer != "0":
        continue
    t = e.dxftype()
    if t == "ARC":
        print("ARC", e.dxf.handle, "center", tuple(e.dxf.center), "r", e.dxf.radius,
              "start", e.dxf.start_angle, "end", e.dxf.end_angle, "ext", tuple(e.dxf.extrusion))
        print("  wcs start", tuple(e.start_point), "wcs end", tuple(e.end_point))

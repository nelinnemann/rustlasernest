"""Inspect the structure of a LaserNest vector PDF: page content, XObjects, fonts."""
from __future__ import annotations

import sys

from pypdf import PdfReader


def main() -> int:
    reader = PdfReader(sys.argv[1])
    print("pages", len(reader.pages))
    page = reader.pages[int(sys.argv[2]) - 1]
    print("--- page dict ---")
    print(page)
    contents = page.get_contents()
    data = contents.get_data() if contents is not None else b""
    print("--- page content bytes", len(data), "---")
    print(repr(data[:2000]))
    resources = page.get("/Resources")
    if resources is not None:
        resources = resources.get_object()
        print("--- resources ---")
        print(resources)
        xobjects = resources.get("/XObject")
        if xobjects is not None:
            xobjects = xobjects.get_object()
            for name, ref in xobjects.items():
                obj = ref.get_object()
                print(f"--- XObject {name} ref={ref} ---")
                print(obj)
                stream = obj.get_data()
                print("stream bytes", len(stream))
                print(repr(stream[:1500]))
                xres = obj.get("/Resources")
                if xres is not None:
                    print("form resources:", xres.get_object())
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

# Native Overprint package exporter

`exporter.py`, `fabrication.py` and `models.py` are from Overprint revision c73215d93550f81e3e31271bf7c2298362daa832, `packages/kicad/overprint_export/`, MIT licensed (LICENSE). This matches deploy/native-overprint.lock.json.

`export.py` is the reviewed integration entry point. It loads only the hub's private PCB snapshot and disables external model lookup. Live in-memory packages come from the separately installed KiCad plugin, whose native UI owns approval. The host checks source and artwork freshness before returning a package.

# Native Overprint package exporter

`exporter.py`, `fabrication.py` and `models.py` are from Overprint revision 094378410b0e035e80e28bb70417df3eaa97cc63, `packages/kicad/overprint_export/`, MIT licensed (LICENSE). This matches deploy/native-overprint.lock.json.

`export.py` is the reviewed integration entry point. It loads only the hub's private PCB snapshot and disables external model lookup for fabrication-only requests. Assembled requests use `secure_models.py`: model reads are confined to the canonical project and installed KiCad 3D library, with private bounded copies; embedded STEP references remain inside the board snapshot. Live in-memory packages come from the separately installed KiCad plugin, whose native UI owns approval. The host checks source and artwork freshness before returning a package.

`compat.py` adapts newer fork snapshots only inside the private export job using the selected Backplane KiCad CLI. It requests a lossless KiCad 10 copy without force or approximation-dropping flags. The original PCB/project is never rewritten; unsupported features refuse native export.

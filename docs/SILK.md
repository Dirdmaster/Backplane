# Silk in Backplane

Silk opens the Overprint SDK inside the GPUI workspace. The hub reads the
selected local thread's canonical KiCad boards in the main hardware checkout,
even when the thread's code uses a worktree, and saves artwork to a sibling
`.overprint` file. It checks both the source and artwork revisions before
replacing the sidecar. Bring the board and sidecar together when copying a
project into a different worktree.

Build the pinned SDK from the Overprint source checkout, then bundle it and
point the hub build at the result:

```sh
root="$PWD"
OVERPRINT_SOURCE=/absolute/path/to/overprint node scripts/build-native-overprint.mjs
(cd native/host && BACKPLANE_OVERPRINT_DIR="$root/build/overprint-assets" \
  ../../scripts/cargo-q build --offline --locked --bin backplane-hub)
(cd native/gpui && ../../scripts/cargo-q build --offline --locked --features cef --bins)
```

Use the [CEF packaging instructions](browser-gpui-cef.md) for the runtime and
helper apps. The native preview uses a separate hub home and board copies.
Select a thread, then pick **silk** in the right-hand rail. A single board opens
automatically. The editor saves changes as they happen. If saving fails,
Silk offers a retry and an artwork backup.

The official browser workspace uses the same hub storage and bundled SDK.
Build its client with `bun web/build.ts`, then select **silk** for a local
thread containing a board. The editor fills its pane and follows the workspace
theme. It requires a same-origin authenticated connection to the hub.

Agents use eleven `overprint_*` MCP tools and the bundled `overprint` skill.
They inspect and change artwork through the same SDK executor as manual editing.
With the pane closed, the hub runs an isolated, short-lived browser helper.
Build it with `scripts/build-browser.sh` and install Chrome on the hub. The helper
uses no personal browser profile and permits same-origin requests only.

Every mutation requires the latest inspection revision. The hub guards source
and artwork revisions when saving, permits one editor/background job per board,
expires disconnected editors, and refuses agent writes during review mode or on
a copied hub. A reconnect checks disk freshness and retains conflicting local
edits for backup. Closed sessions have no retained Undo history. Geist regular
and bold are bundled for text creation without an external font service.

The compact **Board actions** menu has **Export JLCPCB colour ZIP**, **Refresh PCB**,
**Sync from KiCad**, artwork backup and conflict recovery. The ZIP combines native
KiCad Gerbers/drills with both full-colour artwork sides and registration files.
The native exporter reads a private copy and checks PCB/artwork freshness before
and after export. KiCad 10 and its pcbnew Python module are required on the hub;
`BACKPLANE_KICAD_PYTHON` overrides discovery. This is a file export for direct
upload/review at JLCPCB. Backplane's existing Buy it ordering service is unchanged.
No order, payment or upload happens through Silk's export action.

Live sync discovers the current plugin v3 on the hub's loopback ports 43190–43199.
Enable Overprint sync in KiCad, choose its connection in Silk and approve in
KiCad. Credentials stay in hub memory. Snapshot requests check board identity,
size, hash, expiry and PCB/artwork revisions. The source PCB is not saved by sync.
Artwork keeps its millimetre coordinates; changed bounds require confirmation.
Matching saved-file provenance retains assembled models. A changed-source import
that cannot resolve them is refused by background editing. Explicit refresh
requires confirmation and initiates a portable backup containing the previous
models before replacement; Cancel preserves the previous scene. Native backup
delivery is acknowledged after writing the download cache. In a browser, keep
the downloaded backup before discarding the old scene.
Pairing is scoped to the selected session and matching board name. Choose the
correct native board when different projects have the same board filename.

Native iOS and Android clients expose the hub's **silk** rail entry. The editor
loads from the authenticated hub, follows the selected board and theme, and uses
the platform SVG picker. ZIP exports and artwork backups enter the existing
native download/share UI. Dirty work gets a native recovery backup before a
background/close checkpoint; the editor remains alive while its save completes.
Recovery files remain in the app's download cache, so save important backups to
Files/Downloads. Native iOS and Android builds and their automated policy/rail
checks are qualified locally. Physical phone interaction is not yet verified.
Exported files still need fabricator preview and physical validation.

Focused checks: `node --test test/overprint/*.test.mjs` (real Chrome required for
the background test), and `scripts/cargo-q test --offline --bin backplane-hub
overprint`. Tests use synthetic PCB content and private temporary homes.

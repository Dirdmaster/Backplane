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

Manufacturing ZIP export, live KiCad snapshots and native phone launch are the
remaining completion slices. The browser's responsive layout is separate from
native iOS/Android integration.

Focused checks: `node --test test/overprint/*.test.mjs` (real Chrome required for
the background test), and `scripts/cargo-q test --offline --bin backplane-hub
overprint`. Tests use synthetic PCB content and private temporary homes.

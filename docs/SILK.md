# Silk in the native desktop

Silk opens the Overprint SDK inside the GPUI workspace. The hub reads the
selected local thread's KiCad boards and saves artwork to a sibling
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

The native port currently covers manual editing. Chat artwork tools,
manufacturing ZIP export, live KiCad snapshots, and phone clients are outside
this port.

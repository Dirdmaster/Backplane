# Silk in Backplane

Silk opens the Overprint SDK inside the GPUI workspace. The hub reads the
selected local thread's canonical KiCad boards in the main hardware checkout,
even when the thread's code uses a worktree, and saves artwork to a sibling
`.overprint` file. It checks both the source and artwork revisions before
replacing the sidecar. Bring the board and sidecar together when copying a
project into a different worktree.

Silk is distributed by the versioned `overprint-backplane` Rust crate. The hub,
desktop client and bundled-skills crate pin the same exact version. The Cargo
package includes the prebuilt editor, bridge, tool definitions, native export
resources and skill. Backplane builds do not need Bun, a sibling Overprint
checkout or a compatibility patch for Silk.

```sh
(cd native/host && ../../scripts/cargo-q build --offline --locked --bin backplane-hub)
(cd native/gpui && ../../scripts/cargo-q build --offline --locked --features cef --bins)
```

For routine updates, bump `overprint-backplane` in the Cargo manifests and update
the lockfiles. The package manifest drives both served editor resources and the
native authenticated-resource policy. Backplane supplies authentication, canonical
project selection, KiCad IPC and controlled runtime capabilities; the package owns
artwork storage, session and command behaviour, font-provider validation and sync
protocols. Host protocol incompatibility is reported before accepting work.

Package production and release verification are documented in
[the producer repository](https://github.com/Dirdmaster/overprint/tree/main/packages/backplane).
The initial release is available on
[crates.io](https://crates.io/crates/overprint-backplane). Consumer builds use the
registry package and committed lockfile checksums.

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
edits for backup. Closed sessions have no retained Undo history. Fonts are fetched
on demand using the hub operator's Google Fonts API key. No font files or API
keys are bundled with Silk. New text requires configuration and a
network connection; saved text keeps its frozen outlines for offline viewing
and export.

The compact **Board actions** menu has **Export JLCPCB colour ZIP**, **Refresh PCB**,
**Sync from KiCad**, artwork backup and conflict recovery. The ZIP combines native
KiCad Gerbers/drills with both full-colour artwork sides and registration files.
The native exporter reads a private copy and checks PCB/artwork freshness before
and after export. KiCad 10 and its pcbnew Python module are required on the hub;
`BACKPLANE_KICAD_PYTHON` overrides discovery. This is a file export for direct
upload/review at JLCPCB. Backplane's existing Buy it ordering service is unchanged.
No order, payment or upload happens through Silk's export action.

Silk automatically checks the selected board every 1.5 seconds while open. It uses
Backplane's existing GUI IPC route and `SaveDocumentToString` for unsaved changes,
without saving the PCB or starting another KiCad instance. If no editor is open,
it follows the saved project board. The full document path is checked on both
sides of capture. Closed-pane AI commands use the same native snapshot and reject
changes arriving during execution. Native exports use that exact live snapshot,
with freshness checks before and after generation.

When a newer Backplane KiCad format cannot be read by the pinned browser SDK,
the hub converts a private project copy using the selected KiCad runtime's
lossless downgrade command. Unsupported features stop the import; the hub never
forces an approximation or rewrites the source board's version.

Native assembled snapshots also refresh component models when footprints move,
rotate or change board side. Project-local STEP/IGES models and installed KiCad
library models are read through bounded private copies; embedded STEP references
remain inside the private PCB snapshot. Nested boards may reference models
elsewhere in the same canonical project. CLI execution uses private settings,
cache and documents, and the complete process group is cleaned up on timeout.
Unresolved or disallowed models are reported as unavailable, not silently omitted.

Changes refresh geometry while retaining artwork in millimetres. Outline bounds
changes pause for explicit **Refresh PCB** confirmation. A refresh that cannot
resolve previously included models pauses rather than dropping them; explicit
refresh offers a backup. Closing/disconnecting KiCad preserves its last unsaved
snapshot until reconnection or explicit refresh from disk. Network failures retry;
late replies cannot replace a newly selected board. This is bounded IPC polling,
not a push event subscription. It requires an IPC-capable Backplane KiCad editor
for unsaved state; stock KiCad without that connection supplies saved files only.

The optional Overprint plugin remains available for populated model packages.
Plugin sync discovers the current plugin v3 on the hub's loopback ports 43190–43199.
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

## Google Fonts setup

New text and font changes require your own Google Fonts Developer API key on
**the machine running the Backplane hub**. Browser and phone clients do not need
keys. SVG editing, saved text outlines, preview and export work without this key.

1. Follow [Google Fonts Developer API: acquiring an API key](https://developers.google.com/fonts/docs/developer_api#APIKey).
   Choose or create a Google Cloud project, enable **Web Fonts Developer API**, and
   create an API key in [Credentials](https://console.cloud.google.com/apis/credentials).
2. Restrict the key to **Web Fonts Developer API**. The hub calls Google directly;
   browser HTTP-referrer restrictions do not apply to these server requests.
3. Set `BACKPLANE_GOOGLE_FONTS_API_KEY` in the hub's runtime environment before
   starting Backplane. For a shell launch, set it in that shell; for a managed
   hub, configure its service environment and restart that hub. Rebuilding Silk
   or configuring each phone is unnecessary. Do not add the value to source,
   build flags, frontend runtime config or an archive.

Example using a placeholder, replace it locally with your own key:

```sh
export BACKPLANE_GOOGLE_FONTS_API_KEY='your-own-google-fonts-api-key'
# Start Backplane from this environment using your normal launch command.
```

The hub sends the key to Google in a request header through a private stdin pipe.
It is absent from client responses, command arguments and saved artwork. Font
files are downloaded directly from Google's font CDN only after validating their
catalogue identity. Catalogue metadata is cached in memory for up to one hour;
font binaries are not shipped or persisted. A missing key reports how to configure
it. Invalid keys, API restrictions and connectivity failures report an unavailable
service without changing existing artwork. See [Google's API-key guidance](https://docs.cloud.google.com/docs/authentication/api-keys-best-practices).

## Consumer qualification

Run the integration tests against the unpacked Cargo package, rather than copied
editor source files:

```sh
OVERPRINT_BACKPLANE_PACKAGE=/absolute/path/to/overprint-backplane-0.1.0 \
  node --test test/overprint/*.test.mjs
bun test test/overprint/helper-envelope.test.ts
```

The existing browser helper transports the package's stable protocol. It does not
carry its own list of artwork tools, so a compatible package can add tools without
requiring another helper build. The package validates tool ownership.

For a compatible Silk update, run `python3 scripts/bump-silk.py 0.1.1` with the
published version you want. It updates the shared hub workspace pin and the
separate GPUI pin, resolves both Cargo lockfiles, and restores all four files if
either resolution fails. `python3 scripts/bump-silk.py --check` checks that the
pins agree. Review and commit those dependency/lockfile changes together; no
editor assets or integration implementation need copying. Prepublication tests
may pass an external Cargo fixture with `--config PATH --offline`.

## Automatic dependency updates

Dependabot checks crates.io daily for `overprint-backplane`. Its Cargo update
configuration covers both `native/host` and `native/gpui`, allows only this crate,
and groups it by dependency name across both directories. A published update can
therefore update both exact version pins and their lockfiles in one PR. The shared
hub dependency also supplies the bundled-skills crate. Other Cargo dependencies
are not opted into scheduled updates by this configuration.

The normal PR checks build the changed workspaces. CI also checks that the two
Silk pins agree and runs the bump command's consistency and rollback tests.
Dependabot's exact GitHub commit identity is accepted by the author check; this
does not grant it permission to merge. Maintainers review compatibility and merge
through the existing process. No automatic merge is configured.

The integration and `.github/dependabot.yml` must reach the repository's default
branch before scheduled updates work. Forks must also enable Dependabot version
updates in their repository settings. Public crates.io downloads require no
registry credential or cross-repository token. Overprint publishes new crate
versions separately; Dependabot proposes their adoption in Backplane.

See [GitHub's Dependabot options](https://docs.github.com/en/code-security/reference/supply-chain-security/dependabot-options-reference#group-by-groups)
for cross-directory grouping, and
[enabling updates on forks](https://docs.github.com/en/code-security/how-tos/secure-your-supply-chain/secure-your-dependencies/configure-version-updates#enabling-version-updates-on-forks).

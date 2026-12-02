# Android Silk qualification

`SilkQualification` is an opt-in instrumentation test against a disposable hub
and project. It imports artwork and changes the board preview colour. Never use
a person's active project or production hub.

Prepare a synthetic `board.kicad_pcb` with a resolved component model, a thread
in that project, and an authenticated route from the emulator to its test hub.
For a loopback hub, `adb reverse tcp:PORT tcp:PORT` lets the emulator use the same
loopback address. Keep the hub private and authenticated.

Build `:app:assembleDebug`, `:app:assembleDebugAndroidTest`, and
`:app:testDebugUnitTest` using the repository's Android build environment. Install
both debug APKs on the test emulator. Supply its pairing link at runtime in the
target app's private `files/silk-qualification-link` file through stdin. The test
deletes this input after reading it. Do not put credentials in instrumentation
arguments, source, APKs, command lines, or logs.

Run against that emulator only:

```sh
adb -s EMULATOR shell am instrument -w -e thread THREAD_ID \
  dev.backplane.mobile.gpui.test/dev.backplane.mobile.SilkQualification
```

The test checks authenticated editor/model loading, taps the SVG import control,
consumes a real content URI, checks autosave against the hub's document, validates
the native manufacturing ZIP and share-intent handoff, and closes with a delayed
save pending. It verifies native WebView destruction and the final persisted edit.
Document selection is substituted by an instrumentation activity result. The
share chooser is intercepted; no file is sent to another person or service.

The app-private `silk-qualification-result.json` records the checks and result;
`silk-qualification.png` captures the editor. An instrumentation process exit code
alone is insufficient: require `ok: true` in the result. This does not qualify a
physical device, the iOS app, fabricator rendering, or a printed board.

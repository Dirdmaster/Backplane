The STEP importer is based on `occt-import-js` 0.0.23 from the published npm
package and upstream commit `c2148e54b456b571238d35cac037d304053d64b2`:

https://github.com/kovacsv/occt-import-js/releases/tag/0.0.23

The original loader SHA-256 is
`8b090be386bc8ffba32222aa19f38742ae8ed35707819beb7f8ab4938a28c97a`.
The original WebAssembly SHA-256 is
`33391fc9d94ea5c869a6718488bf0a9a464222bac9bdc764dfe1690cef281952`.

The checked-in loader applies the official Emscripten 3.1.69
`DYNAMIC_EXECUTION=0` Embind branches to the generated JavaScript. The source
revision is `40e6b046cf7d3d9d0789196a3e26689ccaec0948`; the invoker fallback is
from [`src/embind/embind.js`](https://github.com/emscripten-core/emscripten/blob/40e6b046cf7d3d9d0789196a3e26689ccaec0948/src/embind/embind.js#L823-L881)
and the method-caller fallback is from
[`src/embind/emval.js`](https://github.com/emscripten-core/emscripten/blob/40e6b046cf7d3d9d0789196a3e26689ccaec0948/src/embind/emval.js#L344-L354).
The generated loader patch is reproducible with
[`scripts/patch-occt-import-js-csp.mjs`](../../../../../scripts/patch-occt-import-js-csp.mjs),
which checks the original and patched loader hashes and fails closed on drift.
The patched loader SHA-256 is
`ff48e2b86bc1d859ed7695c75fee4842783b27cc046a060530160face3a72f06`.

The WebAssembly binary is unchanged. The adapted closure-only Embind fallback
removes the generated `Function` constructor and source-string invocation,
keeps marshalling state local to each call for nested invocations, and
preserves the published importer API and wasm module. This is required for the
desktop CSP (`codeGeneration.strings: false` / `wasm: true`) and does not relax
the policy.

The adapted generated runtime portions originate from Emscripten and retain
the upstream MIT/UIUC license in
[`license.emscripten.txt`](./license.emscripten.txt).

See LICENSE.md, license.occt.txt, and license.occt-import-js.txt for the upstream licenses.

// @effect-diagnostics nodeBuiltinImport:off - Node VM fixture reads the shipped worker and WASM directly.
import * as NodeFSP from "node:fs/promises";
import * as NodeVM from "node:vm";
import { expect, it } from "vite-plus/test";

async function readStep(data: ArrayBuffer) {
  const base = new URL("../../public/kicad-viewer/", import.meta.url);
  const [source, importer, wasm] = await Promise.all([
    NodeFSP.readFile(new URL("step-worker.js", base), "utf8"),
    NodeFSP.readFile(new URL("occt/occt-import-js.js", base), "utf8"),
    NodeFSP.readFile(new URL("occt/occt-import-js.wasm", base)),
  ]);
  const requests: string[] = [];
  type Result = {
    error?: string;
    meshes?: Array<{ attributes: { position: { array: number[] } }; index: { array: number[] } }>;
  };
  const messages: Result[] = [];
  const self = {
    location: { href: "https://example.test/kicad-viewer/step-worker.js" },
    postMessage: (message: Result) => messages.push(message),
    onmessage: async (_event: { data: ArrayBuffer }) => {},
  };
  const context = NodeVM.createContext(
    {
      self,
      URL,
      TextDecoder,
      TextEncoder,
      setTimeout,
      clearTimeout,
      performance,
      console: { log() {}, warn() {}, error() {} },
      fetch: async (url: string) => {
        requests.push(url);
        return url === "https://example.test/kicad-viewer/occt/occt-import-js.wasm"
          ? new Response(wasm, { headers: { "Content-Type": "application/wasm" } })
          : new Response("<!doctype html>", { headers: { "Content-Type": "text/html" } });
      },
    },
    // Match desktop CSP: WebAssembly is allowed, eval and Function are not.
    { codeGeneration: { strings: false, wasm: true } },
  );
  context.importScripts = () => NodeVM.runInContext(importer, context);
  NodeVM.runInContext(source, context);
  await self.onmessage({ data });
  expect(requests).toEqual(["https://example.test/kicad-viewer/occt/occt-import-js.wasm"]);
  return messages;
}

it("initializes the STEP importer without dynamic JavaScript evaluation", async () => {
  const messages = await readStep(new ArrayBuffer(0));
  // Reaching the parser's empty-input error proves that the real WASM module initialized.
  expect(messages).toEqual([{ error: "No solid geometry could be read from this STEP file." }]);
});

it("tessellates a STEP solid under the desktop code-generation restriction", async () => {
  const data = await NodeFSP.readFile(new URL("fixtures/box.step", import.meta.url));
  const messages = await readStep(Uint8Array.from(data).buffer);
  expect(messages).toHaveLength(1);
  expect(messages[0]?.error).toBeUndefined();
  const meshes = messages[0]?.meshes;
  expect(meshes).toHaveLength(1);
  const positions = meshes![0]!.attributes.position.array;
  expect(positions.length).toBeGreaterThan(0);
  expect(meshes![0]!.index.array.length).toBeGreaterThan(0);
  for (const [axis, size] of [2, 3, 4].entries()) {
    const coordinates = positions.filter((_, index) => index % 3 === axis);
    expect(Math.max(...coordinates) - Math.min(...coordinates)).toBeCloseTo(size);
  }
});

// @effect-diagnostics nodeBuiltinImport:off - This test extracts the shipped Embind fallback.
import * as NodeFSP from "node:fs/promises";
import * as NodeVM from "node:vm";
import { expect, it } from "vite-plus/test";

async function readCraftInvokerFunction() {
  const source = await NodeFSP.readFile(
    new URL("../../public/kicad-viewer/occt/occt-import-js.js", import.meta.url),
    "utf8",
  );
  const start = source.indexOf("function craftInvokerFunction(");
  const end = source.indexOf("var ensureOverloadTable=", start);
  if (start < 0 || end < 0) throw new Error("Unable to locate Embind fallback");
  const context = NodeVM.createContext({
    createNamedFunction: (_name: string, body: Function) => body,
    runDestructors: (destructors: Array<unknown>) => {
      while (destructors.length) {
        const pointer = destructors.pop();
        const destructor = destructors.pop() as (value: unknown) => void;
        destructor(pointer);
      }
    },
    throwBindingError: (message: string) => {
      throw new Error(message);
    },
    usesDestructorStack: (argTypes: Array<{ destructorFunction?: unknown } | null>) =>
      argTypes
        .slice(1)
        .some((argType) => argType !== null && argType.destructorFunction === undefined),
  });
  return NodeVM.runInContext(
    `(() => { ${source.slice(start, end)} return craftInvokerFunction; })()`,
    context,
  ) as Function;
}

it("keeps Embind marshalling state isolated across nested calls", async () => {
  const craftInvokerFunction = await readCraftInvokerFunction();
  const destructed: unknown[] = [];
  const argumentType = {
    toWireType: (_destructors: unknown, value: unknown) => value,
    destructorFunction: (value: unknown) => destructed.push(value),
  };
  const returnType = {
    name: "number",
    isVoid: false,
    fromWireType: (value: number) => value,
  };
  let invoke: (value: number) => number;
  const cppInvoker = (...wireArgs: number[]) => {
    const value = wireArgs[1]!;
    return value === 10 ? invoke(20) + 1 : value;
  };
  invoke = craftInvokerFunction("nested", [returnType, null, argumentType], null, cppInvoker, 0);

  expect(invoke(10)).toBe(21);
  expect(destructed).toEqual([20, 10]);
});

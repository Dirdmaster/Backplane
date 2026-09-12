#!/usr/bin/env node

// Regenerates the checked-in occt-import-js 0.0.23 loader after applying the
// upstream Emscripten DYNAMIC_EXECUTION=0 Embind branches. The binary remains
// the official 0.0.23 artifact; this is a mechanical, auditable source patch
// for the generated JavaScript glue while a native Emscripten build is not
// available in the repository build environment.

import * as NodeCrypto from "node:crypto";
import * as NodeFSP from "node:fs/promises";

const ORIGINAL_SHA256 = "8b090be386bc8ffba32222aa19f38742ae8ed35707819beb7f8ab4938a28c97a";
const PATCHED_SHA256 = "ff48e2b86bc1d859ed7695c75fee4842783b27cc046a060530160face3a72f06";

const outputPath = new URL(
  "../apps/web/public/kicad-viewer/occt/occt-import-js.js",
  import.meta.url,
);
let source = await NodeFSP.readFile(outputPath, "utf8");

function sha256(value) {
  return NodeCrypto.createHash("sha256").update(value).digest("hex");
}

const inputSha256 = sha256(source);
if (inputSha256 === PATCHED_SHA256) {
  console.log("occt-import-js.js already has the expected CSP patch.");
  process.exit(0);
}
if (inputSha256 !== ORIGINAL_SHA256) {
  throw new Error(`Unexpected occt-import-js.js input hash ${inputSha256}; refusing to patch`);
}

function replaceBetween(label, start, end, replacement) {
  const startIndex = source.indexOf(start);
  if (startIndex < 0) throw new Error(`Missing ${label} start marker`);
  const endIndex = source.indexOf(end, startIndex + start.length);
  if (endIndex < 0) throw new Error(`Missing ${label} end marker`);
  source = source.slice(0, startIndex) + replacement + source.slice(endIndex);
}

replaceBetween(
  "Embind invoker generation",
  "function newFunc(",
  "var ensureOverloadTable=",
  `function craftInvokerFunction(humanName,argTypes,classType,cppInvokerFunc,cppTargetFunc,isAsync){var argCount=argTypes.length;if(argCount<2){throwBindingError("argTypes array size mismatch! Must at least get return value and 'this' types!")}var isClassMethodFunc=argTypes[1]!==null&&classType!==null;var needsDestructorStack=usesDestructorStack(argTypes);var returns=argTypes[0].name!=="void";var expectedArgCount=argCount-2;var invokerFn=function(...args){var argsWired=new Array(expectedArgCount);var invokerFuncArgs=[];var destructors=[];var thisWired;invokerFuncArgs.length=isClassMethodFunc?2:1;invokerFuncArgs[0]=cppTargetFunc;if(isClassMethodFunc){thisWired=argTypes[1]["toWireType"](destructors,this);invokerFuncArgs[1]=thisWired}for(var i=0;i<expectedArgCount;++i){argsWired[i]=argTypes[i+2]["toWireType"](destructors,args[i]);invokerFuncArgs.push(argsWired[i])}var rv=cppInvokerFunc(...invokerFuncArgs);if(needsDestructorStack){runDestructors(destructors)}else{for(var i=isClassMethodFunc?1:2;i<argTypes.length;++i){var param=i===1?thisWired:argsWired[i-2];if(argTypes[i].destructorFunction!==null){argTypes[i].destructorFunction(param)}}}return returns?argTypes[0]["fromWireType"](rv):undefined};return createNamedFunction(humanName,invokerFn)}
`,
);

replaceBetween(
  "Emval method caller generation",
  "var __emval_get_method_caller=(",
  "var __emval_get_property=",
  `var __emval_get_method_caller=(argCount,argTypes,kind)=>{var types=emval_lookupTypes(argCount,argTypes);var retType=types.shift();argCount--;var argN=new Array(argCount);var invokerFunction=(obj,func,destructorsRef,args)=>{var offset=0;for(var i=0;i<argCount;++i){argN[i]=types[i]["readValueFromPointer"](args+offset);offset+=types[i].argPackAdvance}var rv=kind===1?Reflect.construct(func,argN):func.apply(obj,argN);return retType.isVoid?undefined:emval_returnValue(retType,destructorsRef,rv)};var functionName=\`methodCaller<(\${types.map(t=>t.name).join(", ")}) => \${retType.name}>\`;return emval_addMethodCaller(createNamedFunction(functionName,invokerFunction))};
`,
);

replaceBetween(
  "Emval global lookup",
  "var emval_get_global=",
  "var __emval_get_global=",
  "var emval_get_global=()=>globalThis;",
);

for (const primitive of [
  "newFunc(",
  "createJsInvoker(",
  "new Function",
  "Function.apply",
  "return Function",
  "eval(",
]) {
  if (source.includes(primitive)) {
    throw new Error(`CSP patch left a dynamic JavaScript evaluation primitive: ${primitive}`);
  }
}

const outputSha256 = sha256(source);
if (outputSha256 !== PATCHED_SHA256) {
  throw new Error(`Unexpected patched output hash ${outputSha256}; refusing to accept result`);
}
await NodeFSP.writeFile(outputPath, source);

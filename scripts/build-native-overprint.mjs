// Bundle the reviewed Overprint SDK and its Vue runtime for the Rust hub.
import { execFileSync } from 'node:child_process';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const { revision } = JSON.parse(await readFile(join(root, 'deploy/native-overprint.lock.json'), 'utf8'));
if (!process.env.OVERPRINT_SOURCE) throw new Error('Set OVERPRINT_SOURCE to the built Overprint checkout.');
const source = resolve(process.env.OVERPRINT_SOURCE);
const actual = execFileSync('git', ['rev-parse', 'HEAD'], { cwd: source, encoding: 'utf8' }).trim();
const dirty = execFileSync('git', ['diff', 'HEAD', '--name-only'], { cwd: source, encoding: 'utf8' }).trim();
if (actual !== revision || dirty) throw new Error(`Use an unmodified Overprint checkout at ${revision}.`);
const output = resolve(process.argv[2] || join(root, 'build/overprint-assets'));
const editor = join(source, 'packages/editor');
const { build } = await import(pathToFileURL(join(source, 'node_modules/vite/dist/node/index.js')));
await mkdir(output, { recursive: true });
await build({
  configFile: false,
  root: source,
  resolve: { alias: { vue: join(source, 'node_modules/vue/dist/vue.runtime.esm-bundler.js') } },
  define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: true,
    __VUE_PROD_DEVTOOLS__: false, __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: false },
  build: {
    outDir: output, emptyOutDir: false, copyPublicDir: false, minify: 'esbuild',
    lib: { entry: join(editor, 'dist/editor.js'), formats: ['es'], fileName: () => 'editor.js' },
    rollupOptions: { output: { inlineDynamicImports: true } },
  },
});
const notices = await Promise.all([
  readFile(join(editor, 'LICENSE'), 'utf8'),
  readFile(join(editor, 'THIRD_PARTY_NOTICES.txt'), 'utf8'),
  readFile(join(source, 'node_modules/vue/LICENSE'), 'utf8'),
]);
await writeFile(join(output, 'notices.txt'), `Overprint SDK ${revision}\n\n${notices.join('\n\n')}`);

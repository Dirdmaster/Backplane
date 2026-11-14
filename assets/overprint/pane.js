import { createEditor, readBoard, registerEditor } from './editor.js';

registerEditor();
const thread = new URL(location.href).searchParams.get('thread');
const board = document.querySelector('#board');
const save = document.querySelector('#save');
const refresh = document.querySelector('#refresh');
const download = document.querySelector('#download');
const status = document.querySelector('#status');
const error = document.querySelector('#error');
const canvas = document.querySelector('#canvas');
let session;
let busy = false;
let pendingSave;

async function request(input) {
  const response = await fetch('/overprint', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ ...input, thread }),
  });
  const result = await response.json().catch(() => null);
  if (!response.ok || !result?.ok) throw new Error(result?.error ?? 'Overprint request failed (' + response.status + ').');
  return result;
}

function showError(message = '') {
  error.textContent = message;
  error.hidden = !message;
}

function controls() {
  board.disabled = busy || board.options.length < 2;
  save.disabled = busy || !!pendingSave || !session;
  refresh.disabled = busy || !!pendingSave || !session;
  download.disabled = !session;
}

async function run(action) {
  if (busy) return;
  busy = true;
  controls();
  showError();
  try { await action(); } catch (failure) { showError(failure.message); }
  finally { busy = false; controls(); }
}

function flush() {
  if (pendingSave) return pendingSave;
  const current = session;
  if (!current || current.saved === current.edits) return Promise.resolve(true);
  status.textContent = 'Saving…';
  showError();
  pendingSave = Promise.resolve().then(async () => {
    while (current.saved !== current.edits) {
      const edits = current.edits;
      const result = await request({
        op: 'save', path: current.path, sourceHash: current.sourceHash,
        revision: current.revision, document: current.editor.getDocument(),
      });
      current.revision = result.revision;
      current.saved = edits;
    }
    status.textContent = 'Saved';
    return true;
  }).catch(failure => {
    status.textContent = 'Unsaved edits';
    showError(failure.message);
    return false;
  }).finally(() => { pendingSave = undefined; controls(); });
  controls();
  return pendingSave;
}

const readSource = (opened, path) => readBoard(new File([opened.source], path.split('/').at(-1)));

async function open(path) {
  if (!await flush()) return;
  const opened = await request({ op: 'open', path });
  const geometry = await readSource(opened, path);
  const editor = createEditor(geometry);
  try {
    if (opened.document) {
      if (!await editor.restore(opened.document)) throw new Error('The artwork document could not be restored.');
      if (opened.document.board.sourceSnapshot?.sourceHash !== opened.sourceHash) editor.replaceBoard(geometry);
    }
  } catch (failure) {
    editor.destroy();
    throw failure;
  }
  const previous = session;
  if (!await flush()) { editor.destroy(); return; }
  const element = document.createElement('overprint-editor');
  element.controller = editor;
  element.dataset.theme = document.documentElement.classList.contains('light') ? 'light' : 'dark';
  const current = { path, editor, sourceHash: opened.sourceHash, revision: opened.revision, edits: 0, saved: 0 };
  current.unsubscribe = editor.subscribe(() => { current.edits++; void flush(); });
  session = current;
  canvas.replaceChildren(element);
  previous?.unsubscribe();
  previous?.editor.destroy();
  board.value = path;
  status.textContent = opened.revision ? 'Saved' : 'No sidecar yet';
}

board.addEventListener('change', () => {
  const path = board.value;
  board.value = session?.path ?? '';
  if (path) void run(() => open(path));
});
save.addEventListener('click', () => { void flush(); });
refresh.addEventListener('click', () => run(async () => {
  const current = session;
  const opened = await request({ op: 'open', path: current.path });
  if (opened.revision !== current.revision) throw new Error('Saved artwork changed. Download your edits and reopen the board.');
  const geometry = await readSource(opened, current.path);
  const sourceHash = current.sourceHash;
  current.sourceHash = opened.sourceHash;
  try { current.editor.replaceBoard(geometry); }
  catch (failure) { current.sourceHash = sourceHash; throw failure; }
}));
download.addEventListener('click', () => {
  const blob = new Blob([JSON.stringify(session.editor.getDocument())], { type: 'application/json' });
  const url = URL.createObjectURL(blob);
  const link = document.createElement('a');
  link.href = url;
  link.download = session.path.split('/').at(-1).replace(/\.kicad_pcb$/, '.overprint');
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
});
window.addEventListener('beforeunload', event => {
  if (session && session.saved !== session.edits) event.preventDefault();
});
void run(async () => {
  const { boards } = await request({ op: 'list' });
  for (const path of boards) board.add(new Option(path, path));
  if (boards.length === 1) await open(boards[0]);
  else if (!boards.length) status.textContent = 'No KiCad PCBs in this thread folder.';
});

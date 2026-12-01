import { createEditor, readBoard, registerEditor } from './editor.js';

registerEditor();
const thread = new URL(location.href).searchParams.get('thread');
const board = document.querySelector('#board');
const boardChoice = document.querySelector('#board-choice');
const retry = document.querySelector('#retry');
const download = document.querySelector('#download');
const status = document.querySelector('#status');
const error = document.querySelector('#error');
const errorMessage = document.querySelector('#error-message');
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

function showError(message = '', saveFailed = false) {
  errorMessage.textContent = message;
  error.hidden = !message;
  retry.hidden = !saveFailed;
  download.hidden = !saveFailed;
}

function controls() {
  board.disabled = busy || board.options.length < 2;
  retry.disabled = busy || !!pendingSave;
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
    return true;
  }).catch(failure => {
    showError(failure.message, true);
    return false;
  }).finally(() => { pendingSave = undefined; controls(); });
  controls();
  return pendingSave;
}

const readSource = async (opened, path) => ({
  ...await readBoard(new File([opened.source], path.split('/').at(-1))),
  sourceSnapshot: {
    kind: 'kicad-snapshot', sourceHash: opened.sourceHash,
    boardId: opened.sourceHash, exportedAt: new Date().toISOString(),
  },
});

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
}

board.addEventListener('change', () => {
  const path = board.value;
  board.value = session?.path ?? '';
  if (path) void run(() => open(path));
});
retry.addEventListener('click', () => { void flush(); });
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
  else if (boards.length > 1) boardChoice.hidden = false;
  else {
    status.textContent = 'No KiCad PCBs in this thread folder.';
    status.hidden = false;
  }
});

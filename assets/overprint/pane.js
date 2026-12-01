import { createEditor, readBoard, registerEditor, exportManufacturingZip } from './editor.js';

import { startBoardSync } from './board-sync.js';
import { connectAgent } from './agent.js';
import { configureFontBridge } from './fonts.js';
import { losesComponentModels, retainMatchingModels, modelRefreshMessage } from './geometry.js';

document.documentElement.classList.toggle('light',new URL(location.href).searchParams.get('theme') === 'light');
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
const actions = document.querySelector('#actions');
const actionButtons = [...actions.querySelectorAll('button')];
let session;
let busy = false;
let pendingSave;

async function request(input, signal) {
  const response = await fetch('/overprint', {
    method: 'POST', signal,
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
  for (const button of actionButtons) button.disabled = busy || !session;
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
      current.error = '';
    }
    return true;
  }).catch(failure => {
    current.error = failure.message;
    showError(failure.message, true);
    return false;
  }).finally(() => { current.pending = undefined; pendingSave = undefined; controls(); });
  current.pending = pendingSave;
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

async function open(path, force = false, backedUpEdits) {
  if (!force && !await flush()) return;
  const opened = await request({ op: 'open', path });
  configureFontBridge(thread, path);
  const geometry = await readSource(opened, path);
  const editor = createEditor(geometry);
  let blocked = '';
  try {
    if (opened.document) {
      if (!await editor.restore(opened.document)) throw new Error('The artwork document could not be restored.');
      if (opened.document.board.sourceSnapshot?.sourceHash !== opened.sourceHash) {
        const replacement = retainMatchingModels(opened.document.board, geometry);
        if (opened.document.board.sourceSnapshot?.boardId?.startsWith('ipc:')) blocked = 'The saved PCB changed while this document contains an unsaved KiCad snapshot. Reconnect KiCad or explicitly Refresh PCB. Your artwork is preserved.';
        else if (losesComponentModels(opened.document.board, replacement)) blocked = modelRefreshMessage;
        else if (boundsChanged(opened.document.board.bounds, replacement.bounds)) blocked = 'The PCB outline changed. Refresh PCB to review artwork fit. Your saved artwork is preserved.';
        else editor.replaceBoard(replacement);
      }
    }
  } catch (failure) {
    editor.destroy();
    throw failure;
  }
  const previous = session;
  if ((!force && !await flush()) || (force && previous && previous.edits !== backedUpEdits)) { editor.destroy(); if (force) throw new Error('Artwork changed after backup. Back up again before reopening.'); return; }
  const element = document.createElement('overprint-editor');
  element.controller = editor;
  element.dataset.theme = document.documentElement.classList.contains('light') ? 'light' : 'dark';
  const current = { path, thread, editor, sourceHash: opened.sourceHash, revision: opened.revision, identity: crypto.randomUUID(), edits: 0, saved: 0, error: '', blocked, listeners: new Set() };
  const provenance=editor.getDocument().board.sourceSnapshot;
  current.liveMode=provenance?.boardId?.startsWith('ipc:')?'ipc':provenance?.boardId && provenance.boardId!==provenance.sourceHash?'plugin':'saved';
  current.unsubscribe = editor.subscribe(() => { current.edits++; if (!current.reconciling && !current.blocked) void flush(); });
  session = current;
  canvas.replaceChildren(element);
  previous?.disconnect?.();
  previous?.unsubscribe();
  previous?.editor.destroy();
  board.value = path;
  actions.hidden = false;
  canvas.inert = !!blocked;
  if (blocked) showError(blocked);
  current.disconnect = connectAgent(current, (_thread, input, signal) => request(input, signal), async () => {
    if (!await flush()) throw new Error(current.error || 'Artwork could not be saved.');
  }, message => { status.textContent = message; status.hidden = !message.startsWith('AI unavailable:'); });
}

board.addEventListener('change', () => {
  const path = board.value;
  board.value = session?.path ?? '';
  if (path) void run(() => open(path));
});
retry.addEventListener('click', () => { void flush(); });
async function deliver(blob, name, share = true) {
  const native = window.webkit?.messageHandlers?.silk || window.BackplaneSilk;
  if (native) {
    if (blob.size > 20 * 1024 * 1024) throw new Error('Downloads are limited to 20 MB.');
    const data = await new Promise((resolve, reject) => { const reader = new FileReader(); reader.onload = () => resolve(String(reader.result).split(',')[1]); reader.onerror = reject; reader.readAsDataURL(blob); });
    const accepted = window.webkit?.messageHandlers?.silk
      ? await native.postMessage({name, mime:blob.type, data, share})
      : native.download(name, blob.type, data, share);
    if (!accepted) throw new Error('The phone could not save this download. Your artwork is still open.');
    return;
  }
  const url = URL.createObjectURL(blob);
  const link = document.createElement('a'); link.href = url; link.download = name; link.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
async function backup(share = true) {
  const blob = new Blob([JSON.stringify(session.editor.getDocument())], {type:'application/json'});
  await deliver(blob, session.path.split('/').at(-1).replace(/\.kicad_pcb$/, '.local-backup.overprint'), share);
}
download.addEventListener('click', () => { void run(() => backup()); });
window.addEventListener('beforeunload', event => {
  if (session && session.saved !== session.edits) event.preventDefault();
});
void run(async () => {
  const { boards } = await request({ op: 'list' });
  for (const path of boards) board.add(new Option(path, path));
  const preferred = new URL(location.href).searchParams.get('path');
  const selected = boards.includes(preferred) ? preferred : boards.filter(path => preferred?.endsWith('/'+path));
  if (typeof selected === 'string') await open(selected);
  else if (selected.length === 1) await open(selected[0]);
  else if (boards.length === 1) await open(boards[0]);
  else if (boards.length > 1) boardChoice.hidden = false;
  else {
    status.textContent = 'No KiCad PCBs in this thread folder.';
    status.hidden = false;
  }
});

function boundsChanged(a, b) { return ['x','y','width','height'].some(key => a[key] !== b[key]); }
function confirmDialog(id) {
  const dialog = document.querySelector(id);
  return new Promise(resolve => { dialog.addEventListener('close', () => resolve(dialog.returnValue === 'continue'), { once: true }); dialog.showModal(); });
}
const decodePackage = result => new File([Uint8Array.from(atob(result.package), c => c.charCodeAt(0))], 'board.overprint-board');
async function applyBoard(current, geometry, sourceHash, edits) {
  const previous = current.editor.getDocument().board;
  geometry = retainMatchingModels(previous, geometry);
  const losingModels = losesComponentModels(previous, geometry);
  if (losingModels) {
    if (!await confirmDialog('#confirm-models')) return;
    await backup();
    if (geometry.models) geometry = {...geometry, models:{...geometry.models, warnings:[...geometry.models.warnings.slice(0,99), 'Previous component models were retained in the artwork backup. Sync from KiCad to capture updated models.']}};
  }
  const changed = boundsChanged(current.editor.getDocument().board.bounds, geometry.bounds);
  if (changed && !await confirmDialog('#confirm-bounds')) return;
  if (session !== current || current.edits !== edits) throw new Error('Artwork changed while refreshing. Your edits were preserved. Try again.');
  if (pendingSave) await pendingSave;
  const previousHash = current.sourceHash;
  current.reconciling = true;
  try { current.sourceHash = sourceHash; current.editor.replaceBoard(geometry, { allowBoundsChange: changed }); }
  catch (failure) { current.sourceHash = previousHash; throw failure; }
  finally { current.reconciling = false; }
  current.blocked = ''; current.syncBlocked=false; current.error = ''; canvas.inert = false;
  if (!await flush()) throw new Error(current.error);
  status.textContent = losingModels ? 'Board refreshed. Previous models are in the artwork backup. Sync from KiCad to update the assembled preview.' : 'Board refreshed. Artwork positions preserved. Review outline, holes and clearances.';
  status.hidden = false;
  return true;
}
async function refresh() {
  const current = session, edits = current.edits;
  const opened = await request({op:'open', path:current.path});
  if (opened.revision !== current.revision) throw new Error('Saved artwork changed. Back up & reopen before refreshing.');
  const observed=await request({op:'observe',path:current.path});
  const geometry = await readSource(observed.mode==='ipc'?observed:opened, current.path);
  if(observed.mode==='ipc')geometry.sourceSnapshot.boardId='ipc:'+observed.geometryHash;
  if(await applyBoard(current, geometry, opened.sourceHash, edits))current.liveMode=observed.mode || 'saved';
}
async function sync() {
  const current = session;
  if (!await flush()) throw new Error(current.error || 'Save artwork before syncing.');
  const edits = current.edits;
  const found = await request({op:'discover', path:current.path});
  if (!found.connections.length) throw new Error('No KiCad sync connection found on the hub. Enable Overprint sync in the KiCad PCB Editor.');
  const select = document.querySelector('#sync-connections'); select.replaceChildren();
  for (const item of found.connections) select.add(new Option(item.boardName || 'KiCad connection ' + item.port, item.port));
  if (!await confirmDialog('#choose-sync')) return;
  const scope = {path:current.path, sourceHash:current.sourceHash, revision:current.revision};
  await request({op:'pair', ...scope, port:Number(select.value)});
  const result = await request({op:'snapshot', ...scope});
  const geometry = await readBoard(decodePackage(result));
  geometry.sourceSnapshot = {kind:'kicad-snapshot', sourceHash:current.sourceHash, boardId:result.source.boardId, exportedAt:new Date().toISOString()};
  if (await applyBoard(current, geometry, current.sourceHash, edits)) {
    current.liveMode='plugin';
    status.textContent = 'Unsaved KiCad snapshot captured. Artwork positions preserved. Review fit and clearances.';
    status.hidden = false;
  }
}
async function manufacture() {
  const current = session;
  if (current.blocked) throw new Error(current.blocked);
  if (!await flush()) throw new Error(current.error || 'Save artwork before exporting.');
  const edits = current.edits;
  const boardId=current.editor.getDocument().board.sourceSnapshot?.boardId;
  const geometryHash=boardId?.startsWith('ipc:')?boardId.slice(4):undefined;
  const scope = {path:current.path, sourceHash:current.sourceHash, revision:current.revision,geometryHash};
  const verify = async () => {
    const disk = await request({op:'open', path:current.path});
    if(geometryHash){const live=await request({op:'observe',path:current.path});if(live.mode!=='ipc' || live.geometryHash!==geometryHash)throw Error('KiCad changed. Wait for Silk to sync before exporting.');}
    if (session !== current || current.edits !== edits || disk.sourceHash !== scope.sourceHash || disk.revision !== scope.revision) throw new Error('Board or artwork changed during export. Export again for the current version.');
  };
  await verify();
  let composition = current.editor.getDocument();
  if (!composition.board.fabrication || composition.board.sourceSnapshot?.sourceHash !== current.sourceHash) {
    const result = await request({op:'package', ...scope});
    const geometry = await readBoard(decodePackage(result));
    if (!geometry.fabrication) throw new Error('KiCad returned no native manufacturing files.');
    composition = {...composition, board:{...composition.board, fabrication:geometry.fabrication}};
  }
  const bytes = await exportManufacturingZip(composition);
  await verify();
  await deliver(new Blob([bytes], {type:'application/zip'}), current.path.split('/').at(-1).replace(/\.kicad_pcb$/, '.jlcpcb-colour.zip'));
}
for (const [id, action] of [['refresh',refresh],['sync',sync],['manufacture',manufacture],['backup',() => backup()],['reopen',async () => { await backup(); const current=session, edits=current.edits; if(pendingSave) await pendingSave; await open(current.path,true,edits); }]]) {
  document.querySelector('#'+id).addEventListener('click', () => { actions.open = false; void run(action); });
}

let checkpointing;
async function checkpoint() {
  if (checkpointing) return checkpointing;
  checkpointing = (async () => {
    if (session && session.edits !== session.saved && (window.webkit?.messageHandlers?.silk || window.BackplaneSilk)) await backup(false);
    return flush();
  })().finally(() => { checkpointing = undefined; });
  return checkpointing;
}
window.__backplaneSilk = {
  checkpoint,
  async close() {
    stopBoardSync();
    session?.disconnect?.();
    const saved = await checkpoint();
    session?.unsubscribe?.(); session?.editor.destroy();
    return saved;
  },
};

const stopBoardSync=startBoardSync({
 current:()=>session,request,
 ready:current=>!busy && !pendingSave && !current.agentBusy && !current.reconciling,
 report:message=>showError(message),
 async apply(current,result,signal){
  if(result.revision!==current.revision)throw Error('Saved artwork changed in another session. Back up & reopen before syncing.');
  const old=current.editor.getDocument().board;
  const previous=old.sourceSnapshot;
  if(previous?.sourceHash===result.sourceHash && (previous.boardId==='ipc:'+result.geometryHash || previous.boardId===result.geometryHash || (result.mode==='saved' && previous.boardId===result.sourceHash))){if(current.syncBlocked){current.blocked='';current.syncBlocked=false;canvas.inert=false;showError();}return true;}
  const edits=current.edits;
  const geometry=await readSource({...result,source:result.source},current.path);
  geometry.sourceSnapshot.boardId=result.geometryHash;
  if(result.mode==='ipc')geometry.sourceSnapshot.boardId='ipc:'+result.geometryHash;
  signal.throwIfAborted();
  if(session!==current || current.edits!==edits || busy || pendingSave || current.agentBusy)return false;
  if(losesComponentModels(old,geometry)){current.blocked=modelRefreshMessage;current.syncBlocked=true;canvas.inert=true;showError(modelRefreshMessage);return true;}
  if(boundsChanged(old.bounds,geometry.bounds)){
   current.blocked='PCB outline changed. Refresh PCB to review the new bounds. Your artwork is preserved.';current.syncBlocked=true;canvas.inert=true;showError(current.blocked);
   return true;
  }
  await applyBoard(current,geometry,result.sourceHash,edits);
  status.textContent=result.mode==='ipc'?'Live board synced from Backplane KiCad.':'Saved board synced.';status.hidden=false;
  return true;
 }
});
window.addEventListener('pagehide',stopBoardSync,{once:true});

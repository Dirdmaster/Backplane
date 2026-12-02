// Run the same controller commands without requiring a person to open a viewer.
import { createEditor, readBoard } from './editor.js';
import {readCurrentBoard} from './source.js';
import {configureFontBridge} from './fonts.js';
import { applyCommand } from './agent.js';
import { losesComponentModels, retainMatchingModels, modelRefreshMessage } from './geometry.js';

export async function executeBackground({opened,tool,args,deadline,thread}) {
  if (!Number.isFinite(deadline) || deadline <= Date.now()) throw new Error('This artwork command expired. Inspect before retrying.');
  const signal = AbortSignal.timeout(Math.max(1,deadline-Date.now()));
  configureFontBridge(thread,opened.path);
  const board=await readCurrentBoard(opened,opened.path,async(input,signal)=>{
    const response=await fetch('/overprint',{method:'POST',signal,headers:{'Content-Type':'application/json'},body:JSON.stringify({...input,thread})});
    const result=await response.json();if(!response.ok || !result.ok)throw Error(result.error || 'Native model snapshot unavailable.');return result;
  },signal);
  signal.throwIfAborted();
  const editor = createEditor(board);
  let unsubscribe;
  try {
    if (opened.document) {
      if (!await editor.restore(opened.document,{signal})) throw new Error('The saved document could not be restored.');
      if(opened.document.board.sourceSnapshot?.boardId?.startsWith('ipc:') && opened.mode==='saved')throw new Error('KiCad disconnected. Reconnect before editing its unsaved board snapshot.');
      if(opened.document.board.sourceSnapshot?.sourceHash!==opened.sourceHash || (opened.mode==='ipc' && opened.document.board.sourceSnapshot?.boardId!=='ipc:'+opened.geometryHash)) {
        const previous = editor.getDocument().board;
        const geometry = retainMatchingModels(previous, board);
        if (losesComponentModels(previous, geometry)) throw new Error(modelRefreshMessage);
        editor.replaceBoard(geometry);
      }
    }
    const session = {editor,identity:`background:${opened.sourceHash}:${opened.geometryHash ?? opened.sourceHash}:${opened.revision ?? 'empty'}`,edits:0,saved:0,blocked:'',error:''};
    unsubscribe = editor.subscribe(() => { session.edits++; });
    const result = await applyCommand(session,{tool,args,deadline},async () => {},signal);
    signal.throwIfAborted();
    return {result,...(result.ok && !['overprint_inspect','overprint_preview'].includes(tool) ? {document:editor.getDocument()} : {})};
  } finally {
    unsubscribe?.();
    editor.destroy();
  }
}
window.executeOverprintBackground = executeBackground;

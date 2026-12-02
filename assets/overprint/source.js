import {readBoard} from './editor.js';
// One assembled snapshot path for the visible pane and the isolated AI helper.
export async function readCurrentBoard(opened,path,request,signal){
 let assembled;
 const nativeBoard=async()=>{
  if(assembled)return assembled;
  const result=await request({op:'package',path,sourceHash:opened.sourceHash,revision:opened.revision,models:true,...(opened.mode==='ipc'?{geometryHash:opened.geometryHash}:{})},signal);
  const bytes=Uint8Array.from(atob(result.package),c=>c.charCodeAt(0));
  assembled=await readBoard(new File([bytes],'board.overprint-board'),signal);
  return assembled;
 };
 let board;
 try{board=await readBoard(new File([opened.source],path.split('/').at(-1)),signal);}
 catch(error){
  // The native exporter adapts newer fork formats losslessly. Never relabel a
  // version or approximate transforms in the browser to bypass its parser.
  if(!/supports KiCad|version/i.test(error.message))throw error;
  board={...await nativeBoard(),name:path.split('/').at(-1).replace(/\.kicad_pcb$/,'')};
 }
 const prior=opened.document?.board.models,provenance=opened.document?.board.sourceSnapshot;
 if(prior?.glb && opened.mode!=='ipc' && provenance?.sourceHash===opened.sourceHash && provenance.boardId===opened.sourceHash){board.models=prior;}
 const assignedModels=/\(\s*model\s+[\"]/.test(opened.source);
 if((assignedModels && !board.models?.glb) || board.models?.missing?.length || (prior?.glb && !board.models?.glb)){
  try{
   const next=await nativeBoard();
   if(next.models && (!board.models?.glb || next.models.glb)){
    const included=new Set(next.models.includedReferences);
    if(board.models?.glb && board.models.includedReferences.some(ref=>!included.has(ref)))throw Error('Native and embedded model sets could not be combined safely. Your existing scene is preserved.');
    board.models=next.models;
   }
  }catch(error){
   if(error.message?.includes('could not be combined safely'))throw error;
   board.models={...(board.models || {version:1,status:'unavailable',units:'m',coordinates:{x:'board-x',y:'toward-front',z:'board-y',origin:'board-origin-at-back-surface'},boardThicknessMm:1.6,includedReferences:[],missing:[]}),warnings:[...(board.models?.warnings || []),'Native model refresh unavailable. Existing models will be preserved until a safe refresh is possible.']};
  }
 }
 board.sourceSnapshot={kind:'kicad-snapshot',sourceHash:opened.sourceHash,boardId:opened.mode==='ipc'?'ipc:'+opened.geometryHash:opened.sourceHash,exportedAt:new Date().toISOString()};
 return board;
}

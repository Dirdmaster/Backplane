// The open editor is the authority for agent edits. No sidecar mutation here.
export const revisionOf = session => `${session.identity}:${session.edits}`;
const inspect = (session, requestedSide) => {
  const document = session.editor.getDocument();
  const side=requestedSide || document.side;
  const geometryAvailable=document.board.outline.length + document.board.holes.length <= 200000;
  return { ok:true, revision:revisionOf(session), saved:session.saved===session.edits, saveError:session.error || null, board:{name:document.board.name,bounds:document.board.bounds,
      geometryAvailable,...(geometryAvailable?{outline:document.board.outline,holes:document.board.holes}:{geometryNote:'Outline and hole paths exceed the inspection limit; use the visual preview for geometry.'})},
    side,viewedSide:document.side,settings:{background:document.mask,silkscreen:document.silk,fabrication:document.fabrication,snapshot:document.board.sourceSnapshot || null},grid:session.editor.getPlacementGrid(side),
    artwork:document.artwork.map(({source,drawing,gold,library,...item})=>({...item,linked:!!library})) };
};
export function requireCurrentBoard(session,observed){
 const snapshot=session.editor.getDocument().board.sourceSnapshot;
 if(observed.sourceHash!==session.sourceHash || (observed.mode==='ipc' && snapshot?.boardId!=='ipc:'+observed.geometryHash) || (observed.mode==='saved' && snapshot?.boardId?.startsWith('ipc:')))throw Error('The KiCad board changed or disconnected. Wait for Silk to sync, then inspect again.');
}
export const applyCommand = async (session, command, save, signal) => {
  const {tool,args} = command;
  const guard=()=>{signal.throwIfAborted();if(Date.now()>=command.deadline)throw new Error('This artwork command expired. Inspect before retrying.');};
  guard();
  if(session.blocked)throw new Error(session.blocked);
  if (tool === 'overprint_inspect') return inspect(session,args.side);
  if (tool === 'overprint_preview') {
    const revision=revisionOf(session);
    const side=args.side || session.editor.getDocument().side;
    let width=Math.min(1024,args.width || 800), data, blob;
    do {
      blob=await session.editor.renderPreview({side,width,signal}); guard();
      data=await new Promise((resolve,reject)=>{const reader=new FileReader();reader.onload=()=>resolve(String(reader.result).split(',')[1]);reader.onerror=()=>reject(new Error('Could not encode preview.'));reader.readAsDataURL(blob);});
      if(data.length<=650000)break;width=Math.floor(width/2);
    } while(width>=128);
    if(data.length>650000)throw new Error('This preview exceeds the response limit. Request a smaller preview.');
    guard();if(revisionOf(session)!==revision)throw new Error('The document changed while encoding the preview. Inspect and preview again.');
    return {ok:true,revision,side,width,orientation:side==='back'?'mirrored back view':'front view',screenshot:{mimeType:'image/png',data}};
  }
  if (session.blocked || session.error) throw new Error(session.blocked || session.error);
  // Flush prior manual edits, and recheck the revision after this async boundary.
  await save(session);
  guard();
  if (args.expected_revision !== revisionOf(session)) throw new Error('The document changed. Inspect it again before editing.');
  let id = args.id;
  if (tool === 'overprint_add_svg') {
    const placement=args.reference ? session.editor.resolvePlacement(args.reference,args.side,args.width,args.height) : {x:args.x,y:args.y,width:args.width,height:args.height};
    id = await session.editor.addGraphicAt(new File([args.svg], 'agent.svg', {type:'image/svg+xml'}),
      {name:args.name,side:args.side,...placement},{signal,deadline:command.deadline});
  } else if (tool === 'overprint_replace_svg') {
    await session.editor.replaceGraphic(id,new File([args.svg],'replacement.svg',{type:'image/svg+xml'}),{signal,deadline:command.deadline});
  } else if (tool === 'overprint_recolor') {
    await session.editor.recolorGraphic(id,args.from ?? null,args.to,{signal,deadline:command.deadline});
  } else if (tool === 'overprint_background') {
    session.editor.setMaskColor(args.color);
  } else if (tool === 'overprint_layer') {
    if(args.action==='create') {id=session.editor.createLayer(args.kind || 'layer');if(args.name)session.editor.renameLayer(id,args.name);}
    else if(args.action==='rename') session.editor.renameLayer(id,args.name);
    else if(args.action==='visibility') session.editor.setLayerVisibility(id,args.visible);
    else if(args.action==='lock') session.editor.setLayerLocked(id,args.locked);
    else if(args.action==='move') session.editor.moveLayer(id,args.target_id ?? null,args.position || 'after');
    else if(args.action==='remove') session.editor.removeLayer(id);
    else throw new Error('Unknown layer action.');
  } else if (tool === 'overprint_text') {
    const patch={...(args.text!==undefined?{content:args.text}:{}),...(args.size!==undefined?{size:args.size}:{}),...(args.fill!==undefined?{fill:args.fill}:{}),...(args.weight!==undefined?{weight:args.weight}:{}),...(args.align!==undefined?{align:args.align}:{}),...(args.letter_spacing!==undefined?{letterSpacing:args.letter_spacing}:{}),...(args.line_height!==undefined?{lineHeight:args.line_height}:{})};
    const drawing=id?session.editor.getDocument().artwork.find(item=>item.id===id)?.drawing:null;
    let font;
    if(drawing?.font==='google-fonts-v1' && args.weight===undefined)font={font:drawing.font,google:drawing.google};
    else {
      const weight=args.weight ?? drawing?.weight ?? 400,familyName=drawing?.google?.family || 'Geist';
      const response=await fetch('/api/fonts/catalog?q='+encodeURIComponent(familyName)+'&offset=0',{signal});
      if(!response.ok){const error=await response.json().catch(()=>({}));throw new Error(error.error || 'Google Fonts is unavailable. Set BACKPLANE_GOOGLE_FONTS_API_KEY on the hub; see docs/SILK.md.');}
      const italic=drawing?.google?.variant.endsWith('italic'),variantName=weight===400?(italic?'italic':'regular'):String(weight)+(italic?'italic':'');
      const catalog=await response.json(),family=catalog.families.find(f=>f.family===familyName),variant=family?.variants.find(v=>v.variant===variantName);
      if(!variant)throw new Error('The requested font weight is unavailable.');
      font={font:'google-fonts-v1',google:{family:family.family,version:family.version,variant:variant.variant,id:variant.id}};
    }
    guard();
    if(args.expected_revision!==revisionOf(session))throw new Error('The document changed. Inspect it again before editing.');
    if(id){if(!await session.editor.editText(id,{...patch,...font},{signal,deadline:command.deadline}))throw new Error('Text could not be changed.');}
    else {
      id=await session.editor.addText({type:'text',weight:400,content:args.text,size:3,align:'left',letterSpacing:0,lineHeight:1.2,fill:'#ffffff',...patch,...font},args.x,args.y,{signal,deadline:command.deadline,side:args.side || 'front'});
      if(!id)throw new Error('Text could not be created.');
    }
    guard();
  } else if (tool === 'overprint_place') {
    const item=session.editor.getDocument().artwork.find(item=>item.id===id && !item.kind && !item.nativeSilk);
    if (!item) throw new Error('Unknown editable graphic. Inspect before placing it.');
    const width=args.width ?? item.width, height=args.height ?? item.height;
    const angle=item.rotation*Math.PI/180;
    const footprintWidth=Math.abs(width*Math.cos(angle))+Math.abs(height*Math.sin(angle));
    const footprintHeight=Math.abs(width*Math.sin(angle))+Math.abs(height*Math.cos(angle));
    const placement=session.editor.resolvePlacement(args.reference,item.side,footprintWidth,footprintHeight);
    guard();
    session.editor.transformGraphic(id,{x:placement.x+(footprintWidth-width)/2,y:placement.y+(footprintHeight-height)/2,width,height});
  } else if (tool === 'overprint_transform') {
    const patch = Object.fromEntries(['x','y','width','height','rotation'].filter(key=>Object.hasOwn(args,key)).map(key=>[key,args[key]]));
    session.editor.transformGraphic(id,patch);
  } else if (tool === 'overprint_remove') session.editor.removeGraphic(id);
  else throw new Error('Unknown Overprint tool.');
  try { await save(session); }
  catch(error) { return {ok:false,applied:true,id,revision:revisionOf(session),error:`The edit is visible locally but saving failed: ${error.message}. Inspect before retrying to avoid duplicating it.`}; }
  return {ok:true,id,revision:revisionOf(session),saved:true};
};
// A polling lease proves ownership, not that its document still matches disk.
export async function reconcileSession(session, request, signal) {
  if (session.pending) await session.pending.catch(()=>{});
  signal.throwIfAborted();
  const edits=session.edits, changed=new AbortController();
  const guarded=AbortSignal.any([signal,changed.signal]);
  const stop=session.editor.subscribe(()=>changed.abort());
  try {
    const opened=await request(session.thread,{op:'open',path:session.path},guarded);
    if (session.edits!==edits || guarded.aborted) throw new Error('The document changed while reconnecting. Your edits were preserved.');
    if (opened.sourceHash!==session.sourceHash) throw new Error('The PCB changed. Refresh it before reconnecting.');
    if (opened.revision===session.revision) return;
    if (session.edits!==session.saved) {session.error='Artwork changed in another session. Your unsaved edits were preserved. Download them before reopening.';for(const listener of session.listeners)listener();throw new Error(session.error);}
    if (!opened.document) throw new Error('The saved artwork was removed. Download your project before reopening.');
    session.reconciling=true;
    if (!await session.editor.restore(opened.document,{signal:guarded})) throw new Error('The latest artwork could not be reopened. Your edits were preserved.');
    clearTimeout(session.timer); session.revision=opened.revision; session.saved=session.edits;
    session.identity=crypto.randomUUID(); session.error='';
    for (const listener of session.listeners) listener();
  } finally {session.reconciling=false;stop();}
}
export function connectAgent(session, request, save, status) {
  const client = crypto.randomUUID();
  const lifetime = new AbortController();
  const call = input => request(session.thread,{...input,path:session.path,client},lifetime.signal);
  let connected = false;
  let stopped = false;
  const run = async () => {
    while (!stopped) {
      try {
        if (!connected) {
          await reconcileSession(session,request,lifetime.signal);
          const connection=await call({op:'connect',revision:session.revision});
          if (connection.reopen) {
            await reconcileSession(session,request,lifetime.signal);
            await new Promise(resolve => setTimeout(resolve,250));
            continue;
          }
          await reconcileSession(session,request,lifetime.signal);
          connected=true; status('AI connected');
        }
        const {command} = await call({op:'poll'});
        if (stopped || !command) continue;
        let result;
        const deadline = Number(command.deadline);
        if (!Number.isFinite(deadline) || deadline <= Date.now()) result={ok:false,error:'This artwork command expired. Inspect before retrying.'};
        else {
          const signal = AbortSignal.any([lifetime.signal,AbortSignal.timeout(Math.max(1,deadline-Date.now()))]);
          try { session.agentBusy=true; await reconcileSession(session,request,signal); requireCurrentBoard(session,await request(session.thread,{op:'observe',path:session.path},signal)); result = await applyCommand(session,command,save,signal); }
          catch(error) { result={ok:false,error:error.message,revision:revisionOf(session)}; }
          finally { session.agentBusy=false; }
        }
        if (!stopped) await call({op:'reply',id:command.id,result});
      } catch(error) {
        if (stopped) break;
        connected=false; status(`AI unavailable: ${error.message}`);
        await new Promise(resolve=>{
          const done=()=>{clearTimeout(timer);lifetime.signal.removeEventListener('abort',done);resolve();};
          const timer=setTimeout(done,2000);lifetime.signal.addEventListener('abort',done,{once:true});
        });
      }
    }
  };
  run();
  const stop = () => {
    if (stopped) return;
    stopped=true; lifetime.abort(); window.removeEventListener('pagehide',stop);
    request(session.thread,{op:'disconnect',path:session.path,client}).catch(()=>{});
  };
  window.addEventListener('pagehide',stop,{once:true});
  return stop;
}

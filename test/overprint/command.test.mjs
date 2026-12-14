import {test} from 'node:test';
import assert from 'node:assert/strict';
import {packageAsset} from './package.mjs';
const {applyCommand, reconcileSession, requireCurrentBoard}=await import(packageAsset('agent.js'));
const signal=()=>new AbortController().signal;
test('expired or stale commands cannot mutate artwork',async()=>{
 let calls=0;
 const s={identity:'one',edits:0,saved:0,editor:{setMaskColor(){calls++;}}};
 await assert.rejects(applyCommand(s,{tool:'overprint_background',args:{color:'#ff0000',expected_revision:'one:0'},deadline:Date.now()-1},async()=>{},signal()),/expired/);
 await assert.rejects(applyCommand(s,{tool:'overprint_background',args:{color:'#ff0000',expected_revision:'old:0'},deadline:Date.now()+1000},async()=>{},signal()),/changed/);
 assert.equal(calls,0);
});
test('a visible edit whose save fails reports applied without suggesting a retry',async()=>{
 let saves=0;
 const s={identity:'one',edits:0,saved:0,editor:{setMaskColor(){s.edits++;}}};
 const result=await applyCommand(s,{tool:'overprint_background',args:{color:'#ff0000',expected_revision:'one:0'},deadline:Date.now()+1000},async()=>{if(++saves===2)throw Error('conflict');},signal());
 assert.equal(result.ok,false);assert.equal(result.applied,true);assert.match(result.error,/avoid duplicating/);
});
test('reconnect preserves dirty artwork when disk changed',async()=>{
 let restored=false;
 const s={identity:'one',thread:'t',path:'b.kicad_pcb',sourceHash:'pcb',revision:'old',edits:1,saved:0,listeners:new Set(),editor:{subscribe(){return ()=>{};},async restore(){restored=true;}}};
 await assert.rejects(reconcileSession(s,async()=>({sourceHash:'pcb',revision:'new',document:{}}),signal()),/unsaved edits/);
 assert.equal(restored,false);assert.equal(s.edits,1);
});
test('reconnect cancels restore if a local edit arrives during reopening',async()=>{
 let notify,resolve;
 const pending=new Promise(r=>resolve=r);
 const s={identity:'one',thread:'t',path:'b.kicad_pcb',sourceHash:'pcb',revision:'old',edits:0,saved:0,listeners:new Set(),editor:{subscribe(fn){notify=fn;return ()=>{};},async restore(){throw Error('must not restore');}}};
 const reopening=reconcileSession(s,async()=>{await pending;return {sourceHash:'pcb',revision:'new',document:{}};},signal());
 s.edits++;notify();resolve();await assert.rejects(reopening,/preserved/);
});

test('missing font key explains setup and cannot change artwork',async(t)=>{
 t.mock.method(globalThis,'fetch',async()=>new Response(JSON.stringify({error:'Google Fonts is not configured. Set BACKPLANE_GOOGLE_FONTS_API_KEY on the hub; see docs/SILK.md.'}),{status:503,headers:{'Content-Type':'application/json'}}));
 let changed=false;
 const s={identity:'one',edits:0,saved:0,editor:{addText(){changed=true;}}};
 await assert.rejects(applyCommand(s,{tool:'overprint_text',args:{expected_revision:'one:0',text:'Silk',x:5,y:5},deadline:Date.now()+1000},async()=>{},signal()),/BACKPLANE_GOOGLE_FONTS_API_KEY.*docs\/SILK\.md/);
 assert.equal(changed,false);
});
test('editing saved text preserves its selected Google font',async(t)=>{
 t.mock.method(globalThis,'fetch',async()=>{throw Error('A content edit must use the saved font identity.');});
 const drawing={font:'google-fonts-v1',weight:400,google:{family:'Roboto',variant:'regular',version:'v1',id:'a'.repeat(64)}};
 let changed;
 const s={identity:'one',edits:0,saved:0,editor:{getDocument(){return {artwork:[{id:'text',drawing}]};},async editText(id,patch){changed=patch;s.edits++;return true;}}};
 const result=await applyCommand(s,{tool:'overprint_text',args:{id:'text',expected_revision:'one:0',text:'Changed'},deadline:Date.now()+1000},async()=>{},signal());
 assert.equal(result.ok,true);assert.deepEqual(changed.google,drawing.google);assert.equal(changed.content,'Changed');
});

test('visible AI commands refuse stale native geometry and disconnection',()=>{
 const s={sourceHash:'disk',editor:{getDocument:()=>({board:{sourceSnapshot:{boardId:'ipc:old'}}})}};
 assert.throws(()=>requireCurrentBoard(s,{sourceHash:'disk',mode:'ipc',geometryHash:'new'}),/sync/);
 assert.throws(()=>requireCurrentBoard(s,{sourceHash:'disk',mode:'saved'}),/disconnected/);
 assert.doesNotThrow(()=>requireCurrentBoard(s,{sourceHash:'disk',mode:'ipc',geometryHash:'old'}));
});

test('MCP recolour awaits processing and passes cancellation bounds before saving',async()=>{
 let release,started,saves=0,options;
 const pending=new Promise(r=>release=r),entered=new Promise(r=>started=r);
 const s={identity:'one',edits:0,saved:0,editor:{async recolorGraphic(id,from,to,bounds){options=bounds;started();await pending;s.edits++;}}};
 const abort=new AbortController(),deadline=Date.now()+1000;
 const command=applyCommand(s,{tool:'overprint_recolor',args:{id:'art',to:'#ff5500',expected_revision:'one:0'},deadline},async()=>{saves++;},abort.signal);
 await entered;assert.equal(saves,1);assert.equal(options.signal,abort.signal);assert.equal(options.deadline,deadline);
 release();const result=await command;assert.equal(result.ok,true);assert.equal(saves,2);
});

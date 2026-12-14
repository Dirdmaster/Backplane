import {test} from 'node:test';
import assert from 'node:assert/strict';
import {packageAsset} from './package.mjs';
const {startBoardSync}=await import(packageAsset('board-sync.js'));
const waitFor=async predicate=>{for(let i=0;i<100;i++){if(predicate())return;await new Promise(r=>setTimeout(r,5));}throw Error('Sync did not complete');};
test('native changes are applied automatically with an acknowledged revision token',async()=>{
 const session={path:'board.kicad_pcb'};let reads=0,applied=0,observed;
 const stop=startBoardSync({interval:5,current:()=>session,ready:()=>true,report:assert.fail,request:async input=>{observed=input.token;reads++;return {changed:reads===1,token:'native:2',mode:'ipc'};},apply:async()=>{applied++;}});
 try{await waitFor(()=>reads>=2);assert.equal(applied,1);assert.equal(observed,'native:2');assert.equal(session.liveMode,'ipc');}finally{stop();}
});
test('a delayed snapshot cannot replace the newly selected board',async()=>{
 let session={path:'old.kicad_pcb'},release,applied=0;
 const response=new Promise(r=>release=r);
 const stop=startBoardSync({interval:10000,current:()=>session,ready:()=>true,report:assert.fail,request:()=>response,apply:async()=>{applied++;}});
 session={path:'new.kicad_pcb'};release({changed:true,token:'old',mode:'ipc'});
 await new Promise(r=>setTimeout(r,5));stop();assert.equal(applied,0);
});
test('disconnect preserves unsaved native geometry instead of reverting to disk',async()=>{
 const session={path:'board.kicad_pcb',liveMode:'ipc'};let message,applied=0;
 const stop=startBoardSync({interval:10000,current:()=>session,ready:()=>true,report:m=>message=m,request:async()=>({changed:true,mode:'saved'}),apply:async()=>{applied++;}});
 try{await waitFor(()=>message);assert.match(message,/disconnected/);assert.equal(applied,0);}finally{stop();}
});
test('an edit arriving during a snapshot defers it and does not acknowledge it',async()=>{
 const session={path:'board.kicad_pcb'};let ready=true,release,applied=0;
 const response=new Promise(r=>release=r);
 const stop=startBoardSync({interval:10000,current:()=>session,ready:()=>ready,report:assert.fail,request:()=>response,apply:async()=>{applied++;}});
 ready=false;release({changed:true,mode:'ipc'});await new Promise(r=>setTimeout(r,5));stop();assert.equal(applied,0);
});

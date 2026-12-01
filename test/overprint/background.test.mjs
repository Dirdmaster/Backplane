// Real SDK and ephemeral browser helper, synthetic board and authenticated same-origin fixture.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {createServer} from 'node:http';
import {readFile} from 'node:fs/promises';
import {spawn} from 'node:child_process';
import {createHash} from 'node:crypto';
const pcb=`(kicad_pcb (version 20250102) (generator "pcbnew") (general (thickness 1.6)) (paper "A4")
(layers (0 "F.Cu" signal) (31 "B.Cu" signal) (36 "B.SilkS" user "b.silkscreen") (37 "F.SilkS" user "f.silkscreen") (44 "Edge.Cuts" user))
(gr_rect (start 0 0) (end 40 30) (stroke (width 0.05) (type default)) (fill none) (layer "Edge.Cuts")))`;
const svg='<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><path fill="#ff0000" d="M0 0h32v32H0z"/><path fill="#ffffff" d="M13 6h6v7h7v6h-7v7h-6v-7H6v-6h7z"/></svg>';
const digest=b=>createHash('sha256').update(b).digest('hex');
const assets=new URL('../../assets/overprint/',import.meta.url);
test('closed editor loads, edits, renders, rejects stale revision and reopens portable art', {timeout:120000},async()=>{
 const server=createServer(async(req,res)=>{
  if(req.headers.authorization!=='Bearer synthetic-test-token'){res.writeHead(401).end();return;}
  try {
   if(req.url.split('?')[0]==='/overprint' && req.method==='POST') {
    let body='';for await(const chunk of req)body+=chunk;
    const input=JSON.parse(body),url=new URL(input.request,'http://localhost');
    const manifest=JSON.parse(await readFile(new URL('fonts/manifest.json',assets)));
    let bytes,type;
    if(url.pathname.endsWith('/catalog')) {bytes=Buffer.from(JSON.stringify({families:[{...manifest,variants:manifest.variants.map(({variant,id})=>({variant,id}))}],total:1,offset:0}));type='application/json';}
    else {const selected=manifest.variants.find(v=>v.id===url.searchParams.get('id'));if(!selected){res.writeHead(409).end();return;}bytes=await readFile(new URL('fonts/'+selected.file,assets));type='font/woff';}
    res.setHeader('Content-Type','application/json');res.end(JSON.stringify({ok:true,status:200,contentType:type,body:bytes.toString('base64')}));return;
   }
   const name=new URL(req.url,'http://localhost').pathname.replace('/overprint-pane/','');
   if(!['background.html','background.js','editor.js','agent.js','fonts.js','geometry.js'].includes(name)){res.writeHead(404).end();return;}
   const bytes=await readFile(name==='editor.js'?new URL('../../build/overprint-assets/editor.js',import.meta.url):new URL(name,assets));
   res.setHeader('Content-Type',name.endsWith('.html')?'text/html':'text/javascript');res.end(bytes);
  }catch{res.writeHead(500).end();}
 });
 await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
 const origin=`http://127.0.0.1:${server.address().port}`;
 const opened={path:'board.kicad_pcb',source:pcb,sourceHash:digest(pcb),revision:null,document:null};
 const call=(tool,args)=>new Promise((resolve,reject)=>{
  const child=spawn('bun',['tools/browser/src/main.ts','--overprint'],{stdio:['pipe','pipe','pipe']});let output='',errors='';
  child.stdout.on('data',b=>output+=b);child.stderr.on('data',b=>errors+=b);
  child.once('error',reject);child.once('exit',()=>{try{resolve(JSON.parse(output));}catch{reject(Error(errors.slice(-2000)));}});
  child.stdin.end(JSON.stringify({origin,token:'synthetic-test-token',thread:'synthetic',tool,args,opened,deadline:Date.now()+30000}));
 });
 try{
  let inspected=await call('overprint_inspect',{});assert.equal(inspected.result.ok,true,JSON.stringify(inspected));
  const added=await call('overprint_add_svg',{expected_revision:inspected.result.revision,svg,name:'Swiss flag',side:'front',x:5,y:5,width:5,height:5});
  assert.equal(added.result.ok,true,JSON.stringify(added));assert.ok(added.document.artwork.some(v=>v.id===added.result.id));
  opened.document=added.document;opened.revision=digest(JSON.stringify(added.document));
  inspected=await call('overprint_inspect',{});assert.equal(inspected.result.ok,true,JSON.stringify(inspected));assert.ok(inspected.result.artwork.some(v=>v.id===added.result.id));
  const stale=await call('overprint_remove',{expected_revision:'obsolete:0',id:added.result.id});assert.equal(stale.result.ok,false);assert.equal(stale.document,undefined);
  const text=await call('overprint_text',{expected_revision:inspected.result.revision,text:'Silk',x:15,y:5,size:3,fill:'#ffffff',weight:700});assert.equal(text.result.ok,true,JSON.stringify(text));assert.ok(text.document.artwork.some(v=>v.id===text.result.id));
  const preview=await call('overprint_preview',{width:300,side:'back'});assert.equal(preview.result.ok,true,JSON.stringify(preview));assert.equal(preview.result.orientation,'mirrored back view');assert.match(preview.result.screenshot.data,/^iVBOR/);
  opened.document.board.models={version:1,status:'ready',units:'m',coordinates:{x:'board-x',y:'toward-front',z:'board-y',origin:'board-origin-at-back-surface'},boardThicknessMm:1.5,includedReferences:['U1'],missing:[],warnings:[],glb:(await readFile(new URL('fixtures/embedded-native.glb',import.meta.url))).toString('base64')};
  opened.document.board.sourceSnapshot={kind:'kicad-snapshot',sourceHash:opened.sourceHash,boardId:opened.sourceHash,exportedAt:new Date().toISOString()};
  opened.revision=digest(JSON.stringify(opened.document));
  const assembled=await call('overprint_inspect',{});assert.equal(assembled.result.ok,true,JSON.stringify(assembled));
  opened.source+='\n';opened.sourceHash=digest(opened.source);
  const missingModels=await call('overprint_inspect',{});assert.equal(missingModels.result.ok,false,'saved-source refresh must not silently discard component models');assert.match(missingModels.result.error,/component models/);assert.equal(missingModels.document,undefined);

 }finally{await new Promise(resolve=>server.close(resolve));}
});

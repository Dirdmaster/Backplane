import {test} from 'node:test';
import {gunzipSync} from 'node:zlib';
import assert from 'node:assert/strict';
import {existsSync} from 'node:fs';
import {mkdtemp,copyFile,readFile,writeFile,mkdir,rm} from 'node:fs/promises';
import {join} from 'node:path';
import {tmpdir} from 'node:os';
import {execFileSync} from 'node:child_process';
import {createServer} from 'node:http';
import {createHash} from 'node:crypto';
import {chromium} from 'playwright-core';
import {unzipSync,strFromU8} from 'fflate';
const python=process.env.BACKPLANE_KICAD_PYTHON||'/Applications/KiCad/KiCad.app/Contents/Frameworks/Python.framework/Versions/Current/bin/python3';
const model='/Applications/KiCad/KiCad.app/Contents/SharedSupport/3dmodels/Resistor_SMD.3dshapes/R_0603_1608Metric.step';
const jsonGlb=bytes=>JSON.parse(Buffer.from(bytes).subarray(20,20+Buffer.from(bytes).readUInt32LE(12)).toString());
test('native assembled snapshots follow component placement and refuse external model paths',{skip:!existsSync(python)||!existsSync(model),timeout:120000},async()=>{
 const root=await mkdtemp(join(tmpdir(),'silk-models-'));
 try{
  const settings=join(root,'operator-config');await mkdir(settings);const sentinel=Buffer.from('{"environment":{"vars":{}},"api":{"enable_server":false,"interpreter_path":"/synthetic/python"}}');await writeFile(join(settings,'kicad_common.json'),sentinel);
  const project=join(root,'project');await mkdir(project);await copyFile(model,join(project,'resistor.step'));await copyFile(model,join(root,'outside.step'));
  const produce=async(name,x,y,angle,back,path='resistor.step')=>{
   const source=join(project,name+'.kicad_pcb'),output=join(project,name.replaceAll('/','-')+'.overprint-board');await mkdir(new URL('.', 'file://'+source).pathname,{recursive:true});
   execFileSync(python,['test/overprint/make-board.py',source]);
   execFileSync(python,['test/overprint/make-model-board.py',source,path,String(x),String(y),String(angle),back]);
   const before=await readFile(source),modelBefore=await readFile(join(project,'resistor.step'));
   execFileSync(python,['assets/overprint/native/export.py',source,output,source,project],{env:{...process.env,KICAD_CONFIG_HOME:settings}});
   assert.deepEqual(await readFile(join(settings,'kicad_common.json')),sentinel,'operator settings must remain unchanged');
   assert.deepEqual(await readFile(source),before);assert.deepEqual(await readFile(join(project,'resistor.step')),modelBefore);
   const packageBytes=await readFile(output),files=unzipSync(packageBytes),report=JSON.parse(strFromU8(files['manifest.json'])).models;
   return {files,report,packageBytes,source:before.toString()};
  };
  const a=await produce('first',15,12,0,'front'),b=await produce('moved',20,12,0,'front'),c=await produce('flipped',20,12,90,'back');
  for(const result of [a,b,c])assert.deepEqual(result.report.includedReferences,['R1']);
  const node=result=>jsonGlb(result.files['models/components.glb']).nodes.find(n=>n.name==='R1');
  assert.ok(Math.abs(node(b).translation[0]-node(a).translation[0]-.005)<1e-6);
  assert.notDeepEqual(node(c),node(b),'side and rotation must update the assembled geometry');
  let current=a,document=null,revision=null;
  const hash=b=>createHash('sha256').update(b).digest('hex');
  const assets=new URL('../../assets/overprint/',import.meta.url);
  const server=createServer(async(req,res)=>{
   try{
    if(req.url==='/overprint'){
     let raw='';for await(const chunk of req)raw+=chunk;const input=JSON.parse(raw);let result={ok:true};
     if(input.op==='list')result.boards=['board.kicad_pcb'];
     else if(input.op==='open')Object.assign(result,{source:current.source,sourceHash:hash(current.source),document,revision});
     else if(input.op==='observe')Object.assign(result,{source:current.source,sourceHash:hash(current.source),geometryHash:hash(current.source),mode:'ipc',token:hash(current.source),changed:input.token!==hash(current.source),revision});
     else if(input.op==='package')result.package=current.packageBytes.toString('base64');
     else if(input.op==='save'){document=input.document;revision=hash(JSON.stringify(document));result.revision=revision;}
     else if(input.op==='poll')await new Promise(r=>setTimeout(r,100));
     res.setHeader('Content-Type','application/json');res.end(JSON.stringify(result));return;
    }
    const file=new URL(req.url,'http://localhost').pathname.slice('/overprint-pane/'.length)||'index.html';
    if(!['index.html','pane.js','pane.css','source.js','board-sync.js','geometry.js','agent.js','fonts.js','editor.js','theme.css'].includes(file)){res.writeHead(404).end();return;}
    const path=file==='editor.js'?new URL('../../build/overprint-assets/editor.js',import.meta.url):file==='theme.css'?new URL('../../assets/web/style.css',import.meta.url):new URL(file,assets);
    res.setHeader('Content-Type',file.endsWith('.js')?'text/javascript':file.endsWith('.css')?'text/css':'text/html');res.end(await readFile(path));
   }catch{res.writeHead(500).end();}
  });
  await new Promise(r=>server.listen(0,'127.0.0.1',r));
  let browser;
  try{
   browser=await chromium.launch({executablePath:process.env.BACKPLANE_CHROME||'/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',headless:true});
   const page=await browser.newPage();await page.goto(`http://127.0.0.1:${server.address().port}/overprint-pane/?thread=fixture`);
   await page.waitForFunction(()=>!!document.querySelector('overprint-editor')?.controller.getDocument().board.models?.glb);
   await page.locator('overprint-editor').evaluate(async el=>el.controller.addGraphicAt(new File(['<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path fill="#ff6600" d="M0 0h10v10H0z"/></svg>'],'test.svg',{type:'image/svg+xml'}),{name:'Art',side:'front',x:15,y:15,width:5,height:5}));
   current=b;
   await page.waitForFunction(expected=>document.querySelector('overprint-editor').controller.getDocument().board.sourceSnapshot.boardId==='ipc:'+expected,hash(b.source));
   const moved=await page.locator('overprint-editor').evaluate(el=>el.controller.getDocument());
   const stored=Buffer.from(moved.board.models.glb,'base64'),bytes=moved.board.models.encoding==='gzip-base64'?gunzipSync(stored):stored;assert.ok(Math.abs(jsonGlb(bytes).nodes.find(n=>n.name==='R1').translation[0]-.020)<1e-6);
   const art=moved.artwork.find(item=>item.name==='Art');assert.equal(art.x,15);assert.equal(art.y,15);
   current=c;
   await page.waitForFunction(expected=>document.querySelector('overprint-editor').controller.getDocument().board.sourceSnapshot.boardId==='ipc:'+expected,hash(c.source));
   assert.deepEqual(await page.locator('overprint-editor').evaluate(el=>el.controller.getDocument().board.models.includedReferences),['R1']);
   if(process.env.SILK_FORK_CLI){
    const future=join(project,'future.kicad_pcb'),output=join(project,'future.overprint-board');
    await copyFile(new URL('fixtures/native-fork-live.kicad_pcb',import.meta.url),future);
    const source=await readFile(future,'utf8');
    execFileSync(python,['assets/overprint/native/export.py',future,output,future,project],{env:{...process.env,SILK_KICAD_CLI:process.env.SILK_FORK_CLI}});
    current={source,packageBytes:await readFile(output)};
    await page.waitForFunction(expected=>document.querySelector('overprint-editor').controller.getDocument().board.sourceSnapshot.boardId==='ipc:'+expected,hash(source));
    assert.deepEqual(await page.locator('overprint-editor').evaluate(el=>el.controller.getDocument().board.models.includedReferences),['R1']);
   }

  }finally{await browser?.close();await new Promise(r=>server.close(r));}
  const nested=await produce('boards/nested',15,12,0,'front','../resistor.step');assert.deepEqual(nested.report.includedReferences,['R1']);
  const denied=await produce('outside',15,12,0,'front','../outside.step');assert.deepEqual(denied.report.includedReferences,[]);assert.equal(denied.files['models/components.glb'],undefined);
 }finally{await rm(root,{recursive:true,force:true});}
});
test('actual GUI-captured fork format exports through a lossless private copy',{skip:!existsSync(python)||!process.env.SILK_FORK_CLI,timeout:60000},async()=>{
 const root=await mkdtemp(join(tmpdir(),'silk-fork-format-'));
 try{
  const source=join(root,'board.kicad_pcb'),output=join(root,'native.overprint-board');
  await copyFile(new URL('fixtures/native-fork-live.kicad_pcb',import.meta.url),source);await copyFile(model,join(root,'resistor.step'));
  const before=await readFile(source);
  execFileSync(python,['assets/overprint/native/export.py',source,output,source,root],{env:{...process.env,SILK_KICAD_CLI:process.env.SILK_FORK_CLI}});
  const files=unzipSync(await readFile(output)),manifest=JSON.parse(strFromU8(files['manifest.json']));
  assert.deepEqual(manifest.models.includedReferences,['R1']);assert.ok(manifest.fabrication.files.length>0);assert.deepEqual(await readFile(source),before);
 }finally{await rm(root,{recursive:true,force:true});}
});

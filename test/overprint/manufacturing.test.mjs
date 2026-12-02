import {test} from 'node:test';
import assert from 'node:assert/strict';
import {existsSync} from 'node:fs';
import {readFile,mkdtemp,rm,mkdir} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {execFileSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {createServer} from 'node:http';
import {chromium} from 'playwright-core';
import {unzipSync,strFromU8} from 'fflate';
const python=process.env.BACKPLANE_KICAD_PYTHON || '/Applications/KiCad/KiCad.app/Contents/Frameworks/Python.framework/Versions/Current/bin/python3';
test('actual KiCad manufacturing combines copper, drills and colour without modifying PCB',{skip:!existsSync(python),timeout:120000},async()=>{
 const dir=await mkdtemp(join(tmpdir(),'silk-manufacturing-'));let browser,server;
 try{
  const source=join(dir,'board.kicad_pcb'),output=join(dir,'board.overprint-board');
  execFileSync(python,['test/overprint/make-board.py',source]);const before=await readFile(source);
  execFileSync(python,['assets/overprint/native/export.py',source,output]);assert.deepEqual(await readFile(source),before);
  const native=await readFile(output),files=unzipSync(native);
  assert.ok(files['fabrication/F_Cu.gbr']);assert.ok(Object.keys(files).some(n=>n.endsWith('.drl')));
  const manifest=JSON.parse(strFromU8(files['manifest.json']));assert.equal(manifest.format,'overprint-board');
  const hash=bytes=>createHash('sha256').update(bytes).digest('hex');
  let diskSource=before.toString(),savedDocument=null,revision=null,liveSource=null;
  server=createServer(async(req,res)=>{
   if(req.url.split('?')[0]==='/overprint' && req.method==='POST') {
    let raw='';for await(const b of req)raw+=b;const input=JSON.parse(raw);let result;
    if(input.op==='list') result={ok:true,boards:['board.kicad_pcb']};
    else if(input.op==='open') result={ok:true,path:'board.kicad_pcb',source:diskSource,sourceHash:hash(diskSource),revision,document:savedDocument};
    else if(input.op==='observe') {const source=liveSource??diskSource,token=hash(source);result={ok:true,changed:input.token!==token,token,mode:liveSource?'ipc':'saved',source,sourceHash:hash(diskSource),geometryHash:token,revision};}
    else if(input.op==='save') {
     if(input.revision!==revision || input.sourceHash!==hash(diskSource)){res.writeHead(409,{'Content-Type':'application/json'}).end(JSON.stringify({ok:false,error:'Artwork changed in another session.'}));return;}
     savedDocument=input.document;revision=hash(JSON.stringify(savedDocument));result={ok:true,revision};
    }else if(input.op==='package') result={ok:true,package:native.toString('base64')};
    else {if(input.op==='poll')await new Promise(r=>setTimeout(r,100));result={ok:true,command:null};}
    res.setHeader('Content-Type','application/json');res.end(JSON.stringify(result));return;
   }
   if(req.url.startsWith('/overprint-pane/')) {
    const name=new URL(req.url,'http://localhost').pathname.slice('/overprint-pane/'.length)||'index.html';
    const allowed=['index.html','pane.js','pane.css','agent.js','source.js','board-sync.js','fonts.js','geometry.js','editor.js','theme.css'];
    if(!allowed.includes(name)){res.writeHead(404).end();return;}
    const file=name==='editor.js'?'build/overprint-assets/editor.js':name==='theme.css'?'assets/web/style.css':'assets/overprint/'+name;
    res.setHeader('Content-Type',name.endsWith('.html')?'text/html':name.endsWith('.css')?'text/css':'text/javascript');res.end(await readFile(file));return;
   }
   if(req.url==='/'){res.setHeader('Content-Type','text/html');res.end('<script type="module">import * as sdk from "/editor.js";window.sdk=sdk;</script>');return;}
   if(req.url==='/editor.js'){res.setHeader('Content-Type','text/javascript');res.end(await readFile('build/overprint-assets/editor.js'));return;}res.writeHead(404).end();
  });await new Promise(r=>server.listen(0,'127.0.0.1',r));
  browser=await chromium.launch({executablePath:process.env.BACKPLANE_CHROME||'/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',headless:true});
  const page=await browser.newPage();await page.goto(`http://127.0.0.1:${server.address().port}`);await page.waitForFunction(()=>!!window.sdk);
  const base64=await page.evaluate(async data=>{
   const bytes=Uint8Array.from(atob(data),c=>c.charCodeAt(0));const board=await window.sdk.readBoard(new File([bytes],'board.overprint-board'));
   const editor=window.sdk.createEditor(board);
   try{
    await editor.addGraphicAt(new File(['<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path fill="#ff6600" d="M0 0h10v10H0z"/></svg>'],'orange.svg',{type:'image/svg+xml'}),{name:'Orange',side:'front',x:15,y:15,width:5,height:5});
    const zip=await window.sdk.exportManufacturingZip(editor.getDocument());
    return await new Promise((resolve,reject)=>{const reader=new FileReader();reader.onload=()=>resolve(String(reader.result).split(',')[1]);reader.onerror=reject;reader.readAsDataURL(new Blob([zip]));});
   }finally{editor.destroy();}
  },native.toString('base64'));
  const zip=unzipSync(Buffer.from(base64,'base64')),names=Object.keys(zip);
  assert.ok(names.some(n=>n.endsWith('.FCTS')));assert.ok(names.some(n=>n.endsWith('.FCBS')));assert.ok(names.some(n=>n.endsWith('.FCBM')));
  assert.ok(names.some(n=>/GTL$|F_Cu\.gbr$/.test(n)));assert.ok(names.some(n=>/DRL$|\.drl$/.test(n)));
  assert.deepEqual(await readFile(source),before);
  await page.goto(`http://127.0.0.1:${server.address().port}/overprint-pane/?thread=fixture`);
  await page.waitForFunction(()=>!!document.querySelector('overprint-editor')?.controller);
  await page.locator('overprint-editor').evaluate(async el=>{
   await el.controller.addGraphicAt(new File(['<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path fill="#ff6600" d="M0 0h10v10H0z"/></svg>'],'orange.svg',{type:'image/svg+xml'}),{name:'Orange',side:'front',x:15,y:15,width:5,height:5});
  });
  for(let i=0;i<100 && !savedDocument?.artwork.some(v=>v.name==='Orange');i++)await new Promise(r=>setTimeout(r,20));
  assert.ok(savedDocument?.artwork.some(v=>v.name==='Orange'));
  const holesBefore=await page.locator('overprint-editor').evaluate(el=>JSON.stringify(el.controller.getDocument().board.holes));
  liveSource=diskSource.replaceAll('(at 10 10)', '(at 12 10)');assert.notEqual(liveSource,diskSource);
  await page.waitForFunction(before=>JSON.stringify(document.querySelector('overprint-editor').controller.getDocument().board.holes)!==before,holesBefore);
  const liveArt=await page.locator('overprint-editor').evaluate(el=>el.controller.getDocument().artwork.find(v=>v.name==='Orange'));assert.equal(liveArt.x,15);assert.equal(liveArt.y,15);
  const priorLive=liveSource;
  liveSource=liveSource.replaceAll('(end 40 ', '(end 42 ').replaceAll('(start 40 ', '(start 42 ');
  await page.waitForFunction(()=>document.querySelector('#canvas').inert);
  await page.locator('#actions summary').click();await page.locator('#manufacture').click();
  assert.match(await page.locator('#error-message').textContent(),/outline changed/);
  assert.equal(await page.locator('overprint-editor').evaluate(el=>el.controller.getDocument().board.bounds.width),40);
  liveSource=priorLive;
  await page.waitForFunction(()=>!document.querySelector('#canvas').inert);
  // A reopened unsaved snapshot must survive a disconnected native editor.
  const captured=liveSource;liveSource=null;diskSource+='\n';
  await page.reload();await page.waitForFunction(()=>!!document.querySelector('overprint-editor')?.controller);
  await page.waitForFunction(()=>document.querySelector('#error-message').textContent.includes('KiCad disconnected'));
  const reopenedId=await page.locator('overprint-editor').evaluate(el=>el.controller.getDocument().board.sourceSnapshot.boardId);assert.equal(reopenedId,'ipc:'+hash(captured));
  liveSource=captured;
  await page.waitForFunction(()=>!document.querySelector('#canvas').inert);
  // Keep the captured snapshot stable for the remaining export/phone cases.

  await page.locator('#actions summary').click();
  const downloading=page.waitForEvent('download');await page.locator('#manufacture').click();const downloaded=await downloading;
  assert.equal(downloaded.suggestedFilename(),'board.jlcpcb-colour.zip');const zipPath=join(dir,'ui.zip');await downloaded.saveAs(zipPath);
  assert.ok(Object.keys(unzipSync(await readFile(zipPath))).some(n=>n.endsWith('.FCTS')));
  await page.addInitScript(() => {
    window.phoneDownloads=[];
    window.BackplaneSilk={download(name,mime,data,share){window.phoneDownloads.push({name,mime,data,share});return true;}};
  });
  await page.setViewportSize({width:390,height:844});await page.reload();
  await page.waitForFunction(()=>!!document.querySelector('overprint-editor')?.controller);
  const count=await page.locator('overprint-editor').evaluate(el=>el.controller.getDocument().artwork.length);
  await page.getByLabel('Choose SVG graphic',{exact:true}).setInputFiles({name:'phone.svg',mimeType:'image/svg+xml',buffer:Buffer.from('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path fill="#3399ff" d="M0 0h10v10H0z"/></svg>')});
  await page.waitForFunction(n=>document.querySelector('overprint-editor').controller.getDocument().artwork.length>n,count);
  await page.locator('#actions summary').click();await page.locator('#manufacture').click();
  await page.waitForFunction(()=>window.phoneDownloads.length>0);
  const phoneDownload=await page.evaluate(()=>window.phoneDownloads[0]);assert.equal(phoneDownload.name,'board.jlcpcb-colour.zip');assert.equal(phoneDownload.share,true);
  assert.ok(Object.keys(unzipSync(Buffer.from(phoneDownload.data,'base64'))).some(n=>n.endsWith('.FCTS')));
  await mkdir('build/test-artifacts',{recursive:true});await page.screenshot({path:'build/test-artifacts/silk-phone.png'});
  await page.route('**/overprint',route=>route.request().postDataJSON()?.op==='save'?route.abort():route.continue());
  await page.locator('overprint-editor').evaluate(el=>el.controller.setMaskColor('#f56600'));
  assert.equal(await page.evaluate(()=>window.__backplaneSilk.checkpoint()),false);
  const recovery=await page.evaluate(()=>window.phoneDownloads.find(d=>d.share===false));assert.ok(recovery);assert.equal(JSON.parse(Buffer.from(recovery.data,'base64').toString()).mask,'#f56600');
  await page.unroute('**/overprint');assert.equal(await page.evaluate(()=>window.__backplaneSilk.close()),true);
  await page.setViewportSize({width:1280,height:720});await page.reload();await page.waitForFunction(()=>!!document.querySelector('overprint-editor')?.controller);
  liveSource=null;
  diskSource=diskSource.replaceAll('(end 40 ', '(end 45 ').replaceAll('(start 40 ', '(start 45 ');
  await page.locator('#actions summary').click();await page.locator('#refresh').click();
  await page.locator('#confirm-bounds[open]').waitFor();await page.getByRole('button',{name:'Keep positions & refresh',exact:true}).click();
  await page.waitForFunction(()=>document.querySelector('overprint-editor').controller.getDocument().board.bounds.width===45);
  const kept=await page.locator('overprint-editor').evaluate(el=>el.controller.getDocument().artwork.find(v=>v.name==='Orange'));assert.equal(kept.x,15);assert.equal(kept.y,15);
  const glb=(await readFile(new URL('fixtures/embedded-native.glb',import.meta.url))).toString('base64');
  savedDocument.board.models={version:1,status:'ready',units:'m',coordinates:{x:'board-x',y:'toward-front',z:'board-y',origin:'board-origin-at-back-surface'},boardThicknessMm:1.5,includedReferences:['U1'],missing:[],warnings:[],glb};revision=hash(JSON.stringify(savedDocument));
  await page.reload();await page.waitForFunction(()=>!!document.querySelector('overprint-editor')?.controller);
  diskSource+='\n';
  await page.locator('#actions summary').click();await page.locator('#refresh').click();await page.locator('#confirm-models[open]').waitFor();
  await page.locator('#confirm-models').getByRole('button',{name:'Cancel',exact:true}).click();
  assert.equal(await page.locator('overprint-editor').evaluate(el=>el.controller.getDocument().board.models.glb),glb);
  await page.locator('#actions summary').click();await page.locator('#refresh').click();await page.locator('#confirm-models[open]').waitFor();
  await page.locator('#confirm-models').getByRole('button',{name:'Back up models & refresh',exact:true}).click();
  await page.waitForFunction(()=>!document.querySelector('overprint-editor').controller.getDocument().board.models?.glb);
  const savedModels=await page.evaluate(()=>window.phoneDownloads.find(d=>d.name.endsWith('.overprint')));
  assert.equal(JSON.parse(Buffer.from(savedModels.data,'base64').toString()).board.models.glb,glb);
  await mkdir('build/test-artifacts',{recursive:true});await page.screenshot({path:'build/test-artifacts/silk-actions.png'});
 }finally{await browser?.close();if(server)await new Promise(r=>server.close(r));await rm(dir,{recursive:true,force:true});}
});

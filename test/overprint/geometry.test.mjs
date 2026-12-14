import {test} from 'node:test';
import assert from 'node:assert/strict';
import {packageAsset} from './package.mjs';
const {losesComponentModels,retainMatchingModels}=await import(packageAsset('geometry.js'));
const assembled={models:{glb:'synthetic',includedReferences:['U1','U2']},sourceSnapshot:{sourceHash:'same',boardId:'same'}};
test('identical saved provenance retains assembled data when raw import cannot resolve it',()=>{
 const imported={models:{status:'unavailable'},sourceSnapshot:{sourceHash:'same',boardId:'same'}};
 const result=retainMatchingModels(assembled,imported);assert.equal(result.models,assembled.models);assert.equal(imported.models.status,'unavailable');
});
test('changed source or live snapshot cannot reuse older component placement as current',()=>{
 for(const next of [{sourceSnapshot:{sourceHash:'new',boardId:'new'}},{sourceSnapshot:{sourceHash:'same',boardId:'live-session'}}]) {
  assert.equal(retainMatchingModels(assembled,next),next);assert.equal(losesComponentModels(assembled,next),true);
 }
});
test('partial imports cannot silently drop a previously included component',()=>{
 assert.equal(losesComponentModels(assembled,{models:{glb:'updated',includedReferences:['U1']}}),true);
 assert.equal(losesComponentModels(assembled,{models:{glb:'updated',includedReferences:['U1','U2']}}),false);
});

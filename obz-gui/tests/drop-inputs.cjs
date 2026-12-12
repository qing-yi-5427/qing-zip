const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const app = fs.readFileSync(path.join(__dirname, '../frontend/app.js'), 'utf8');
const functions = app.slice(app.indexOf('function appendArchiveInputs('), app.indexOf('function refreshSources('));

function fixture(id) {
  const input = id && {id, value: 'C:\\original', isConnected: true};
  const calls = [];
  const context = {
    deepExtract:{acceptDrop:()=>false}, s: {active: null,page:'files',archive:'C:\\current.zip'}, overlay: {hidden: !id, querySelector: () => input},
    lines: () => input.value.split(/\r?\n/).map(p => p.trim()).filter(Boolean),
    refreshSources: () => calls.push('refresh'),
    enqueueArchives: paths => calls.push(paths),
    toast: () => calls.push('busy')
  };
  vm.runInNewContext(functions, context);
  return {input, calls, context};
}

test('native drops add files and directories to the open creation or update form', () => {
  for (const id of ['qa-inputs', 'qa-edit-inputs']) {
    const {input, calls, context} = fixture(id);
    context.acceptDroppedPaths(['C:\\original', 'D:\\Folder', 'D:\\文件 1.txt',
      'D:\\Folder', 'x\ninjected.txt', null],'sources');
    assert.equal(input.value, 'C:\\original\nD:\\Folder\nD:\\文件 1.txt');
    assert.deepEqual(calls, ['refresh']);
  }
});

test('dropping into the batch list retains its current inputs and view', () => {
  const {input,calls,context}=fixture('qa-batch-inputs');
  Object.assign(context,{s:{page:'batch'},$:(id)=>id===input.id&&input,
    updateBatchPage:()=>calls.push('batch')});
  context.overlay.hidden=true;
  context.acceptDroppedPaths(['C:\\original','C:\\next.zip','C:\\next.zip']);
  assert.equal(input.value,'C:\\original\nC:\\next.zip');
  assert.deepEqual(calls,['batch']);
});

test('other drops still open archives, busy forms and dismissed pickers keep their inputs', () => {
  const plain = fixture(null);
  const paths = ['C:\\one.zip', 'C:\\two.7z'];
  plain.context.acceptDroppedPaths(paths);
  assert.deepEqual(plain.calls, [paths]);
  const {input, calls, context} = fixture('qa-inputs');
  context.s.active = 123;
  context.acceptDroppedPaths(paths);
  input.isConnected = false;
  context.appendArchiveInputs(input, paths);
  assert.deepEqual(calls, ['busy']);
  assert.equal(input.value, 'C:\\original');
});

test('unrelated form controls do not add sources or change the output',()=>{
 const {input,calls,context}=fixture('qa-inputs');
 for(const zone of [undefined,'create','smart','archive'])context.acceptDroppedPaths(['D:\\other'],zone);
 assert.equal(input.value,'C:\\original');
 assert.ok(!calls.includes('refresh'));
});

test('native drop rechecks device pixels at release and switches from open to pack without inspecting',()=>{
 const listeners={},events=[],fields={};
 const context=fixture(null).context;
 const make=(id)=>({dataset:{qzDrop:id},closest:selector=>selector==='[inert]'?null:fields[id],
   classList:{add(c){events.push(['enter',id]);},remove(c){events.push(['leave',id]);}},
   querySelector:()=>null});
 fields.smart=make('smart');fields.create=make('create');
 const point=(x,y)=>x>=100&&y<100?fields.create:fields.smart;
 Object.assign(context,{
  s:{page:'files',archive:''},QingIntake:require('../frontend/intake.js'),
  document:{elementFromPoint:point,addEventListener(){}},filename:path.win32.basename,
  window:{devicePixelRatio:1.5,addEventListener(){},__TAURI__:{event:{listen:async(name,fn)=>{listeners[name]=fn;}}}},
  error:e=>{throw e;},archiveKey:String,tabBusy:()=>false,
  showCompressionFiles:paths=>events.push(['create',Array.from(paths)]),
  invoke:()=>assert.fail('explicit pack must not call format detection')
 });
 vm.runInNewContext(app.slice(app.indexOf('let nativeDropTarget='),app.indexOf('async function showProperties(')),context);
 const send=(event,x,y,paths)=>listeners['tauri://drag-'+event]({payload:{position:{x,y},paths}});
 const mixed=['C:\\folder','C:\\报价.zip','C:\\文档.txt'];
 send('enter',125,50,mixed);
 send('over',135,70);
 send('over',160,70);
 send('over',145,70);
 send('drop',160,70,mixed);
 assert.deepEqual(events,[['enter','smart'],['leave','smart'],['enter','create'],['leave','create'],
    ['enter','smart'],['leave','smart'],['create',mixed]]);
 for(const scale of [1,1.25,1.5,2]){
  context.window.devicePixelRatio=scale;
  assert.equal(context.dropTargetAt({x:scale*110,y:50}),fields.create);
  assert.equal(context.dropTargetAt({x:scale*90,y:50}),fields.smart);
 }
 send('enter',360,60,mixed);send('leave');
 assert.deepEqual(events.at(-1),['leave','create']);
});

test('same names require distinct projections; keep parent never selects a sibling',()=>{
 const {projection,suggestedAlias}=require('../frontend/intake.js');
 const paths=['C:/上海/photos','D:/北京/Photos','D:/keep.txt'];
 const aliases=new Map();
 assert.equal(projection(paths,aliases,false).conflicts.size,2);
 for(const p of paths.slice(0,2))aliases.set(p,suggestedAlias(p));
 assert.deepEqual(projection(paths,aliases,false).names,['上海/photos','北京/Photos','keep.txt']);
 assert.equal(projection(paths,aliases,false).conflicts.size,0);
 assert.equal(projection(paths,aliases,true).conflicts.size,0);
 aliases.set(paths[2],'上海');
 assert.equal(projection(paths,aliases,false).conflicts.size,2);
});

test('virtualized list selection persists when appending, scrolling and removing',()=>{
 const intake=require('../frontend/intake.js');
 const globals={document:{activeElement:null},module:{exports:{}}};
 vm.runInNewContext(fs.readFileSync(path.join(__dirname,'../frontend/intake.js'),'utf8'),globals);
 const host={clientHeight:160,scrollTop:0,contains:()=>false,querySelectorAll:()=>[]};
 const paths=Array.from({length:3000},(_,i)=>'C:/folder/file'+i),input={id:'qa-inputs'};
 const render=()=>globals.module.exports.updateRows(host,{input,paths,parents:paths,
  projection:intake.projection(paths,new Map(),false),icon:()=>'',esc:String,invoke:async()=>[],onSelection(){}});
 const state=render();
 assert.ok((host.innerHTML.match(/data-source-remove=/g)||[]).length<=16);
 state.manage=true;state.selected.add(paths[1]);
 paths.push('C:/other');render();
 assert.match(host.innerHTML,/data-source-index="1" checked/);
 state.show(3000);
 assert.match(host.innerHTML,/data-source-index="3000"/);
 state.show(1);
 assert.match(host.innerHTML,/data-source-index="1" checked/);
 paths.splice(1,1);render();
 assert.equal(state.selected.size,0);
});

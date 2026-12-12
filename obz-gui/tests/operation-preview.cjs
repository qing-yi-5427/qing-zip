const test = require('node:test');
const assert = require('node:assert/strict');
const {mount} = require('../frontend/operation-preview.js');

function fixture(kind) {
  const doc = {createElement(tag) { return {
    ownerDocument:doc, tag, isConnected:true, children:[], events:{},
    setAttribute() {}, append(...items){this.children.push(...items);},
    replaceChildren(){this.children=[];}, addEventListener(name,fn){this.events[name]=fn;},
    focus(){this.focused=true;}, closest(){return null;}
  }; }};
  const host=doc.createElement('section'), confirm=kind==='sync'?doc.createElement('input'):undefined;
  const state={dest:'a', result:null, calls:[]};
  const api=mount(host,{kind, confirm, bytes:n=>n+' B', date:value=>value,decision:()=>state.overwrite,
    request:()=>({dest:state.dest,options:{password:state.password}}),
    invoke:async(command,args)=>{state.calls.push([command,args.dest]);return state.result;}});
  return {state,api,confirm,host};
}

test('ordinary extraction lists both sides, detects a change on submit, and paginates', async()=>{
  const {state,api,host}=fixture('extract');
  const row={member:'资料/1.txt',archive_size:3,existing_size:8,archive_modified:'2020-01-01',
    existing_modified_ms:null,kind:'file',target:'C:/out/资料/1.txt'};
  state.result={conflicts:Array(51).fill(row),revision:'old'};
  assert.equal(await api.approval(),undefined);
  await api.refresh();
  const [button,status,list,more]=host.children;
  assert.equal(button.disabled,false);
  assert.match(status.textContent,/51/);
  assert.equal(list.children.length,50);
  assert.match(list.children[0].children[1].textContent,/包内 3 B.*已有 8 B/);
  more.events.click();
  assert.equal(list.children.length,51);
  assert.equal(more.hidden,true);
  state.result={conflicts:[],revision:'new'};
  await assert.rejects(api.approval(),/清单已更新/);
  assert.match(status.textContent,/没有同名/);
  assert.equal(await api.approval(),'new');
});

test('switching the destination discards a late result and sync requires explicit approval', async()=>{
  const {state,api,host,confirm}=fixture('sync');
  let resolve;
  state.result=new Promise(done=>{resolve=done;});
  const pending=api.refresh();
  state.dest='b';api.sync();
  resolve({removed:['wrong.txt'],revision:'old'});
  await pending;
  assert.equal(host.children[2].children.length,0);
  assert.equal(confirm.disabled,true);
  state.result={removed:['target/资料.txt'],revision:'current'};
  await assert.rejects(api.approval(true),/请查看清单/);
  assert.equal(host.children[2].children[0].textContent,'target/资料.txt');
  await assert.rejects(api.approval(true),/确认同步预览/);
  confirm.checked=true;
  assert.equal(await api.approval(true),'current');
  state.dest='elsewhere';api.sync();
  assert.equal(confirm.checked,false);
  assert.equal(confirm.disabled,true);
});

test('a pending extraction confirmation rejects repeat submits and a changed decision', async()=>{
  const {state,api}=fixture('extract');
  state.overwrite='overwrite';
  const unchanged={conflicts:[],revision:'old'};
  state.result=unchanged;
  await api.refresh();
  let finish;
  state.result=new Promise(resolve=>{finish=resolve;});
  const first=api.approval();
  await assert.rejects(api.approval(),/等待预览/);
  state.overwrite='skip';
  finish(unchanged);
  await assert.rejects(first,/解压选项已变化/);
});

test('one-shot replace asks to review real conflicts but never silently accepts a changed destination',async()=>{
 const {state,api}=fixture('extract');
 state.result={conflicts:[],revision:'clear'};
 assert.equal(await api.approval('replace'),'clear');
 api.invalidate();
 state.result={conflicts:[{member:'a',target:'C:/a',kind:'file'}],revision:'reviewed'};
 await assert.rejects(api.approval('replace'),/查看清单/);
 state.result={...state.result,revision:'changed'};
 await assert.rejects(api.approval('replace'),/清单已更新/);
 assert.equal(await api.approval('replace'),'changed');
});

test('first no-conflict approval refuses decision or password changes while checking',async()=>{
 for(const field of ['overwrite','password']){
  const {state,api}=fixture('extract');
  state.overwrite='overwrite, recycle';
  state.password='a';
  let finish;
  state.result=new Promise(resolve=>{finish=resolve;});
  const pending=api.approval('replace');
  state[field]=field==='password'?'b':'skip, retain';
  finish({conflicts:[],revision:'clear'});
  await assert.rejects(pending,/解压选项已变化/);
 }
});

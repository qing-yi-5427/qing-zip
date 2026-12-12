const test=require('node:test'), assert=require('node:assert/strict'), vm=require('node:vm');
const source=require('node:fs').readFileSync(require('node:path').join(__dirname,'../frontend/app.js'),'utf8');
const {prepare}=require('../frontend/large-search.js');
const context={};
vm.runInNewContext(source.slice(source.indexOf('const folderViews ='),source.indexOf('function visibleEntries()')),context);
const entries=Array.from({length:25998},(_,i)=>({name:(i%9)+'/IMG-'+(25998-i)+'.txt',size:i%13}));
const compare=(a,b)=>Number(b.is_dir)-Number(a.is_dir)||a.size-b.size;
const options={entries,append:context.appendFlatChildren,folder:'',current:()=>true,compare};
test('large searches keep stable sort order and projected names across search scopes',async()=>{
 const first=await prepare({...options,query:'img-2'});
 const expected=Array.from(context.flatChildren(entries,'')).filter(e=>e.name.toLowerCase().includes('img-2')).sort(compare);
 assert.deepEqual(first.rows.map(e=>e.name),expected.map(e=>e.name));
 assert.ok(first.rows.every((e,i)=>first.positions.get(e.name)===i));
 const again=await prepare({...options,prior:first.projection,query:'0/img-'});
 assert.ok(again.rows.length>1000&&again.rows.every(e=>e.name.startsWith('0/')));
 const flat=await prepare({...options,prior:first.projection});
 assert.equal(flat.rows.length,entries.length+9);
});
test('stale queries do not publish after a yield',async()=>{
 let active=true;
 const result=await prepare({...options,current:()=>active,yieldTask:async()=>{active=false;}});
 assert.equal(result,undefined);
});

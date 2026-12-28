const test=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs');
const vm=require('node:vm');
const app=fs.readFileSync(require('node:path').join(__dirname,'../frontend/app.js'),'utf8');
const runner=app.slice(app.indexOf('async function run('),app.indexOf('let nextCompressionJob='))
 +app.slice(app.indexOf('async function finishExtraction('),app.indexOf('async function runSecondaryListing('));
const tick=()=>new Promise(resolve=>setImmediate(resolve));

function fixture(){
 const settled=new Map(),cancelled=[],forgotten=[],windows=[];
 const s={jobs:[],active:null,archive:'one.zip'};
 let id=0;
 const state=vm.createContext({
  s,performance,$:()=>null,archiveKey:path=>path.toUpperCase(),
  updateToolbar(){},renderInlineTask(){},renderHistoryJob(){},schedulePendingQueue(){},close(){},
  setTimeout:()=>1,clearTimeout(){},deepCanContinue:()=>false,
  updateJobProgress:(job,v)=>Object.assign(job,{status:v.status,error:v.error}),
  passwordBook:{automaticSavingEnabled:()=>false},
  async invoke(command,params){
   if(command==='start_operation')return ++id;
   if(command==='wait_operation')return new Promise(resolve=>settled.set(params.id,resolve));
   if(command==='cancel_operation'){cancelled.push(params.id);return;}
   if(command==='forget_operation'){forgotten.push(params.id);return;}
   if(command==='window_action'){windows.push(params.action);return;}
   throw Error(command);
  }
 });
 vm.runInContext(runner,state);
 const start=(path,options={})=>state.run({operation:'extract',path,dest:'output',smart:true},'智能解压',{tabExtraction:true,...options});
 const end=(id,status='complete')=>settled.get(id)({status,result:{files:2,destination:'folder-'+id},error:status==='cancelled'?'cancelled':null});
 return {state,s,cancelled,forgotten,windows,start,end};
}

test('both finish orders preserve the other task, reject conflicting actions and release both slots',async()=>{
 for(const first of [1,2]){
  const f=fixture(),{s,state}=f;
  const one=f.start('one.zip');
  await assert.rejects(f.start('two.zip'),/等待/);
  await tick();
  await assert.rejects(f.start('ONE.zip'),/正在解压/);
  const two=f.start('two.zip');
  await tick();
  await assert.rejects(f.start('three.zip'),/两个压缩包/);
  await assert.rejects(state.run({operation:'delete'},'删除'),/已有任务/);
  assert.equal(s.tabExtractions.length,2);
  f.end(first);
  const result=await [one,two][first-1];
  assert.equal(s.active,3-first);
  assert.equal(s.inlineTask,3-first);
  assert.equal(s.backgroundExtraction,true);
  await state.finishExtraction('archive','dest',result,{closeAfter:true});
  assert.deepEqual(f.windows,[]);
  f.end(3-first);
  await Promise.all([one,two]);
  assert.deepEqual(s.jobs.map(job=>job.outputPath),['folder-1','folder-2']);
  assert.equal(s.active,null);
  assert.equal(s.backgroundExtraction,false);
  assert.deepEqual(f.forgotten,[first,3-first]);
 }
});

test('cancelling the first task once does not stop its sibling, a batch or the shell queue',async()=>{
 const f=fixture();
 const one=f.start('one.zip');
 await tick();
 const two=f.start('two.zip');
 await tick();
 await f.state.cancelTask(1);
 await f.state.cancelTask(1);
 assert.deepEqual(f.cancelled,[1]);
 assert.equal(f.s.batchStop,undefined);
 assert.ok(!f.s.jobs[1].cancelRequested);
 f.end(1,'cancelled');
 await assert.rejects(one,/cancelled/);
 assert.equal(f.s.active,2);
 f.end(2);
 assert.equal((await two).destination,'folder-2');
});

test('a denied or pending start does not lose a running extraction or leave a phantom task',async()=>{
 const f=fixture(),one=f.start('one.zip');
 await tick();
 await assert.rejects(f.start('two.zip',{startJob:async()=>{throw Error('重叠');}}),/重叠/);
 assert.equal(f.s.active,1);
 assert.equal(f.s.jobs.length,1);
 let proceed;
 const next=f.start('three.zip',{startJob:()=>new Promise(resolve=>proceed=resolve)});
 f.end(1);
 await one;
 assert.equal(f.s.active,'starting');
 await assert.rejects(f.start('four.zip'),/等待/);
 proceed(3);
 await tick();
 f.end(3);
 await next;
 assert.equal(f.s.tabExtractions.length,0);
 assert.equal(f.s.active,null);
});

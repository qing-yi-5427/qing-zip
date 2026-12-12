const test=require('node:test'),assert=require('node:assert/strict'),fs=require('node:fs'),vm=require('node:vm');
const QingProgress=require('../frontend/progress.js');
const src=fs.readFileSync(require.resolve('../frontend/app.js'),'utf8');
test('cancellation keeps completed counts but stops presenting speed and ETA',()=>{
 const context={QingProgress,performance:{now:()=>1100},size:n=>`${n} B`,esc:String,btn:()=>'',s:{},deepExtract:{jobActions:()=>''},compressionDrafts:new Map()};
 vm.createContext(context);
 vm.runInContext(src.slice(src.indexOf('const ordinaryRetries='),src.indexOf('function jobs()')),context);
 const job={id:1,label:'解压',status:'running',cancelRequested:true,startedAt:0,phase:'extracting',work:{items_done:2,items_total:10,bytes_done:200,bytes_total:1000},rate:{bps:100,time:1000}};
 const rendered=context.jobCard(job);
 assert.match(rendered,/2 \/ 10 个文件/);
 assert.doesNotMatch(rendered,/\/秒|本阶段约/);
 assert.match(rendered,/正在取消/);
 job.cancelRequested=false;
 const active=context.jobCard(job);
 assert.match(active,/100 B\/秒/);
 assert.match(active,/本阶段约 8 秒/);
});
test('byte-only engine progress does not invent a zero-file total',()=>{
 const context={QingProgress,performance:{now:()=>1000},size:n=>`${n} B`};
 vm.createContext(context);
 vm.runInContext(src.slice(src.indexOf('function jobMeasurements('),src.indexOf('function elapsedTime(')),context);
 const text=context.jobMeasurements({status:'running',work:{items_done:0,items_total:0,bytes_done:40,bytes_total:100}});
 assert.equal(text,'40 B / 100 B');
});
test('compressed TAR decoding exposes its actual phase in the task card',()=>{
 const context={QingProgress,performance:{now:()=>1000},size:n=>`${n} B`,esc:String,btn:()=>'',s:{},deepExtract:{jobActions:()=>''},compressionDrafts:new Map()};
 vm.createContext(context);
 vm.runInContext(src.slice(src.indexOf('const ordinaryRetries='),src.indexOf('function jobs()')),context);
 const rendered=context.jobCard({id:1,label:'解压',status:'running',startedAt:0,phase:'decompressing',message:'Reading compressed TAR stream'});
 assert.match(rendered,/解压压缩流/);
 assert.doesNotMatch(rendered,/Reading compressed TAR stream/);
});
test('progress replacement restores logical action, falls back on completion, never steals outside focus',()=>{
 let focused=null;const cancel={dataset:{action:'canceljob'},focus(){focused='cancel'}},output={dataset:{action:'reveal-output'},focus(){focused='output'}},close={dataset:{action:'close'},focus(){focused='close'}};
 let controls=[cancel],inside=true;const content={contains:()=>inside,querySelectorAll:()=>controls,querySelector:selector=>selector.includes('reveal-output')?controls.find(b=>b===output):null};
 const context={document:{activeElement:cancel},$:()=>content,overlay:{querySelector:()=>close},s:{active:1}};vm.createContext(context);vm.runInContext(src.slice(src.indexOf('function replaceSiblings('),src.indexOf('function renderProgress(')),context);
 context.refreshJobContent('running');assert.equal(focused,'cancel');controls=[output];context.refreshJobContent('done');assert.equal(focused,'output');controls=[];context.s.active=null;context.refreshJobContent('failed');assert.equal(focused,'close');focused=null;inside=false;context.refreshJobContent('running');assert.equal(focused,null);
});
test('background progress stays visible while collapsed, reflects unknown work, and retires progress on confirmed completion',()=>{
 const elements=new Map();
 const get=id=>{
  if(!elements.has(id))elements.set(id,{dataset:{},style:{setProperty(){},removeProperty(){}},hasAttribute(name){return name in this;},toggleAttribute(name,enabled){if(enabled)this[name]='';else delete this[name];},getAttribute(name){return this[name]??null;},setAttribute(name,value){this[name]=value;},removeAttribute(name){delete this[name];}});
  return elements.get(id);
 };
 const job={id:1,label:'解压到此处',status:'running',startedAt:0,percent:null,inlineDetails:false};
 const s={active:1,jobs:[job],inlineTask:1,inlineExpanded:false};
 const context={s,QingProgress,$:get,document:{activeElement:null},shellQueuePaused:false,filename:path=>path,performance:{now:()=>1000}};
 vm.createContext(context);
 vm.runInContext(src.slice(src.indexOf('const phaseLabels='),src.indexOf('function updateJobProgress(')),context);
 vm.runInContext(src.slice(src.indexOf('function elapsedTime('),src.indexOf('function compressionStageLabel(')),context);
 vm.runInContext(src.slice(src.indexOf('function renderInlineTask('),src.indexOf('function taskDetailSelection(')),context);
 const compact=get('oa-task-compact-progress'),expanded=get('oa-task-progress');
 context.renderInlineTask();
 assert.equal(compact.hidden,false);
 assert.equal(compact.getAttribute('aria-valuenow'),null);
 assert.equal(expanded.hidden,true);
 job.percent=38;
 context.renderInlineTask();
 assert.equal(compact.getAttribute('aria-valuenow'),'38');
 s.inlineExpanded=true;
 context.renderInlineTask();
 assert.equal(compact.hidden,true);
 assert.equal(expanded.hidden,false);
 assert.equal(expanded.getAttribute('aria-valuenow'),'38');
 job.cancelRequested=true;
 context.renderInlineTask();
 assert.equal(expanded.getAttribute('aria-valuenow'),null);
 job.status='cancelled';
 context.renderInlineTask();
 assert.equal(compact.hidden,true);
 assert.equal(expanded.hidden,true);
 job.status='complete';
 job.cancelRequested=false;
 context.renderInlineTask();
 assert.equal(expanded.hidden,true);
 assert.equal(compact.hidden,true);
 assert.equal(expanded.getAttribute('aria-valuenow'),null);
 assert.equal(get('oa-task-phase').textContent,'已完成');
 assert.equal(get('oa-task-metric').textContent,'');
 job.partial=true;
 context.renderInlineTask();
 assert.equal(expanded.hidden,true);
 assert.equal(expanded.getAttribute('aria-valuenow'),null);
});

test('measured progress uses genuine stage totals and does not invent deep totals',()=>{
 assert.equal(QingProgress.sample({phase:'decoding',percent:90,work:{bytes_done:14,bytes_total:40}}).value,35);
 const high=QingProgress.sample({phase:'testing',percent:92});
 assert.equal(QingProgress.sample({phase:'testing',percent:88},high).value,92);
 assert.equal(QingProgress.sample({phase:'testing',percent:100},high).value,99);
 assert.equal(QingProgress.sample({phase:'publishing-files',work:{items_done:1,items_total:4}},high).value,25);
 assert.equal(QingProgress.sample({phase:'listing',message:'Identifying archive directory',percent:99}).value,null);
 assert.equal(QingProgress.sample({phase:'listing',message:'Reading archive entries',percent:99}).value,99);
 assert.equal(QingProgress.sample({phase:'deep-inspect',deep:{depth:3}},high).value,null);
 assert.equal(QingProgress.value({status:'complete',deep:{finished:false}}),null);
 assert.equal(QingProgress.value({status:'complete',deep:{finished:true}}),100);
});

test('matching per-operation measurements advance the total and survive unmeasured finalization',()=>{
 const job={status:'running',phase:'compressing',percent:62};
 assert.equal(QingProgress.value(job),62);
 job.archives=[{}];
 job.stage='create';
 job.overall={done:0,total:2};
 QingProgress.observeOperation(job);
 assert.equal(QingProgress.value(job),31);
 job.phase='publishing';
 job.percent=null;
 QingProgress.observeOperation(job);
 assert.equal(QingProgress.value(job),31);
 assert.equal(QingProgress.activity(job),true);
 job.overall.done=1;
 job.overall.active=0;
 job.stage='verify';
 job.phase='testing';
 job.percent=60;
 QingProgress.observeOperation(job);
 assert.equal(QingProgress.value(job),80);
 assert.equal(QingProgress.activity(job),false);
 job.phase='complete';
 job.percent=null;
 QingProgress.observeOperation(job);
 assert.equal(QingProgress.value(job),80);
 job.overall.done=2;
 job.status='complete';
 assert.equal(QingProgress.value(job),100);
});

test('automatic expansion leaves a pressed task toggle in place and respects the eventual click',()=>{
 const start=src.indexOf('const expandWhenIdle=');
 const end=src.indexOf('}else if(!silent)',start);
 assert.ok(start>=0&&end>start);
 for(const outcome of ['click','cancel','finished']){
  const state={active:1,inlineToggled:false,inlineExpanded:false};
  let pressed=true,pending,rendered=0;
  const context={s:state,id:1,$:()=>({matches:selector=>selector===':active'&&pressed}),
   renderInlineTask:()=>rendered++,setTimeout:(fn,ms)=>{pending={fn,ms};return 1;}};
  vm.runInNewContext('let autoExpand;'+src.slice(start,end),context);
  assert.equal(pending.ms,300);
  pending.fn();
  assert.equal(state.inlineExpanded,false);
  assert.equal(pending.ms,100);
  pressed=false;
  if(outcome==='click')state.inlineToggled=true;
  if(outcome==='finished')state.active=null;
  pending.fn();
  assert.equal(rendered,outcome==='cancel'?1:0);
  assert.equal(state.inlineExpanded,outcome==='cancel');
 }
});

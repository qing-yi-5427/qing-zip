// Pure queue model tests. These do not claim Explorer or desktop GUI clicks.
const assert=require('node:assert/strict'),fs=require('node:fs'),vm=require('node:vm'),test=require('node:test');
const source=fs.readFileSync(require('node:path').join(__dirname,'../frontend/app.js'),'utf8');
const names=['archiveKey','archivePasswordError','pumpArchiveQueue'];
const functions=names.map(name=>source.split('\n').find(line=>line.startsWith(`function ${name}(`)||line.startsWith(`async function ${name}(`))).join('\n');
assert.equal(functions.split('\n').length,names.length);
const drain=source.slice(source.indexOf('async function drainNativeArchives('),source.indexOf('let pendingNestedOpen='));
assert.ok(drain.includes('take_pending_compression_files'));
const shell=drain+source.slice(source.indexOf('function shellQueueStatus('),source.indexOf('function showCompressionFiles('));
const finish=source.slice(source.indexOf('async function finishExtraction('),source.indexOf('async function runSecondaryListing('));
const errorText=source.slice(source.indexOf('function archiveDirectoryError('),source.indexOf('function archiveOpenMessage('))+source.slice(source.indexOf('function taskError('),source.indexOf('function showPreservationNotice('));
function fixture(options={}){
 const timers=[],calls=[],errors=[],elements={},native={extractions:[],folders:[],files:[],archives:[]};
 const context={
  setTimeout:callback=>{timers.push(callback);return timers.length;},
  s:{archive:'',password:'',codepage:null,overwrite:'error',recycleAfter:false,openAfter:false,closeAfter:false,jobs:[],recent:[],view:'jobs',...options},
  pendingShellExtractions:[],pendingFolders:[],pendingFileGroups:[],pendingArchivePaths:[],archiveTabs:[],
  shellQueueRunning:false,shellQueuePaused:false,shellQueueInterrupted:false,shellActiveRequest:null,shellPasswordRequest:null,openQueueRunning:false,drainingNativeQueue:false,nativeDrainAgain:false,
  overlay:{hidden:true,dataset:{}},filename:p=>p.split(/[\\/]/).at(-1),
  esc:x=>String(x),btn:(label,action)=>`<button data-action="${action}">${label}</button>`,
  renderProgress:()=>{},renderHistoryJob:()=>{},render:()=>{},renderArchiveTabs:()=>{},toast:x=>calls.push(['toast',x]),error:e=>errors.push(String(e)),
  localStorage:{setItem:(key,value)=>calls.push(['storage',key,value])},discardArchiveTab:(path)=>calls.push(['discard',path]),
  tabBusy:()=>!!context.s.active,compress:()=>calls.push(['compress']),refreshSources:()=>{if(elements['qa-inputs'])elements['qa-save'].value=context.suggestedCompressionPath(elements['qa-inputs'].value.split('\n').filter(Boolean),'zip',false);},$:id=>elements[id]||null,
  dialog:(title,body,footer)=>{calls.push(['dialog',title,body,footer]);context.overlay.hidden=false;elements['qa-shell-password']={value:''};},
  close:()=>{context.overlay.hidden=true;delete elements['qa-shell-password'];},
  openArchive:async path=>calls.push(['open',path]),openDialog:()=>{},
  invoke:async(command,args)=>{calls.push([command,args]);switch(command){case'take_pending_shell_extractions':return native.extractions.splice(0);case'take_pending_compression_files':return native.files.splice(0);case'take_pending_folders':return native.folders.splice(0);case'take_pending_archives':return native.archives.splice(0);default:return null;}},
  run:async(request,label,settings={})=>{calls.push(['run',JSON.parse(JSON.stringify(request)),settings]);context.s.jobs.push({summary:'done'});return {destination:request.dest,recycled:settings.recycleAfter};},
 };
 context.enqueueArchives=paths=>context.pendingArchivePaths.push(...paths);
 const compression=source.slice(source.indexOf('function showCompressionFiles('),source.indexOf('async function pumpArchiveQueue('));
 const naming=source.slice(source.indexOf('const compressionExtensions='),source.indexOf('function sourceFields('));
 vm.createContext(context);vm.runInContext(errorText+'\n'+naming+'\n'+compression+'\n'+finish+shell+functions,context);
 const actions=source.slice(source.indexOf("case'shell-continue':"),source.indexOf("case'clear-recent':"));
 vm.runInContext(source.slice(source.indexOf('async function cancelTask('),source.indexOf('let nextCompressionJob=')),context);
 assert.ok(actions,'real queue action handlers must be present');
 vm.runInContext(`async function queueAction(action){switch(action){${actions}}}`,context);
 return {context,calls,errors,elements,native,timers,queue:(path,smart=true)=>context.enqueueShellExtractions([{path,dest:'C:\\archives',smart}])};
}
test('Explorer file selections are grouped in one compression dialog, including deferred selections',async()=>{
 const f=fixture();
 f.context.compress=(_profile,paths)=>{
  f.context.overlay.hidden=false;
  f.elements['qa-inputs']={value:paths.join('\n')};
  f.elements['qa-save']={value:f.context.suggestedCompressionPath(paths,'zip',false)};
 };
 const first=['C:\\sample\\one.txt','C:\\sample\\子 项.txt'];
 const second=['D:\\single.bin'];
 f.native.files.push({Ok:first},{Err:'selection invalid'},{Ok:second});
 await f.context.drainNativeArchives();
 await f.context.pumpArchiveQueue();
 assert.equal(f.elements['qa-inputs'].value,first.join('\n'));
 assert.equal(f.elements['qa-save'].value,'C:\\sample\\sample.zip');
 await f.context.pumpArchiveQueue();
 assert.equal(f.elements['qa-inputs'].value,first.join('\n'));
 f.context.overlay.hidden=true;
 await f.context.pumpArchiveQueue();
 assert.equal(f.elements['qa-inputs'].value,second[0]);
 assert.equal(f.elements['qa-save'].value,'D:\\single.bin.zip');
 assert.ok(f.calls.some(([op,label])=>op==='toast'&&label==='selection invalid'));
});
test('smart and here keep original archives despite legacy recycle settings',async()=>{
 const f=fixture({overwrite:'rename',recycleAfter:true,openAfter:true,closeAfter:true});
 f.queue('C:\\archives\\one.zip',true);f.queue('C:\\archives\\two.7z',false);
 await f.context.pumpShellExtractions();
 const runs=f.calls.filter(c=>c[0]==='run');
 assert.deepEqual(runs.map(c=>c[1].smart),[true,false]);
 for(const [,request,settings] of runs){assert.equal(request.options.overwrite,'rename');assert.deepEqual(request.options.selected,[]);assert.equal(settings.recycleAfter,undefined);}
 assert.equal(f.calls.filter(c=>c[0]==='reveal_path').length,2);
 assert.equal(f.calls.filter(c=>c[0]==='discard').length,0);
 assert.equal(f.calls.filter(c=>c[0]==='window_action').length,1);
 assert.equal(f.calls.at(-1)[0],'window_action');
});
test('one-click continues the native deep session on a password miss and never relaunches it',async()=>{
 const f=fixture({closeAfter:true,keepInitial:false});
 const request={path:'C:\\archives\\one.zip',dest:'C:\\archives',smart:true,quick:true};
 const report={deep_session:13,finished:false,pending:[{reason:'需要密码'}]};
 const actions=[];
 f.context.deepExtract={
  quick:async item=>{actions.push(['quick',item.keep_initial]);return {result:report,options:{closeAfter:false}};},
  finish:async result=>actions.push(['finish',result.deep_session]),
  manage:id=>{actions.push(['manage',id]);f.context.overlay.hidden=false;},
 };
 f.context.enqueueShellExtractions([request,{...request,keep_initial:true}]);
 f.queue(request.path);
 assert.equal(f.context.pendingShellExtractions.length,2);
 await f.context.pumpShellExtractions();
 assert.deepEqual(actions,[['quick',true],['finish',13],['manage',13]]);
 assert.equal(f.context.pendingShellExtractions.length,1);
 assert.equal(f.context.pendingShellExtractions[0].quick,false);
 assert.equal(f.calls.filter(([name])=>name==='window_action').length,0);
 f.context.close();
 await f.context.pumpShellExtractions();
 assert.equal(f.context.pendingShellExtractions.length,0);
 assert.equal(f.calls.filter(([name])=>name==='window_action').length,0);
});
test('a cancelled one-click session pauses queued items and preserves a keep request',async()=>{
 const f=fixture({closeAfter:true,keepInitial:true});
 const request={path:'C:\\archives\\one.zip',dest:'C:\\archives',smart:true,quick:true,keep_initial:false};
 f.context.deepExtract={
  quick:async item=>{
   assert.equal(item.keep_initial,true);
   return {result:{deep_session:22,finished:false,cancelled:true,pending:[{reason:'需要密码'}]}};
  },
  finish:async()=>{},
  manage:()=>assert.fail('a cancelled session should not reopen'),
 };
 f.context.enqueueShellExtractions([request]);
 f.context.s.keepInitial=false;
 f.queue('C:\\archives\\two.zip');
 await f.context.pumpShellExtractions();
 assert.equal(f.context.shellQueuePaused,true);
 assert.equal(f.context.pendingShellExtractions.length,1);
 assert.equal(f.calls.filter(([name])=>['run','window_action'].includes(name)).length,0);
 await f.context.queueAction('shell-continue');
 assert.equal(f.context.pendingShellExtractions.length,0);
 assert.equal(f.calls.filter(([name])=>name==='window_action').length,0);
});
test('smart shell extraction opens the retained top-level directory',async()=>{
 const f=fixture({openAfter:true});
 const native=f.context.run;
 f.context.run=async (...args)=>({...await native(...args),output_directory:'C:\\archives\\Bundle'});
 f.queue('C:\\archives\\bundle.zip',true);
 await f.context.pumpShellExtractions();
 assert.equal(f.calls.find(([command])=>command==='reveal_path')[1].path,'C:\\archives\\Bundle');
});
test('the first completed job progress dialog permits the next extraction but never a user confirmation',async()=>{
 for(const modal of ['jobs','close-confirm']){
  const f=fixture();
  const run=f.context.run;
  f.context.run=async(...args)=>{
   const result=await run(...args);
   f.context.overlay.hidden=false;
   f.context.overlay.dataset.page=modal;
   return result;
  };
  f.queue('C:\\archives\\one.zip');f.queue('C:\\archives\\two.zip');
  await f.context.pumpShellExtractions();
  assert.equal(f.calls.filter(c=>c[0]==='run').length,modal==='jobs'?2:1);
  assert.equal(f.context.pendingShellExtractions.length,modal==='jobs'?0:1);
 }
});
test('skip and unverified or split formats preserve source despite saved recycle preference',async()=>{
 for(const [path,overwrite] of [['a.zip','skip'],['a.rar','error'],['a.7z.001','rename']]){
  const f=fixture({recycleAfter:true,overwrite});f.queue('C:\\archives\\'+path);await f.context.pumpShellExtractions();
  assert.equal(f.calls.find(c=>c[0]==='run')[2].recycleAfter,undefined);
  assert.equal(f.calls.some(c=>c[0]==='discard'),false);
 }
});
test('failure pauses remaining queue and never runs completion actions',async()=>{
 const f=fixture({openAfter:true,closeAfter:true});f.queue('C:\\archives\\first.zip');f.queue('C:\\archives\\next.zip');
 f.context.run=async()=>{throw Error('existing destination file');};
 await f.context.pumpShellExtractions();
 assert.equal(f.context.pendingShellExtractions.length,2);assert.equal(f.context.shellQueuePaused,true);
 assert.equal(f.context.pendingShellExtractions[0].path,'C:\\archives\\first.zip');assert.equal(f.context.pendingShellExtractions[0].state,'failed');
 assert.equal(f.calls.some(c=>['reveal_path','window_action'].includes(c[0])),false);
 assert.match(f.errors[0],/existing destination/);assert.match(f.context.shellQueueStatus(),/shell-continue/);
 assert.equal(f.context.pendingShellExtractions[0].error,'existing destination file');
});
test('cancellation stops the batch and leaves next request pending',async()=>{
 const f=fixture({closeAfter:true});f.queue('C:\\archives\\first.zip');f.queue('C:\\archives\\next.zip');
 f.context.run=async()=>{f.context.shellQueuePaused=true;f.context.shellQueueInterrupted=true;throw Error('operation cancelled');};
 await f.context.pumpShellExtractions();
 assert.equal(f.context.pendingShellExtractions.length,2);assert.equal(f.calls.some(c=>c[0]==='window_action'),false);
});
test('only the matching archive supplies password and codepage',async()=>{
 const f=fixture({archive:'C:\\archives\\current.zip',password:'current-secret',codepage:936});
 f.context.archiveTabs.push({archive:'C:\\archives\\saved.zip',password:'saved-secret',codepage:932});
 for(const path of ['current.zip','saved.zip','unknown.zip'])f.queue('C:\\archives\\'+path);
 await f.context.pumpShellExtractions();
 assert.deepEqual(f.calls.filter(c=>c[0]==='run').map(c=>c[1].options.password),['current-secret','saved-secret',null]);
 assert.deepEqual(f.calls.filter(c=>c[0]==='run').map(c=>c[1].options.codepage),[936,932,null]);
});
test('pending native opens or compression requests prevent automatic window close',async()=>{
 for(const field of ['folders','archives','extractions']){
  const f=fixture({closeAfter:true});f.queue('C:\\archives\\one.zip');
  f.native[field].push(field==='extractions'?{path:'C:\\archives\\two.zip',dest:'C:\\archives',smart:false}:'C:\\later');
  await f.context.pumpShellExtractions();assert.equal(f.calls.some(c=>c[0]==='window_action'),false);
 }
});
test('canonical duplicate requests collapse while distinct case and extraction modes survive',()=>{
 const f=fixture();
 f.queue('C:\\archives\\one.zip');f.queue('c:/archives/one.zip');
 f.queue('C:\\archives\\ONE.zip');f.queue('C:\\archives\\one.zip',false);
 assert.equal(f.context.pendingShellExtractions.length,3);
});
test('skipping a failed queue item runs only remaining requests and keeps the window open',async()=>{
 const f=fixture({closeAfter:true});f.queue('C:\\archives\\one.zip');f.queue('C:\\archives\\two.zip');
 const first=f.context.pendingShellExtractions[0],run=f.context.run;
 first.password='manual-secret';
 f.context.run=async()=>{throw Error('existing destination file');};
 await f.context.pumpShellExtractions();
 assert.match(f.context.shellQueueStatus(),/跳过并继续/);
 f.context.run=run;await f.context.queueAction('shell-skip');
 assert.equal('password' in first,false);
 assert.equal(f.context.pendingShellExtractions.length,0);
 assert.deepEqual(f.calls.filter(c=>c[0]==='run').map(c=>c[1].path),['C:\\archives\\two.zip']);
 assert.equal(f.calls.some(c=>c[0]==='window_action'),false);
});
test('retry after a skip does not hide the earlier failure by closing the window',async()=>{
 const f=fixture({closeAfter:true});
 f.queue('C:\\archives\\first.zip');f.queue('C:\\archives\\second.zip');
 const run=f.context.run;
 f.context.run=async()=>{throw Error('destination unavailable');};
 await f.context.pumpShellExtractions();
 await f.context.queueAction('shell-skip');
 assert.equal(f.context.pendingShellExtractions[0].path,'C:\\archives\\second.zip');
 assert.equal(f.context.shellQueuePaused,true);
 f.context.run=run;
 await f.context.queueAction('shell-continue');
 assert.equal(f.context.pendingShellExtractions.length,0);
 assert.equal(f.calls.some(c=>c[0]==='window_action'),false);
});
test('an unrelated active task or open dialog blocks queue execution',async()=>{
 const f=fixture();f.queue('C:\\archives\\one.zip');f.context.s.active='123';await f.context.pumpShellExtractions();
 f.context.s.active=null;f.context.overlay.hidden=false;await f.context.pumpShellExtractions();
 assert.equal(f.calls.some(c=>c[0]==='run'),false);assert.equal(f.context.pendingShellExtractions.length,1);
});
test('last failed item remains available for explicit generic retry',async()=>{
 const f=fixture({closeAfter:true,openAfter:true});f.queue('C:\\archives\\one.zip');
 const good=f.context.run;f.context.run=async()=>{throw Error('temporary destination error');};
 await f.context.pumpShellExtractions();const item=f.context.pendingShellExtractions[0];
 assert.equal(item.state,'failed');assert.doesNotMatch(f.context.shellQueueStatus(),/shell-password/);
 assert.equal(f.calls.some(c=>c[0]==='dialog'),false,'no error-message guessing or automatic password dialog');
 f.context.run=good;await f.context.queueAction('shell-continue');
 assert.equal(f.context.pendingShellExtractions.length,0);assert.equal(item.state,'complete');
 assert.equal(f.calls.filter(c=>c[0]==='window_action').length,1);
});
test('explicit password retry is bound to the failed archive and cleared on success',async()=>{
 const f=fixture({archive:'C:\\archives\\unrelated.zip',password:'unrelated-secret',recycleAfter:true});
 f.queue('C:\\archives\\protected.zip');f.queue('C:\\archives\\other.zip');
 const item=f.context.pendingShellExtractions[0],good=f.context.run;let first=true;
 f.context.run=async(...args)=>{if(first){first=false;throw Error('password required');}return good(...args);};
 await f.context.pumpShellExtractions();await f.context.queueAction('shell-password');
 const input=f.elements['qa-shell-password'];input.value='only-this-archive-secret';
 assert.equal(f.calls.filter(c=>c[0]==='dialog').length,1);
 await f.context.queueAction('shell-password-submit');
 const runs=f.calls.filter(c=>c[0]==='run');
 assert.deepEqual(runs.map(c=>c[1].path),['C:\\archives\\protected.zip','C:\\archives\\other.zip']);
 assert.deepEqual(runs.map(c=>c[1].options.password),['only-this-archive-secret',null]);
 assert.equal(input.value,'');assert.equal('password' in item,false);assert.equal(f.context.shellPasswordRequest,null);
 assert.equal(f.calls.filter(c=>['storage','dialog','toast'].includes(c[0])).some(c=>JSON.stringify(c).includes('only-this-archive-secret')),false);
 assert.equal(f.context.s.password,'unrelated-secret');
});
test('explicit retry overrides only the matching tab password',async()=>{
 const f=fixture({archive:'C:\\archives\\one.zip',password:'old-tab-secret'});f.queue('C:\\archives\\one.zip');
 const good=f.context.run;f.context.run=async()=>{throw Error('wrong password');};await f.context.pumpShellExtractions();
 f.context.showShellPassword();f.elements['qa-shell-password'].value='corrected-secret';f.context.run=good;
 await f.context.retryShellExtraction(true);
 assert.equal(f.calls.find(c=>c[0]==='run')[1].options.password,'corrected-secret');
 assert.equal(f.context.s.password,'old-tab-secret','queue secret must not silently enter tab storage');
});
test('wrong password retry stays paused and clear removes secret references',async()=>{
 const f=fixture({closeAfter:true,openAfter:true,recycleAfter:true});f.queue('C:\\archives\\one.zip');
 f.context.run=async()=>{throw Error('wrong password');};await f.context.pumpShellExtractions();
 f.context.showShellPassword();f.elements['qa-shell-password'].value='temporary-password';
 await f.context.retryShellExtraction(true);const item=f.context.pendingShellExtractions[0];
 assert.equal('password' in item,false);assert.equal(item.state,'failed');assert.equal(f.context.shellQueuePaused,true);
 assert.equal(f.context.shellQueueStatus().includes('temporary-password'),false);
 f.context.showShellPassword();const field=f.elements['qa-shell-password'];field.value='not-submitted';
 await f.context.queueAction('shell-clear');
 assert.equal('password' in item,false);assert.equal(field.value,'');assert.equal(f.context.shellPasswordRequest,null);
 assert.equal(f.context.pendingShellExtractions.length,0);assert.equal(f.context.overlay.hidden,true);
 assert.equal(f.calls.some(c=>['discard','reveal_path','window_action'].includes(c[0])),false);
});
test('cancel action retains cancelled request and suppresses all completion side effects',async()=>{
 const f=fixture({recycleAfter:true,closeAfter:true,openAfter:true});f.queue('C:\\archives\\one.zip');f.queue('C:\\archives\\two.zip');
 let reject;const gate=new Promise((_,no)=>{reject=no;});
 f.context.renderInlineTask=()=>{};
 f.context.run=async()=>{f.context.s.active=7;f.context.s.jobs.push({id:7,status:'running'});try{await gate;}finally{f.context.s.active=null;}};
 const pumping=f.context.pumpShellExtractions();await Promise.resolve();await f.context.queueAction('canceljob');
 reject(Error('operation cancelled'));await pumping;
 assert.equal(f.context.pendingShellExtractions.length,2);assert.equal(f.context.pendingShellExtractions[0].state,'cancelled');
 assert.equal(f.context.shellQueuePaused,true);assert.equal(f.calls.filter(c=>c[0]==='cancel_operation').length,1);
 assert.equal(f.calls.some(c=>['discard','reveal_path','window_action'].includes(c[0])),false);
});
test('clearing waiting items wipes their passwords and keeps only the current task',async()=>{
 const f=fixture({closeAfter:true});f.queue('C:\\archives\\one.zip');f.queue('C:\\archives\\two.zip');
 const first=f.context.pendingShellExtractions[0],second=f.context.pendingShellExtractions[1];
 first.password='active-secret';second.password='waiting-secret';
 const good=f.context.run;f.context.run=async(...args)=>{f.context.clearShellQueue();assert.equal(f.context.pendingShellExtractions.length,1);assert.equal(f.context.pendingShellExtractions[0],first);return good(...args);};
 await f.context.pumpShellExtractions();
 assert.equal('password' in first,false);assert.equal('password' in second,false);
 assert.equal(f.calls.filter(c=>c[0]==='run').length,1);assert.equal(f.calls.some(c=>c[0]==='window_action'),false);
});
test('native enqueue cannot seed password or overwrite failed state',async()=>{
 const f=fixture();f.context.enqueueShellExtractions([{path:'C:\\archives\\one.zip',dest:'C:\\archives',smart:true,password:'injected-secret',state:'complete'}]);
 const item=f.context.pendingShellExtractions[0];assert.equal('password' in item,false);assert.equal(item.state,'pending');
 f.context.run=async()=>{throw Error('failure');};await f.context.pumpShellExtractions();f.queue('C:\\archives\\one.zip');
 assert.equal(f.context.pendingShellExtractions.length,1);assert.equal(item.state,'failed');assert.equal(f.context.shellQueuePaused,true);
});
test('empty password is rejected and stale dialog cannot retry a different archive',async()=>{
 const f=fixture();f.queue('C:\\archives\\one.zip');f.context.run=async()=>{throw Error('password required');};await f.context.pumpShellExtractions();
 f.context.showShellPassword();await assert.rejects(f.context.retryShellExtraction(true),/请输入密码/);
 assert.equal(f.context.pendingShellExtractions[0].state,'failed');f.context.clearShellQueue();f.queue('C:\\archives\\different.zip');
 await assert.rejects(f.context.retryShellExtraction(true),/已移出队列/);
 assert.equal('password' in f.context.pendingShellExtractions[0],false);
});

test('queue retry wakes only for pending work and disarms after it drains',async()=>{
 const f=fixture();
 f.context.schedulePendingQueue();
 assert.equal(f.timers.length,0);
 f.context.overlay.hidden=false;
 f.native.archives.push('C:\\archives\\queued.zip');
 await f.context.drainNativeArchives();
 f.context.schedulePendingQueue();
 assert.equal(f.timers.length,1);
 await f.timers.shift()();
 await new Promise(resolve=>setImmediate(resolve));
 assert.equal(f.timers.length,1);
 f.context.overlay.hidden=true;
 await f.timers.shift()();
 await new Promise(resolve=>setImmediate(resolve));
 assert.equal(f.timers.length,0);
 assert.equal(f.calls.filter(([name])=>name==='open').length,1);
});

test('shell selection over the transport limit offers a fresh dialog and never submits a prefix',async()=>{
 const f=fixture();
 f.native.files.push({Err:'右键入口最多接收 128 项，请拖入「新建压缩包」。'});
 await f.context.drainNativeArchives();
 await f.context.pumpArchiveQueue();
 const dialog=f.calls.find(call=>call[0]==='dialog');
 assert.match(dialog[2],/128/);
 assert.match(dialog[3],/data-action="compress"/);
 assert.deepEqual(f.errors,[]);
 assert.equal(f.context.pendingFileGroups.length,0);
 assert.equal(f.calls.some(call=>call[0]==='compress'||call[0]==='run'),false);
});

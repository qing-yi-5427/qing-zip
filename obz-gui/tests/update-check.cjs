const test=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs');
const vm=require('node:vm');
const app=fs.readFileSync(require('node:path').join(__dirname,'../frontend/app.js'),'utf8');
const updates=app.slice(app.indexOf('let pendingUpdateCheck='),app.indexOf('function changedAssociations('));

function context(){
 const calls=[],views=[];
 const ui=vm.createContext({
  appVersion:'0.18.0',esc:s=>s,btn:()=>'', $:key=>views.at(-1)[key],
  invoke(...args){return new Promise((resolve,reject)=>calls.push({args,resolve,reject}));},
  dialog(title,body,footer){
   if(views.length)views.at(-1)['oa-update-check'].isConnected=false;
   views.push({title,body,footer,
    'oa-version-current':{},
    'oa-update-check':{isConnected:true,classList:{toggle(){}},focus(){this.focused=true;}},
    'oa-update-status':{firstElementChild:{},lastElementChild:{},setAttribute(name,value){this[name]=value;}},
    'oa-update-release':{hidden:true},
    'oa-update-notes':{hidden:true,lastElementChild:{}}
   });
  }
 });
 vm.runInContext(updates,ui);
 return {show:ui.showUpdateDialog,notice:ui.updateNotice,calls,views};
}

test('About stays offline, reopening an active check shares one request and discards stale views',async()=>{
 const {show,calls,views}=context();
 await show(false);
 assert.equal(calls.length,0);
 assert.equal(views[0]['oa-update-check'].focused,true);
 const first=show(true),next=show(true);
 assert.equal(calls.length,1);
 assert.deepEqual(calls[0].args,['check_for_updates']);
 const notes='### 修复\n- **多选压缩** [详情](https://example.invalid)\n<img src=x onerror=alert(1)>';
 calls[0].resolve({state:'update',current:'0.18.0',latest:'0.19.0',notes});
 await Promise.all([first,next]);
 const [_,old,live]=views;
 assert.equal(old['oa-update-status'].firstElementChild.textContent,undefined);
 assert.equal(live['oa-update-status'].firstElementChild.textContent,'发现新版本 0.19.0');
 assert.equal(live['oa-update-release'].hidden,false);
 assert.equal(live['oa-update-notes'].hidden,false);
 assert.equal(live['oa-update-notes'].lastElementChild.textContent,'修复\n• 多选压缩 详情\n<img src=x onerror=alert(1)>');
 assert.equal(live['oa-update-notes'].lastElementChild.innerHTML,undefined);
 assert.ok(!live.body.includes('onerror')&&!live.body.includes('example.invalid'));
});

test('a failed lookup can be retried, current and locally newer builds never offer a downgrade',async()=>{
 const {show,calls,views,notice}=context();
 for(const type of ['network','rate_limit','timeout','invalid_response','unavailable','busy']){
  const pending=show(true);
  calls.at(-1).reject(type);
  await pending;
  const ui=views.at(-1);
  assert.equal(ui['oa-update-check'].disabled,false);
  assert.equal(ui['oa-update-check'].textContent,'重试');
  assert.equal(ui['oa-update-release'].hidden,true);
  assert.equal(ui['oa-update-status']['aria-busy'],'false');
  assert.ok(notice(null,type).failed);
 }
 const limited=notice({state:'update',current:'0.17.0',latest:'0.18.0',notes:''});
 assert.equal(limited.available,true);
 assert.match(limited.detail,/发布页查看更新说明/);
 for(const state of ['current','ahead']){
  const pending=show(true);
  calls.at(-1).resolve({state,latest:state==='ahead'?'0.17.0':'0.18.0'});
  await pending;
  const ui=views.at(-1);
  assert.equal(ui['oa-update-release'].hidden,true);
  assert.equal(ui['oa-update-notes'].hidden,true);
  assert.match(ui['oa-update-status'].firstElementChild.textContent,state==='ahead'?/当前版本较新/:/已是最新/);
 }
});

test('closing the update dialog never reopens it after an asynchronous result',async()=>{
 const {show,calls,views}=context();
 const check=show(true);
 const old=views[0];
 old['oa-update-check'].isConnected=false;
 calls[0].resolve({state:'update',latest:'1.1.0'});
 await check;
 assert.equal(views.length,1);
 assert.equal(old['oa-update-release'].hidden,true);
});

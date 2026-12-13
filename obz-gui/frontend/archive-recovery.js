(() => {
'use strict';
// Keep recovery choices local to their dialog. No passwords or member names
// enter storage. A delayed folder listing must never reopen a closed dialog.
window.QingArchiveRecovery=({$,s,esc,btn,dialog,invoke,run,error,toast,close,openArchive,
 archiveParent,archiveStem,joinExtractionPath,filename,size,deepExtract,canContinue,extract,ordinaryRetries,openExtractionRetry,extractionLocation,offerCompression})=>{
 const folders=new WeakMap();
 const results=new WeakMap();
 const pickSource=async()=> (await invoke('pick_files'))[0];
 const reveal=path=>invoke('reveal_path',{path});
 const newFolder=(path,suffix,base)=>joinExtractionPath(base||archiveParent(path),(archiveStem(path)||'RAR')+suffix);
 // Never replace a typed destination or the result of a newer picker.
 const suggestions=new WeakMap();
 async function suggest(field,path=field?.value){
  if(!field||!path)return;
  const token={path};
  suggestions.set(field,token);
  field.value=path;
  field.setAttribute('aria-busy','true');
  try{
   const value=await invoke('suggest_recovery_folder',{path});
   if(field.isConnected&&suggestions.get(field)===token&&field.value===path&&value){
    token.path=field.value=value;
   }
  }catch{/* The operation will still validate its destination. */}
  finally{if(suggestions.get(field)===token)field.removeAttribute('aria-busy');}
 }
 const eligible=row=>row.can_recycle&&!row.busy&&row.session==null;
 const volumeIssue=text=>/^(?:分卷(?:不完整|可能不完整)|请打开同一文件夹里的第一卷|压缩包缺少必要分卷)/.test(text);
 function offer(path,reason,passwordError){
  const row=$('oa-volume-rescue');
  if(!row)return;
  const failed=reason&&reason!=='任务已取消'&&!passwordError;
  const volume=failed&&volumeIssue(reason);
  const rar=failed&&/\.(?:rar|r\d\d|rev)$/i.test(path)&&!/上限|无法安全|权限|压缩包已变化/.test(reason);
  row.innerHTML=(volume?btn('选择分卷目录…','recovery-volumes','quiet','folder'):'')+
   (rar?btn('恢复 RAR…','recovery-rar-failed','quiet','wrench'):'');
  row.hidden=!row.innerHTML;
  row.dataset.failedPath=failed?path:'';
  // Derive the first name from the selected path. Never use the contents
  // of a decoder error as a filesystem path.
  const first=volume&&/^请打开同一文件夹里的第一卷 /.test(reason)&&/\.\d{3,}$/.test(path)
   ?path.replace(/\.(\d+)$/,(_,digits)=>'.'+'1'.padStart(digits.startsWith('0')?digits.length:3,'0')):'';
  row.dataset.first=first;
  const open=row.closest('.qa-dialog').querySelector('[data-action=open-submit]');
  if(open)open.textContent=first?'打开第一卷':volume?'重新检查':'打开';
 }
 function repackDialog(){
  if(!s.archive||s.nestedId||s.listStale||!s.archiveRevision||s.archiveDetails?.editable||s.archiveDetails?.conflicts?.length)return;
  const path=s.archive;
  dialog('解压后重新打包',`<p class="qa-sub"><bdi>${esc(filename(path))}</bdi> · 整包</p>
   <div class="qa-field"><label for="oa-repack-dest">解压到新文件夹</label>
    <div class="qa-inlinefield"><input id="oa-repack-dest" value="${esc(newFolder(path,'-解包'))}" spellcheck="false">${btn('选择位置…','recovery-pick-repack')}</div></div>
   ${s.headerEncrypted||s.entries.some(e=>e.encrypted)?'<label class="qa-field">解压密码<input id="oa-repack-password" type="password" autocomplete="off" data-password-book></label>':''}
   <p class="qa-sub">解压成功后，用整个新文件夹新建压缩包。原包和解压文件都将保留。</p>`,
   btn('取消','close')+btn('解压并继续…','recovery-run-repack','primary'),'oa-recovery-dialog');
  const field=$('oa-repack-dest');
  field.context={path,revision:s.archiveRevision,codepage:s.codepage||null};
  suggest(field);
  if($('oa-repack-password'))$('oa-repack-password').value=s.password||'';
  field.focus();
 }
 async function repack(choose){
  const field=$('oa-repack-dest'),context=field?.context;
  if(!context)return;
  const {path,revision,codepage}=context;
  if(choose){
   const folder=await invoke('pick_folder');
   if(folder&&field.isConnected)await suggest(field,newFolder(path,'-解包',folder));
   return;
  }
  if(path!==s.archive||revision!==s.archiveRevision||s.listStale)throw Error('原包已变化，请重新打开。');
  const dest=field.value.trim(),password=$('oa-repack-password');
  if(!dest)throw Error('请选择一个新文件夹。');
  if(password&&!password.value){password.focus();throw Error('请输入解压密码。');}
  let job;
  const value=await run({operation:'extract',path,dest,smart:false,require_new_folder:true,
   options:{password:password?.value||null,codepage,overwrite:'error',reviewed_archive:revision}},
   '解压后重新打包',{rememberPassword:false,onStart:current=>{job=current;}});
  if(!job?.partial&&value?.files>0&&value.destination&&!value.cancelled&&!value.partial&&!value.skipped){
   offerCompression([value.destination]);
  }else toast('已停止重新打包。请先检查解压结果。');
 }
 function rarDialog(path='',dest=''){
  dialog('恢复 RAR',`
   <div class="qa-field"><label for="oa-rar-path">RAR 文件或 REV 恢复卷</label>
    <div class="qa-inlinefield"><input id="oa-rar-path" value="${esc(path)}" spellcheck="false">${btn('浏览…','recovery-pick-rar')}</div></div>
   <div class="qa-field"><label for="oa-rar-dest">恢复到新文件夹</label>
    <div class="qa-inlinefield"><input id="oa-rar-dest" value="${esc(dest||(path?newFolder(path,'-恢复'):''))}" spellcheck="false">${btn('选择位置…','recovery-pick-dest')}</div></div>
   <label class="qa-field">密码（需要时填写）<input id="oa-rar-password" type="password" autocomplete="off" data-password-book></label>
   <p class="qa-sub">使用同目录的恢复卷或包内恢复记录。原文件保留。</p>`,
   btn('取消','close')+btn('校验并恢复','recovery-run-rar','primary'),'oa-recovery-dialog');
  const input=$('oa-rar-path'),target=$('oa-rar-dest');
  if(!dest)suggest(target);
  input.addEventListener('input',()=>{
   if(!target.value||target.value===suggestions.get(target)?.path){
    const next=input.value.trim()?newFolder(input.value.trim(),'-恢复'):'';
    suggestions.set(target,{path:next});
    target.removeAttribute('aria-busy');
    target.value=next;
   }
  });
  input.addEventListener('change',()=>{
   if(target.value===suggestions.get(target)?.path)suggest(target);
  });
  (path?target:input).focus();
 }
 async function repair(){
  const path=$('oa-rar-path').value.trim(),dest=$('oa-rar-dest').value.trim();
  if(!path||!dest)throw Error('请选择来源和新文件夹。');
  const password=$('oa-rar-password').value||null;
  let result;
  try{
   result=await run({operation:'repair-rar',path,dest,options:{password}},'恢复 RAR',{rememberPassword:false});
  }catch(e){
   if(!s.active&&s.view==='jobs'){
    rarDialog(path,dest);
    error(e);
    $('oa-rar-password').focus();
    return;
   }
   throw e;
  }
  dialog('恢复副本已通过整包校验',`<p id="oa-recovered-rar" class="qa-sub">${esc(result.method)} · 已恢复 ${result.restored.length} 个文件</p>
   <p class="oa-recovery-path" dir="auto">${esc(result.directory)}</p>`,
   btn('完成','close')+btn('打开文件夹','recovery-show-rar')+btn('打开恢复副本','recovery-open-rar','primary'),'oa-recovery-dialog');
  results.set($('oa-recovered-rar'),result);
 }
 function summary(rows){
  const total=rows.reduce((sum,row)=>sum+row.bytes,0);
  return `${rows.length} 个文件夹 · ${rows.some(row=>!row.complete)?'至少 ':''}${total>=1073741824?(total/1073741824).toFixed(2)+' GB':size(total)}`;
 }
 function rowMarkup(row,i,confirming){
  const resume=row.session!=null&&!row.busy&&canContinue(row.session);
  const state=row.busy?'正在使用':resume?'可继续':row.session!=null?'会话中':'仅可取回文件';
  const stamp=row.modified_ms?new Date(row.modified_ms).toLocaleString('zh-CN',{dateStyle:'medium',timeStyle:'short'}):'';
  const change=eligible(row)&&!confirming;
  return `<li class="oa-recovery-row">
    ${change?`<input type="checkbox" id="oa-hold-${i}" value="${i}" aria-label="选择 ${esc(row.path)}">`:''}
    <div><div class="oa-recovery-line"><strong>${state}</strong><span>${row.complete?'':'至少 '}${size(row.bytes)} · ${esc(stamp)}</span></div>
     <bdi class="oa-recovery-path">${esc(row.path)}</bdi></div>
    ${confirming?'':`<div class="qa-actions">${btn('打开','recovery-show-'+i,'quiet') }${resume?btn('继续…','recovery-resume-'+i):''}</div>`}
   </li>`;
 }
 function render(rows,confirming=false,checked=[]){
  const select=rows.some(eligible);
  const title=confirming?'将选中的恢复副本移入回收站？':'深度解压恢复文件';
  dialog(title,`<p class="qa-sub" role="status">${rows.length?summary(rows):'没有找到保留的恢复文件。'}</p>
   <ul id="oa-recovery-list">${rows.map((row,i)=>rowMarkup(row,i,confirming)).join('')}</ul>
   ${confirming?'<p>请先取回需要的文件。原压缩包不会被回收。</p>':
      rows.some(row=>!eligible(row)&&!row.busy&&row.session==null)?'<p class="qa-sub">旧版或已变动的目录只能打开。</p>':''}`,
   confirming?btn('返回','recovery-back')+btn('移入回收站','recovery-confirm','danger'):
    btn('刷新','recovery-list')+(select?btn('回收所选…','recovery-review','danger'):'')+btn('完成','close'),'oa-recovery-dialog');
  const list=$('oa-recovery-list');
  folders.set(list,{rows,confirming});
  if(!select||confirming)return;
  const review=list.closest('.qa-dialog').querySelector('[data-action=recovery-review]');
  const update=()=>{
   const count=list.querySelectorAll('input:checked').length;
   review.disabled=!count;
   review.textContent=count?`回收所选（${count}）…`:'回收所选…';
  };
  for(const element of list.querySelectorAll('input'))element.checked=checked.includes(rows[Number(element.value)].id);
  list.addEventListener('change',update);
  update();
 }
 async function listFolders(checked=[]){
  dialog('深度解压恢复文件','<p id="oa-recovery-pending" role="status">正在核对恢复文件…</p>',btn('关闭','close'),'oa-recovery-dialog');
  const pending=$('oa-recovery-pending');
  try{
   const rows=await invoke('recovery_folders');
   if(pending.isConnected)render(rows,false,checked);
  }catch(e){
   if(pending.isConnected){pending.textContent='暂时无法读取恢复目录。';error(e);}
  }
 }
 function conflicts(start=0){
  const items=s.archiveDetails?.conflicts||[];
  if(!items.length)return;
  const end=Math.min(items.length,start+50);
  dialog('同名文件',`<p class="qa-sub">按包内序号区分。列表已显示编号后的保存名称。</p>
   <ol class="oa-aliases">${items.slice(start,end).map(item=>`<li><span>#${item.ordinal}</span><div><bdi>${esc(item.original)}</bdi><strong><bdi>${esc(item.name)}</bdi></strong></div></li>`).join('')}</ol>
   ${items.length>50?`<div class="qa-actions">${start?btn('上一页','recovery-aliases-'+(start-50)):''}<span>${start+1}–${end} / ${items.length}</span>${end<items.length?btn('下一页','recovery-aliases-'+end):''}</div>`:''}`,
   btn('返回选择','close')+btn('编号并全部保留…','recovery-extract-all','primary'),'oa-recovery-dialog');
 }
 async function recheckVolume(choose){
  const field=$('oa-retry-id'),id=Number(field?.value),req=ordinaryRetries.get(id);
  if(!req?.volumeIssue||s.active)return;
  const folder=choose?await invoke('pick_folder'):null;
  if(!field.isConnected||(choose&&!folder))return;
  const source=choose?joinExtractionPath(folder,filename(req.source)):req.source;
  const path=await invoke('canonical_archive_path',{path:source});
  if(!field.isConnected)return;
  const password=choose?null:$('oa-retry-password')?.value||null;
  const listing=await run({operation:'list',path,options:{password,codepage:req.codepage}},'重新检查分卷',{silent:true,rememberPassword:false});
  if(!field.isConnected||ordinaryRetries.get(id)!==req)return;
  if(!listing.archive_revision)throw Error('无法确认分卷版本，请重新打开压缩包。');
  if(req.selected.length){
   const remaining=new Set(req.selected.map(name=>name.replaceAll('\\','/').replace(/\/+$/,'')));
   for(const entry of listing.entries){
    const parts=entry.name.replaceAll('\\','/').split('/');
    while(parts.length){remaining.delete(parts.join('/'));parts.pop();}
    if(!remaining.size)break;
   }
   if(remaining.size)throw Error('新分卷中找不到部分选中项。请重新打开压缩包核对。');
  }
  const location=extractionLocation(path,listing.entries,req.selected,req.sameFolder,false);
  ordinaryRetries.set(id,{...req,source:path,dest:$('oa-retry-dest').value.trim(),location,
   archiveRevision:listing.archive_revision,sourceChecked:true,reviewedConflicts:null,volumeIssue:false,
   overwrite:$('oa-retry-conflict').value==='overwrite'?'error':$('oa-retry-conflict').value,
   requiresPassword:!!req.requiresPassword||listing.entries.some(e=>e.encrypted),reuseTabPassword:false,recycle:false});
  openExtractionRetry(id);
  if(password&&$('oa-retry-password'))$('oa-retry-password').value=password;
 }
 function salvage(id){
  const request=ordinaryRetries.get(id);
  if(!request?.canSalvage)return;
  const base=$('oa-retry-dest')?.value.trim()||request.dest;
  const selected=request.selected.slice(0,8);
  dialog('仅取回选中项',`<p class="qa-sub">整包校验失败。所有选中项均通过校验后，才会写入新文件夹。原包保留。</p>
   <ul class="oa-preview-members">${selected.map(name=>`<li><bdi>${esc(name)}</bdi></li>`).join('')}</ul>
   ${request.selected.length>8?`<p>共 ${request.selected.length} 项</p>`:''}
   <div class="qa-field"><label for="oa-salvage">保存到新文件夹</label>
    <div class="qa-inlinefield"><input id="oa-salvage" data-retry="${id}" value="${esc(newFolder(request.source,'-取回',base))}" spellcheck="false">${btn('选择位置…','recovery-pick-salvage')}</div></div>`,
   btn('常规重试…','recovery-standard-'+id)+btn('取消','close')+btn('校验并取回','recovery-run-salvage','primary'),'oa-recovery-dialog');
  suggest($('oa-salvage'));
 }
 async function recoverSelection(choose){
  const field=$('oa-salvage'),id=Number(field?.dataset.retry),req=ordinaryRetries.get(id);
  if(!field||!req?.canSalvage||!req.archiveRevision||!req.selected.length)return;
  if(choose){
   const folder=await invoke('pick_folder');
   if(folder&&field.isConnected)await suggest(field,newFolder(req.source,'-取回',folder));
   return;
  }
  const dest=field.value.trim();
  if(!dest)throw Error('请选择一个尚不存在的新文件夹。');
  const result=await run({operation:'salvage-zip',path:req.source,dest,require_selection:true,
   options:{selected:req.selected,codepage:req.codepage||null,overwrite:'error',reviewed_archive:req.archiveRevision}},
   '取回选中项',{rememberPassword:false});
  if(result.archive_verified===false){
   dialog('已取回并校验 '+result.verified_selection+' 个文件',`<p>整包未通过校验，原包已保留。</p>
    <p class="oa-recovery-path" id="oa-salvage-output" dir="auto">${esc(result.directory)}</p>`,
    btn('完成','close')+btn('打开文件夹','recovery-show-salvage','primary'),'oa-recovery-dialog');
  }
 }
 async function action(a){
  const list=$('oa-recovery-list'),state=folders.get(list);
  const index=Number(a.slice(a.lastIndexOf('-')+1)),row=state?.rows[index];
  if(a.startsWith('recovery-show-')&&row)return reveal(row.path);
  if(a.startsWith('recovery-resume-')&&row?.session!=null)return deepExtract.manage(row.session);
  if(a.startsWith('recovery-aliases-'))return conflicts(index);
  if(a.startsWith('recovery-standard-'))return openExtractionRetry(index);
  switch(a){
   case'recovery-list':return listFolders();
   case'recovery-repack':return repackDialog();
   case'recovery-pick-repack':return repack(true);
   case'recovery-run-repack':return repack(false);
   case'recovery-retry-choose':return recheckVolume(true);
   case'recovery-retry-check':return recheckVolume(false);
   case'recovery-salvage':return salvage(Number($('oa-retry-id')?.value));
   case'recovery-pick-salvage':return recoverSelection(true);
   case'recovery-run-salvage':return recoverSelection(false);
   case'recovery-show-salvage':return reveal($('oa-salvage-output').textContent);
   case'recovery-review':{
    if(!state||state.confirming)return;
    const rows=Array.from(list.querySelectorAll('input:checked'),el=>state.rows[Number(el.value)]).filter(eligible);
    if(rows.length)render(rows,true);
    return;
   }
   case'recovery-back':if(state?.confirming)return listFolders(state.rows.map(row=>row.id));return;
   case'recovery-confirm':{
    if(!state?.confirming||list.hasAttribute('aria-busy'))return;
    list.setAttribute('aria-busy','true');
    const selected=state.rows.map(row=>[row.id,row.revision]);
    try{
     const count=await invoke('recycle_recovery_folders',{selected});
     if(list.isConnected)await listFolders();
     toast(`已回收 ${count} 个恢复文件夹`);
    }catch(e){
     if(list.isConnected)await listFolders();
     throw e;
    }
    return;
   }
   case'recovery-volumes':{
    const field=$('qa-open-path'),initial=field.value,folder=await invoke('pick_folder');
    if(folder&&field.isConnected&&field.value===initial){
     field.value=joinExtractionPath(folder,filename($('oa-volume-rescue')?.dataset.first||initial.trim()));
     $('qa-open-password').value='';
     offer('','',false);
     field.closest('.qa-dialog').querySelector('[data-action=open-submit]').textContent='重新检查';
     $('qa-formerror').textContent='';
     field.focus();
    }
    return;
   }
   case'recovery-rar-failed':{
    const path=$('oa-volume-rescue')?.dataset.failedPath;
    if(path&&path===$('qa-open-path')?.value.trim())rarDialog(path);
    return;
   }
   case'recovery-rar':return rarDialog(s.archive);
   case'recovery-rar-tool':return rarDialog();
   case'recovery-pick-rar':{
    const field=$('oa-rar-path'),path=await pickSource();
    if(path&&field.isConnected){field.value=path;field.dispatchEvent(new Event('input'));field.dispatchEvent(new Event('change'));}
    return;
   }
   case'recovery-pick-dest':{
    const field=$('oa-rar-dest'),folder=await invoke('pick_folder');
    if(folder&&field.isConnected)await suggest(field,newFolder($('oa-rar-path').value.trim(),'-恢复',folder));
    return;
   }
   case'recovery-run-rar':return repair();
   case'recovery-show-rar':return reveal(results.get($('oa-recovered-rar')).directory);
   case'recovery-open-rar':return openArchive(results.get($('oa-recovered-rar')).archive);
   case'recovery-conflicts':return conflicts();
   case'recovery-extract-all':return extract({forceStandard:true,forceAll:true});
  }
 }
 return {action,offer,salvage,rarDialog};
};
})();

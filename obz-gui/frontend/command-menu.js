(function(scope){
'use strict';

// A null between non-empty sections represents a separator. The app supplies
// availability so menu construction never has to walk the archive listing.
function sections(...groups){
 const items=[];
 for(const group of groups){
  const rows=group.filter(Boolean);
  if(!rows.length)continue;
  if(items.length)items.push(null);
  items.push(...rows);
 }
 return items;
}
// Hide known unsupported edits early. Keep unknown/renamed containers available
// for engine detection, and leave verification to the backend in every case.
function readOnlyContainer(path){
 return /\.(?:rar|cbr|r\d{2,}|z\d{2,}|iso|(?:7z|zip)\.\d{3,}|tar\.(?:gz|gzip|xz|bz2|bzip2|zst|zstd)|t(?:gz|xz|bz2?|zst))$/i.test(path);
}
function layout(saved){
 return {
  tree:saved?.tree==='hidden'?'hidden':'shown',
  status:saved?.status==='hidden'?'hidden':'shown',
  toolbar:['small','large','hidden'].includes(saved?.toolbar)?saved.toolbar:'standard'
 };
}
function commands(ctx,group='main'){
 const {browsing,count=0,busy,stale,searching,canEdit,canRecycle,hasChild,nested}=ctx;
 const pending=busy||stale||searching;
 const extractionPending=(busy&&!ctx.canExtract)||stale||searching;
 const one=count===1, selected=count>0;
 const command=(action,label,key='',icon='',disabled=false)=>({
  action,label,key,icon,disabled:!!disabled||ctx.allowed?.(action)===false
 });
 const choice=(action,label,checked,key='',radio=false)=>({
  ...command(action,label,key),checked,radio
 });
 const submenu=(menu,label,icon)=>({menu,label,icon});
 const extract=command('extract',selected?`解压选中 ${count} 项…`:ctx.folder?'解压当前目录…':'解压到…','Ctrl+E','folder-output',extractionPending);
 const items=one?[
  command('preview-selected',ctx.singleFile?'预览':'打开文件夹','','',searching||stale||ctx.canPreview===false||(busy&&!ctx.background)),
  ctx.singleFile&&command('open-as-archive','作为压缩包打开','','',pending),
  ctx.singleFile&&canEdit&&command('external-edit','外部编辑…','','',pending)
 ]:[];
 const copy=[
  command('copy-files','复制文件','Ctrl+C','',pending||!selected),
  command('copy-path','复制完整路径','Ctrl+Shift+C','',!selected)
 ];
 const edit=[
  canEdit&&one&&command('rename','重命名…','F2','',pending||!one),
  canEdit&&command('delete','删除包内条目…','Del','',pending||!selected)
 ];
 const properties=command('properties','所选项属性','Alt+Enter','',!selected);
 const selectAll=command('select-all','全选','Ctrl+A','',searching);
 switch(group){
  case 'main':return sections(
   [command('open','打开压缩包…','Ctrl+O','folder-open',busy&&!ctx.background),
    command('compress','新建压缩包…','Ctrl+N','plus',busy),
    command('open-path','从路径打开…','','path',busy&&!ctx.background),
    ctx.recent&&command('recent-menu','最近打开…','','history',busy)],
   browsing?[extract,command('test','检查完整性','Ctrl+T','shield',busy),
    command('find','查找文件','Ctrl+F','search')]:[],
   browsing?[submenu('file','当前压缩包','archive'),(canEdit||selected)&&submenu('edit','文件操作','file'),
    submenu('select','选择','select'),submenu('view','视图','grid')]:[],
   [submenu('tools','工具箱','wrench'),command('settings','设置','F5','settings',busy),
    submenu('help','帮助与关于','help')],
   [command('exit','退出','Alt+F4','exit')]
  );
  case 'tools':return sections(
   [command('batch','批量处理…'),command('checksum-tool','文件校验值…'),
    command('repair-tool','修复 ZIP 压缩包…'),command('recovery-rar-tool','恢复 RAR…'),command('recover-tool','密码恢复…')],
   [command('password-book','解压密码本…'),command('profiles','压缩预设…'),
    command('shell-settings','资源管理器右键设置…')],
   [command('external-sessions','外部编辑会话…'),command('external-copies','保留的编辑副本…')],
   [command('tools-home','查看全部工具')]
  );
  case 'help':return [command('help','使用说明'),command('check-updates','检查更新'),command('about','关于 qing-zip','F1')];
 }
 if(!browsing)return [];
 switch(group){
  case 'file':return sections(
   [nested&&command('save-nested','保存至外层压缩包','Ctrl+S','',pending),
    !ctx.multiVolume&&command('save-as','另存为…','','',busy),
    ctx.repack&&command('recovery-repack','解压后重新打包…','','',pending),
    !nested&&command('reveal','打开所在文件夹'),
    command('refresh-archive','刷新','Ctrl+R','',busy),
    ctx.zip&&canEdit&&!ctx.multiVolume&&command('comment','ZIP 注释…','Ctrl+Shift+M','',pending),
    command('archive-properties','压缩包属性')],
   [command('close-archive','关闭当前标签','Ctrl+W','',busy),
    ctx.multiple&&command('close-all-tabs','关闭所有标签','','',busy)],
   [canRecycle&&!ctx.multiVolume&&command('extract-recycle','完整解压后回收原包…','','',extractionPending),
    !nested&&!hasChild&&!ctx.multiVolume&&!ctx.conflicts&&command('recycle-archive','将原包移到回收站…','Ctrl+Del','',pending)]
  );
  case 'edit':return sections(
   [canEdit&&command('add','添加文件…','Ins','',pending),
    canEdit&&command('paste-files','粘贴文件','Ctrl+V','',pending)],
   items,selected?copy:[],selected?edit:[],selected?[properties]:[]
  );
  case 'row':return sections([extract],items,copy,edit,[selectAll,properties]);
  case 'select':return sections(
   [selectAll,command('invert','反向选择','','',searching)],
   [command('select-mask','按名称选中…','小键盘 +','',searching),
    command('unselect-mask','按名称取消选中…','小键盘 −','',searching||!selected)],
   [command('select-type','选中同类型','Alt+小键盘 +','',searching||!ctx.cursor),
    command('unselect-type','取消选中同类型','Alt+小键盘 −','',searching||!ctx.cursor||!selected)]
  );
  case 'view':return sections(
   [choice('details','详细信息',!ctx.icons,'',true),choice('icons','大图标',!!ctx.icons,'',true),
    command('columns','列表列设置…'),command('codepage','文件名编码…','','',busy)],
   [choice('toggle-tree','目录树',ctx.tree,'F7'),choice('toggle-flat','平铺视图',!!ctx.flat),
    choice('toggle-status','状态栏',ctx.status)],
   [['standard','标准工具栏'],['small','小工具栏'],['large','大工具栏'],['hidden','隐藏工具栏']]
    .map(([mode,label])=>choice('toolbar-'+mode,label,ctx.toolbar===mode,'',true))
  );
  default:return [];
 }
}

function markup(items,icon,esc){
 return items.map(item=>{
  if(!item)return '<hr role="separator">';
  const {action,menu,label,key,disabled,checked,radio}=item;
  const role=checked===undefined?'menuitem':radio?'menuitemradio':'menuitemcheckbox';
  const state=checked===undefined?'':` aria-checked="${checked}"`;
  const target=menu?`data-menu="${menu}" aria-haspopup="menu" aria-expanded="false"`:`data-action="${action}"`;
  const glyph=item.icon||(checked?(radio?'active-option':'tick'):'');
  const shortcut=key&&!key.includes('小键盘')?key.replace('Ctrl+','Control+').replace(/Del$/,'Delete').replace(/^Ins$/,'Insert'):'';
  const accelerator=shortcut?` aria-keyshortcuts="${esc(shortcut)}"`:'';
  const hint=menu?icon('chevron'):key?`<small aria-hidden="true">${esc(key)}</small>`:'';
  return `<button type="button" tabindex="-1" role="${role}" ${target}${state}${accelerator}${disabled?' disabled':''}>
    <span class="oa-command-icon">${glyph?icon(glyph):''}</span><span class="oa-command-label">${esc(label)}</span>${hint}</button>`;
 }).join('');
}

// The flyout stays inside the one application popup, with independent scrolling.
// On narrow windows drill in explicitly instead of covering the row on hover.
function placement(root,row,width,height,viewport){
 const margin=8,gap=3;
 const right=root.right+gap,left=root.left-gap-width;
 const x=right+width<=viewport.width-margin?right:left>=margin?left:null;
 if(x===null)return null;
 return {left:x-root.left,top:Math.max(margin,Math.min(row.top-6,viewport.height-height-margin))-root.top};
}
function attach(box,{getItems,icon,esc,position}){
 let anchor,primary,parent,child,timer,hover;
 const enabled=panel=>panel?.querySelector('button:not(:disabled)');
 const render=group=>markup(getItems(group),icon,esc);
 const cancel=()=>{clearTimeout(timer);timer=hover=undefined;};
 function reset(){
  cancel();
  if(!primary)return;
  box.replaceChildren();
  box.removeAttribute('data-command-menu');
  box.removeAttribute('aria-label');
  box.removeAttribute('data-inline');
  anchor=primary=parent=child=null;
 }
 function show(group,trigger,last=false){
  anchor=trigger;
  box.dataset.commandMenu=group;
  box.setAttribute('aria-label',group==='main'?'主菜单':'所选文件');
  box.innerHTML=`<div class="oa-command-list" role="presentation">${render(group)}</div>`;
  primary=box.firstElementChild;
  position(box,anchor);
  const items=primary.querySelectorAll('button:not(:disabled)');
  (last?items[items.length-1]:items[0])?.focus();
 }
 function back(restore=true){
  cancel();
  if(!child)return false;
  const item=parent,hadFocus=child.contains(document.activeElement);
  item.setAttribute('aria-expanded','false');
  item.removeAttribute('aria-controls');
  child.remove();
  child=parent=null;
  if(primary.hidden){
   primary.hidden=false;
   box.removeAttribute('data-inline');
   position(box,anchor);
  }
  if(restore||hadFocus)item.focus({preventScroll:true});
  return true;
 }
 function expand(button,focus=true){
  cancel();
  if(!primary?.contains(button)||!button.dataset.menu||button.disabled||box.hidden)return;
  if(parent===button){
   if(focus)enabled(child)?.focus();
   return;
  }
  back(false);
  const content=render(button.dataset.menu);
  if(!content)return;
  const panel=document.createElement('div');
  panel.className='oa-command-flyout';
  panel.dataset.group=button.dataset.menu;
  panel.setAttribute('role','menu');
  const label=button.querySelector('.oa-command-label').textContent;
  panel.setAttribute('aria-label',label);
  panel.id='oa-command-flyout';
  panel.innerHTML=content;
  box.append(panel);
  const coords=placement(box.getBoundingClientRect(),button.getBoundingClientRect(),
    panel.offsetWidth,panel.offsetHeight,{width:innerWidth,height:innerHeight});
  if(!coords&&!focus){panel.remove();return;}
  parent=button;child=panel;
  button.setAttribute('aria-expanded','true');
  button.setAttribute('aria-controls',panel.id);
  if(coords){
   panel.style.left=coords.left-box.clientLeft+'px';
   panel.style.top=coords.top-box.clientTop+'px';
  }else{
   primary.hidden=true;
   box.dataset.inline='true';
   panel.insertAdjacentHTML('afterbegin',`<button type="button" role="menuitem" tabindex="-1" data-menu-back aria-label="返回主菜单">
     <span class="oa-command-icon">${icon('chevron')}</span><span class="oa-command-label">${esc(label)}</span></button><hr role="separator">`);
   position(box,anchor);
  }
  if(focus)(panel.querySelector('button:not(:disabled):not([data-menu-back])')||enabled(panel))?.focus();
 }
 function keyboard(){
  cancel();
  if(!child)return box;
  if(child.contains(document.activeElement))return child;
  back(false);
  return primary;
 }
 box.addEventListener('pointermove',event=>{
  if(!primary||event.pointerType!=='mouse')return;
  const button=event.target.closest('button');
  if(button&&!button.disabled&&button!==document.activeElement)button.focus({preventScroll:true});
  if(child?.contains(event.target)){cancel();return;}
  if(!primary.contains(button))return;
  if(parent===button){cancel();return;}
  if(hover===button)return;
  cancel();
  if(!button.dataset.menu&&!child)return;
  // Allow a diagonal mouse path over neighbouring commands into an open panel.
  hover=button;
  timer=setTimeout(()=>{
   timer=hover=undefined;
   if(!button.matches(':hover')||!button.isConnected)return;
   if(button.dataset.menu)expand(button,false);
   else back(false);
  },child?260:150);
 });
 box.addEventListener('pointerleave',cancel);
 box.addEventListener('scroll',event=>{if(event.target===primary)back(false);},true);
 return {show,reset,expand,back,keyboard};
}
const api={commands,markup,placement,attach,readOnlyContainer,layout};
if(typeof module!=='undefined'&&module.exports)module.exports=api;
else scope.QingCommands=api;
})(globalThis);

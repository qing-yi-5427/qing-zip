const assert=require('node:assert/strict');
const test=require('node:test');
const {commands,markup,placement,readOnlyContainer,layout}=require('../frontend/command-menu.js');

const archive={
 browsing:true, count:1, singleFile:true, cursor:'hello', recent:true, multiple:true,
 zip:true, canEdit:true, canRecycle:true, tree:true, status:true, toolbar:'standard'
};
const rows=(ctx,group)=>commands(ctx,group).filter(Boolean);
const keys=(ctx,group)=>rows(ctx,group).map(item=>item.action||item.menu);
const item=(ctx,group,key)=>rows(ctx,group).find(it=>it.action===key||it.menu===key);

test('empty start, hidden archive and open archive expose different direct commands',()=>{
 const home=['open','compress','open-path','tools','settings','help','exit'];
 assert.deepEqual(keys({}),home);
 assert.deepEqual(keys({...archive,browsing:false,recent:false}),home);
 assert.deepEqual(keys({...archive,browsing:false},'file'),[]);
 for(const action of ['open','compress','recent-menu','extract','test','find','settings']){
  assert.equal(item(archive,'main',action).action,action);
 }
 assert.ok(!item(archive,'view','close-archive'));
 assert.deepEqual(keys({},'help'),['help','check-updates','about']);
 assert.ok(keys({},'tools').includes('external-copies'),'retained documents can be recovered before opening any archive');
});

test('every previous command is reachable without a duplicate path or empty section',()=>{
 const expected=`about add archive-properties batch checksum-tool close-all-tabs close-archive codepage columns
 check-updates comment compress copy-files copy-path delete details exit external-copies external-edit external-sessions extract
 extract-recycle find help icons invert open open-as-archive open-path password-book paste-files preview-selected
 profiles properties recent-menu recover-tool recovery-rar-tool recycle-archive refresh-archive rename repair-tool reveal save-as
 save-nested select-all select-mask select-type settings shell-settings test toggle-flat toggle-status toggle-tree tools-home
 toolbar-hidden toolbar-large toolbar-small toolbar-standard unselect-mask unselect-type`.split(/\s+/);
 const all=new Set();
 for(const ctx of [{},archive,{...archive,nested:true,canRecycle:false},{...archive,canEdit:false,zip:false}]){
  const seen=new Set();
  function visit(group){
   const list=commands(ctx,group);
   assert.ok(list[0]&&list.at(-1));
   list.forEach((it,i)=>{
    if(!it)return assert.ok(list[i-1]);
    const key=it.menu?'group-'+it.menu:it.action;
    assert.ok(!seen.has(key),key);seen.add(key);
    if(it.menu)visit(it.menu);else all.add(key);
   });
  }
  visit('main');
 }
 assert.deepEqual([...all].sort(),expected.sort());
});

test('scopes distinguish selected items, the current folder and the source archive',()=>{
 const none={...archive,count:0,singleFile:false,folder:'docs'};
 assert.equal(item(none,'main','extract').label,'解压当前目录…');
 assert.equal(item({...none,folder:''},'main','extract').label,'解压到…');
 for(const key of ['open-as-archive','external-edit','rename','delete','copy-files','properties']){
  assert.ok(!item(none,'edit',key),key);
 }
 const multi={...archive,count:2,singleFile:false};
 assert.ok(!item(multi,'row','rename'));
 assert.ok(!item(multi,'row','preview-selected'));
 assert.ok(!item(multi,'row','delete').disabled);
 assert.equal(item(multi,'row','extract').label,'解压选中 2 项…');
 assert.match(item(multi,'row','delete').label,/包内/);
 assert.match(item(multi,'file','recycle-archive').label,/原包/);
 assert.ok(!item(multi,'row','recycle-archive'));
 assert.ok(!item(multi,'file','save-nested'));
 assert.ok(!item({...multi,hasChild:true},'file','recycle-archive'));
 assert.ok(!item({...multi,nested:true},'file','reveal'));
 assert.ok(!item({...multi,canEdit:false},'edit','delete'));
 assert.ok(!item({...multi,zip:false},'file','comment'));
 for(const ctx of [{busy:true},{searching:true},{stale:true}]){
  assert.ok(item({...archive,...ctx},'edit','rename').disabled);
  assert.ok(item({...archive,...ctx},'main','extract').disabled);
 }
 assert.ok(item({...archive,allowed:a=>a!=='settings'},'main','settings').disabled);
});

test('view flags and application affordances are exposed to assistive technology',()=>{
 const html=group=>markup(commands(archive,group),key=>'['+key+']',String);
 assert.match(html('main'),/aria-keyshortcuts="Control\+O"/);
 assert.match(html('file'),/aria-keyshortcuts="Control\+Delete"/);
 assert.match(html('main'),/data-menu="file" aria-haspopup="menu" aria-expanded="false"/);
 assert.match(html('view'),/role="menuitemcheckbox" data-action="toggle-tree" aria-checked="true"/);
 assert.match(html('view'),/role="menuitemradio" data-action="details" aria-checked="true"/);
 assert.equal((html('view').match(/role="menuitemradio"[^>]*aria-checked="true"/g)||[]).length,2);
 assert.ok(!html('row').includes('data-menu'));
});

test('flyouts align to the parent row, clamp vertically and fall back to inline on narrow screens',()=>{
 const anchor={left:100,top:46,right:338},row={top:160};
 assert.deepEqual(placement(anchor,row,268,260,{width:780,height:620}),{left:241,top:108});
 assert.deepEqual(placement({...anchor,left:470,right:708},row,268,500,{width:780,height:620}),{left:-271,top:66});
 assert.equal(placement(anchor,row,268,260,{width:480,height:620}),null);
});

test('known read-only formats and multi-volume sets do not offer misleading edits',()=>{
 for(const name of ['docs.RAR','part02.rar','book.cbr','src.tgz','code.tar.xz','r.tar.gz','x.TAR.ZST','s.7z.001','x.r00']){
  assert.equal(readOnlyContainer(name),true,name);
 }
 for(const name of ['test.zip','plain.7z','demo.zipx','project.tar','readme.zip.old','docs.jar']){
  assert.equal(readOnlyContainer(name),false,name);
 }
 const vol={...archive,multiVolume:true,canEdit:false};
 for(const key of ['recycle-archive','extract-recycle','save-as','comment']){
  assert.ok(!item(vol,'file',key),key);
 }
 for(const key of ['add','paste-files','external-edit','rename','delete']){
  assert.ok(!item(vol,'edit',key),key);
 }
 assert.equal(item(vol,'main','extract').disabled,false);
 assert.ok(!item({...vol,count:0},'main','edit'));
 assert.equal(item({...archive,singleFile:false},'row','preview-selected').label,'打开文件夹');
});

test('menu layout restores explicit choices without importing unrelated or invalid data',()=>{
 const defaults={tree:'shown',status:'shown',toolbar:'standard'};
 assert.deepEqual(layout(null),defaults);
 assert.deepEqual(layout({toolbar:'bad',tree:false,theme:'dark',archive:'skip'}),defaults);
 const chosen={tree:'hidden',status:'hidden',toolbar:'small'};
 assert.deepEqual(layout(chosen),chosen);
});

test('background work cannot relabel a selected file as a folder or enable an unavailable preview',()=>{
 const fs=require('node:fs'),vm=require('node:vm');
 const source=fs.readFileSync(require('node:path').join(__dirname,'../frontend/app.js'),'utf8');
 const section=(a,b)=>source.slice(source.indexOf(a),source.indexOf(b,source.indexOf(a)));
 const list=[{name:'file.txt'},{name:'image.png'},{name:'folder/',is_dir:true}];
 const s={page:'files',archive:'other.zip',active:1,backgroundExtraction:true,
          selected:new Set(['file.txt']),recent:[],jobs:[{id:1,path:'busy.zip'}]};
 const state={s,archiveKey:String,archiveTabs:[],visibleEntries:()=>list,tabBusy:()=>true,
   $:()=>null,isText:name=>name.endsWith('.txt'),root:{dataset:{}},
   QingCommands:require('../frontend/command-menu.js')};
 vm.runInNewContext(
  section('function visibleEntry(','async function entry(')+
  section('const entryPositions =','function rowButtons(')+
  section('function recycleBlockReason(','function syncRecycleOption(')+
  section('const backgroundActions=','action=async a=>')+
  section('function archiveMenuItems(','Object.assign(root.dataset,QingCommands.layout'),state);
 const preview=()=>state.archiveMenuItems('row').find(it=>it?.action==='preview-selected');
 assert.equal(preview().label,'预览');
 assert.equal(preview().disabled,false);
 s.archive='busy.zip';
 assert.equal(preview().disabled,true);
 s.archive='other.zip';
 s.selected=new Set(['image.png']);
 assert.equal(preview().label,'预览');
 assert.equal(preview().disabled,true);
 s.selected=new Set(['folder/']);
 assert.equal(preview().label,'打开文件夹');
 assert.equal(preview().disabled,false);
 assert.equal(state.canExtractAndRecycle(),true);
 state.archiveTabs.push({parentArchive:'other.zip'});
 assert.equal(state.canExtractAndRecycle(),false);
 s.archive='plain.rar';
 assert.equal(state.canExtractAndRecycle(),false);
 s.deepExtract=true;
 assert.equal(state.canExtractAndRecycle(),true);
 s.multiVolume=true;
 assert.equal(state.canExtractAndRecycle(),false);
});

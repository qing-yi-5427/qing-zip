const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const test = require('node:test');
const vm = require('node:vm');
const source = fs.readFileSync(path.join(__dirname, '../frontend/app.js'), 'utf8');
function block(start, end) {
  const a = source.indexOf(start);
  const b = source.indexOf(end, a + start.length);
  assert.ok(a >= 0 && b > a);
  return source.slice(a, b);
}
function browser() {
  const state = {archive:'D:/a.zip',archiveRevision:'version1',folder:'folder/',
    entries:[{name:'./folder/item.txt'},{name:'folder\\sub\\also.txt'},{name:'folder2/not.txt'}],
    selected:new Set(['./folder/item.txt','folder\\sub\\also.txt']),codepage:936};
  const dest = {};
  const page = {
    s:state, dest, currentTabId:1, busy:false, scope:'selected',
    archiveTabs:[{...state,id:1},{...state,archive:'D:/b.zip',id:2}],
    archiveKey:name=>name.toLowerCase(),archiveOptions:()=>({codepage:state.codepage}),
    $:id=>({'qa-search':{hasAttribute:attr=>attr==='aria-busy' && page.busy},'qa-destination':dest})[id],
    overlay:{querySelector:()=>page.scope?{value:page.scope}:null},
    stopArchiveSearch(){page.stopped=true;},updateToolbar(){page.updated=true;},
    openArchive:async()=>{throw Error('load failed');},esc:String,filename:path.basename
  };
  vm.runInNewContext(block('function extractSelection(', 'function extractPasswordRequired(')
    + block('function extractPasswordRequired(', 'function syncExtractPassword(')
    + block('function selectedExportRequest(', 'async function run(')
    + block('function invalidateListing(', 'function saveCurrentTab('), page);
  dest.oaSelection=page.selectionContext();
  return page;
}

test('a reviewed scope retains the original two member names, including their exact spelling',()=>{
  const p=browser();
  const names=[...p.s.selected];
  p.s.selected.clear();
  p.s.folder='';
  const copy=p.extractSelection();
  assert.deepEqual([...copy],names);
  copy.pop();
  assert.deepEqual([...p.extractSelection()],names);
  p.scope='folder';
  assert.deepEqual([...p.extractSelection()],['folder/']);
  assert.match(p.deletionSummary({...p.dest.oaSelection,names:['folder']}),/含 2 个文件/);
  p.scope='all';
  assert.equal(p.extractSelection().length,0);
  p.scope='selected';
  p.dest.oaSelection=p.selectionContext();
  assert.throws(()=>p.extractSelection(),/没有可解压/);
  assert.throws(()=>p.selectedExportRequest(),/至少/);
  for(const scope of [null,'folder','unknown']){
    p.scope=scope;
    assert.throws(()=>p.extractSelection());
  }
});

test('search blocks a new selection and stale dialogs cannot switch archive, listing, revision or decoding',()=>{
  const p=browser();
  p.busy=true;
  assert.throws(()=>p.selectedExportRequest(),/搜索/);
  assert.throws(()=>p.selectionContext(),/搜索/);
  for(const change of [{archive:'D:/b.zip'},{archiveRevision:'version2'},{codepage:932},{entries:[]},{listStale:true}]){
    const q=browser();
    Object.assign(q.s,change);
    for(const scope of ['all','selected']){
      q.scope=scope;
      assert.throws(()=>q.extractSelection(),/变化/);
    }
    assert.throws(()=>q.reviewedEditOptions(q.dest.oaSelection),/变化/);
  }
});

test('drag and clipboard requests enforce a selection and bind both code page and archive revision',()=>{
  const p=browser();
  const req=p.selectedExportRequest();
  assert.equal(req.require_selection,true);
  assert.equal(req.allow_unencrypted_projection,true);
  assert.equal(req.options.codepage,936);
  assert.equal(req.options.reviewed_archive,'version1');
  assert.deepEqual([...req.options.selected],[...p.s.selected]);
  p.s.password='temporary';
  p.s.entries[2].encrypted=true;
  assert.equal(p.selectedExportRequest().options.password,null);
  assert.equal(p.selectedExportRequest().allow_unencrypted_projection,true);
  for(const selected of [['folder2/not.txt'],['folder2'],['folder2/not.txt','./folder/item.txt']]){
    p.s.selected=new Set(selected);
    assert.equal(p.selectedExportRequest().options.password,'temporary');
    assert.equal(p.selectedExportRequest().allow_unencrypted_projection,undefined);
  }
  p.s.headerEncrypted=true;
  p.s.selected=new Set(['./folder/item.txt']);
  assert.equal(p.selectedExportRequest().options.password,'temporary');
  p.s.password=null;
  assert.equal(p.selectedExportRequest().allow_unencrypted_projection,undefined);
  p.s.archiveRevision='';
  assert.throws(()=>p.selectedExportRequest(),/刷新/);
  assert.throws(()=>p.reviewedEditOptions(p.selectionContext()),/刷新/);
});

test('only the matching revision is invalidated, including background tabs',()=>{
  const p=browser();
  p.invalidateListing('D:/a.zip','old');
  assert.equal(p.s.archiveRevision,'version1');
  p.invalidateListing('D:/B.ZIP','version1');
  assert.equal(p.archiveTabs[1].listStale,true);
  assert.equal(p.archiveTabs[1].selected.size,0);
  assert.equal(p.s.selected.size,2);
  assert.equal(p.updated,undefined);
  p.invalidateListing(p.s.archive,p.s.archiveRevision);
  assert.equal(p.updated && p.stopped,true);
  assert.equal(p.s.selected.size,0);
  assert.throws(()=>p.selectionContext(),/刷新/);
  const newer={entries:[{name:'new'}],archive_revision:'version2'};
  p.refreshListedTab(p.archiveTabs[0],newer);
  p.invalidateListing('D:/a.zip','version1');
  assert.equal(p.selectionContext().revision,'version2');
  assert.equal(p.selectionContext().entries,newer.entries);
});

test('failed reload after a successful edit clearly says the archive changed and expires the old listing',async()=>{
  const p=browser();
  await assert.rejects(p.reloadEditedArchive(p.dest.oaSelection),/已更新.*无法重新打开/);
  assert.equal(p.s.listStale,true);
  assert.equal(p.archiveTabs[0].archiveRevision,'');
  assert.throws(()=>p.selectionContext(),/刷新/);
});

test('Ctrl+Del freezes the original and refuses stale confirmations before and during the session check', async()=>{
  const p=browser();
  const node={};
  p.$=id=>id==='oa-recycle-selection'?node:null;
  p.btn=()=>'';p.dialog=()=>{};
  vm.runInNewContext(block('function hasChildArchive(', 'function canExtractAndRecycle(')
    +'async function recycle(name){switch(name){'+block("case'recycle-archive':","case'copy-path':")+'}}',p);
  p.archiveTabs[1].parentArchive=p.s.archive;
  let blocked;
  p.toast=message=>{blocked=message;};
  await p.recycle('recycle-archive');
  assert.match(blocked,/关闭内层标签/);
  assert.equal(node.oaSelection,undefined);
  delete p.archiveTabs[1].parentArchive;
  p.s.listStale=true;
  await assert.rejects(p.recycle('recycle-archive'),/刷新/);
  p.s.listStale=false;
  await p.recycle('recycle-archive');
  assert.equal(node.oaSelection.revision,'version1');
  const calls=[];
  p.invoke=async(command,args)=>{
    calls.push(command);
    if(command==='external_edits'){p.s.archiveRevision='version2';return [];}
    assert.equal(args.reviewedArchive,'version1');
  };
  await assert.rejects(p.recycle('recycle-confirm'),/变化/);
  assert.deepEqual(calls,['external_edits']);
  await assert.rejects(p.recycle('recycle-confirm'),/变化/);
  assert.deepEqual(calls,['external_edits']);
  p.s.archiveRevision='version1';
  p.invoke=async command=>{
    if(command==='external_edits')return [];
    throw Error('压缩包已变化或无法确认版本。请刷新后重新选择。');
  };
  await assert.rejects(p.recycle('recycle-confirm'),/刷新/);
  assert.equal(p.s.listStale,true);
  assert.equal(p.s.selected.size,0);
});

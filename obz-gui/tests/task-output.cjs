const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const test = require('node:test');
const vm = require('node:vm');
const makeContext=value=>vm.createContext({
  QingProgress:require('../frontend/progress.js'),renderHistoryJob() {},deepExtract:{jobActions:()=>''},
  performance,updateToolbar:()=>{},schedulePendingQueue:()=>{},
  passwordBook:{automaticSavingEnabled:()=>true},...value,
});
const taskSource=source=>source.slice(source.indexOf('const ordinaryRetries='),source.indexOf('function pageHeading(')) + source.slice(source.indexOf('function archiveDirectoryError('),source.indexOf('function archiveOpenMessage('));
const runSource=source=>source.slice(source.indexOf('async function run('),source.indexOf('function forgetRecycledArchives('));
const historySource=source=>source.slice(source.indexOf('function historyPage()'),source.indexOf('function hideMenu()'));


test('cancelled tasks use a neutral message without hiding real failure details', () => {
  const source=fs.readFileSync(path.join(__dirname,'../frontend/app.js'),'utf8');
  const field={textContent:''};const notices=[];
  const context=makeContext({s:{jobs:[]},esc:String,shellQueueStatus:()=>'',btn:()=>'',overlay:{hidden:false,querySelector:()=>null},$:()=>field,toast:value=>notices.push(value)});
  vm.runInContext(source.slice(source.indexOf('function archiveOpenMessage('),source.indexOf('function openDialog(')),context);
  vm.runInContext(historySource(source),context);
  vm.runInContext(source.slice(source.indexOf('function taskError('),source.indexOf('async function copySelectedFiles(')),context);
  vm.runInContext(taskSource(source),context);
  context.error(Error('operation cancelled'));
  assert.equal(context.taskError(Error('destination conflict: D:/中文/既有内容.txt')), '目标位置已有同名项目。\nD:/中文/既有内容.txt');
  assert.equal(context.taskError('incorrect password or damaged encrypted archive'), '密码不正确，或加密压缩包已损坏。');
  assert.equal(context.taskError(Error('incorrect password or damaged encrypted archive')), '密码不正确，或加密压缩包已损坏。');
  assert.equal(context.taskError('incorrect password or damaged encrypted archive: detail'), 'incorrect password or damaged encrypted archive: detail');
  const singleStream='single-stream format requires exactly one regular file; create a TAR first for multiple files';
  assert.match(context.taskError(Error('duplicate or case-colliding archive names: fILE.txt')), /只差大小写[\s\S]*\nfILE\.txt\n/);
  assert.match(context.taskError('missing archive volume: v.zip.002'), /^分卷不完整，缺少：v\.zip\.002/);
  assert.match(context.taskError('archive volumes may be incomplete after: v.7z.003'), /最后一卷是 v\.7z\.003/);
  assert.match(context.taskError('commit private output: 拒绝访问。 (os error 5)'), /^无法写入目标文件：拒绝访问/);
  assert.match(context.taskError(Error(singleStream)), /^所选格式只能压缩单个文件，不能直接压缩文件夹。请改用 TAR\.GZ/);
  assert.equal(context.taskError(singleStream+': detail'), singleStream+': detail');
  const locked='C:\\Users\\a\\src\\locked.txt';
  const dump=`archive engine failed (2): \nNanaZip 7.0 , version 2610.2 (x64) : (c) M2-Team and Contributors. All rights reserved.\n\nScanning the drive:\n1 folder, 2 files, 13000 bytes (13 KiB)\n\nCreating archive: C:\\Users\\a\\.tmpo34LoX\\out.7z\n\n  0%\n\nWARNING: 另一个程序正在使用此文件，进程无法访问。\n${locked}\n\n\n\nSystem ERROR:\n另一个程序正在使用此文件，进程无法访问。\n `;
  assert.equal(context.taskError(Error(dump)), `归档引擎未能完成（代码 2）：\n另一个程序正在使用此文件，进程无法访问。\n${locked}\n请关闭正在使用该文件的程序后重试。`);
  assert.equal(context.taskError('archive engine failed (2): ERROR: Data Error : a.bin'), '归档引擎未能完成（代码 2）：\nData Error : a.bin');
  const broken='C:\\t\\.qing-zip-stage-3af6\\broken.zip';
  assert.equal(context.taskError(Error(`archive engine failed (2):    0M Scan C:\\t\\\n          \n\nERROR: ${broken} : ${broken}\nOpen ERROR: Cannot open the file as [zip] archive\n\n\nERRORS:\nIs not archive\n\nErrors: 1\n`)),
    `归档引擎未能完成（代码 2）：\n${broken} : ${broken}\nCannot open the file as [zip] archive\nIs not archive`);
  const opaque='archive engine failed (255): Enter password (will not be echoed): Break signaled';
  assert.equal(context.taskError(opaque), opaque);
  assert.match(context.taskError('output archive already exists; use update to modify it'), /^目标位置已出现同名文件.*未覆盖。\n重试时会重新检查/);
  assert.match(context.taskError('output exists: D:\\out\\b.zip.002'), /未覆盖。\nD:\\out\\b\.zip\.002\n重试时/);
  assert.deepEqual(notices,['任务已取消']);assert.equal(field.textContent,'');
  context.overlay.hidden=true;
  context.error(Error('incorrect password or damaged encrypted archive'));
  assert.equal(notices.at(-1),'密码不正确，或加密压缩包已损坏。');
  context.s.jobs=[{label:'解压',status:'failed',error:'incorrect password or damaged encrypted archive'}];
  for(const name of ['jobs','historyPage']) assert.match(context[name](),/密码不正确，或加密压缩包已损坏。/);
  context.overlay.hidden=false;
  const nested='写回失败，内层工作副本已保留，可重试或另存为：operation cancelled';
  context.error(Error(nested));
  assert.equal(notices.at(-1),'任务已取消。内层工作副本已保留，可重试或另存为。');
  assert.equal(field.textContent,'');
  assert.equal(context.taskError(nested+'; cleanup failed'),nested+'; cleanup failed');
  context.s.jobs=[{label:'解压',status:'cancelled',error:'operation cancelled'}];
  for(const name of ['jobs','historyPage']) {
    const html=context[name]();assert.match(html,/任务已取消/);assert.doesNotMatch(html,/operation cancelled|Error:/);
  }
  const detail='CRC failed: operation cancelled.txt';
  context.s.jobs[0]={label:'解压',status:'failed',error:detail};
  assert.ok(context.jobs().includes(detail));
  context.error(Error(detail));assert.equal(field.textContent,detail);
  context.error(Error('请输入有效的压缩包文件名。'));assert.equal(field.textContent,'请输入有效的压缩包文件名。');
  context.error('Error: backend text');assert.equal(field.textContent,'backend text');
  assert.equal(context.s.jobs[0].error,detail);
});

test('compression error scrolls the focused invalid field after showing the message', () => {
  const source=fs.readFileSync(path.join(__dirname,'../frontend/app.js'),'utf8');
  const field={textContent:''}, observed=[];
  const invalid={scrollIntoView:options=>observed.push({message:field.textContent,options})};
  const overlay={hidden:false,dataset:{},querySelector:selector=>selector.includes('aria-invalid')?invalid:null};
  const context=makeContext({overlay,$:()=>field,toast(){},archiveDirectoryError:()=>''});
  vm.runInContext(source.slice(source.indexOf('function taskError('),source.indexOf('async function copySelectedFiles(')),context);
  context.error(Error('invalid value'));
  assert.equal(field.textContent,'invalid value');
  assert.equal(observed.length,1);
  assert.equal(observed[0].message,'invalid value');
  assert.equal(observed[0].options.block,'nearest');
});

test('restoring the compression draft shows the same actionable failure as the task card', () => {
  const source = fs.readFileSync(path.join(__dirname,'../frontend/app.js'),'utf8');
  const lockedPath = String.raw`D:\source\locked.txt`;
  const collisionPath = String.raw`D:\destination\archive.zip`;
  const locked = `archive engine failed (2):\nNanaZip console banner\nScanning the drive\nWARNING: 另一个程序正在使用此文件，进程无法访问。\n${lockedPath}\n\nSystem ERROR:\n另一个程序正在使用此文件，进程无法访问。`;
  const conflict = `output exists: ${collisionPath}`;
  const opaque = 'archive engine failed (255): Enter password (will not be echoed): Break signaled';
  const field = {textContent:''};
  const inputs = {value:''};
  const focused = [];
  const draft = {dataset:{},querySelector:selector=>selector==='#qa-formerror'?field:{focus:()=>focused.push(selector)}};
  const restored = [];
  const context = makeContext({
    compressionDrafts:new WeakMap(),s:{},dialog(){},overlay:{replaceChildren:node=>restored.push(node)},
    $:()=>inputs,refreshSources(){},syncCompressionPassword(){},renderInlineTask(){},archiveDirectoryError(){return '';},
  });
  vm.runInContext(source.slice(source.indexOf('function taskError('), source.indexOf('function showPreservationNotice(')), context);
  vm.runInContext(source.slice(source.indexOf('function restoreCompressionDraft('), source.indexOf('async function recheckCompressionOutput(')), context);

  for (const [error,hadPassword,expected] of [
    [locked,false,`归档引擎未能完成（代码 2）：\n另一个程序正在使用此文件，进程无法访问。\n${lockedPath}\n请关闭正在使用该文件的程序后重试。`],
    [conflict,false,`目标位置已出现同名文件（可能在检查名称后由其他程序创建），已保留该文件，未覆盖。\n${collisionPath}\n重试时会重新检查并选用其他名称，也可更改保存位置。`],
    [opaque,false,opaque],
    [undefined,false,''],
    [undefined,true,'请重新输入密码。'],
  ]) {
    const job = {archives:[{state:error ? 'createFailed' : 'createCancelled',error}]};
    context.compressionDrafts.set(job,{draft,hadPassword,inputs:[lockedPath]});
    context.restoreCompressionDraft(job);
    assert.equal(field.textContent,expected);
    assert.equal(job.archives[0].error,error);
    assert.equal(inputs.value,lockedPath);
    assert.equal(restored.at(-1),draft);
    assert.equal(focused.at(-1),hadPassword?'#qa-new-password':'#qa-save');
    assert.equal(draft.dataset.retryPasswordRequired,String(hadPassword));
  }
});

test('a blocked output directory names the existing file in the task and extraction retry', () => {
  const source = fs.readFileSync(path.join(__dirname, '../frontend/app.js'), 'utf8');
  const blocked = 'D:/解压/相册';
  const cause = `destination conflict: output parent is a file: ${blocked}`;
  const expected = `解压需要创建文件夹，但这个位置已有同名文件。\n${blocked}\n请选择其他保存位置后重试。`;
  const selected = ['另一份.txt', '相册'];
  let retryBody;
  const context = makeContext({
    ordinaryRetries: new Map([[1, {job: {error: cause}, selected, source: 'photos.zip', dest: 'D:/解压',
      location: {item: '', label: '预计输出目录'}, overwrite: 'skip'}]]),
    archiveDirectoryError: () => '', esc: String, filename: String, btn: () => '',
    dialog: (_title, body) => { retryBody = body; }, extractionPathMarkup: () => '', conflicts: () => '',
    updateExtractionRetry() {}, labelExtractionShortcut() {}, $: () => ({focus() {}}),
  });
  vm.runInContext(source.slice(source.indexOf('function taskError('), source.indexOf('function showPreservationNotice(')), context);
  vm.runInContext(source.slice(source.indexOf('function openExtractionRetry('), source.indexOf('function updateExtractionRetry(')), context);
  assert.equal(context.taskError(Error(cause)), expected);
  context.openExtractionRetry(1);
  assert.ok(retryBody.includes(expected));
  assert.match(retryBody, /原选定范围（2 项）/);
  assert.doesNotMatch(retryBody, /destination conflict:|output parent is a file:/);
});

test('an ordinary conflict retry can reuse a matching open tab password without caching it in the task', () => {
 const source=fs.readFileSync(path.join(__dirname,'../frontend/app.js'),'utf8');
 const request={job:{error:'destination conflict'},selected:[],source:'C:/secure.zip',
  dest:'D:/out',location:{label:'预计输出目录'},requiresPassword:true,reuseTabPassword:true};
 const input={value:'',focus(){}};
 let markup;
 const context=makeContext({
  ordinaryRetries:new Map([[1,request]]),s:{archive:'C:/other.zip',password:'unrelated'},
  archiveTabs:[{archive:'C:/secure.zip',password:'tab-secret'}],archiveKey:String,esc:String,filename:String,btn:()=>'',taskError:String,
  dialog:(_title,body)=>{markup=body;input.value='';},extractionPathMarkup:()=>'',conflicts:()=>'',updateExtractionRetry(){},
  labelExtractionShortcut(){},$:()=>input,
 });
 vm.runInContext(source.slice(source.indexOf('function tabExtractionPassword('),source.indexOf('function updateExtractionRetry(')),context);
 context.openExtractionRetry(1);
 assert.equal(input.value,'tab-secret');
 assert.ok(!markup.includes('tab-secret'));
 context.archiveTabs.length=0;
 context.openExtractionRetry(1);
 assert.equal(input.value,'');
 context.archiveTabs.push({archive:'C:/secure.zip',password:'tab-secret'});
 request.job.retryLabel='输入密码重试';
 context.openExtractionRetry(1);
 assert.equal(input.value,'');
});

test('nested disk space failure keeps the recovery advice and is announced once in its task dialog', () => {
  const source=fs.readFileSync(path.join(__dirname,'../frontend/app.js'),'utf8');
  const cause='写回失败，内层工作副本已保留，可重试或另存为：create private stage: There is not enough space on the disk. (os error 112)';
  const advice='磁盘空间不足。内层更改已保留，释放空间后可重试，也可另存为。';
  const field={textContent:''},card={textContent:advice};
  const context=makeContext({
    s:{view:'jobs'},esc:String,btn:()=>'',overlay:{hidden:false,dataset:{page:'jobs'},querySelector:selector=>selector.includes('.qa-jobcard')?card:null},$:()=>field,
  });
  vm.runInContext(taskSource(source),context);
  vm.runInContext(source.slice(source.indexOf('function taskError('),source.indexOf('async function copySelectedFiles(')),context);
  assert.equal(context.taskError(cause),advice);
  assert.equal(context.taskError(Error(cause)),advice);
  assert.equal(context.taskError(cause.replace('There is not enough space on the disk.', '磁盘空间不足。')),advice);
  assert.equal(context.taskError(cause+'; rollback requires attention'),cause+'; rollback requires attention');
  assert.equal(context.taskError('CRC failed: '+cause),'CRC failed: '+cause);
  assert.match(context.jobCard({id:1,label:'保存至外层压缩包',status:'failed',error:cause}), /role="alert"[^>]*>磁盘空间不足/);
  context.error(Error(cause));
  assert.equal(field.textContent,'');
  card.textContent='another task failed';
  context.error(Error(cause));
  assert.equal(field.textContent,advice);
});

test('nested parent conflict names the changed source and announces the recovery action once', () => {
  const source = fs.readFileSync(path.join(__dirname, '../frontend/app.js'), 'utf8');
  const cause = '写回失败，内层工作副本已保留，可重试或另存为：parent archive or its member changed since opening';
  const expected = '外层压缩包或其中的文件已被修改。工作副本已保留，请从有未保存更改的标签另存为。';
  const field = { textContent: '' };
  const context = makeContext({
    s: { view: 'jobs' }, esc: String, btn: () => '',
    overlay: { hidden: false, dataset: { page: 'jobs' }, querySelector: selector => selector.includes('.qa-jobcard') ? { textContent: expected } : null },
    $: () => field,
  });
  vm.runInContext(taskSource(source), context);
  vm.runInContext(source.slice(source.indexOf('function taskError('), source.indexOf('async function copySelectedFiles(')), context);
  const card = context.jobCard({ id: 1, label: '保存至外层压缩包', status: 'failed', error: cause });
  assert.ok(card.includes(expected));
  assert.equal(context.taskError(Error(cause)), expected);
  context.error(Error(cause));
  assert.equal(field.textContent, '');
  const compound = cause + ' (failed to verify the working copy)';
  assert.equal(context.taskError(compound), compound);
});

test('nested save shows the real outer archive and the path of each enclosed member', () => {
  const source=fs.readFileSync(path.join(__dirname,'../frontend/app.js'),'utf8');
  const outer={archive:'D:/archives/outer.zip'};
  const child={nestedId:1,archive:'D:/temp/private1/inside.zip',parentArchive:outer.archive,nestedMember:'dir/inside.zip'};
  const leaf={nestedId:2,archive:'D:/temp/private2/inside.zip',parentArchive:child.archive,nestedMember:'nested/inside.zip'};
  const context=makeContext({archiveTabs:[outer,child,leaf],archiveKey:p=>p.toLowerCase(),filename:p=>p.split('/').pop()});
  const start=source.indexOf('function nestedSaveDisplayPath(');
  assert.ok(start>=0);
  vm.runInContext(source.slice(start,source.indexOf('async function saveNested(',start)),context);
  assert.equal(context.nestedSaveDisplayPath(leaf),'D:/archives/outer.zip › dir/inside.zip › nested/inside.zip');
  vm.runInContext(taskSource(source),context);
  Object.assign(context,{s:{view:'jobs'},esc:String,btn:()=>''});
  const card=context.jobCard({id:1,label:'保存至外层',status:'complete',path:leaf.archive,displayPath:context.nestedSaveDisplayPath(leaf)});
  assert.match(card,/D:\/archives\/outer.zip › dir\/inside.zip › nested\/inside.zip/);
  assert.doesNotMatch(card,/private2/);
  context.archiveTabs=[];
  assert.equal(context.nestedSaveDisplayPath(leaf),'inside.zip › nested/inside.zip');
});

test('clicking a task result reveals that task output, including numeric native job IDs', async () => {
  const source = fs.readFileSync(path.join(__dirname, '../frontend/app.js'), 'utf8');
  const start = source.lastIndexOf("root.addEventListener('click',async", source.indexOf('if(b.dataset.jobOutput){'));
  const handler = source.slice(start,source.indexOf("root.addEventListener('input'",start));
  assert.ok(start>=0 && handler.includes('dataset.jobOutput'));
  let click;
  const calls = [];
  const jobs = [
    {id: 7, outputPath: 'D:\\extracted'},
    {id: 8, outputPath: 'D:\\new archive.zip'}
  ];
  vm.runInNewContext(handler, {
    root: {addEventListener: (_, fn) => { click = fn; }},
    s: {jobs}, invoke: (command, args) => calls.push([command, args.path]),
    error: e => { throw e; }
  });
  for (const id of ['8', '7', '42']) {
    await click({target: {closest: () => ({dataset: {jobOutput: id}})}});
  }
  assert.deepEqual(calls, [['reveal_path', jobs[1].outputPath], ['reveal_path', jobs[0].outputPath]]);
});

test('listing results belong to the caller and are not retained in task history', async () => {
  const source = fs.readFileSync(path.join(__dirname, '../frontend/app.js'), 'utf8');
  const run = taskSource(source)+runSource(source);
  const wire = fs.readFileSync(path.join(__dirname, '../frontend/archive-listing.js'), 'utf8');
  const result = new TextEncoder().encode(JSON.stringify({
    rows:[['文件/member.txt',6,28,18,'01112223','2021-02-03','A','Deflate']]
  }));
  const state = {jobs: []};
  const calls = [];
  const context = makeContext({
    s: state, TextDecoder,
    invoke: async (command,args) => {
      calls.push(command);
      if(command==='wait_operation'){
        assert.equal(args.deferListing,true);
        return {status:'complete',progress:{},result:null};
      }
      if(command==='take_archive_listing')return result;
      return 1;
    },
  });
  vm.runInContext(wire+run, context);
  const received = await context.run({operation:'list'}, 'list', {silent:true});
  assert.deepEqual(JSON.parse(JSON.stringify(received)),{entries:[{
    name:'文件/member.txt',is_dir:false,encrypted:true,size_known:true,size:28,packed_size:18,crc:'01112223',
    modified:'2021-02-03',attributes:'A',method:'Deflate',created:'',accessed:'',comment:'',leaf:'member.txt',
  }]});
  assert.deepEqual(calls,['start_operation','wait_operation','take_archive_listing','forget_operation']);
  assert.equal(state.jobs.length, 1);
  assert.equal(state.jobs[0].status, 'complete');
  assert.ok(!JSON.stringify(state.jobs).includes('member.txt'));
});

test('compact directories restore the original path when adjacent rows share a parent', () => {
  const source = fs.readFileSync(path.join(__dirname, '../frontend/archive-listing.js'), 'utf8');
  const body = new TextEncoder().encode(JSON.stringify({ rows: [
    ['父\\目录\\甲.txt', 4, 2, 1],
    ['乙.txt', 12, 3, 2, 'C82F0A11'],
    ['同/层/a.txt', 4, 4, 3],
    ['b.txt', 12, 5, 4],
    ['root.txt', 4, 6, 5],
  ] }));
  const context = makeContext({ TextDecoder, body });
  const rows = vm.runInContext(source + '\nQingArchiveListing.read(body).entries', context);
  assert.deepEqual(Array.from(rows, row => row.name), [
    '父\\目录\\甲.txt', '父\\目录\\乙.txt', '同/层/a.txt', '同/层/b.txt', 'root.txt',
  ]);
  assert.deepEqual(Array.from(rows, row => row.leaf), [
    '父\\目录\\甲.txt', '父\\目录\\乙.txt', 'a.txt', 'b.txt', 'root.txt',
  ]);
  assert.equal(rows[1].crc, 'C82F0A11');
  assert.equal(rows[1].size_known, true);
});

test('clipboard export discards incomplete output and publishes only a completed selection', async () => {
  const source = fs.readFileSync(path.join(__dirname, '../frontend/app.js'), 'utf8');
  const copy = source.slice(source.indexOf('function extractPasswordRequired('),source.indexOf('function syncExtractPassword('))+source.slice(source.indexOf('function selectionContext('),source.indexOf('function checkSelectionContext('))+source.slice(source.indexOf('async function copySelectedFiles('), source.indexOf('async function run('));
  for (const failure of [null, 'extract', 'publish_clipboard_export']) {
    const calls = [], notices = [];
    const context = makeContext({
      s: {archive: 'sample.zip', entries:[{name:'nested/item.txt'}],selected: new Set(['nested/item.txt'])}, $:()=>null,
      invoke: async (name, args) => {
        calls.push(name);
        if (name === failure) throw Error(name);
        if (name === 'clipboard_directory') return 'C:\\export';
        if (name === 'publish_clipboard_export') assert.equal(args.members[0], 'nested/item.txt');
      },
      run: async (request, label, options) => {
        calls.push('extract');
        assert.equal(request.dest, 'C:\\export');
        assert.equal(options.temporaryOutput, true);
        assert.equal(request.allow_unencrypted_projection,true);
        assert.equal(request.require_selection,true);
        if (failure === 'extract') throw Error('cancelled');
      },
      toast: message => notices.push(message)
    });
    const result = vm.runInContext(copy + '\ncopySelectedFiles()', context);
    if (failure) await assert.rejects(result);
    else await result;
    assert.equal(calls.at(-1), 'discard_clipboard_export');
    assert.equal(calls.includes('publish_clipboard_export'), failure !== 'extract');
    assert.equal(notices.length, failure ? 0 : 1);
  }
});

test('native extraction follows the password preference and never saves for temporary output', async () => {
  const source = fs.readFileSync(path.join(__dirname, '../frontend/app.js'), 'utf8');
  const rememberPassword = [];
  let saveAutomatically = true;
  const context = makeContext({
    s: {jobs: []},
    passwordBook: {automaticSavingEnabled: () => saveAutomatically},
    invoke: async (command, args) => {
      if (command === 'start_operation') {
        rememberPassword.push(args.rememberPassword);
        return rememberPassword.length;
      }
      if (command === 'wait_operation') {
        return {status: 'complete', progress: {}, result: {
          files: 1, destination: 'C:/test-output', output_directory: 'C:/test-output/BUNDLE', password_book_error: 'fixture backend detail',
        }};
      }
    },
  });
  vm.runInContext(taskSource(source) + runSource(source), context);
  const request = {operation: 'extract', options: {password: 'fixture'}};
  await context.run(request, 'copy', {temporaryOutput: true, silent: true});
  await context.run(request, 'extract', {silent: true});
  saveAutomatically = false;
  await context.run(request, 'extract', {silent: true});
  await context.run({operation:'deep-extract'}, 'deep extract', {silent: true});
  assert.deepEqual(rememberPassword, [false, true, false, false]);
  assert.equal(context.s.jobs[1].outputPath, 'C:/test-output/BUNDLE');
  assert.match(context.s.jobs[1].summary, /C:\/test-output\/BUNDLE/);
  assert.match(context.s.jobs[1].summary, /解压密码未能保存到密码本/);
  assert.doesNotMatch(context.s.jobs[1].summary, /fixture/);
});

test('deep extraction with recycling reflects the actual report in task completion', async () => {
  const source = fs.readFileSync(path.join(__dirname, '../frontend/app.js'), 'utf8');
  for (const recycleError of [null, '原压缩包已保留']) {
    const result = {
      deep_session:1, finished:true, partial:false, outputs:['C:/output'],
      recycled_originals:recycleError?[]:['C:/source.zip'], recycle_error:recycleError,
    };
    const state = {jobs: []};
    const context = makeContext({
      s:state,
      invoke: async command => command==='wait_operation'?{status:'complete',progress:{},result}:1,
    });
    vm.runInContext(taskSource(source)+runSource(source),context);
    await context.run({operation:'deep-extract'},'深度解压',{silent:true,recycleAfter:true});
    assert.equal(state.jobs[0].partial,Boolean(recycleError));
    assert.equal(context.QingProgress.value(state.jobs[0]),recycleError?null:100);
  }
});

function recoveryFixture() {
  const source = fs.readFileSync(path.join(__dirname, '../frontend/app.js'), 'utf8');
  const deepSource = fs.readFileSync(path.join(__dirname, '../frontend/deep-extract.js'), 'utf8');
  const s = {jobs: [], entries: [], page: 'history', view: 'history'};
  const fields = {
    'oa-retry-id': {value: ''}, 'oa-retry-dest': {value: 'C:/second'},
    'oa-retry-conflict': {value: 'rename'},
  };
  let id = 0, reply, startError;
  const context = makeContext({
    s, window: {}, esc: String, taskError: String, btn: (label,action)=>`<button data-action="${action}">${label}</button>`,
    $: key=>fields[key], close() {}, renderInlineTask() {}, finishExtraction: async()=>{},
    archivePasswordError: () => false, extractionLocation: () => ({relative: 'source'}),
    setTimeout: () => 1, clearTimeout() {},
    invoke: async command => {
      if (command === 'start_operation') {
        if (startError) throw Error(startError);
        return ++id;
      }
      if (command === 'wait_operation') return {progress: {}, ...reply};
      assert.equal(command,'forget_operation');
    },
  });
  const workflows = source.slice(source.indexOf('async function runExtraction('),source.indexOf('async function quickExtract('));
  vm.runInContext(taskSource(source)+runSource(source)+workflows+deepSource,context);
  context.deepExtract = context.window.QingDeepExtract({
    root: {addEventListener() {}}, s, pref: {}, esc: String,
    currentReport: context.currentDeepReport, canContinue: vm.runInContext('deepCanContinue',context),
  });
  return {
    context, s, retries: vm.runInContext('ordinaryRetries',context),
    setReply(value) {reply=value;},
    failStart(message) {startError=message;},
    retryFrom(job) {fields['oa-retry-id'].value=String(job.id);return context.submitExtractionRetry();},
  };
}

test('ordinary retry hands off only after a native job starts and leaves the latest unresolved attempt retryable', async () => {
  const f = recoveryFixture(), {context,s,retries} = f;
  const request = {source:'C:/source.zip',dest:'C:/first',selected:[],sameFolder:true,overwrite:'error',password:'fixture'};
  f.setReply({status:'failed',error:'first conflict'});
  await assert.rejects(context.runExtraction(request),/first conflict/);
  const original=s.jobs[0];
  assert.equal(retries.get(original.id).password,undefined);

  f.failStart('native start failed');
  await assert.rejects(f.retryFrom(original),/native start failed/);
  assert.equal(s.jobs.length,1);
  assert.equal(original.followedBy,undefined);
  assert.equal(context.needsAttention(original),true);
  assert.match(context.jobCard(original),/data-action="extract-retry-1"/);

  f.failStart(null);
  f.setReply({status:'failed',error:'second conflict'});
  await assert.rejects(f.retryFrom(original),/second conflict/);
  const second=s.jobs[1];
  assert.equal(original.followedBy,second.id);
  assert.equal(original.status,'failed');
  assert.match(context.jobCard(original),/data-attention="false".*?[\s\S]*first conflict/);
  assert.doesNotMatch(context.jobCard(original),/data-action="extract-retry-/);
  assert.equal(context.needsAttention(second),true);
  assert.deepEqual([...retries.keys()],[second.id]);

  f.setReply({status:'cancelled',error:'operation cancelled'});
  await assert.rejects(f.retryFrom(second),/operation cancelled/);
  const cancelled=s.jobs[2];
  assert.equal(context.needsAttention(second),false);
  assert.equal(context.needsAttention(cancelled),true);
  assert.deepEqual([...retries.keys()],[cancelled.id]);

  f.setReply({status:'complete',result:{files:1,destination:'C:/second/source'}});
  await f.retryFrom(cancelled);
  assert.equal(s.jobs[3].outputPath,'C:/second/source');
  assert.ok(s.jobs.every(job=>!context.needsAttention(job)));
  assert.equal(retries.size,0);
});

test('deep recovery follows the latest attempt and preserves historical paths after completion or end of session', async () => {
  for(const endSession of [false,true]){
    const f=recoveryFixture(),{context:c,s}=f;
    const pending={deep_session:19,finished:false,partial:true,outputs:['C:/saved'],recovery_path:'C:/recovery',
      pending:[{node:3,name:'inner.zip',reason:'需要密码'}]};
    const start={operation:'deep-extract',path:'C:/outmost.zip'};
    const resume={operation:'deep-resume',deep_session:19};
    f.setReply({status:'complete',result:pending});
    await c.run(start,'深度解压');
    const original=s.jobs[0];
    assert.equal(c.currentDeepReport(19),pending);
    assert.match(c.jobCard(original),/输入密码并继续/);

    f.failStart('backend unavailable');
    await assert.rejects(c.run(resume,'继续深度解压'),/backend unavailable/);
    assert.equal(original.followedBy,undefined);
    assert.equal(c.currentDeepReport(19),pending);
    assert.equal(c.needsAttention(original),true);

    f.failStart(null);
    f.setReply({status:'failed',error:'请先提高限制'});
    await assert.rejects(c.run(resume,'继续深度解压'),/请先提高限制/);
    const failed=s.jobs[1];
    assert.equal(failed.deep,undefined);
    assert.equal(c.currentDeepReport(19),pending);
    assert.equal(c.needsAttention(original),false);
    assert.equal(c.needsAttention(failed),true);
    const failedCard=c.jobCard(failed),previousCard=c.jobCard(original);
    assert.match(failedCard,/data-state="failed">失败/);
    assert.match(failedCard,/data-deep-action="manage"/);
    assert.doesNotMatch(previousCard,/data-deep-action="manage"/);
    assert.match(previousCard,/部分完成/);
    assert.match(previousCard,/C:\/saved/);
    assert.match(previousCard,/C:\/recovery/);

    const updated={...pending,pending:[],publish_error:'已有同名文件'};
    f.setReply({status:'complete',result:updated});
    await c.run(resume,'继续深度解压');
    const latest=s.jobs[2];
    assert.equal(c.currentDeepReport(19),updated);
    assert.equal(c.needsAttention(failed),false);
    assert.match(c.jobCard(latest),/处理保存冲突/);
    assert.match(c.jobCard(latest),/data-deep-action="recovery"/);
    assert.doesNotMatch(c.jobCard(failed),/data-deep-action="manage"/);

    const final=endSession?{...updated,session_closed:true}:{deep_session:19,finished:true,outputs:['C:/saved']};
    f.setReply({status:'complete',result:final});
    await c.run({operation:endSession?'deep-discard':'deep-resume',deep_session:19},'完成深度解压');
    assert.equal(c.currentDeepReport(19),undefined);
    assert.ok(s.jobs.every(job=>!c.needsAttention(job)));
    assert.ok(s.jobs.every(job=>!c.jobCard(job).includes('data-deep-action="manage"')));
    if(endSession){
      assert.match(c.jobCard(s.jobs.at(-1)),/会话已结束/);
      assert.match(c.jobCard(s.jobs.at(-1)),/data-deep-action="recovery"/);
    }
  }
});

test('an updated history row preserves focus in the original card or on the filter when it becomes hidden', () => {
  const source=fs.readFileSync(path.join(__dirname,'../frontend/app.js'),'utf8');
  const update=source.slice(source.indexOf('function renderHistoryJob('),source.indexOf('function renderProgress('));
  for(const attentionOnly of [false,true]){
    const focused=[],active={tagName:'BUTTON',dataset:{deepAction:'manage',session:'19'}};
    const node={dataset:{attention:'false'},querySelector:()=>null,childNodes:[]};
    const card={
      dataset:{attention:'true'},contains:value=>value===active,
      querySelector:()=>null,querySelectorAll:()=>[],replaceChildren(){},
      getClientRects(){return attentionOnly&&this.dataset.attention==='false'?[]:[{}];},
      focus:()=>focused.push('card'),
    };
    const filter={focus:()=>focused.push('filter')},inserted=[];
    const list={insertAdjacentHTML:(where,html)=>inserted.push([where,html])};
    const context=makeContext({
      s:{page:'history'},overlay:{hidden:true},jobCard:job=>`<div>${job.id}</div>`,
      $:id=>id==='oa-history-attention'?filter:list,
      main:{querySelector:selector=>selector.includes('"1"')?card:null},
      document:{activeElement:active,createElement:()=>({content:{firstElementChild:node}})},
      render:()=>assert.fail('should not recreate existing history'),
    });
    vm.runInContext(update,context);
    context.renderHistoryJob({id:1});
    assert.deepEqual(focused,[attentionOnly?'filter':'card']);
    context.renderHistoryJob({id:2});
    assert.deepEqual(inserted,[['afterbegin','<div>2</div>']]);
    assert.equal(focused.length,1);
  }
});

test('partial moves retain counts and the backend reason in task history', async () => {
  const source=fs.readFileSync(path.join(__dirname,'../frontend/app.js'),'utf8');
  const run=taskSource(source)+runSource(source);
  for(const reason of [null,'目标的数据流已改变，保留来源']) {
    const result={moved:2,copied:1,retained_sources:['C:/source/a'],retained_reasons:reason?[reason]:[]};
    const state={jobs:[]};let forgotten=false;
    const context=makeContext({s:state,invoke:async command=>{
      if(command==='wait_operation')return {status:'complete',progress:{},result};
      if(command==='forget_operation')forgotten=true;
      return 1;
    }});
    vm.runInContext(run,context);
    assert.equal(await context.run({operation:'fs-move'},'移动文件',{silent:true}),result);
    assert.ok(forgotten);assert.match(state.jobs[0].summary,/已移动 2 项/);
    assert.match(state.jobs[0].summary,/1 个来源仍保留/);
    assert.match(state.jobs[0].summary,/目标副本已保留/);
    if(reason)assert.ok(state.jobs[0].summary.includes(reason));
    assert.equal(state.jobs[0].partial,true);
    Object.assign(context,{esc:String,shellQueueStatus:()=>'',btn:()=>''});
    const card=context.jobs();assert.match(card,/部分完成/);assert.ok(!card.includes('已完成'));
    if(reason)assert.ok(card.includes(reason));
    vm.runInContext(historySource(source),context);
    const history=context.historyPage();assert.match(history,/部分完成/);assert.ok(!history.includes('已完成'));
    if(reason)assert.ok(history.includes(reason));
  }
});


test('directory content merge shows retained metadata in both task presentations',async()=>{
 const source=fs.readFileSync(path.join(__dirname,'../frontend/app.js'),'utf8');
 const result={copied:3,retained_sources:[],metadata_not_merged:['C:/source/folder']};const state={jobs:[]};
 const context=makeContext({s:state,esc:String,shellQueueStatus:()=>'',btn:()=>'',invoke:async command=>command==='wait_operation'?{status:'complete',progress:{},result}:1});
 vm.runInContext(taskSource(source)+runSource(source),context);
 assert.equal(await context.run({operation:'fs-copy'},'复制文件',{silent:true}),result);
 vm.runInContext(historySource(source),context);
 for(const name of ['jobs','historyPage']){
  const html=context[name]();assert.match(html,/部分完成/);assert.match(html,/已复制 3 个文件/);assert.match(html,/附加数据未合并/);assert.ok(html.includes('C:/source/folder'));
 }
});


test('access-time warnings survive task cleanup without marking archive data failed',async()=>{
 const source=fs.readFileSync(path.join(__dirname,'../frontend/app.js'),'utf8');
 for(const uncertain of [false,true]){
  const result={outputs:['C:/out.zip'],input_atime:{applied_handles:1,unavailable_handles:0,unconfirmed_sources:uncertain?1:0,warnings:uncertain?[{source:'C:/input.txt',phase:'alternate_stream_proof'}]:[]}};
  const state={jobs:[]};const context=makeContext({s:state,QingInputAtime:require('../frontend/input-atime.js'),esc:String,shellQueueStatus:()=>'',btn:()=>'',invoke:async command=>command==='wait_operation'?{status:'complete',progress:{},result}:1});
  vm.runInContext(taskSource(source)+runSource(source),context);
  await context.run({operation:'create'},'新建压缩文件',{silent:true});
  assert.equal(state.jobs[0].partial,false);
  vm.runInContext(historySource(source),context);
  for(const name of ['jobs','historyPage']){
   const html=context[name]();assert.match(html,/已完成/);assert.ok(!html.includes('部分完成'));
   assert.equal(html.includes('部分来源文件的访问时间保护无法逐项确认。'),uncertain);
   assert.equal(html.includes('C:/input.txt'),uncertain);
   assert.ok(!html.includes('读取句柄'));
  }
 }
});

test('batch count excludes failed integrity and advances the next job from the completed steps',async()=>{
 const source=fs.readFileSync(path.join(__dirname,'../frontend/app.js'),'utf8');
 const state={jobs:[]}, batch={done:0,total:3};
 let valid=true;
 const context=makeContext({s:state,invoke:async name=>name==='wait_operation'?{status:'complete',progress:{},result:{valid}}:1});
 vm.runInContext(taskSource(source)+runSource(source),context);
 await context.run({operation:'test'},'a',{silent:true,batch});
 valid=false;
 await context.run({operation:'test'},'b',{silent:true,batch});
 valid=true;
 await context.run({operation:'test'},'c',{silent:true,batch});
 const values=state.jobs.map(require('../frontend/progress.js').value);
 assert.deepEqual(values,[33,null,66]);
 assert.equal(batch.done,2);
 Object.assign(context,{esc:String,btn:()=>''});
 const lastCard=context.jobCard(state.jobs[2]);
 assert.match(lastCard,/完整性检查通过/);
 assert.doesNotMatch(lastCard,/100%|data-job-progress/);
 assert.doesNotMatch(lastCard,/总进度|66%/);
});

test('queued archive progress appears only for a slow listing and can cancel it', async () => {
  const source = fs.readFileSync(path.join(__dirname, '../frontend/app.js'), 'utf8');
  const cancel = source.split('\n').find(line => line.startsWith("case'canceljob':"));
  const scenario = () => {
    const s = {jobs: [], view: 'home'};
    const rendered = [], timers = new Map(), commands = [];
    let ready, settle;
    const waiting = new Promise(resolve => { ready = resolve; });
    const reply = new Promise(resolve => { settle = resolve; });
    const context = makeContext({
      s, overlay: {hidden: true, dataset: {}}, shellQueueRunning: false, $: () => null,
      setTimeout(fn, delay) { timers.set(delay, fn); return delay; },
      clearTimeout(id) { timers.delete(id); },
      close() {}, render() { rendered.push(s.view); },
      renderProgress() {}, renderInlineTask() {},
      QingArchiveListing: {read: listing => listing},
      invoke: async (name, args) => {
        commands.push([name, args]);
        if (name === 'start_operation') return 11;
        if (name === 'wait_operation') { ready(); return reply; }
        if (name === 'take_archive_listing') return {entries: []};
      },
    });
    vm.runInContext(taskSource(source)+runSource(source)+
      `async function cancelJob(){switch('canceljob'){${cancel}}}`, context);
    return {
      context, s, rendered, timers, commands, waiting, settle,
      result: context.run({operation: 'list'}, '打开压缩包', {deferProgress: true}),
    };
  };

  const fast = scenario();
  await fast.waiting;
  assert.deepEqual(fast.rendered, []);
  fast.settle({status: 'complete', progress: {}});
  assert.deepEqual((await fast.result).entries, []);
  assert.deepEqual(fast.rendered, []);
  assert.equal(fast.timers.size, 0);

  const failed = scenario();
  await failed.waiting;
  failed.settle({status: 'failed', error: 'archive error', progress: {}});
  await assert.rejects(failed.result, /archive error/);
  assert.deepEqual(failed.rendered, []);
  assert.equal(failed.timers.size, 0);

  const slow = scenario();
  await slow.waiting;
  const showProgress = slow.timers.get(180);
  slow.timers.delete(180);
  showProgress();
  assert.deepEqual(slow.rendered, ['jobs']);
  await slow.context.cancelJob();
  assert.equal(slow.commands.find(([name]) => name === 'cancel_operation')[1].id, 11);
  slow.settle({status: 'complete', progress: {}});
  await assert.rejects(slow.result, /operation cancelled/);
  assert.equal(slow.s.active, null);
});

test('a native retained-output receipt survives error translation and identifies the actual output folder',()=>{
  const source=fs.readFileSync(path.join(__dirname,'../frontend/app.js'),'utf8');
  const context=makeContext({});
  vm.runInContext(taskSource(source),context);
  for(const status of ['failed','cancelled']){
    const job={operation:'extract',background:true};
    const progress={phase:'decoding',partial_output:{retained:17,destination:'D:/chosen',cleanup_incomplete:true}};
    context.updateJobProgress(job,{status,error:'archive CRC verification failed',progress});
    assert.equal(context.jobStatus(job),'部分完成');
    assert.equal(job.partial,true);
    assert.equal(job.outputPath,'D:/chosen');
    assert.equal(job.partialOutput.retained,17);
    assert.match(job.summary,/17.*未能清理.*检查/);
    const privateJob={operation:'extract',background:false};
    context.updateJobProgress(privateJob,{status,error:'cancelled',progress});
    assert.equal(privateJob.outputPath,undefined);
  }
});

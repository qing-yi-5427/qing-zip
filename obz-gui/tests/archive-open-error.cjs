const assert=require('node:assert/strict'),fs=require('node:fs'),vm=require('node:vm'),test=require('node:test');
const source=fs.readFileSync(require('node:path').join(__dirname,'../frontend/app.js'),'utf8');
const context={};vm.createContext(context);
vm.runInContext(source.slice(source.indexOf('function archiveDirectoryError('),source.indexOf('function openDialog(')),context);
test('encrypted directory asks for a password instead of exposing console cancellation',()=>{
 const result=context.archiveOpenMessage('archive engine failed (255): Enter password (will not be echoed): Break signaled');
 assert.match(result,/目录已加密/);assert.doesNotMatch(result,/255|Break/);
});
test('wrong supplied password is distinguishable from a missing password',()=>{
 assert.match(context.archiveOpenMessage('ERROR: Wrong password?',true),/密码不正确/);
 assert.match(context.archiveOpenMessage('Enter password:',true),/检查密码/);
 assert.match(context.archiveOpenMessage('incorrect password or damaged encrypted archive',true),/或加密压缩包已损坏/);
});
test('ordinary corruption and cancellation errors remain visible',()=>{
 for(const message of ['CRC failed','operation cancelled','Cannot open C:\\password.zip as archive'])
  assert.equal(context.archiveOpenMessage('Error: '+message),message);
});
test('opening a later numbered archive names the first volume and distinguishes a missing one',()=>{
 vm.runInContext(source.slice(source.indexOf('function taskError('),source.indexOf('function showPreservationNotice(')),context);
 for(const translate of [context.archiveOpenMessage,context.taskError]){
  assert.equal(translate('Error: open the first archive volume: 假期.ZIP.001'),'请打开同一文件夹里的第一卷 假期.ZIP.001。');
  assert.match(translate('missing archive volume: 假期.7z.001'),/缺少：假期\.7z\.001/);
 }
});
test('corrupt ZIP recovery targets the failed path and clears an obsolete offer',()=>{
 const button={hidden:true,dataset:{}};
 context.overlay={querySelector:()=>button};
 vm.runInContext(source.slice(source.indexOf('function taskError('),source.indexOf('function showPreservationNotice(')),context);
 const failed='C:\\fixture\\bad.zip';
 context.offerRepairAfterOpenFailure(failed,Error('Cannot open as archive'));
 assert.equal(button.hidden,false);
 assert.equal(button.dataset.failedPath,failed);
 for(const [path,error] of [
  [failed,'wrong password'],[failed,'operation cancelled'],[failed,'missing archive volume: bad.z02'],
  [failed,context.archiveOpenMessage('missing archive volume: bad.z02')],['C:\\fixture\\bad.7z','Cannot open as archive'],['','']
 ]){
  context.offerRepairAfterOpenFailure(path,Error(error));
  assert.equal(button.hidden,true);
  assert.equal(button.dataset.failedPath,'');
 }
});

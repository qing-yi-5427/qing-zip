const assert = require('node:assert/strict');
const test = require('node:test');
const fs = require('node:fs');
const vm = require('node:vm');

const source = fs.readFileSync(require.resolve('../frontend/app.js'), 'utf8');
const catalog = source.slice(source.indexOf('const toolCatalog='), source.indexOf('function toolPage()'));

test('returning to a filtered toolbox matches only the named tools and their descriptions', () => {
  const state = {};
  const context = vm.createContext({s:state, esc:String, icon:()=>'', btn:()=>''});
  vm.runInContext(catalog,context);
  for (const [query,expected] of [
    ['密码',['password-book','recover-tool']],
    [' ZIP  修复 ',['repair-tool']],
    ['校验文件大小',[]],
    ['校验',['checksum-tool','checksum-manifest']],
    ['右键',['shell-settings']],
    ['RAR',['recovery-rar-tool','capabilities']],
    ['REV',['recovery-rar-tool']],['恢复 RAR',['recovery-rar-tool']],
    ...['sha-256','SHA256'].map(term=>[term,['checksum-tool','checksum-manifest']]),
    ...['MD5','哈希','校验值'].map(term=>[term,['checksum-tool']]),
  ]) {
    state.toolQuery=query;
    const html = context.toolbox();
    const cards = [...html.matchAll(/<button type="button" class="oa-toolcard"\s+([^>]+)>/g)];
    const visible = cards.filter(([,attrs]) => !/\bhidden\b/.test(attrs));
    assert.deepEqual(visible.map(([,attrs])=>attrs.match(/aria-labelledby="oa-tool-([^"]+)"/)[1]),expected);
    assert.equal(html.includes('id="oa-tool-empty" hidden'),expected.length>0);
  }
  state.toolQuery='分卷';
  const markup=context.toolbox();
  assert.match(markup,/data-action="volume-create" id="oa-volume-create" *>.*创建分卷压缩包/);
  assert.match(markup,/id="oa-tool-empty" hidden/);
});

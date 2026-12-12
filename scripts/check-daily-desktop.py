"""Exercise everyday workflows in a packaged x64 GUI on a private Windows desktop.

All inputs, destinations, passwords and WebView settings are disposable.
No mouse input or clipboard operation is sent to the interactive desktop.
"""
import argparse
import base64
import contextlib
import io
import json
from pathlib import Path
import runpy
import statistics
import subprocess
import tarfile
import tempfile
import time
import zipfile

from websockets.sync.client import connect

desktop = runpy.run_path(str(Path(__file__).with_name('compare-slim-desktop.py')))


def require(ok, why):
    if not ok:
        raise AssertionError(why)


@contextlib.contextmanager
def launch(exe, archive, profile, results):
    version = desktop['identify'](exe)['version']
    record = {'version': version}
    results['launches'].append(record)
    with desktop['private_process'](exe, archive, profile, [version], record, reuse=profile.exists()) as (proc, desk, pid, _):
        url = desktop['endpoint'](profile / 'webview', proc)
        with connect(url, proxy=None, open_timeout=5, close_timeout=2, max_size=2**25) as sock:
            page = desktop['Page'](sock, desk, pid)
            page.wait('Boolean(document.querySelector("button[data-entry]"))')
            page.settle()
            record['viewport'] = page.js('[innerWidth,innerHeight,devicePixelRatio]')
            try:
                yield page
            except Exception:
                print(page.js("document.body.innerText.slice(-1200)"))
                raise


def click(page, selector):
    page.settle()
    item = 'document.querySelector(' + json.dumps(selector) + ')'
    page.wait(f'!!{item} && !{item}.disabled')
    page.js(item + '.click()')


def action(page, key):
    click(page, f'[data-action="{key}"]')


def fill(page, key, value, event='input'):
    page.js(f"""(()=>{{const el=document.getElementById({json.dumps(key)});
        el.value={json.dumps(str(value))};
        el.dispatchEvent(new Event('{event}',{{bubbles:true}}))}})()""")


def shot(page, out, name):
    page.settle()
    data = page.call('Page.captureScreenshot', format='png', captureBeyondViewport=False)
    (out / (name + '.png')).write_bytes(base64.b64decode(data['data']))


def wait_file(file):
    deadline = time.monotonic()+12
    while not file.is_file() and time.monotonic() < deadline:
        time.sleep(.025)
    require(file.is_file(), str(file))


def complete(page):
    page.wait("document.querySelector('#oa-task-phase')?.textContent.includes('已完成') || document.querySelector('#oa-task-toggle')?.innerText.includes('已完成') || "
              "document.querySelector('.oa-compression-results')?.innerText.includes('检查通过')")
    page.settle()


def ordinary(exe, here, out, results):
    profile = here / 'ordinary'
    first, second = here/'first.zip', here/'second.zip'
    for file in (first, second):
        with zipfile.ZipFile(file, 'w') as z:
            z.writestr('交接清单.txt', file.stem)
    target = here/'second'/'交接清单.txt'
    target.parent.mkdir()
    target.write_bytes(b'independent')
    with launch(exe, first, profile, results) as p:
        action(p, 'extract-menu')
        action(p, 'extract-standard')
        fill(p, 'qa-conflict', 'overwrite', 'change')
        action(p, 'startextract')
        wait_file(here/'first'/'交接清单.txt')
        complete(p)
        require(p.js("JSON.parse(localStorage.getItem('qing-preferences')).overwrite")== 'error',
                'single-use replace persisted')
        p.js("""(()=>{const key='qing-preferences',v=JSON.parse(localStorage.getItem(key));
                    v.overwrite='overwrite';localStorage.setItem(key,JSON.stringify(v))})()""")
    with launch(exe, second, profile, results) as p:
        action(p, 'quick-extract')
        p.wait("!!document.querySelector('#oa-retry-conflict')")
        p.wait("document.querySelector('#oa-retry-file-list')?.innerText.includes('交接清单.txt')")
        require(target.read_bytes() == b'independent', 'existing file was lost')
        shot(p, out, 'conflict')
        fill(p, 'oa-retry-conflict', 'rename', 'change')
        action(p, 'extract-retry-submit')
        actual=target.with_name('交接清单 (1).txt')
        wait_file(actual)
        complete(p)
        require(target.read_bytes()==b'independent' and actual.read_bytes()==b'second','rename')
        p.wait("document.body.innerText.includes('交接清单 (1).txt')")
        shot(p, out, 'receipt')
        results['overwrite'] = 'same setting, restart with old overwrite, conflict, rename verified'


def selected(exe, here, out, results):
    archive=here/'project.tar.gz'
    with tarfile.open(archive,'w:gz') as tar:
        member=tarfile.TarInfo('./project/readme.txt')
        member.size=5
        tar.addfile(member,io.BytesIO(b'hello'))
    with launch(exe, archive, here/'selected', results) as p:
        click(p,'[data-select]')
        action(p,'extract-menu')
        action(p,'extract-standard')
        location=here/'output'
        fill(p,'qa-destination',location)
        expected=location/'project'
        preview=p.js("document.querySelector('#oa-expected-output').innerText")
        require(preview==str(expected),preview)
        action(p,'startextract')
        wait_file(expected/'readme.txt')
        require((expected/'readme.txt').read_bytes()==b'hello','selected content')
        complete(p)
        results['selected'] = 'smart projected folder and output match'


def mapped(exe, here, results):
    archive=here/'mapped.zip'
    with zipfile.ZipFile(archive,'w') as z:
        z.writestr('a?.txt',b'mapped')
        z.writestr('同事.txt',b'other')
    output=here/'output'
    target=output/'mapped'/'a_.txt'
    target.parent.mkdir(parents=True)
    target.write_bytes(b'original')
    with launch(exe,archive,here/'profile',results) as p:
        action(p,'app-menu')
        click(p,'[data-menu="view"]')
        action(p,'codepage')
        fill(p,'oa-codepage','65001','change')
        p.wait("document.querySelector('#oa-codepage-status').textContent.includes('预览文件名 ·')")
        require(p.js("document.querySelector('#oa-codepage-names').innerText.includes('同事.txt')"),'code page')
        action(p,'close')
        click(p,'[data-select="a?.txt"]')
        action(p,'extract-menu')
        action(p,'extract-standard')
        fill(p,'qa-destination',output)
        fill(p,'qa-conflict','skip','change')
        p.wait("!!document.querySelector('#oa-expected-output').dataset.path")
        require(p.js("document.querySelector('#oa-expected-output').dataset.path")==str(target),'mapped path')
        action(p,'startextract')
        click(p,'button[data-action^="extract-retry-"]')
        p.wait("!!document.querySelector('#oa-retry-output').dataset.path")
        require(p.js("document.querySelector('#oa-retry-output').dataset.path")==str(target),'retry path')
        action(p,'extract-retry-submit')
        actual=target.with_name('a_ (1).txt')
        wait_file(actual)
        require(target.read_bytes()==b'original' and actual.read_bytes()==b'mapped','retry')
        require(not target.with_name('同事.txt').exists(),'unselected output')
        results['mapped']='code page preview, mapped path, skipped original member and retry verified'


def edit(exe, here, results):
    archive=here/'edit.zip'
    with zipfile.ZipFile(archive,'w') as z:
        z.writestr('空目录/',b'')
        z.writestr('keep.txt',b'preserved')
    with launch(exe, archive, here/'edit-profile', results) as p:
        click(p,'[data-select="空目录/"]')
        action(p,'delete')
        action(p,'delete-submit')
        p.wait("!document.querySelector('[data-select=\"空目录/\"]') && !!document.querySelector('[data-select=\"keep.txt\"]')")
        with zipfile.ZipFile(archive) as z:
            require(z.namelist()==['keep.txt'] and z.read('keep.txt')==b'preserved','delete')
        results['edit']='empty folder removed, sibling byte verified'

def create(exe, here, out, results):
    sources=[]
    for city in ['上海','北京']:
        folder=here/city/'photos'
        (folder/'空目录').mkdir(parents=True)
        (folder/'内容.txt').write_text(city,encoding='utf-8')
        (folder.parent/'不要打包.txt').write_text('other')
        sources.append(str(folder))
    base=here/'base.zip'
    with zipfile.ZipFile(base,'w') as z:
        z.writestr('base.txt',b'1')
    with launch(exe,base,here/'create',results) as p:
        for fmt in ['zip','7z']:
            action(p,'compress')
            fill(p,'qa-inputs','\n'.join(sources))
            fill(p,'qa-format',fmt,'change')
            p.wait('!document.getElementById("oa-source-parents").hidden')
            if fmt=='zip':
                shot(p,out,'sources')
            click(p,'#oa-source-parents')
            file=here/('both.'+fmt)
            fill(p,'oa-save-folder',file.parent)
            fill(p,'qa-save',file.name)
            if fmt=='zip':
                shot(p,out,'resolved')
            action(p,'startcompress')
            wait_file(file)
            p.wait("document.body.innerText.includes('检查通过')")
            if fmt=='zip':
                with zipfile.ZipFile(file) as z:
                    require(z.testzip() is None, 'bad CRC')
                    for city in ['上海','北京']:
                        require(z.read(city+'/photos/内容.txt').decode()==city,city)
                        require(city+'/photos/空目录/' in z.namelist(), 'empty directory')
                    require(not any('不要打包' in f for f in z.namelist()),'sibling published')
            else:
                ref = next((exe.parent/'runtime').rglob('7z.exe'))
                target=here/'check-seven'
                subprocess.run([str(ref),'x','-y','-o'+str(target),str(file)],
                               check=True,stdout=subprocess.DEVNULL,creationflags=subprocess.CREATE_NO_WINDOW)
                for city in ['上海','北京']:
                    require((target/city/'photos'/'内容.txt').read_text(encoding='utf-8')==city,city)
                    require((target/city/'photos'/'空目录').is_dir(), 'empty directory')
                require(not list(target.rglob('不要打包.txt')), 'sibling published')
            results[fmt]='both branches preserved, unselected siblings excluded'
        p.call('Emulation.setDeviceMetricsOverride',width=780,height=620,deviceScaleFactor=1,mobile=False)
        action(p,'compress')
        action(p,'compression-advanced')
        p.settle()
        p.wait("""(()=>{const panel=document.querySelector('#oa-compression-advanced');
            return !panel.hidden && panel.getBoundingClientRect().top+30 <
            panel.closest('.oa-dialog-body').getBoundingClientRect().bottom})()""")
        shot(p,out,'small-advanced')
        results['advanced_visible']=True
        action(p,'close')


def password(exe, here, results):
    archive=here/'protected.zip'
    source=here/'test.txt'
    source.write_bytes(b'fixture')
    secret='isolated-fixture-only'
    subprocess.run([str(exe.with_name('obz.exe')),'create',str(archive),str(source),
                    '--format','zip','--encryption','AES256','--password-stdin'],
                   input=secret+'\n',text=True,capture_output=True,timeout=90,check=True,
                   creationflags=subprocess.CREATE_NO_WINDOW)
    profile=here/'profile'
    for remember in (False,True):
        with launch(exe,archive,profile,results) as p:
            action(p,'extract-menu')
            action(p,'extract-standard')
            folder=here/('save' if remember else 'skip')
            fill(p,'qa-destination',folder)
            p.wait("!document.querySelector('#qa-extract-password').disabled")
            require(not p.js("document.querySelector('#oa-save-password').checked"),'implicit opt-in')
            if remember:
                click(p,'#oa-save-password')
            fill(p,'qa-extract-password',secret)
            action(p,'startextract')
            wait_file(folder/'protected'/'test.txt')
            complete(p)
            require((folder/'protected'/'test.txt').read_bytes()==b'fixture','encrypted content')
            require((profile/'local/OpenBandiZip/passwords.dpapi').is_file()==remember,'unexpected password save')
            require(not p.js("document.body.innerText.includes("+json.dumps(secret)+")"),'visible secret')
    results['password']='default off, opt-in saved only to isolated profile'


def sources(exe, here, results):
    archive=here/'test.zip'
    with zipfile.ZipFile(archive,'w') as z:
        z.writestr('note.txt',b'fixture')
    with launch(exe,archive,here/'profile',results) as p:
        action(p,'compress')
        paths=[str(here/'a.txt'),str(here/'b.txt')]
        fill(p,'qa-inputs','\n'.join(paths))
        click(p,'#oa-source-manage')
        click(p,'[data-source-index="0"]')
        fill(p,'qa-save','保留我的包名.zip')
        fill(p,'qa-inputs','\n'.join(paths+[str(archive)]))
        require(p.js("document.querySelector('[data-source-index=\"0\"]').checked"),'selection reset')
        require(p.js("document.querySelector('#qa-save').value")=='保留我的包名.zip','name reset')
        elapsed=[]
        for step in range(5):
            elapsed.append(p.js("""(()=>{const el=document.getElementById('qa-inputs');
                el.value=Array.from({length:3000},(_,i)=>'C:/sample/group'+i+'/source'+i+'.txt').join('\\n');
                const start=performance.now();
                el.dispatchEvent(new Event('input',{bubbles:true}));
                document.querySelector('#oa-sources').getBoundingClientRect();
                return Math.round((performance.now()-start)*100)/100})()"""))
        visible=p.js("document.querySelectorAll('[data-oa-source]').length")
        require(0<visible<50,visible)
        results['source_3000']={'ms':elapsed,'median':statistics.median(elapsed),'visible':visible}
        action(p,'close')


def search(exe, here, results):
    archive=here/'many.zip'
    with zipfile.ZipFile(archive,'w') as z:
        for i in range(100000):
            z.writestr('album-%03d/img-%05d.txt'%(i%100,i),b'x')
    results['search']=[]
    for run in range(3):
        with launch(exe,archive,here/f'search-{run}',results) as p:
            row=[]
            for term in ['img','img-0','img-00','img-000','']:
                handler=p.js("""(()=>{const el=document.getElementById('qa-search');
                    el.value="""+json.dumps(term)+""";
                    window.startSearch=performance.now();
                    el.dispatchEvent(new Event('input',{bubbles:true}));
                    document.getElementById('qa-rows').getBoundingClientRect();
                    return performance.now()-window.startSearch;})()""")
                elapsed=p.wait("""(()=>{if(document.getElementById('qa-search').matches('[aria-busy]'))return null;
                    document.getElementById('qa-rows').getBoundingClientRect();
                    return performance.now()-window.startSearch;})()""")
                status=p.js("document.getElementById('oa-search-count').innerText")
                if term:
                    require(str(100000//(10**max(0,len(term)-4))) in status,status)
                row.append([term,round(handler,2),round(elapsed,2)])
            fill(p,'qa-search','img-9')
            fill(p,'qa-search','img-12345')
            p.wait("document.querySelector('[data-entry=\"album-045/img-12345.txt\"]')!==null")
            require(p.js("document.getElementById('qa-rows').childElementCount")==1,'stale results')
            cancelled=p.js("""(()=>{const el=document.getElementById('qa-search');
                const send=term=>{el.value=term;el.dispatchEvent(new Event('input',{bubbles:true}))};
                send('');send('album-');
                const pending=el.hasAttribute('aria-busy');
                el.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true,cancelable:true}));
                return pending&&!el.value&&!el.hasAttribute('aria-busy')})()""")
            require(cancelled,'Esc did not cancel pending initial query')
            p.settle()
            require(p.js("document.getElementById('oa-search-results').hidden"),'stale results after Escape')
            results['search'].append(row)
    results['first_input_ms']=statistics.median(run[0][1] for run in results['search'])
    results['first_results_ms']=statistics.median(run[0][2] for run in results['search'])


@contextlib.contextmanager
def temporary_samples():
    scratch = tempfile.TemporaryDirectory(prefix='qing-daily-')
    try:
        yield scratch.name
    finally:
        # WebView2 helper processes can hold their private metrics file briefly.
        for attempt in range(20):
            try:
                scratch.cleanup()
                break
            except PermissionError:
                if attempt == 19:
                    raise
                time.sleep(.25)


def main():
    parser=argparse.ArgumentParser()
    parser.add_argument('--exe',type=Path,required=True)
    parser.add_argument('--out',type=Path,required=True)
    parser.add_argument('--cases',nargs='+',default=['ordinary','selected','mapped','edit','create','password','sources','search'])
    args=parser.parse_args()
    exe=args.exe.resolve(strict=True)
    args.out.mkdir(parents=True,exist_ok=True)
    results={'launches':[],'dll_sha256':desktop['digest'](exe.with_name('qing_zip_app.dll'))}
    with temporary_samples() as name:
        for case in args.cases:
            here=Path(name)/case
            here.mkdir()
            try:
                if case in ['edit','search','password','sources','mapped']:
                    {'mapped':mapped,'edit':edit,'search':search,'password':password,'sources':sources}[case](exe,here,results)
                else:
                    {'ordinary':ordinary,'selected':selected,'create':create}[case](exe,here,args.out,results)
                print(case,'OK',flush=True)
            finally:
                (args.out/'desktop.json').write_text(json.dumps(results,ensure_ascii=False,indent=2)+'\n',encoding='utf-8')


if __name__=='__main__':
    main()

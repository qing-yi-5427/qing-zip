"""Check the packaged title-bar menu and row popup on a private Windows desktop.

Uses a temporary profile, ordinary ZIP and CDP keyboard/pointer events. Windows
display and high contrast settings are never changed. Requires pywin32 and Playwright.
"""
import argparse
import hashlib
import io
import json
from pathlib import Path
import runpy
import shutil
import tarfile
import tempfile
import time
import zipfile

from playwright.sync_api import expect

desktop = runpy.run_path(str(Path(__file__).with_name("check-nested-multi-layer.py")))


def verify(page, archive, output, report):
    trigger = page.locator('[data-action="app-menu"]')
    popup = page.locator('#oa-menu')
    panel = popup.locator('.oa-command-flyout')
    overlay = page.locator('#qa-overlay')
    keyboard = page.keyboard
    press = keyboard.press
    primary = popup.locator('.oa-command-list')
    client = page.context.new_cdp_session(page)

    def size(width, height, scale=1):
        client.send('Emulation.setDeviceMetricsOverride', {
            'width': width, 'height': height, 'deviceScaleFactor': scale, 'mobile': False,
        })
        page.wait_for_timeout(200)

    def capture(name):
        page.wait_for_timeout(220)
        geometry = page.evaluate("""() => {
          const box = document.querySelector('#oa-menu');
          const visible = el => el.getClientRects().length;
          const rect = el => {
            const r = el.getBoundingClientRect();
            return {x:r.x,y:r.y,right:r.right,bottom:r.bottom,width:r.width,height:r.height,
              fits:r.left>=0&&r.top>=0&&r.right<=innerWidth+.5&&r.bottom<=innerHeight+.5,
              scrollY:el.scrollHeight-el.clientHeight,scrollX:el.scrollWidth-el.clientWidth};
          };
          return {
            viewport:[innerWidth,innerHeight,devicePixelRatio],
            panels:[box,...box.querySelectorAll('.oa-command-list,.oa-command-flyout')].filter(visible).map(rect),
            labels:[...box.querySelectorAll('button')].filter(visible).map(b=>b.innerText),
            overflow:[...box.querySelectorAll('.oa-command-label')].filter(visible)
                         .filter(n=>n.scrollWidth>n.clientWidth+1).map(el=>el.innerText),
            forced:matchMedia('(forced-colors:active)').matches,
            reduced:matchMedia('(prefers-reduced-motion:reduce)').matches,
            focus:document.activeElement.outerHTML.slice(0,140)
          } }""")
        report["states"][name] = geometry
        page.screenshot(path=output / (name + '.png'), scale='css')
        assert geometry['labels'] and not geometry['overflow'], geometry
        assert all(r['fits'] for r in geometry['panels']), geometry
        # The container's overflow includes the flyout. Only its lists scroll.
        assert all(r['scrollX'] <= 1 for r in geometry['panels'][1:]), geometry
        if geometry['viewport'][1] >= 620:
            assert all(r['scrollY'] <= 1 for r in geometry['panels'][1:]), geometry

    def command(name):
        return popup.locator('[data-action="' + name + '"]')

    def group(name):
        return primary.locator('[data-menu="' + name + '"]')

    def closed(focus=True):
        expect(popup).to_be_hidden()
        expect(trigger).to_have_attribute('aria-expanded', 'false')
        if focus:
            expect(trigger).to_be_focused()

    def from_keyboard(name):
        press('Home')
        for _ in range(primary.locator('button').count()):
            if group(name).evaluate('(el)=>el===document.activeElement'):
                break
            press('ArrowDown')
        expect(group(name)).to_be_focused()
        press('ArrowRight')
        expect(panel).to_be_visible()
        expect(group(name)).to_have_attribute('aria-expanded', 'true')

    expect(trigger).to_be_visible(timeout=25000)
    size(960, 640, 1.5)
    trigger.click()
    expect(trigger).to_have_attribute('aria-expanded', 'true')
    expect(command('open')).to_be_focused()
    expect(command('extract')).to_have_count(0)
    expect(group('edit')).to_have_count(0)
    capture('home')
    trigger.click()
    closed()
    press('ArrowUp')
    expect(command('exit')).to_be_focused()
    press('ArrowDown')
    expect(command('open')).to_be_focused()
    from_keyboard('tools')
    expect(command('batch')).to_be_focused()
    press('End')
    expect(command('tools-home')).to_be_focused()
    press('ArrowDown')
    expect(command('batch')).to_be_focused()
    press('ArrowLeft')
    expect(group('tools')).to_be_focused()
    expect(panel).to_have_count(0)
    press('ArrowRight')
    press('Escape')
    expect(group('tools')).to_be_focused()
    press('Escape')
    closed()
    press('ArrowDown')
    expect(command('open')).to_be_focused()
    press('Tab')
    closed(False)
    trigger.click()
    group('tools').hover()
    expect(command('batch')).to_be_visible()
    command('external-copies').hover()
    capture('home-tools')
    page.mouse.click(860, 480)
    closed(False)
    trigger.click()
    group('help').click()
    expect(command('help')).to_be_focused()
    expect(command('check-updates')).to_be_visible()
    command('about').click()
    expect(overlay).to_contain_text('关于 qing-zip')
    expect(overlay.locator('#oa-update-check')).to_be_enabled()
    expect(overlay.locator('#oa-update-status')).to_contain_text('第三方组件')
    press('Escape')
    closed()
    trigger.click()
    command('compress').click()
    expect(overlay).to_be_visible()
    press('Escape')
    closed()
    report['passed'].append('home')

    trigger.click()
    command('open-path').click()
    page.locator('#qa-open-path').fill(str(archive))
    page.locator('[data-action="open-submit"]').click()
    file = page.locator('[data-entry="hello.txt"]')
    other = page.locator('[data-entry="hello2.txt"]')
    expect(file).to_be_visible(timeout=30000)
    size(780, 620)
    trigger.click()
    expect(command('extract')).to_contain_text('解压到')
    expect(command('test')).to_be_visible()
    capture('archive')
    from_keyboard('file')
    expect(command('save-as')).to_be_focused()
    expect(command('save-nested')).to_have_count(0)
    expect(command('close-all-tabs')).to_have_count(0)
    expect(command('recycle-archive')).to_contain_text('原包')
    capture('archive-file')
    press('Escape')
    expect(group('file')).to_be_focused()
    press('Control+w')
    press('Delete')
    expect(group('file')).to_be_focused()
    expect(overlay).to_be_hidden()
    expect(file).to_be_visible()
    from_keyboard('edit')
    expect(command('add')).to_be_enabled()
    expect(command('delete')).to_have_count(0)
    expect(command('rename')).to_have_count(0)
    press('ArrowLeft')
    from_keyboard('view')
    expect(command('details')).to_have_attribute('aria-checked','true')
    expect(command('toggle-tree')).to_have_attribute('aria-checked','true')
    capture('archive-view')
    command('toggle-tree').click()
    closed()
    trigger.click()
    group('view').click()
    expect(command('toggle-tree')).to_have_attribute('aria-checked','false')
    command('toggle-tree').click()
    trigger.click()
    command('find').click()
    expect(page.locator('#qa-search')).to_be_focused()
    report['passed'].append('archive')

    file.click()
    other.click(modifiers=['Control'])
    other.click(button='right')
    expect(command('extract')).to_contain_text('2 项')
    expect(command('rename')).to_have_count(0)
    expect(command('preview-selected')).to_have_count(0)
    expect(command('delete')).to_be_enabled()
    expect(command('recycle-archive')).to_have_count(0)
    press('ArrowLeft')
    expect(command('extract')).to_be_focused()
    capture('row')
    press('Escape')
    expect(other).to_be_focused()
    press('Shift+F10')
    expect(command('extract')).to_contain_text('2 项')
    command('delete').click()
    expect(overlay).to_contain_text('删除选中条目')
    overlay.locator('[data-action="close"]').last.click()
    expect(other).to_be_focused()
    trigger.click()
    expect(command('extract')).to_contain_text('2 项')
    group('edit').click()
    capture('selection-edit')
    press('Escape')
    command('extract').click()
    expect(overlay.locator('[name="extract-scope"][value="selected"]')).to_be_checked()
    press('Escape')
    closed()
    trigger.click()
    group('file').click()
    command('recycle-archive').click()
    expect(overlay).to_contain_text(archive.name)
    overlay.locator('[data-action="close"]').last.click()
    closed()
    expect(file).to_be_visible()
    press('F6')
    expect(file).to_be_visible()
    report['passed'].append('selection-and-cancel')

    for action in ('extract-menu','archive-maintenance'):
        launcher = page.locator('[data-action="' + action + '"]')
        launcher.click()
        expect(popup).to_be_visible()
        expect(popup.locator('.oa-command-list')).to_have_count(0)
        press('End')
        press('Escape')
        expect(launcher).to_be_focused()
        expect(launcher).to_have_attribute('aria-expanded','false')
    page.locator('[data-theme="dark"]').click()
    size(1080, 700, 2)
    trigger.click()
    group('select').click()
    capture('dark-selection')
    press('Escape')
    press('Escape')
    page.emulate_media(forced_colors='active', reduced_motion='reduce')
    size(780, 620, 1.5)
    trigger.click()
    group('view').click()
    capture('forced-reduced')
    assert report['states']['forced-reduced']['forced'] and report['states']['forced-reduced']['reduced']
    press('Escape')
    press('Escape')
    page.emulate_media(forced_colors='none', reduced_motion='no-preference')
    page.locator('[data-theme="light"]').click()
    size(466, 438)
    trigger.click()
    group('tools').hover()
    page.wait_for_timeout(350)
    expect(panel).to_have_count(0)
    group('tools').click()
    expect(popup).to_have_attribute('data-inline','true')
    expect(command('batch')).to_be_focused()
    capture('inline')
    panel.locator('[data-menu-back]').click()
    expect(group('tools')).to_be_focused()
    press('ArrowRight')
    press('Escape')
    expect(group('tools')).to_be_focused()
    press('Escape')
    closed()
    report['passed'].append('themes-scale-and-inline')

    size(960, 640)
    trigger.click()
    command('settings').click()
    expect(page.locator('#qing-archive')).to_have_attribute('data-page','settings')
    trigger.click()
    expect(group('file')).to_have_count(0)
    expect(command('extract')).to_have_count(0)
    expect(command('settings')).to_be_visible()
    press('Escape')
    page.locator('[data-view=files]').click()
    expect(file).to_be_visible()
    trigger.click()
    group('file').click()
    command('close-archive').click()
    expect(file).to_have_count(0)
    trigger.click()
    expect(group('file')).to_have_count(0)
    expect(command('recent-menu')).to_be_visible()
    press('Escape')
    report['passed'].append('pages-and-tabs')



def verify_read_only(page, folder, output, report):
    """Check ordinary and split archives by content, including plain .rar and .zip names."""
    fixtures = Path(__file__).resolve().parents[1] / 'qzip-rs/tests/fixtures'
    archives = [
        ('regular-rar', fixtures / 'deep', 'rar5-m3.rar', 'rar5-m3.rar', False),
        ('split-rar', fixtures / 'deep/rar15', 'multivol_oldnaming_rar300.r*', 'multivol_oldnaming_rar300.rar', True),
        ('split-zip', fixtures / 'original-bandizip', 'split.z*', 'split.zip', True),
    ]
    with tarfile.open(folder/'source.tar.gz', 'w:gz', format=tarfile.PAX_FORMAT) as archive:
        entry = tarfile.TarInfo('sample.txt')
        entry.size = 5
        archive.addfile(entry, io.BytesIO(b'hello'))
    archives.append(('tar-gzip', folder, 'source.tar.gz', 'source.tar.gz', False))
    trigger = page.locator('[data-action=app-menu]')
    popup = page.locator('#oa-menu')
    overlay = page.locator('#qa-overlay')
    press = page.keyboard.press
    report['archives'] = {}
    for case, source, pattern, name, split in archives:
        dest = folder / case
        dest.mkdir()
        original = {file.name:digest(file) for file in source.glob(pattern) if file.is_file()}
        assert name in original and (len(original)>1)==split
        for leaf in original:
            shutil.copyfile(source / leaf, dest / leaf)
        trigger.click()
        popup.locator('[data-action=open-path]').click()
        page.locator('#qa-open-path').fill(str(dest / name))
        page.locator('[data-action=open-submit]').click()
        row = page.locator('button[data-entry]').first
        expect(row).to_be_visible(timeout=30000)
        expect(page.locator('#oa-toolbar [data-action=add]')).to_be_disabled()
        row.click(button='right')
        expect(popup.locator('[data-action=extract]')).to_be_enabled()
        expect(popup.locator('[data-action=delete],[data-action=rename],[data-action=external-edit]')).to_have_count(0)
        press('Escape')
        expect(row).to_be_focused()
        expect(page.locator('#oa-selection-actions [data-action=delete]')).to_be_disabled()
        press('F2')
        expect(overlay).to_be_hidden()
        if split:
            press('Control+Delete')
            expect(overlay).to_be_hidden()
        # The split button and the title-bar menu must agree on what can be recycled.
        page.locator('#oa-toolbar [data-action=extract-menu]').click()
        expect(popup.locator('[data-action=extract-standard]')).to_be_visible()
        expected_recycle = 1 if case == 'tar-gzip' else 0
        expect(popup.locator('[data-action=extract-recycle]')).to_have_count(expected_recycle)
        press('Escape')
        trigger.click()
        popup.locator('[data-menu=file]').click()
        expect(popup.locator('[data-action=save-as]')).to_have_count(0 if split else 1)
        expect(popup.locator('[data-action=extract-recycle]')).to_have_count(expected_recycle)
        expect(popup.locator('[data-action=recycle-archive]')).to_have_count(0 if split else 1)
        expect(popup.locator('[data-action=comment]')).to_have_count(0)
        page.wait_for_timeout(180)
        page.screenshot(path=output/(case+'.png'), scale='css')
        popup.locator('[data-action=close-archive]').click()
        expect(row).to_have_count(0)
        after = {file.name:digest(file) for file in dest.iterdir() if file.is_file()}
        assert original==after
        report['archives'][case] = {'files':original,'split':split,'unchanged':True}
    report['passed'].append('read-only-and-volumes')


def choose_layout(page, archive):
    trigger = page.locator('[data-action=app-menu]')
    popup = page.locator('#oa-menu')

    def choose(group, action):
        trigger.click()
        popup.locator(f'[data-menu="{group}"]').click()
        popup.locator(f'[data-action="{action}"]').click()
        expect(popup).to_be_hidden()

    trigger.click()
    popup.locator('[data-action=open-path]').click()
    page.locator('#qa-open-path').fill(str(archive))
    page.locator('[data-action=open-submit]').click()
    expect(page.locator('[data-entry="hello.txt"]')).to_be_visible(timeout=30000)
    for action in ('toggle-tree', 'toggle-status', 'toolbar-small'):
        choose('view', action)
    choose('tools', 'checksum-tool')
    frame = page.locator('iframe')
    expect(frame).to_be_visible()
    trigger.click()
    expect(popup).to_be_visible()
    page.frame_locator('iframe').locator('input:visible,textarea:visible,button:visible').first.focus()
    expect(popup).to_be_hidden()
    expect(trigger).to_have_attribute('aria-expanded','false')


def close_window(page, process):
    try:
        page.locator('[data-window="close"]').click(timeout=2000)
    except desktop['Error']:
        pass
    assert desktop['win32event'].WaitForSingleObject(process,10000)==0
    assert desktop['win32process'].GetExitCodeProcess(process)==0


def verify_restored(exe, folder, archive, report):
    with desktop['private_process'](exe, folder, archive) as (page, process, _):
        expect(page.locator('[data-entry="hello.txt"]')).to_be_visible(timeout=30000)
        root = page.locator('#qing-archive')
        for field, value in [('toolbar','small'),('tree','hidden'),('status','hidden')]:
            expect(root).to_have_attribute('data-'+field,value)
        page.locator('[data-action=app-menu]').click()
        page.locator('#oa-menu [data-menu=view]').click()
        for action, value in [('toolbar-small','true'),('toggle-tree','false'),('toggle-status','false')]:
            expect(page.locator(f'#oa-menu [data-action="{action}"]')).to_have_attribute('aria-checked',value)
        page.keyboard.press('Escape')
        page.keyboard.press('Escape')
        close_window(page, process)
    report['passed'].append('tool-focus-and-restart')


def digest(path):
    with path.open('rb') as handle:
        return hashlib.file_digest(handle,'sha256').hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    args = parser.parse_args()
    exe = args.exe.resolve(strict=True)
    args.out.mkdir(parents=True, exist_ok=False)
    report = {'exe':digest(exe), 'states':{}, 'passed':[], 'errors':[]}
    dll = exe.with_name('qing_zip_app.dll')
    if dll.is_file():
        report['dll'] = digest(dll)
    scratch = tempfile.TemporaryDirectory(prefix='qing-menu-')
    try:
        folder = Path(scratch.name)
        archive = folder / '示例.zip'
        with zipfile.ZipFile(archive,'x',compression=zipfile.ZIP_DEFLATED) as z:
            z.writestr('hello.txt','你好')
            z.writestr('hello2.txt','hello')
            z.writestr('文档/说明.txt','说明')
        report['source'] = digest(archive)
        with desktop['private_process'](exe,folder,None) as (page, process, _):
            page.on('pageerror', lambda error:report['errors'].append(str(error)))
            try:
                verify(page, archive, args.out, report)
                verify_read_only(page, folder, args.out, report)
                choose_layout(page, archive)
                assert not report['errors'], report['errors']
            except Exception:
                page.screenshot(path=args.out/'failure.png',scale='css')
                print(page.evaluate("document.activeElement?.outerHTML?.slice(0,240)"), flush=True)
                raise
            close_window(page, process)
        verify_restored(exe, folder, archive, report)
        report['after'] = digest(archive)
        assert report['after']==report['source']
        print('OK', report['passed'])
    finally:
        (args.out/'result.json').write_text(json.dumps(report,ensure_ascii=False,indent=2)+'\n',encoding='utf8')
        for attempt in range(40):
            try:
                scratch.cleanup()
                break
            except PermissionError:
                if attempt==39:
                    raise
                time.sleep(.25)


if __name__=='__main__':
    main()

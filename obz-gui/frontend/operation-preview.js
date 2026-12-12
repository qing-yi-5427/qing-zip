(function () {
  'use strict';
  const pageSize = 50;
  function mount(host, {kind, request, invoke, bytes, date, confirm, decision, toolbar, willReplace}) {
    const doc = host.ownerDocument;
    const button = doc.createElement('button'), status = doc.createElement('p');
    const list = doc.createElement('ul'), more = doc.createElement('button');
    button.type = more.type = 'button';
    button.className = more.className = 'qa-button quiet';
    button.textContent = kind === 'sync' ? '查看将删除的条目' : toolbar ? '检查同名' : '查看同名文件';
    status.className = 'qa-sub';
    status.setAttribute('role', 'status');
    list.className = 'oa-preview-members';
    more.textContent = '显示更多';
    more.hidden = list.hidden = status.hidden = true;
    if (toolbar) {
      toolbar.append(button);
      host.append(status, list, more);
    } else host.append(button, status, list, more);
    let generation = 0, running = false, reviewed = null, displayed = 0, requested = false, key;
    const keyOf = args => args && JSON.stringify({...args, options:{...args.options, password:!!args.options.password}});
    function state(message) {
      status.textContent = message;
      status.hidden = !message;
    }
    function invalidate() {
      generation++;
      running = false;
      reviewed = null;
      requested = false;
      list.replaceChildren();
      list.hidden = more.hidden = true;
      if (confirm) { confirm.checked = false; confirm.disabled = true; }
      state('');
    }
    function sync() {
      const args = request(), next = keyOf(args);
      if (next !== key) { invalidate(); key = next; }
      host.hidden = !args;
      if (toolbar) toolbar.hidden = !args;
      button.disabled = !args || running;
    }
    function appendPage() {
      if (!reviewed) return;
      const items = kind === 'sync' ? reviewed.removed : reviewed.conflicts;
      const end = Math.min(displayed + pageSize, items.length);
      for (; displayed < end; displayed++) {
        const item = items[displayed], row = doc.createElement('li');
        if (kind === 'sync') { row.textContent = item; }
        else {
          const name = doc.createElement('strong'), info = doc.createElement('span');
          name.textContent = item.member;
          const existingTime = item.existing_modified_ms == null ? '未知时间' : new Date(item.existing_modified_ms).toLocaleString();
          const size = value => value == null ? '—' : bytes(value);
          info.textContent = item.target + ' · 包内 ' + size(item.archive_size) + ' · ' + (date(item.archive_modified) || '未知时间') +
            ' ／ 已有 ' + size(item.existing_size) + ' · ' + existingTime;
          row.append(name, info);
          if (item.kind !== 'file') {
            const reason = doc.createElement('span');
            reason.textContent = (item.kind === 'parent-file' ? '上级目录已被文件占用 · ' : '文件与文件夹同名 · ') + item.target;
            row.append(reason);
          }
        }
        list.append(row);
      }
      list.hidden = items.length === 0;
      more.hidden = displayed >= items.length;
    }
    async function refresh() {
      sync();
      const args = request();
      if (!args || running) return null;
      const sequence = ++generation, query = key;
      requested = running = true; button.disabled = true;
      reviewed = null;
      list.replaceChildren();
      more.hidden = list.hidden = true;
      if (confirm) { confirm.disabled = true; confirm.checked = false; }
      state('正在检查…');
      try {
        const data = await invoke(kind === 'sync' ? 'preview_sync_deletions' : 'preview_extract_conflicts', args);
        if (sequence !== generation || !host.isConnected || query !== keyOf(request())) return null;
        reviewed = data;
        displayed = 0;
        const count = kind === 'sync' ? data.removed.length : data.conflicts.length;
        state(kind === 'sync' ? (count ? '将删除 ' + count + ' 个包内条目' : '此次同步没有待删除条目') :
          (count ? toolbar && willReplace?.() && data.conflicts.every(c => c.kind === 'file')
            ? '将替换 ' + count + ' 个文件' : '发现 ' + count + ' 个同名或阻挡输出的项目' : '此位置没有同名文件'));
        appendPage();
        if (confirm) confirm.disabled = false;
        return data;
      } catch (error) {
        if (sequence === generation && host.isConnected) state(String(error.message || error));
        return null;
      } finally {
        if (sequence === generation && host.isConnected) { running = false; sync(); }
      }
    }
    async function approval(required = false) {
      sync();
      if (running) throw Error('请等待预览完成。');
      if (!reviewed && !requested && !required) return undefined;
      if (kind === 'extract') {
        const previous = reviewed?.revision;
        const previousDecision = decision?.(), previousPassword = request()?.options.password;
        const dialog = host.closest('.qa-dialog');
        const controls = dialog?.querySelectorAll('.oa-dialog-body,.qa-dialog-footer [data-action=startextract],.qa-dialog-footer [data-action=extract-retry-submit]') || [];
        const snapshot = Array.from(controls, control => [control, control.inert]);
        let current;
        try {
          snapshot.forEach(([control]) => { control.inert = true; });
          current = await refresh();
        } finally {
          snapshot.forEach(([control, inert]) => { control.inert = inert; });
        }
        if (!current || (previous !== undefined && current.revision !== previous)) {
          throw Error('清单已更新，请查看后重新确认。');
        }
        if (decision?.() !== previousDecision || request()?.options.password !== previousPassword) {
          throw Error('解压选项已变化，请确认当前选择后重新开始。');
        }
        if (previous === undefined && !(required === 'replace' && current.conflicts.length === 0)) {
          host.scrollIntoView?.({block:'nearest'});
          throw Error('请查看清单后再次确认。');
        }
      } else if (!reviewed) {
        await refresh();
        host.scrollIntoView?.({block:'nearest'});
        throw Error('请查看清单后再次确认。');
      }
      if (confirm && !confirm.checked) { confirm.focus(); throw Error('请确认同步预览。'); }
      return reviewed.revision;
    }
    button.addEventListener('click', refresh);
    more.addEventListener('click', appendPage);
    host.review = {sync, refresh, approval, invalidate};
    sync();
    return host.review;
  }
  if (typeof module !== 'undefined') module.exports = {mount};
  else window.QingOperationPreview = {mount};
})();

// Decisions shared by creation, add and the native drag listener. No file I/O.
const QingIntake=(()=>{
 const trim=path=>path.replace(/[\\/]+$/,'');
 const leaf=path=>trim(path).split(/[\\/]/).at(-1);
 const key=path=>trim(path).replaceAll('/','\\').replace(/^[a-z]:/,s=>s.toUpperCase());
 const archives=/\.(?:zipx?|7z|rar|tar|tgz|gz|bz2|xz|zst|tzst|cab|iso|wim|001)$/i;
 const supportsNames=format=>['zip','7z','sfx','tar','tgz','tbz2','txz','tzst'].includes(format);

 function hit(position,scale,find){
  if(!position||!Number.isFinite(position.x)||!Number.isFinite(position.y)||!Number.isFinite(scale)||scale<=0)return null;
  return find(position.x/scale,position.y/scale)?.closest('[data-qz-drop]')||null;
 }
 function suggestedAlias(path){
  const parts=trim(path).split(/[\\/]/),parent=parts.at(-2);
  return !parent||parent.includes(':')?'':parent+'/'+parts.at(-1);
 }
 function collisions(names){
  const seen=new Map(),parents=new Map(),bad=new Set();
  for(const [i,name] of names.entries()){
   const k=name.toLowerCase();
   if(seen.has(k)){bad.add(seen.get(k));bad.add(i);}
   seen.set(k,i);
   const parent=k.split('/')[0];
   if(k!==parent){
    if(!parents.has(parent))parents.set(parent,[]);
    parents.get(parent).push(i);
   }
  }
  for(const [parent,children] of parents)if(seen.has(parent)){
   bad.add(seen.get(parent));
   for(const i of children)bad.add(i);
  }
  return bad;
 }
 function projection(paths,custom,separate){
  const names=paths.map(path=>(!separate&&custom.get(path))||leaf(path));
  return {names,conflicts:separate?new Set():collisions(names)};
 }
 function updateRows(host,config){
  const {input,paths,parents,projection,icon,esc,invoke,appended,onSelection}=config;
  const state=host.qzState||{selected:new Set(),kinds:new Map(),loading:new Set(),manage:false};
  host.qzState=state;
  const alive=new Set(paths),selected=state.selected;
  for(const p of selected)if(!alive.has(p))selected.delete(p);
  for(const p of state.kinds.keys())if(!alive.has(p))state.kinds.delete(p);
  state.paths=paths;
  const rowHeight=32,virtual=paths.length>90;
  const {names,conflicts}=projection;
  const scrollTop=host.scrollTop;
  const focused=host.contains(document.activeElement)?document.activeElement:null;
  const focusedPath=focused?.closest('[data-oa-source]')?.dataset.oaSource;
  const focusSelector=focused?.matches('input')?'input':'button';
  function render(force=false){
   const first=virtual?Math.max(0,Math.min(paths.length-1,Math.floor(host.scrollTop/rowHeight))-4):0;
   const last=virtual?Math.min(paths.length,first+16):paths.length;
   if(!force&&first===state.first&&last===state.last)return;
   state.first=first;state.last=last;
   const active=host.contains(document.activeElement)?document.activeElement:null;
   const old=active?.closest('[data-oa-source]')?.dataset.oaSource;
   const missing=[];
   let markup='';
   for(let i=first;i<last;i++){
    const path=paths[i],kind=state.kinds.get(path),archive=kind!=='directory'&&archives.test(path);
    if(!kind&&!state.loading.has(path))missing.push(path);
    const label=leaf(path),alias=names[i],bad=conflicts.has(i);
    const title=path+(alias!==label?' → '+alias:'');
    const badge=bad?'同名冲突':archive&&input.id==='qa-inputs'?'原样放入':'';
    markup+='<div class="qa-source-row'+(bad?' oa-source-conflict':'')+'" data-oa-source="'+esc(path)+'" title="'+esc(title)+'">'
     +(state.manage?'<input type="checkbox" aria-label="选中以移除 '+esc(path)+'" data-source-index="'+i+'" '+(selected.has(path)?'checked':'')+'>':'')
     +icon(kind==='directory'?'folder':archive?'archive':'file')
     +'<span>'+esc(alias!==label?label+' → '+alias:label)+'</span>'
     +(badge?'<em>'+badge+'</em>':'')+'<small aria-hidden="true">'+esc(parents[i])+'</small>'
     +'<button type="button" data-source-remove="'+i+'" title="从来源列表移除" aria-label="从列表移除 '+esc(path)+'">'+icon('x')+'</button></div>';
   }
   const gap=height=>height?'<div aria-hidden="true" style="height:'+height+'px"></div>':'';
   host.innerHTML=paths.length?gap(first*rowHeight)+markup+gap((paths.length-last)*rowHeight)
     :'<p class="qa-sub">拖入文件或文件夹，或使用上方按钮添加。</p>';
   if(old)focusPath(old,active.matches('input')?'input':'button');
   if(missing.length){
    for(const p of missing)state.loading.add(p);
    invoke('source_kinds',{paths:missing}).catch(()=>[]).then(kinds=>{
     missing.forEach((path,i)=>{state.loading.delete(path);state.kinds.set(path,kinds[i]||'unknown');});
     if(!host.isConnected)return;
     // Update only the icon and hint. Async completion must not steal focus.
     for(const row of host.querySelectorAll('[data-oa-source]')){
      if(state.kinds.get(row.dataset.oaSource)!=='directory')continue;
      row.querySelector('svg').outerHTML=icon('folder');
      if(!row.classList.contains('oa-source-conflict'))row.querySelector('em')?.remove();
     }
    });
   }
  }
  function focusPath(path,selector){
   const row=Array.from(host.querySelectorAll('[data-oa-source]')).find(r=>r.dataset.oaSource===path);
   row?.querySelector(selector)?.focus({preventScroll:true});
  }
  function show(index,selector){
   if(index<0||index>=paths.length)return;
   if(index*rowHeight<host.scrollTop)host.scrollTop=index*rowHeight;
   else if((index+1)*rowHeight>host.scrollTop+host.clientHeight)host.scrollTop=(index+1)*rowHeight-host.clientHeight;
   render();
   if(selector)focusPath(paths[index],selector);
  }
  state.show=show;
  host.onscroll=()=>render();
  host.onchange=e=>{
   const p=e.target.closest('[data-oa-source]')?.dataset.oaSource;
   if(p&&e.target.matches('input')){e.target.checked?selected.add(p):selected.delete(p);onSelection();}
  };
  host.onkeydown=e=>{
   const index=Number(e.target.dataset.sourceIndex??e.target.dataset.sourceRemove);
   if(!Number.isInteger(index))return;
   const to={ArrowDown:index+1,ArrowUp:index-1,Home:0,End:paths.length-1}[e.key];
   if(to===undefined)return;
   e.preventDefault();show(to,e.target.matches('input')?'input':'button');
  };
  render(true);
  host.scrollTop=scrollTop;
  render();
  if(focusedPath)focusPath(focusedPath,focusSelector);
  if(appended?.length){
   show(paths.length-1);
   if(!matchMedia('(prefers-reduced-motion: reduce)').matches){
    for(const row of host.querySelectorAll('[data-oa-source]'))if(appended.includes(row.dataset.oaSource)){
     row.animate([{backgroundColor:'var(--qa-tint)'},{backgroundColor:'transparent'}],{duration:140});
    }
   }
  }
  return state;
 }
 return {key,leaf,hit,suggestedAlias,projection,collisions,updateRows,supportsNames};
})();
if(typeof module!=='undefined')module.exports=QingIntake;

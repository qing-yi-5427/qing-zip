// Keyboard behavior regressions; native desktop acceptance is separate.
const assert=require('node:assert/strict'),fs=require('node:fs'),vm=require('node:vm'),test=require('node:test');
const source=fs.readFileSync(require('node:path').join(__dirname,'../frontend/app.js'),'utf8');
const keyboard=source.split('// File and menu keyboard behavior. Keep focus separate from the range anchor.')[1].split('// End file and menu keyboard behavior.')[0];
const select=source.split('\n').find(line=>line.startsWith('function selectRow('));
const compositionGuard=source.split('\n').find(line=>line.startsWith('function isCompositionKey('));
function fixture(count=8,columns=1){
 const calls=[],document={activeElement:null},buttons=[];
 const state={selected:new Set(),cursor:null,anchor:null,listStyle:columns>1?'icons':'details'};
 for(let i=0;i<count;i++){
  const row={dataset:{row:'file'+i},scrollIntoView(){},getBoundingClientRect:()=>({left:(i%columns)*100,right:(i%columns+1)*100,top:Math.floor(i/columns)*50,bottom:Math.floor(i/columns)*50+50,height:50})};
  const button={dataset:{entry:row.dataset.row},tabIndex:-1,closest:()=>row,focus(){document.activeElement=button;},getBoundingClientRect:row.getBoundingClientRect};
  buttons.push(button);
 }
 const menu={hidden:true,contains:node=>menu.items.includes(node),items:[],querySelectorAll:()=>menu.items,querySelector:()=>null};
 const viewport={scrollTop:0,scrollLeft:120,clientHeight:200,querySelector:()=>null,getBoundingClientRect:()=>({left:0,top:0})};
 const context={s:state,root:{querySelectorAll:()=>buttons},archiveViewport:()=>viewport,overlay:{hidden:true},document,
  window:{getSelection:()=>({removeAllRanges(){}})},visibleEntries:()=>buttons.map(b=>({name:b.dataset.entry})),refreshSelection(){},
  entry:async name=>calls.push(['open',name]),error:message=>calls.push(['error',message]),showRowMenu:row=>calls.push(['menu','row',row.dataset.row]),commandMenu:{keyboard:()=>menu,back:()=>false},
  $:()=>menu,menuReturnFocus:null,locateSearchResult:name=>calls.push(['locate',name])};
 context.root.querySelector=()=>null;
 vm.createContext(context);vm.runInContext([keyboard,select,compositionGuard,source.slice(source.indexOf('function hideMenu('),source.indexOf('function rememberMenuFocus('))].join('\n'),context);
 const press=(index,key,modifiers={})=>{let prevented=false,stopped=false;const e={target:buttons[index],key,preventDefault(){prevented=true;},stopPropagation(){stopped=true;},...modifiers};context.handleFileKeydown(e);return {prevented,stopped};};
 return {context,state,buttons,calls,menu,document,press,viewport};
}
test('direction, page and boundary movement work in details and icon grids',()=>{
 const f=fixture(),index=f.context.fileKeyIndex;
 assert.equal(index('ArrowDown',3,8),4);assert.equal(index('ArrowUp',0,8),0);
 assert.equal(index('End',0,8),7);assert.equal(index('Home',7,8),0);
 assert.equal(index('ArrowDown',2,8,3),5);assert.equal(index('ArrowUp',4,8,3),1);
 assert.equal(index('PageDown',1,20,3,4),13);assert.equal(index('PageUp',13,20,3,4),1);
 assert.equal(index('ArrowRight',7,8,3),7);assert.equal(index('End',0,0),-1);
});
test('Shift expands and contracts from a stable anchor; Ctrl movement keeps selection',()=>{
 const f=fixture();f.context.selectRow('file2',{});f.press(2,'ArrowDown',{shiftKey:true});f.press(3,'ArrowDown',{shiftKey:true});
 assert.deepEqual([...f.state.selected],['file2','file3','file4']);assert.equal(f.state.anchor,'file2');
 f.press(4,'ArrowUp',{shiftKey:true});assert.deepEqual([...f.state.selected],['file2','file3']);
 f.press(3,'ArrowDown',{ctrlKey:true});assert.deepEqual([...f.state.selected],['file2','file3']);assert.equal(f.state.cursor,'file4');
 assert.equal(f.buttons.filter(b=>b.tabIndex===0).length,1);assert.equal(f.document.activeElement,f.buttons[4]);
 assert.equal(f.viewport.scrollLeft,120);
});
test('first Shift movement anchors the focused file, not a stale hidden entry',()=>{
 const f=fixture();f.state.anchor='hidden';f.press(3,'ArrowDown',{shiftKey:true});
 assert.equal(f.state.anchor,'file3');assert.deepEqual([...f.state.selected],['file3','file4']);
});
test('icon vertical movement follows the visible column count',()=>{
 const f=fixture(8,3);f.context.selectRow('file1',{});f.press(1,'ArrowDown');
 assert.equal(f.state.cursor,'file4');assert.deepEqual([...f.state.selected],['file4']);
 f.press(4,'ArrowRight');assert.equal(f.state.cursor,'file5');
});
test('space toggles without opening; Enter opens focused entry once',()=>{
 const f=fixture();f.context.selectRow('file1',{});f.press(1,' ');assert.equal(f.state.selected.size,0);
 f.press(1,' ');assert.deepEqual([...f.state.selected],['file1']);assert.equal(f.calls.length,0);
 assert.equal(f.press(1,'Enter').prevented,true);assert.deepEqual(f.calls,[['open','file1']]);
 f.press(1,'Enter',{ctrlKey:true});assert.equal(f.calls.length,1);
});
test('Ctrl+Enter in search locates the focused result without opening it',()=>{
 const f=fixture();f.state.search='file';
 assert.equal(f.press(1,'Enter',{ctrlKey:true}).prevented,true);
 assert.deepEqual(f.calls,[['locate','file1']]);
});
test('keyboard context menu keeps existing multiple selection and anchors to row',()=>{
 const f=fixture();f.state.selected=new Set(['file1','file2']);f.press(1,'F10',{shiftKey:true});
 assert.deepEqual([...f.state.selected],['file1','file2']);assert.deepEqual(f.calls,[['menu','row','file1']]);
 f.press(4,'ContextMenu');assert.deepEqual([...f.state.selected],['file4']);assert.equal(f.state.cursor,'file4');
});
test('active task or modal does not trigger archive keyboard actions',()=>{
 const f=fixture();f.state.active='job';assert.equal(f.press(0,'Enter').prevented,false);
 f.state.active=null;f.context.overlay.hidden=false;f.press(0,' ');assert.equal(f.state.selected.size,0);assert.equal(f.calls.length,0);
});
test('all menu types support wrapping, Home/End, Escape and focus return',()=>{
 const f=fixture();const items=[0,1,2].map(i=>({disabled:false,dataset:{},isConnected:true,focus(){f.document.activeElement=this;}}));
 f.menu.items=items;f.menu.hidden=false;items[2].focus();
 const origin={isConnected:true,focus(){f.document.activeElement=this;}};f.context.menuReturnFocus=origin;
 const event=key=>({key,target:f.document.activeElement,preventDefault(){},stopPropagation(){},stopImmediatePropagation(){}});
 f.context.handleMenuKeydown(event('ArrowDown'));assert.equal(f.document.activeElement,items[0]);
 f.context.handleMenuKeydown(event('End'));assert.equal(f.document.activeElement,items[2]);
 f.context.handleMenuKeydown(event('Home'));assert.equal(f.document.activeElement,items[0]);
 f.context.handleMenuKeydown(event('Escape'));assert.equal(f.menu.hidden,true);assert.equal(f.document.activeElement,origin);
});
test('context menu stays at the row or pointer; app menu is anchored to its own trigger',()=>{
 const {context:c}=fixture(),positions=[];
 c.rememberMenuFocus=()=>{};
 c.commandMenu.show=(name,anchor,last=false)=>positions.push([name,anchor.getBoundingClientRect(),last]);
 const trigger={setAttribute(){},getBoundingClientRect:()=>({left:20,bottom:50})};
 c.root.querySelector=()=>trigger;
 vm.runInContext(source.slice(source.indexOf('function showRowMenu('),source.indexOf('// File and menu keyboard'))+
  source.slice(source.indexOf('function showMore('),source.indexOf('// Thumbnail requests')),c);
 c.showRowMenu({getBoundingClientRect:()=>({left:700,bottom:420})});
 c.showMore(true);
 assert.deepEqual(positions,[['row',{left:700,bottom:420},false],['main',{left:20,bottom:50},true]]);
 assert.equal(c.menuReturnFocus,trigger);
});

test('popup navigation never forwards close or delete shortcuts to the archive',()=>{
 const {context:c,menu,document}=fixture();
 const button={dataset:{action:'open'},focus(){document.activeElement=this;}};
 menu.items=[button];menu.hidden=false;button.focus();
 for(const key of ['Delete','F2','w','ArrowLeft']){
  let stopped=false;
  c.handleMenuKeydown({key,ctrlKey:key==='w',target:button,preventDefault(){},stopPropagation(){},stopImmediatePropagation(){stopped=true;}});
  assert.ok(stopped);assert.ok(!menu.hidden);
 }
});

test('range selection and keyboard focus use the logical order outside the mounted window',()=>{
 const f=fixture(1000),all=f.buttons;
 let mounted=all.slice(0,10);
 f.context.root.querySelectorAll=()=>mounted;
 f.context.testWindow={reveal(index){mounted=all.slice(Math.max(0,index-3),index+4)}};
 vm.runInContext("listingWindow=testWindow",f.context);
 f.context.selectRow('file2',{});
 f.press(2,'End',{shiftKey:true});
 assert.equal(f.state.cursor,'file999');assert.equal(f.state.selected.size,998);assert.equal(f.state.anchor,'file2');
 f.press(999,'Home',{ctrlKey:true});
 assert.equal(f.state.cursor,'file0');assert.equal(f.state.selected.size,998);
 f.press(0,'ArrowDown',{shiftKey:true});
 assert.deepEqual([...f.state.selected],['file1','file2']);
});

test('select by type uses visible leaf extensions, independent of each member path',()=>{
 const f=fixture(6);
 const entries=['left/report.TXT','right/note.txt','left/data.zip','LICENSE','README','dir.txt/'].map((name,i)=>({
  name,leaf:name.split('/').filter(Boolean).at(-1),is_dir:i===5
 }));
 f.context.visibleEntries=()=>entries;
 f.buttons.forEach((b,i)=>{b.closest().dataset.row=entries[i].name;});
 f.state.selected.add('left/data.zip');
 assert.equal(f.press(0,'+',{altKey:true,code:'NumpadAdd'}).prevented,true);
 assert.deepEqual([...f.state.selected],['left/data.zip','left/report.TXT','right/note.txt']);
 f.press(1,'-',{altKey:true,code:'NumpadSubtract'});
 assert.deepEqual([...f.state.selected],['left/data.zip']);
 f.state.cursor='LICENSE';f.context.selectFocusedType(true);
 assert.deepEqual([...f.state.selected],['left/data.zip','LICENSE','README']);
 f.press(5,'+',{altKey:true,code:'NumpadAdd'});
 assert.equal(f.state.selected.has('dir.txt/'),true);
});
test('Backspace on an archive row returns to its parent and respects active dialogs',()=>{
 const f=fixture();f.context.action=async name=>f.calls.push(name);
 f.state.folder='nested/';assert.equal(f.press(0,'Backspace').prevented,true);
 f.state.folder='';f.press(0,'Backspace');
 f.context.overlay.hidden=false;f.state.folder='nested/';f.press(0,'Backspace');
 assert.deepEqual(f.calls,['up']);
});

test('name mask selection treats punctuation literally and matches the entire leaf name',()=>{
 const {context}=fixture();
 for(const [mask,name,want] of [
  ['*','',true],['?','',false],['','a',false],['*.TXT','archive.txt',true],
  ['*.txt','file.txt.bak',false],['*.*','README',false],['a?c','abc',true],
  ['*ab?c*xy','00ab00ab1c2xy',true],['**a**?','a',false],['a[1].*','a[1].md',true],
  ['a[1].*','a1.md',false],['*.zip','archive.ZIP',true],['*ss','x\u00df',false]
 ])assert.equal(context.nameMask(mask)(name),want,JSON.stringify([mask,name]));
});

test('extract flyout is anchored to its split group and resets expanded state when dismissed',()=>{
 const f=fixture();
 const parentElement={};
 const frames=[];
 const arrow={parentElement,setAttribute(name,value){frames.push([name,value]);}};
 f.context.root.querySelector=()=>arrow;
 f.context.rememberMenuFocus=()=>{};
 f.context.canExtractAndRecycle=()=>true;
 f.context.positionMenu=(menu,anchor,alignEnd)=>{assert.equal(menu,f.menu);assert.equal(anchor,parentElement);assert.equal(alignEnd,true);menu.hidden=false;};
 vm.runInContext(source.slice(source.indexOf('function showExtractMenu('),source.indexOf('function renderChrome(')),f.context);
 f.context.showExtractMenu();
 assert.match(f.menu.innerHTML,/extract-standard.*[\s\S]*extract-deep.*[\s\S]*extract-recycle/);
 assert.equal(f.menu.hidden,false);
 f.context.hideMenu();
 assert.deepEqual(frames,[['aria-expanded','true'],['aria-expanded','false']]);
 assert.equal(f.menu.hidden,true);
 f.context.canExtractAndRecycle=()=>false;
 f.context.showExtractMenu();
 assert.doesNotMatch(f.menu.innerHTML,/extract-recycle/);
});

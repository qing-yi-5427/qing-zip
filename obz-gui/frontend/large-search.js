// Yield between work slices. Keep one projection per listing, without sending
// an entire archive across a worker boundary on every key press.
const QingLargeSearch=(()=>{
 const tick=()=>globalThis.scheduler?.yield?.()??new Promise(resolve=>setTimeout(resolve,0));
 async function prepare({entries,folder,append,prior,compare,query='',current,yieldTask=tick}){
  let deadline=performance.now()+7;
  async function pause(){
   await yieldTask();
   deadline=performance.now()+7;
   return current();
  }
  let projection=prior;
  if(!projection){
   const byName=new Map();
   for(let i=0;i<entries.length;i+=1024){
    append(byName,entries,folder,i,Math.min(i+1024,entries.length));
    if(performance.now()>=deadline&&!await pause())return;
   }
   projection={folder,entries:Array.from(byName.values())};
  }
  const all=projection.entries,rows=[],queryKeys=projection.keys??[];
  for(let i=0;i<all.length;i++){
   const key=queryKeys[i]??=all[i].name.slice(folder.length).toLowerCase();
   if(!query||key.includes(query))rows.push(all[i]);
   if((i&2047)===2047&&performance.now()>=deadline&&!await pause())return;
  }
  projection.keys=queryKeys;
  let sorted=rows;
  {
   // Bounded stable runs, then merge. Preserve the original order on ties.
   const chunk=2048;
   for(let i=0;i<rows.length;i+=chunk){
    const run=rows.slice(i,i+chunk).sort(compare);
    for(let j=0;j<run.length;j++)rows[i+j]=run[j];
    if(performance.now()>=deadline&&!await pause())return;
   }
   let scratch=new Array(rows.length);
   for(let width=chunk;width<rows.length;width*=2){
    for(let start=0;start<rows.length;start+=2*width){
     const mid=Math.min(start+width,rows.length),stop=Math.min(start+2*width,rows.length);
     let a=start,b=mid;
     const ordered=b===stop||compare(sorted[mid-1],sorted[mid])<=0;
     for(let i=start;i<stop;i++){
      scratch[i]=ordered?sorted[i]:b===stop||(a<mid&&compare(sorted[a],sorted[b])<=0)?sorted[a++]:sorted[b++];
      if((i&2047)===2047&&performance.now()>=deadline&&!await pause())return;
     }
    }
    [sorted,scratch]=[scratch,sorted];
   }
  }
  const positions=new Map();
  for(let i=0;i<sorted.length;i++){
   positions.set(sorted[i].name,i);
   if((i&2047)===2047&&performance.now()>=deadline&&!await pause())return;
  }
  if(current())return {projection,rows:sorted,positions};
 }
 return {prepare};
})();
if(typeof module!=='undefined')module.exports=QingLargeSearch;

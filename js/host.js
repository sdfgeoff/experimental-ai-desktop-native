// Field's native host controls. This runtime is separate from the agent canvas.
const text=api.text.createRenderer();
const C={bg:[15/255,21/255,18/255,1],panel:[.085,.12,.095,1],line:[.19,.25,.20,1],fg:[.89,.93,.88,1],muted:[.53,.64,.55,1],accent:[.72,.87,.55,1],error:[1,.48,.4,1]};
let state={},hits=[],editHits=[],drag=null,scrolls={reply:0,source:0};
const measure=(s,size)=>text.measure(s,size);
const draw=(s,x,y,size=15,color=C.fg)=>text.draw(s,x*state.scale,y*state.scale,size*state.scale,color);
const box=(x,y,w,h,c)=>text.box(x*state.scale,y*state.scale,w*state.scale,h*state.scale,c);
// Draw small icons from geometry: the bundled text font has no symbol glyphs.
const segment=(x,y,ax,ay,bx,by)=>{const dx=bx-ax,dy=by-ay,t=Math.max(0,Math.min(1,((x-ax)*dx+(y-ay)*dy)/(dx*dx+dy*dy)));return Math.hypot(x-ax-t*dx,y-ay-t*dy);};
function shape(x,y,w,h,distanceAt,color=C.accent){
 const scale=state.scale;
 for(let py=0;py<Math.ceil(h*scale);py++)for(let px=0;px<Math.ceil(w*scale);px++){
  const u=(px+.5)/scale,v=(py+.5)/scale;
  const distance=distanceAt(u,v);
  const coverage=Math.max(0,Math.min(1,.5-distance*scale));
  if(coverage)text.box(x*scale+px,y*scale+py,1,1,[color[0],color[1],color[2],color[3]*coverage]);
 }
}
function icon(name,x,y){
 shape(x,y,16,name==='tick'?16:22,(u,v)=>name==='tick'
   ?Math.min(segment(u,v,2.5,8,6,11.5),segment(u,v,6,11.5,13.5,3.5))-1.1
   :Math.min(segment(u,v,8,4,8,9)-3,
     v>=9?Math.abs(Math.hypot(u-8,v-9)-6)-.8:Math.min(segment(u,v,2,7,2,9),segment(u,v,14,7,14,9))-.8,
     segment(u,v,8,15,8,20)-.8,segment(u,v,4,20,12,20)-.8));
}
function spinner(x,y,time){
 for(let i=0;i<10;i++){
  const phase=i/10,angle=(phase+time)*Math.PI*2;
  shape(x+7+Math.cos(angle)*6,y+7+Math.sin(angle)*6,4,4,
   (u,v)=>Math.hypot(u-2,v-2)-1.4,[...C.accent.slice(0,3),.2+.8*phase]);
 }
}
function button(label,x,y,w,action,active=false){box(x,y,w,30,active?C.line:C.panel);draw(label,x+10,y+21,14,C.accent);hits.push({x,y,w,h:30,action});}
function lines(s,max,size){
 let list=[],line='',width=0,start=0,at=0;
 for(const ch of s){const adv=measure(ch,size);if(ch==='\n'||(width+adv>max&&line)){list.push({text:line,start,end:at});line='';width=0;start=at;if(ch==='\n'){at+=ch.length;start=at;continue;}}
 line+=ch;width+=adv;at+=ch.length;}
 list.push({text:line,start,end:at});return list;
}
function editor(field,value,x,y,w,h,size=15,readonly=false){
 box(x,y,w,h,C.panel);const all=lines(value.text,w-20,size),lineH=size*1.45,visible=Math.max(1,Math.floor((h-12)/lineH));
 let offset=field==='reply'?Math.max(0,all.length-visible-(scrolls.reply||0)):Math.max(0,Math.min(scrolls[field]||0,all.length-visible));
 const focus=state.focus===field;
 if(focus&&field!=='reply'&&!readonly){const caretLine=all.findIndex((l,i)=>value.cursor>=l.start&&(value.cursor<=l.end||i===all.length-1));if(caretLine<offset)offset=caretLine;if(caretLine>=offset+visible)offset=caretLine-visible+1;scrolls[field]=offset;}
 editHits.push({field,x,y,w,h,size,all,offset,lineH});
 for(let i=offset;i<Math.min(all.length,offset+visible);i++){
  const l=all[i],baseline=y+size+7+(i-offset)*lineH;
  const a=Math.max(value.selection[0],l.start),b=Math.min(value.selection[1],l.end);
  if(b>a){const left=measure(l.text.slice(0,a-l.start),size),width=measure(l.text.slice(a-l.start,b-l.start),size);box(x+10+left,baseline-size,width,lineH,[.2,.32,.23,1]);}
  draw(l.text,x+10,baseline,size);
  if(focus&&value.cursor>=l.start&&value.cursor<=l.end&&state.caret){const cx=x+10+measure(l.text.slice(0,value.cursor-l.start),size);box(cx,baseline-size,1,lineH,C.accent);}
 }
 if(!value.text&&field==='prompt')draw('What do you want to do?  /help',x+10,y+size+7,size,C.muted);
}
function update(s){state=s;}
api.onFrame(({time})=>{
 if(!state.scale)return;const w=api.width/state.scale,h=api.height/state.scale,top=state.canvasHeight/state.scale;
 text.begin(api.width,api.height);hits=[];editHits=[];
 if(state.inspector){
  draw('SOURCE INSPECTOR',16,27,14,C.accent);button('Reload',w-202,8,86,'reload');button('Close',w-106,8,90,'close-inspector');
  editor('path',state.path,16,46,w-32,34,14);
  editor('source',state.source,16,90,w-32,Math.max(30,top-230),14);
  draw('RUNTIME LOG',16,top-123,12,C.muted);
  const log=lines(state.logs.join('\n'),w-40,12).slice(-5);log.forEach((l,i)=>draw(l.text,20,top-101+i*18,12,C.muted));
 }
 box(0,top,w,1,C.line);let y=top+9;
 if(state.error){draw(state.error.slice(0,Math.max(20,Math.floor((w-90)/8))),16,y+16,14,C.error);button('Clear',w-80,y-2,64,'clear-error');y+=36;}
 if(state.response.text){editor('reply',state.response,12,y,w-24,state.replyHeight/state.scale,14,true);y+=state.replyHeight/state.scale+8;}
 if(state.speechStatus){
  const label=state.speechStatus==='finishing'?'Finishing…':state.speechStatus==='starting'?'Opening microphone…':'Recording · Ctrl+Space to talk · click End to finish';
  const preview=state.speechPartial||label;
  draw(preview.slice(0,Math.max(10,Math.floor((w-32)/8))),16,y+17,13,C.accent);y+=26;
 }
 const inputHeight=h-y-12,actions=state.busy?364:262;
 editor('prompt',state.prompt,12,y,w-actions-28,inputHeight,16);
 const fastX=w-actions+2,fastY=y+5;
 // A tickbox, with the complete label as its click target.
 box(fastX+3,fastY+7,16,16,C.line);box(fastX+5,fastY+9,12,12,C.bg);
 if(state.fastMode)icon('tick',fastX+3,fastY+7);
 draw('Fast',fastX+26,fastY+21,14,C.accent);
 hits.push({x:fastX,y:fastY,w:70,h:30,action:'toggle-fast'});
 if(state.speechStatus)button(state.speechStatus==='finishing'?'Wait':'End',fastX+74,fastY,78,'toggle-voice',true);
 else{
  box(fastX+74,fastY,78,30,C.panel);icon('microphone',fastX+80,fastY+4);
  draw('Record',fastX+101,fastY+20,12,C.accent);
  hits.push({x:fastX+74,y:fastY,w:78,h:30,action:'toggle-voice'});
 }
 if(state.busy){spinner(w-194,y+11,time);button('Stop',w-170,y+5,68,'stop');}
 button(state.busy?'Steer':'Submit',w-94,y+5,80,'submit');
 text.render();
});
function inside(e,r){return e.x>=r.x&&e.x<r.x+r.w&&e.y>=r.y&&e.y<r.y+r.h;}
function hitEditor(e,r,extend){
 const index=Math.max(0,Math.min(r.all.length-1,r.offset+Math.floor((e.y-r.y-6)/r.lineH))),l=r.all[index];let col=0,advance=0;
 for(const ch of l.text){const a=measure(ch,r.size);if(e.x-r.x-10<advance+a*.5)break;advance+=a;col+=ch.length;}
 // Native editor offsets are UTF-8 bytes, whereas JavaScript strings use UTF-16.
 const prefix=state[r.field==='reply'?'response':r.field].text.slice(0,l.start+col);
 let bytes=0;for(const ch of prefix){const n=ch.codePointAt(0);bytes+=n<128?1:n<2048?2:n<65536?3:4;}
 api.emit('host',{action:'focus',field:r.field,cursor:bytes,extend});
}
api.onEvent(e=>{
 if(!state.scale)return;const p={...e,x:e.x/state.scale,y:e.y/state.scale};
 if(e.type==='pointerdown'){
  for(const b of hits)if(inside(p,b)){api.emit('host',{action:b.action});return;}
  for(const r of editHits)if(inside(p,r)){drag=r;hitEditor(p,r,!!e.shiftKey);return;}
 }
 if(e.type==='pointermove'&&drag&&e.buttons){hitEditor(p,drag,true);}
 if(e.type==='pointerup')drag=null;
 if(e.type==='wheel')for(const r of editHits)if(inside(p,r)){scrolls[r.field]=Math.max(0,(scrolls[r.field]||0)+(r.field==='reply'?-1:1)*Math.sign(e.deltaY)*3);break;}
});
globalThis.host={update};

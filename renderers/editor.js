// Local file browser and text editor. Files change only on explicit Save.
const {gpu,font}=api;
const atlas=gpu.createTexture({size:[font.width,font.height],format:'r8unorm',usage:GPUTextureUsage.COPY_DST|GPUTextureUsage.TEXTURE_BINDING});
gpu.writeTexture(atlas,font.pixels);
const module=gpu.createShaderModule({code:`
struct Screen {size:vec2f,pad:vec2f}
@group(0) @binding(0) var<uniform> screen:Screen;
@group(0) @binding(1) var atlas:texture_2d<f32>;
@group(0) @binding(2) var atlasSampler:sampler;
struct Out { @builtin(position) position:vec4f,@location(0) uv:vec2f,@location(1) color:vec4f }
@vertex fn vs(@location(0) p:vec2f,@location(1) uv:vec2f,@location(2) color:vec4f)->Out {
 var o:Out;o.position=vec4f(p.x/screen.size.x*2-1,1-p.y/screen.size.y*2,0,1);o.uv=uv;o.color=color;return o;
}
@fragment fn fs(o:Out)->@location(0) vec4f {
 let d=textureSample(atlas,atlasSampler,o.uv).r;
 let aa=max(fwidth(d),0.005);
 let alpha=select(smoothstep(0.5-aa,0.5+aa,d),1.0,o.uv.x<0);
 return vec4f(o.color.rgb,o.color.a*alpha);
}`});
const vertices=gpu.createBuffer({size:8388608,usage:GPUBufferUsage.VERTEX|GPUBufferUsage.COPY_DST});
const screen=gpu.createBuffer({size:16,usage:GPUBufferUsage.UNIFORM|GPUBufferUsage.COPY_DST});
const pipeline=gpu.createRenderPipeline({vertex:{module,buffers:[{arrayStride:32,attributes:[{shaderLocation:0,offset:0,format:'float32x2'},{shaderLocation:1,offset:8,format:'float32x2'},{shaderLocation:2,offset:16,format:'float32x4'}]}]},fragment:{module,targets:[{format:'rgba8unorm',blend:true}]}});
const group=gpu.createBindGroup({layout:gpu.getBindGroupLayout(pipeline),entries:[{binding:0,resource:{kind:'buffer',id:screen}},{binding:1,resource:{kind:'view',id:gpu.createView(atlas)}},{binding:2,resource:{kind:'sampler',id:gpu.createSampler()}}]});
const TextDocument=new Function(api.files.text('renderers/editor-model.js')+';return TextDocument;')();
const ROOT='/home/geoffrey/Reference/OffTopic/experimental-ai-desktop-native';
let root=ROOT,pathInput=ROOT,focus='code',query='',findVisible=false,status='Ready',modal=null;
const docs=new Map(),expanded=new Set([ROOT,ROOT+'/src',ROOT+'/js',ROOT+'/renderers']),listing=new Map();
let active=null,treeScroll=0,codeFont=16,treeRows=[],hits=[],layout={},drag=false,dirty=true,oldW=0,oldH=0;
let draftPending=false,draftTime=0,lastTime=0;
const ink=[0.16,0.21,0.25,1],muted=[0.43,0.49,0.54,1],accent=[0.18,0.43,0.34,1],pale=[0.85,0.93,0.89,1],white=[1,1,1,1];
function document(){return docs.get(active);}
function mark(){dirty=true;draftPending=true;draftTime=lastTime;}
function entries(path){if(!listing.has(path)){try{listing.set(path,api.files.list(path).sort((a,b)=>{const names=['src','js','renderers','examples','assets','scripts','tests'];const rank=e=>path===ROOT?(names.includes(e.name)?names.indexOf(e.name):e.name.startsWith('.')?30:20):0;return Number(b.directory)-Number(a.directory)||rank(a)-rank(b)||a.name.localeCompare(b.name);}));}catch(e){status=String(e);listing.set(path,[]);}}return listing.get(path);}
function rows(path,depth=0){const result=[];for(const e of entries(path)){if(e.name==='.git'||e.name==='target'||e.name==='node_modules'||e.name==='__pycache__')continue;const full=path+'/'+e.name;result.push({...e,path:full,depth});if(e.directory&&expanded.has(full))result.push(...rows(full,depth+1));}return result;}
function openFile(path){try{if(!docs.has(path)){if(api.files.read(path).byteLength>1024*1024)throw Error('File exceeds the editor limit of 1 MiB.');const text=api.files.text(path);if(text.includes('\0'))throw Error('Binary file: choose a text file.');docs.set(path,new TextDocument(path,text));}active=path;focus='code';status='Opened '+path.split('/').pop();mark();}catch(e){status=String(e);dirty=true;}}
function changeRoot(path){try{api.files.list(path);root=path.replace(/\/$/,'')||'/';pathInput=root;expanded.add(root);treeScroll=0;listing.clear();focus='code';status='Folder opened';mark();}catch(e){status=String(e);dirty=true;}}
function save(force=false){const d=document();if(!d)return;try{if(!force&&api.files.text(d.path)!==d.original){modal={type:'conflict'};dirty=true;return;}api.files.writeText(d.path,d.text);d.original=d.text;modal=null;status='Saved '+d.path.split('/').pop();listing.clear();mark();}catch(e){status='Save failed: '+e;dirty=true;}}
function revert(){const d=document();if(!d)return;try{const text=api.files.text(d.path);d.replace(0,d.text.length,text);d.original=text;modal=null;status='Reloaded from disk';mark();}catch(e){status=String(e);dirty=true;}}
function persistDrafts(){try{api.files.writeText('.local/editor-session.json',JSON.stringify({root,active,docs:[...docs.values()].map(d=>({path:d.path,text:d.text,original:d.original,caret:d.caret,anchor:d.anchor,scroll:d.scroll,horizontal:d.horizontal}))}));draftPending=false;}catch(e){status='Draft recovery could not be saved: '+e;dirty=true;}}
try{const session=api.files.json('.local/editor-session.json');if(session.root){root=session.root;pathInput=root;}for(const state of session.docs||[]){const d=new TextDocument(state.path,state.text);d.original=state.original;if(!d.dirty){try{d.text=d.original=api.files.text(d.path);}catch(_){}}d.caret=Math.min(state.caret,d.text.length);d.anchor=Math.min(state.anchor,d.text.length);d.scroll=state.scroll;d.horizontal=state.horizontal;docs.set(d.path,d);}active=session.active;if(!docs.has(active))active=null;}catch(_){}
expanded.add(root);
if(!active)openFile(ROOT+'/src/main.rs');
function ensureCaret(){const d=document();if(!d||!layout.rows)return;const p=d.location(),line=d.lines.strings[p.line],column=visualColumn(line,p.column);if(p.line<d.scroll)d.scroll=p.line;if(p.line>=d.scroll+layout.rows)d.scroll=p.line-layout.rows+1;if(column<d.horizontal)d.horizontal=column;if(column>=d.horizontal+layout.columns)d.horizontal=Math.max(0,column-layout.columns+2);}
function visualColumn(line,column){let v=0;for(let i=0;i<column;i++)v+=line[i]==='\t'?4-v%4:1;return v;}
function actualColumn(line,visual){let v=0;for(let i=0;i<line.length;i++){const next=v+(line[i]==='\t'?4-v%4:1);if(next>visual)return i;v=next;}return line.length;}
function pointIndex(x,y){const d=document();const line=Math.max(0,Math.min(d.lines.strings.length-1,d.scroll+Math.floor((y-layout.top)/layout.lineHeight)));return d.index(line,actualColumn(d.lines.strings[line],Math.max(0,Math.round((x-layout.codeX)/layout.cell)+d.horizontal)));}
function findNext(back=false){const d=document();if(d){status=d.find(query,back)?'Match selected':'No match';ensureCaret();mark();}}
api.onEvent(e=>{
 const d=document();lastTime=lastTime||0;
 if(e.type==='resize'){dirty=true;return;}
 if(e.type==='pointerdown'&&e.button===0){
  const hit=hits.slice().reverse().find(t=>e.x>=t.x&&e.x<=t.x+t.w&&e.y>=t.y&&e.y<=t.y+t.h);
  if(hit){hit.fn();dirty=true;return;}
  if(!modal&&d&&e.x>=layout.codeX-50&&e.y>=layout.top&&e.y<layout.bottom){focus='code';const index=pointIndex(e.x,e.y);d.move(index,e.shiftKey);drag=true;mark();}
 }
 if(e.type==='pointermove'&&drag&&d){d.move(pointIndex(e.x,e.y),true);mark();}
 if(e.type==='pointerup')drag=false;
 if(e.type==='wheel'&&!modal){if(e.x<layout.sidebar){treeScroll=Math.max(0,treeScroll+Math.sign(e.deltaY)*3);}else if(d){if(e.shiftKey||Math.abs(e.deltaX||0)>Math.abs(e.deltaY||0))d.horizontal=Math.max(0,d.horizontal+Math.sign(e.deltaX||e.deltaY)*5);else d.scroll=Math.max(0,Math.min(d.lines.strings.length-1,d.scroll+Math.sign(e.deltaY)*3));}dirty=true;}
 if(modal){if(e.type==='keydown'&&e.key==='Escape'){modal=null;dirty=true;}return;}
 if(e.type==='textinput'){
  if(focus==='path')pathInput+=e.text.replace(/[\r\n]/g,'');
  else if(focus==='find')query+=e.text.replace(/[\r\n]/g,'');
  else if(d){d.insert(e.text);ensureCaret();}
  mark();return;
 }
 if(e.type!=='keydown')return;
 const control=e.ctrlKey||e.metaKey,key=e.key;
 if(control&&key.toLowerCase()==='s'){save();return;}
 if(control&&key.toLowerCase()==='f'){findVisible=true;focus='find';dirty=true;return;}
 if(focus==='path'||focus==='find'){
  if(control&&key.toLowerCase()==='a'){if(focus==='path')pathInput='';else query='';}
  else if(key==='Backspace'){if(focus==='path')pathInput=pathInput.slice(0,-1);else query=query.slice(0,-1);}
  else if(key==='Enter'){if(focus==='path')changeRoot(pathInput);else findNext(e.shiftKey);}
  else if(key==='Escape'){focus='code';findVisible=false;}
  dirty=true;return;
 }
 if(!d)return;
 if(control&&key.toLowerCase()==='a'){d.anchor=0;d.caret=d.text.length;}
 else if(control&&key.toLowerCase()==='z'){if(e.shiftKey)d.redo();else d.undo();}
 else if(control&&key.toLowerCase()==='y')d.redo();
 else if(key==='ArrowLeft')d.horizontalMove(-1,e.shiftKey,control);
 else if(key==='ArrowRight')d.horizontalMove(1,e.shiftKey,control);
 else if(key==='ArrowUp')d.verticalMove(-1,e.shiftKey);
 else if(key==='ArrowDown')d.verticalMove(1,e.shiftKey);
 else if(key==='PageUp')d.verticalMove(-Math.max(1,layout.rows-1),e.shiftKey);
 else if(key==='PageDown')d.verticalMove(Math.max(1,layout.rows-1),e.shiftKey);
 else if(key==='Home')d.move(control?0:d.index(d.location().line,0),e.shiftKey);
 else if(key==='End')d.move(control?d.text.length:d.index(d.location().line,Infinity),e.shiftKey);
 else if(key==='Backspace')d.erase(true);
 else if(key==='Delete')d.erase(false);
 else if(key==='Enter')d.newline();
 else if(key==='Tab')d.insert('    ');
 else if(key==='Escape'){d.anchor=d.caret;findVisible=false;}
 else return;
 ensureCaret();mark();
});
api.onFrame(({width:w,height:h,time})=>{
 lastTime=time;if(draftPending&&time-draftTime>0.8)persistDrafts();
 if(!dirty&&w===oldW&&h===oldH)return;dirty=false;oldW=w;oldH=h;
 const d=document(),data=[];hits=[];
 const sidebar=Math.min(330,Math.max(245,w*0.23)),top=164,lineHeight=codeFont*1.5,cell=codeFont*0.63;
 layout={sidebar,top,lineHeight,cell,codeX:sidebar+73,bottom:h-43,rows:Math.max(1,Math.floor((h-43-top)/lineHeight)),columns:Math.max(8,Math.floor((w-sidebar-96)/cell))};
 function quad(x,y,w,h,u,v,uw,vh,c){for(const [a,b] of [[0,0],[1,0],[0,1],[0,1],[1,0],[1,1]])data.push(x+a*w,y+b*h,u+a*uw,v+b*vh,c[0],c[1],c[2],c[3]);}
 function rect(x,y,w,h,c,r=8){if(api.roundedRect)api.roundedRect(quad,x,y,w,h,c,r);else quad(x,y,w,h,-1,0,0,0,c);}
 function text(s,x,y,size=15,c=ink,max=10000,mono=false){const k=size/font.size,end=x+max;for(const ch of s){const g=font.glyphs[ch]||font.glyphs['?'],advance=mono?cell:g.advance*k;if(x+advance>end)break;quad(x+(mono?(cell-g.advance*k)/2:0)+g.xOffset*k,y+g.yOffset*k,g.width*k,g.height*k,g.x/font.width,g.y/font.height,g.width/font.width,g.height/font.height,c);x+=advance;}}
 function hit(x,y,w,h,fn){hits.push({x,y,w,h,fn});}
 function button(label,x,y,width,fn,active=false){rect(x,y,width,32,active?pale:[0.92,0.94,0.95,1]);text(label,x+11,y+22,14,active?accent:ink,width-16);hit(x,y,width,32,fn);}
 rect(0,0,w,h,[0.985,0.99,0.995,1]);
 text('Files & code',22,35,26);text('Browse Field and edit local text files',22,60,14,muted);
 const pathX=sidebar+20;rect(pathX,15,w-pathX-22,39,focus==='path'?pale:white);text(pathInput+(focus==='path'?'|':''),pathX+12,41,14,muted,w-pathX-48);hit(pathX,15,w-pathX-22,39,()=>focus='path');
 button('Up',20,78,49,()=>{const parent=root.slice(0,root.lastIndexOf('/'))||'/';changeRoot(parent);});button('Field',77,78,66,()=>changeRoot(ROOT));button('Refresh',151,78,81,()=>{listing.clear();status='Folder refreshed';});
 text(root.split('/').pop()||'/',22,143,13,muted,sidebar-34);
 let bx=sidebar+20;button('Save',bx,76,67,()=>save(),d?.dirty);bx+=75;button('Revert',bx,76,72,()=>{if(d?.dirty)modal={type:'revert'};else revert();});bx+=80;button('Undo',bx,76,66,()=>{d?.undo();ensureCaret();mark();});bx+=74;button('Redo',bx,76,66,()=>{d?.redo();ensureCaret();mark();});bx+=74;button('Find',bx,76,62,()=>{findVisible=!findVisible;focus=findVisible?'find':'code';});bx+=70;
 button('-',w-85,76,28,()=>{codeFont=Math.max(12,codeFont-1);});button('+',w-49,76,28,()=>{codeFont=Math.min(24,codeFont+1);});
 rect(0,157,sidebar,h-157,[0.945,0.96,0.97,1]);
 treeRows=rows(root);const visibleTree=Math.max(1,Math.floor((h-211)/27));treeScroll=Math.max(0,Math.min(treeScroll,Math.max(0,treeRows.length-visibleTree)));
 for(let i=0;i<visibleTree&&i+treeScroll<treeRows.length;i++){
  const row=treeRows[i+treeScroll],y=165+i*27,x=18+row.depth*15;
  if(row.path===active)rect(8,y-2,sidebar-16,26,pale,5);
  const title=(row.directory?(expanded.has(row.path)?'v  ':'>  '):'    ')+row.name+(docs.get(row.path)?.dirty?' *':'');
  text(title,x,y+17,14,row.path===active?accent:ink,sidebar-x-15);hit(6,y-2,sidebar-12,27,()=>{if(row.directory){if(expanded.has(row.path))expanded.delete(row.path);else expanded.add(row.path);dirty=true;}else openFile(row.path);});
 }
 let tx=sidebar+15;
 for(const doc of docs.values()){const name=doc.path.split('/').pop()+(doc.dirty?' *':''),tw=Math.min(210,name.length*8+22);if(tx+tw>w-20)break;button(name,tx,118,tw,()=>{active=doc.path;focus='code';mark();},doc.path===active);tx+=tw+7;}
 if(findVisible){rect(sidebar+13,115,w-sidebar-28,39,[0.95,0.97,0.98,1]);text('Find:',sidebar+25,141,14,muted);rect(sidebar+70,120,Math.max(80,w-sidebar-300),28,white);text(query+(focus==='find'?'|':''),sidebar+80,141,14,ink,Math.max(60,w-sidebar-320));hit(sidebar+70,120,Math.max(80,w-sidebar-300),28,()=>focus='find');button('Next',w-207,118,58,()=>findNext());button('Prev',w-142,118,58,()=>findNext(true));button('Close',w-77,118,58,()=>{findVisible=false;focus='code';});}
 if(d){
  const [a,b]=d.range,caret=d.location();d.scroll=Math.min(d.scroll,Math.max(0,d.lines.strings.length-1));
  for(let row=0;row<layout.rows&&row+d.scroll<d.lines.strings.length;row++){
   const lineIndex=row+d.scroll,source=d.lines.strings[lineIndex],y=top+row*lineHeight,base=y+codeFont+2,start=d.lines.starts[lineIndex];
   if(lineIndex===caret.line)rect(sidebar+5,y,w-sidebar-14,lineHeight,[0.95,0.97,0.985,1],3);
   text(String(lineIndex+1),sidebar+11,base,codeFont-2,muted,47);
   let expandedLine='',col=0;for(const ch of source){if(ch==='\t'){const n=4-col%4;expandedLine+=' '.repeat(n);col+=n;}else{expandedLine+=ch;col++;}}
   const first=Math.max(a,start),last=Math.min(b,start+source.length+(lineIndex<d.lines.strings.length-1?1:0));
   if(first<last){const c1=Math.max(0,visualColumn(source,Math.min(source.length,first-start))-d.horizontal),c2=Math.min(layout.columns,visualColumn(source,Math.min(source.length,last-start))-d.horizontal+(last>start+source.length?1:0));if(c2>c1)rect(layout.codeX+c1*cell,y,(c2-c1)*cell,lineHeight,[0.79,0.87,0.95,1],2);}
   const visible=expandedLine.slice(d.horizontal,d.horizontal+layout.columns),comment=source.trimStart().startsWith('//')||source.trimStart().startsWith('#');
   const token=/(["'`][^"'`]*["'`]|\b(?:const|let|var|fn|pub|use|mod|struct|impl|enum|match|if|else|for|while|return|function|class|new|async|await|true|false|null|self|mut|def|import|from)\b|\b\d+(?:\.\d+)?\b)/g;
   let lastToken=0,m;
   const drawCode=(s,at,color)=>text(s,layout.codeX+at*cell,base,codeFont,color,layout.columns*cell-at*cell,true);
   if(comment)drawCode(visible,0,[0.37,0.49,0.43,1]);else{while((m=token.exec(visible))){drawCode(visible.slice(lastToken,m.index),lastToken,ink);const color=/^["'`]/.test(m[0])?[0.56,0.34,0.19,1]:/^\d/.test(m[0])?[0.12,0.42,0.57,1]:[0.43,0.31,0.62,1];drawCode(m[0],m.index,color);lastToken=m.index+m[0].length;}drawCode(visible.slice(lastToken),lastToken,ink);}
   if(lineIndex===caret.line&&focus==='code'&&!modal){const column=visualColumn(source,caret.column)-d.horizontal;if(column>=0&&column<=layout.columns)rect(layout.codeX+column*cell,y+2,1.5,lineHeight-4,accent,0);}
  }
  const pos=d.location();rect(sidebar,h-39,w-sidebar,39,[0.93,0.96,0.97,1]);text('Ln '+(pos.line+1)+', Col '+(pos.column+1)+'   '+(d.dirty?'Unsaved':'Saved')+'   |   '+d.path.split('/').pop(),sidebar+15,h-15,13,muted,w-sidebar-30);
 }
 rect(0,h-42,sidebar,42,[0.91,0.94,0.95,1]);text(status,15,h-16,12,muted,sidebar-25);
 if(modal){hits=[];rect(0,0,w,h,[0.91,0.94,0.96,0.83]);const mw=Math.min(610,w-50),mx=(w-mw)/2,my=h/2-95;rect(mx,my,mw,190,white,16);text(modal.type==='conflict'?'This file changed on disk':'Discard unsaved changes?',mx+25,my+40,23);text(modal.type==='conflict'?'Reload the disk version, or overwrite it with your buffer.':'Revert reloads the file from disk. Undo can restore your edits.',mx+25,my+78,15,muted,mw-50);button('Cancel',mx+25,my+123,85,()=>modal=null);button('Reload disk',mx+124,my+123,116,()=>revert());if(modal.type==='conflict')button('Save anyway',mx+255,my+123,130,()=>save(true));}
 gpu.writeBuffer(vertices,new Float32Array(data));gpu.writeBuffer(screen,new Float32Array([w,h,0,0]));gpu.submit([{op:'render',attachment:{view:0,clearValue:[0.985,0.99,0.995,1]},commands:[{op:'pipeline',id:pipeline},{op:'group',index:0,id:group},{op:'vertex',slot:0,id:vertices},{op:'draw',count:data.length/8}]}]);
});
api.editor={inspect:()=>({root,path:active,focus,dirty:document()?.dirty,caret:document()?.caret,selection:document()?.range,scroll:document()?.scroll,text:document()?.text,open:[...docs.keys()],status,modal:modal?.type}),open:openFile,save:()=>save(),revert,flush:persistDrafts};

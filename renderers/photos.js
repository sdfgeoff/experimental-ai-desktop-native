// Local photo browser. Build its private index with scripts/index_photos.py.
const {gpu,font}=api;
const photos=api.files.json('.local/photos/index.json');
const folders=[...new Set(photos.map(p=>p.folder))].sort();
let folder=folders.find(p=>p.endsWith('/PhotoReview/SamplePhotos'))||null;
let scroll=0,folderScroll=0,selected=-1,hover=null,targets=[],filtered=[];
const cache=new Map();
const folderCounts=new Map();for(const p of photos)folderCounts.set(p.folder,(folderCounts.get(p.folder)||0)+1);
let dirty=true,needsImages=false,loadsThisFrame=0,lastWidth=0,lastHeight=0;
const screen=gpu.createBuffer({size:16,usage:GPUBufferUsage.UNIFORM|GPUBufferUsage.COPY_DST});
const vertices=gpu.createBuffer({size:2097152,usage:GPUBufferUsage.VERTEX|GPUBufferUsage.COPY_DST});
const sampler=gpu.createSampler({magFilter:'linear'});
const shader=`
struct Screen { size:vec2f,pad:vec2f }
@group(0) @binding(0) var<uniform> screen:Screen;
@group(0) @binding(1) var tex:texture_2d<f32>;
@group(0) @binding(2) var smp:sampler;
struct Out { @builtin(position) p:vec4f,@location(0) uv:vec2f,@location(1) color:vec4f }
@vertex fn vs(@location(0) p:vec2f,@location(1) uv:vec2f,@location(2) color:vec4f)->Out {
 var o:Out;o.p=vec4f(p.x/screen.size.x*2-1,1-p.y/screen.size.y*2,0,1);o.uv=uv;o.color=color;return o;
}
@fragment fn fs(o:Out)->@location(0) vec4f {
 let d=textureSample(tex,smp,o.uv).r; let aa=max(fwidth(d),0.005);
 return vec4f(o.color.rgb,o.color.a*select(smoothstep(0.5-aa,0.5+aa,d),1.0,o.uv.x<0));
}
@fragment fn photo(o:Out)->@location(0) vec4f {
 let q=abs(o.uv-0.5)-vec2f(0.475);let d=length(max(q,vec2f(0.0)))+min(max(q.x,q.y),0.0)-0.025;
 let c=textureSample(tex,smp,o.uv)*o.color;return vec4f(c.rgb,c.a*(1.0-smoothstep(-fwidth(d),fwidth(d),d)));
}
`;
const module=gpu.createShaderModule({code:shader});
function pipeline(entryPoint){return gpu.createRenderPipeline({vertex:{module,buffers:[{arrayStride:32,attributes:[{shaderLocation:0,offset:0,format:'float32x2'},{shaderLocation:1,offset:8,format:'float32x2'},{shaderLocation:2,offset:16,format:'float32x4'}]}]},fragment:{module,entryPoint,targets:[{format:'rgba8unorm',blend:true}]}});}
const ui=pipeline('fs'),photo=pipeline('photo');
function binding(texture,pipelineId){return gpu.createBindGroup({layout:gpu.getBindGroupLayout(pipelineId),entries:[{binding:0,resource:{kind:'buffer',id:screen}},{binding:1,resource:{kind:'view',id:gpu.createView(texture)}},{binding:2,resource:{kind:'sampler',id:sampler}}]});}
const atlas=gpu.createTexture({size:[font.width,font.height],format:'r8unorm',usage:GPUTextureUsage.COPY_DST|GPUTextureUsage.TEXTURE_BINDING});gpu.writeTexture(atlas,font.pixels);
const uiGroup=binding(atlas,ui);
function imageFor(p){
 const path=selected<0?(p.thumbnail||p.preview):p.preview;
 if(cache.has(path)){const v=cache.get(path);cache.delete(path);cache.set(path,v);return v;}
 if(loadsThisFrame>=1){needsImages=true;return null;}
 loadsThisFrame++;
 const im=api.files.image(path),texture=gpu.createTexture({size:[im.width,im.height],format:'rgba8unorm',usage:GPUTextureUsage.COPY_DST|GPUTextureUsage.TEXTURE_BINDING});gpu.writeTexture(texture,im.pixels);
 const value={texture,group:binding(texture,photo),w:im.width,h:im.height};cache.set(path,value);return value;
}
const white=[0.15,0.20,0.24,1],muted=[0.43,0.48,0.52,1],accent=[0.17,0.39,0.32,1];
let data=[],draws=[];
function quad(x,y,w,h,u,v,uw,vh,color,pipe=ui,group=uiGroup){const first=data.length/8;for(const [a,b] of [[0,0],[1,0],[0,1],[0,1],[1,0],[1,1]])data.push(x+a*w,y+b*h,u+a*uw,v+b*vh,color[0],color[1],color[2],color[3]);const prev=draws[draws.length-1];if(prev&&prev.pipe===pipe&&prev.group===group)prev.count+=6;else draws.push({pipe,group,first,count:6});}
function rect(x,y,w,h,c){if(api.roundedRect)api.roundedRect(quad,x,y,w,h,c,12);else quad(x,y,w,h,-1,0,0,0,c);}
function text(s,x,y,size=16,c=white,max=1000){let end=x+max;const scale=size/font.size;for(const ch of s){const g=font.glyphs[ch]||font.glyphs['?'];if(x+g.advance*scale>end)break;quad(x+g.xOffset*scale,y+g.yOffset*scale,g.width*scale,g.height*scale,g.x/font.width,g.y/font.height,g.width/font.width,g.height/font.height,c);x+=g.advance*scale;}}
function button(label,x,y,w,fn,active=false){rect(x,y,w,34,active?[0.83,0.91,0.87,1]:[0.93,0.95,0.96,1]);text(label,x+12,y+23,15,active?accent:white,w-20);targets.push({x,y,w,h:34,fn});}
function drawImage(p,x,y,w,h){const im=imageFor(p);if(!im)return;const s=Math.min(w/im.w,h/im.h),iw=im.w*s,ih=im.h*s;quad(x+(w-iw)/2,y+(h-ih)/2,iw,ih,0,0,1,1,[1,1,1,1],photo,im.group);}
function refresh(){filtered=photos.filter(p=>!folder||p.folder===folder);}
refresh();
function choose(f){folder=f;scroll=0;selected=-1;refresh();}
function move(d){selected=Math.max(0,Math.min(filtered.length-1,selected+d));}
api.onEvent(e=>{
 if(e.type==='pointermove')return;
 if(['pointerdown','wheel','keydown','resize'].includes(e.type))dirty=true;
 if(e.type==='pointerdown'&&e.button===0){const t=targets.slice().reverse().find(t=>e.x>=t.x&&e.x<t.x+t.w&&e.y>=t.y&&e.y<t.y+t.h);if(t)t.fn();}
 if(e.type==='wheel'&&selected<0){if(e.x<280)folderScroll=Math.max(0,Math.min(Math.max(0,folders.length*47-(api.height-265)),folderScroll+e.deltaY));else scroll=Math.max(0,scroll+e.deltaY);}
 if(e.type==='keydown'){
  if(e.key==='Escape')selected=-1;
  if(selected>=0){if(e.key==='ArrowRight')move(1);if(e.key==='ArrowLeft')move(-1);}
  else {if(e.key==='PageDown')scroll+=api.height-250;if(e.key==='PageUp')scroll=Math.max(0,scroll-api.height+250);if(e.key==='Home')scroll=0;}
 }
});
api.onFrame(({width:w,height:h})=>{
 if(!dirty&&w===lastWidth&&h===lastHeight)return;
 dirty=false;lastWidth=w;lastHeight=h;needsImages=false;loadsThisFrame=0;
 data=[];draws=[];targets=[];
 rect(0,0,w,h,[0.98,0.985,0.99,1]);
 text('Photos',30,54,32);text('ON THIS COMPUTER',31,80,11,muted);
 if(selected>=0){
  const p=filtered[selected];
  button('Back to gallery',30,101,155,()=>selected=-1);
  button('< Previous',w-280,30,118,()=>move(-1));button('Next >',w-148,30,118,()=>move(1));
  text(`${selected+1} / ${filtered.length}`,w/2-35,52,16,muted);
  drawImage(p,35,152,w-70,h-280);
  text(p.name,35,h-94,20);text(p.path,35,h-66,14,muted,w-70);
  text(`${p.width} x ${p.height}   |   Left / right to browse   |   Esc to return`,35,h-40,14,muted);
 }else{
  rect(0,104,280,h-104,[0.94,0.96,0.965,1]);
  button('All JPEGs  ('+photos.length+')',20,123,240,()=>choose(null),!folder);
  text('FOLDERS',25,192,12,muted);
  let y=212-folderScroll;
  for(const f of folders){
   if(y>=206&&y+42<h-52){const count=folderCounts.get(f);button(f.split('/').pop()+'  ('+count+')',20,y,240,()=>choose(f),f===folder);text(f.replace('/home/geoffrey/',''),27,y+43,10,muted,230);}
   y+=47;
  }
  const left=310,area=w-left-30,cols=Math.max(1,Math.floor(area/290)),cw=(area-(cols-1)*20)/cols,rowH=cw*0.66+61;
  text(folder?folder.split('/').pop():'All JPEGs',left,58,26);text(`${filtered.length} images  |  Click a photo to enlarge`,left,86,14,muted);
  text(folder?folder.replace('/home/geoffrey/','~/'):'Home folder scan; datasets, hidden folders and dependencies excluded',left,115,13,muted,area);
  const available=h-204;scroll=Math.min(scroll,Math.max(0,Math.ceil(filtered.length/cols)*rowH-available));
  for(let i=0;i<filtered.length;i++){
   const p=filtered[i],x=left+(i%cols)*(cw+20),y=148+Math.floor(i/cols)*rowH-scroll;
   if(y<135||y+rowH>h-44)continue;
   const ih=cw*0.66;
   rect(x,y,cw,ih,[0.91,0.93,0.94,1]);drawImage(p,x+3,y+3,cw-6,ih-6);
   text(p.name,x,y+ih+24,14,white,cw);text(`${p.width} x ${p.height}`,x,y+ih+43,12,muted,cw);
   targets.push({x,y,w:cw,h:rowH-6,fn:()=>selected=i});
  }
  rect(280,h-40,w-280,40,[0.98,0.985,0.99,1]);text('Scroll to browse  /  Choose a folder on the left',left,h-17,13,muted);
 }
 gpu.writeBuffer(vertices,new Float32Array(data));gpu.writeBuffer(screen,new Float32Array([w,h,0,0]));
 const commands=[{op:'vertex',slot:0,id:vertices}];for(const d of draws)commands.push({op:'pipeline',id:d.pipe},{op:'group',index:0,id:d.group},{op:'draw',count:d.count,firstVertex:d.first});
 gpu.submit([{op:'render',attachment:{view:0,clearValue:[0.98,0.985,0.99,1]},commands}]);
 dirty=needsImages;
 while(cache.size>80){const key=cache.keys().next().value;const v=cache.get(key);gpu.destroy(v.group);gpu.destroy(v.texture);cache.delete(key);}
});

api.photoGallery={inspect:()=>({folder,selected,scroll,folderScroll,count:filtered.length,cached:cache.size,needsImages,dirty})};

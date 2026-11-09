// Persistent desktop chrome. Views keep their own resources, camera and selection.
const {gpu,font}=api;
const definitions=api.files.json('renderers/views.json');
const views=new Map();
const saved=api.state.desktop;
let history=saved?.history?.filter(id=>definitions.some(d=>d.id===id))||definitions.map(d=>d.id);
if(!history.length)history=definitions.map(d=>d.id);
let cursor=Math.min(saved?.cursor??history.length-1,history.length-1);
let width=api.width,height=api.height,texture=null,viewTarget=null,contentGroup=null,lastClock='',buttons=[],shellDirty=true,contentDirty=true;
let contentW=width-24,contentH=height-92;
// Horizontal strips approximate circular corners without extra pipelines.
function roundedRect(quad,x,y,w,h,c,r=12){
 r=Math.min(r,w/2,h/2);quad(x,y+r,w,h-2*r,-1,0,0,0,c);
 const steps=24;for(let i=0;i<steps;i++){const a=i*r/steps,b=(i+1)*r/steps;const inset=r-Math.sqrt(Math.max(0,r*r-(r-(a+b)/2)**2));quad(x+inset,y+a,w-2*inset,b-a,-1,0,0,0,c);quad(x+inset,y+h-b,w-2*inset,b-a,-1,0,0,0,c);}
}
function current(){return history[cursor];}
function persist(){api.save({...api.state,desktop:{history,cursor}});}
function activate(){shellDirty=true;const v=getView(current());v.event?.({type:'resize',width:contentW,height:contentH});}
function navigate(delta){const next=cursor+delta;if(next<0||next>=history.length)return;cursor=next;persist();activate();}
function open(id){if(!definitions.some(d=>d.id===id)||id===current())return;history=history.slice(0,cursor+1);history.push(id);cursor++;persist();activate();}
function getView(id){
 if(views.has(id))return views.get(id);
 const def=definitions.find(d=>d.id===id),v={frame:null,event:null};
 const viewGpu={...gpu,submit(passes){contentDirty=true;gpu.submit(passes.map(pass=>pass.op==='render'?{...pass,attachment:{...pass.attachment,view:pass.attachment?.view===0?viewTarget:pass.attachment?.view}}:pass));}};
 const viewApi={...api,gpu:viewGpu,roundedRect,onFrame(fn){v.frame=fn;},onEvent(fn){v.event=fn;}};
 Object.defineProperties(viewApi,{width:{get:()=>contentW},height:{get:()=>contentH}});
 new Function('api',api.files.text(def.path))(viewApi);v.api=viewApi;views.set(id,v);return v;
}
const atlas=gpu.createTexture({size:[font.width,font.height],format:'r8unorm',usage:GPUTextureUsage.COPY_DST|GPUTextureUsage.TEXTURE_BINDING});gpu.writeTexture(atlas,font.pixels);
const screen=gpu.createBuffer({size:16,usage:GPUBufferUsage.UNIFORM|GPUBufferUsage.COPY_DST});
const vertices=gpu.createBuffer({size:524288,usage:GPUBufferUsage.VERTEX|GPUBufferUsage.COPY_DST});
const module=gpu.createShaderModule({code:`
struct Screen {size:vec2f,pad:vec2f}
@group(0) @binding(0) var<uniform> screen:Screen;
@group(0) @binding(1) var tex:texture_2d<f32>;
@group(0) @binding(2) var smp:sampler;
struct Out { @builtin(position) p:vec4f,@location(0) uv:vec2f,@location(1) color:vec4f }
@vertex fn vs(@location(0) p:vec2f,@location(1) uv:vec2f,@location(2) color:vec4f)->Out {var o:Out;o.p=vec4f(p.x/screen.size.x*2-1,1-p.y/screen.size.y*2,0,1);o.uv=uv;o.color=color;return o;}
@fragment fn fs(o:Out)->@location(0) vec4f {let d=textureSample(tex,smp,o.uv).r;let aa=max(fwidth(d),0.005);return vec4f(o.color.rgb,o.color.a*select(smoothstep(0.5-aa,0.5+aa,d),1.0,o.uv.x<0));}
@fragment fn content(o:Out)->@location(0) vec4f {
 let size=vec2f(textureDimensions(tex));let p=(o.uv-0.5)*size;let q=abs(p)-(size*0.5-vec2f(16.0));let d=length(max(q,vec2f(0.0)))+min(max(q.x,q.y),0.0)-16.0;
 return vec4f(textureSample(tex,smp,o.uv).rgb,1.0-smoothstep(-0.7,0.7,d));
}`});
function pipeline(entry){return gpu.createRenderPipeline({vertex:{module,buffers:[{arrayStride:32,attributes:[{shaderLocation:0,offset:0,format:'float32x2'},{shaderLocation:1,offset:8,format:'float32x2'},{shaderLocation:2,offset:16,format:'float32x4'}]}]},fragment:{module,entryPoint:entry,targets:[{format:'rgba8unorm',blend:true}]}});}
const ui=pipeline('fs'),content=pipeline('content'),sampler=gpu.createSampler({magFilter:'linear'});
function bind(pipe,view){return gpu.createBindGroup({layout:gpu.getBindGroupLayout(pipe),entries:[{binding:0,resource:{kind:'buffer',id:screen}},{binding:1,resource:{kind:'view',id:view}},{binding:2,resource:{kind:'sampler',id:sampler}}]});}
const uiGroup=bind(ui,gpu.createView(atlas));
function resize(w,h){width=w;height=h;contentW=Math.max(1,w-24);contentH=Math.max(1,h-92);if(contentGroup)gpu.destroy(contentGroup);if(viewTarget)gpu.destroy(viewTarget);if(texture)gpu.destroy(texture);texture=gpu.createTexture({size:[contentW,contentH],format:'rgba8unorm',usage:GPUTextureUsage.RENDER_ATTACHMENT|GPUTextureUsage.TEXTURE_BINDING});viewTarget=gpu.createView(texture);contentGroup=bind(content,viewTarget);activate();}
api.onEvent(e=>{
 if(e.type==='resize'){resize(e.width,e.height);return;}
 if(e.type==='keydown'&&e.altKey&&(e.key==='ArrowLeft'||e.key==='ArrowRight')){navigate(e.key==='ArrowLeft'?-1:1);return;}
 if(e.type==='pointerdown'&&e.y<76){const b=buttons.find(b=>e.x>=b.x&&e.x<=b.x+b.w&&e.y>=b.y&&e.y<=b.y+40);if(b)b.fn();return;}
 if(e.type.startsWith('pointer')||e.type==='wheel'){
  if(e.y<80&&e.type!=='pointerup')return;
  getView(current()).event?.({...e,x:e.x-12,y:e.y-80});
 }else getView(current()).event?.(e);
});
api.onFrame(frame=>{
 if(frame.width!==width||frame.height!==height)resize(frame.width,frame.height);
 getView(current()).frame?.({...frame,width:contentW,height:contentH});
 const now=new Date(),clock=String(now.getHours()).padStart(2,'0')+':'+String(now.getMinutes()).padStart(2,'0');
 if(!shellDirty&&!contentDirty&&clock===lastClock)return;
 lastClock=clock;shellDirty=false;contentDirty=false;
 const data=[];buttons=[];
 function quad(x,y,w,h,u,v,uw,vh,c){for(const [a,b] of [[0,0],[1,0],[0,1],[0,1],[1,0],[1,1]])data.push(x+a*w,y+b*h,u+a*uw,v+b*vh,c[0],c[1],c[2],c[3]);}
 function rect(x,y,w,h,c,r=12){roundedRect(quad,x,y,w,h,c,r);}
 function text(s,x,y,size=16,c=[0.19,0.24,0.28,1]){const scale=size/font.size;for(const ch of s){const g=font.glyphs[ch]||font.glyphs['?'];quad(x+g.xOffset*scale,y+g.yOffset*scale,g.width*scale,g.height*scale,g.x/font.width,g.y/font.height,g.width/font.width,g.height/font.height,c);x+=g.advance*scale;}}
 function button(label,x,w,fn,active=false,enabled=true){rect(x,18,w,40,active?[0.84,0.91,0.88,1]:[0.95,0.965,0.97,1]);text(label,x+14,44,15,enabled?[0.21,0.29,0.32,1]:[0.66,0.70,0.72,1]);buttons.push({x,y:18,w,fn:enabled?fn:()=>{}});}
 rect(12,8,width-24,60,[1,1,1,1],16);
 button('< Back',24,90,()=>navigate(-1),false,cursor>0);button('Forward >',122,110,()=>navigate(1),false,cursor<history.length-1);
 text('FIELD',255,43,14,[0.39,0.46,0.50,1]);let x=330;
 for(const d of definitions){const bw=d.title.length*8+30;button(d.title,x,bw,()=>open(d.id),current()===d.id);x+=bw+8;}
 const days=['Sun','Mon','Tue','Wed','Thu','Fri','Sat'];text(days[now.getDay()]+' '+now.getDate(),width-195,43,14,[0.47,0.53,0.57,1]);text(clock,width-101,44,20);
 const uiCount=data.length/8;
 quad(12,80,contentW,contentH,0,0,1,1,[1,1,1,1]);
 gpu.writeBuffer(vertices,new Float32Array(data));gpu.writeBuffer(screen,new Float32Array([width,height,0,0]));
 gpu.submit([{op:'render',attachment:{view:0,clearValue:[0.91,0.935,0.95,1]},commands:[{op:'vertex',slot:0,id:vertices},{op:'pipeline',id:ui},{op:'group',index:0,id:uiGroup},{op:'draw',count:uiCount},{op:'pipeline',id:content},{op:'group',index:0,id:contentGroup},{op:'draw',count:6,firstVertex:uiCount}]}]);
});
resize(width,height);
api.desktop={back:()=>navigate(-1),forward:()=>navigate(1),open,inspect:()=>({current:current(),history:[...history],cursor,clock:lastClock,loaded:[...views.keys()],viewStates:Object.fromEntries([...views].map(([id,v])=>[id,v.api.robotViewer?.inspect()||v.api.photoGallery?.inspect()||v.api.jetting?.inspect()||v.api.editor?.inspect()]))})};

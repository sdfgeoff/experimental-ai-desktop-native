// Orbit viewer for the mesh exported by the quadruped project.
const {gpu,font}=api,meta=api.files.json('.local/robot/model.json');
const mesh=gpu.createBuffer({size:meta.count*36,usage:GPUBufferUsage.VERTEX|GPUBufferUsage.COPY_DST});gpu.writeBuffer(mesh,api.files.read('.local/robot/vertices.bin'));
const camera=gpu.createBuffer({size:80,usage:GPUBufferUsage.UNIFORM|GPUBufferUsage.COPY_DST});
const sceneModule=gpu.createShaderModule({code:`
struct Camera { eye:vec4f, right:vec4f, up:vec4f, forward:vec4f, screen:vec4f }
@group(0) @binding(0) var<uniform> cam:Camera;
struct Out { @builtin(position) p:vec4f, @location(0) world:vec3f, @location(1) normal:vec3f, @location(2) color:vec3f }
@vertex fn vs(@location(0) p:vec3f,@location(1) n:vec3f,@location(2) c:vec3f)->Out {
 let rel=p-cam.eye.xyz;let z=dot(rel,cam.forward.xyz);var o:Out;
 o.p=vec4f(dot(rel,cam.right.xyz)*cam.screen.z/cam.screen.x,dot(rel,cam.up.xyz)*cam.screen.z,z*1.0001-0.010001,z);
 o.world=p;o.normal=n;o.color=c;return o;
}
@fragment fn fs(o:Out,@builtin(front_facing) front:bool)->@location(0) vec4f {
 let n=normalize(o.normal)*select(-1.0,1.0,front);let l=normalize(vec3f(-0.6,-0.4,1.0));
 let diffuse=max(dot(n,l),0.0);let rim=pow(1.0-abs(dot(n,normalize(cam.eye.xyz-o.world))),3.0);
 let color=o.color*(0.32+0.68*diffuse)+vec3f(0.11,0.16,0.19)*rim;
 return vec4f(pow(max(color,vec3f(0.0)),vec3f(0.82)),1.0);
}`});
const scenePipeline=gpu.createRenderPipeline({vertex:{module:sceneModule,buffers:[{arrayStride:36,attributes:[{shaderLocation:0,offset:0,format:'float32x3'},{shaderLocation:1,offset:12,format:'float32x3'},{shaderLocation:2,offset:24,format:'float32x3'}]}]},fragment:{module:sceneModule,targets:[{format:'rgba8unorm'}]},depthStencil:{format:'depth24plus',depthWriteEnabled:true,depthCompare:'less'}});
const sceneGroup=gpu.createBindGroup({layout:gpu.getBindGroupLayout(scenePipeline),entries:[{binding:0,resource:{kind:'buffer',id:camera}}]});
const lines=[];function line(a,b,c){for(const p of [a,b])lines.push(...p,0,0,1,...c);}
for(let i=-10;i<=10;i++){let p=i*0.25;let c=i===0?[0.64,0.70,0.74]:[0.78,0.82,0.85];line([-2.5,p,meta.floor-0.01],[2.5,p,meta.floor-0.01],c);line([p,-2.5,meta.floor-0.01],[p,2.5,meta.floor-0.01],c);}
const grid=gpu.createBuffer({size:lines.length*4,usage:GPUBufferUsage.VERTEX|GPUBufferUsage.COPY_DST});gpu.writeBuffer(grid,new Float32Array(lines));
const gridPipeline=gpu.createRenderPipeline({vertex:{module:sceneModule,buffers:[{arrayStride:36,attributes:[{shaderLocation:0,offset:0,format:'float32x3'},{shaderLocation:1,offset:12,format:'float32x3'},{shaderLocation:2,offset:24,format:'float32x3'}]}]},fragment:{module:sceneModule,targets:[{format:'rgba8unorm'}]},primitive:{topology:'line-list'},depthStencil:{format:'depth24plus',depthWriteEnabled:true,depthCompare:'less'}});
const gridGroup=gpu.createBindGroup({layout:gpu.getBindGroupLayout(gridPipeline),entries:[{binding:0,resource:{kind:'buffer',id:camera}}]});
const atlas=gpu.createTexture({size:[font.width,font.height],format:'r8unorm',usage:GPUTextureUsage.COPY_DST|GPUTextureUsage.TEXTURE_BINDING});
gpu.writeTexture(atlas,font.pixels);
const uiModule=gpu.createShaderModule({code:`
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
const uiVertices=gpu.createBuffer({size:262144,usage:GPUBufferUsage.VERTEX|GPUBufferUsage.COPY_DST});
const screen=gpu.createBuffer({size:16,usage:GPUBufferUsage.UNIFORM|GPUBufferUsage.COPY_DST});
const pipeline=gpu.createRenderPipeline({vertex:{module:uiModule,buffers:[{arrayStride:32,attributes:[{shaderLocation:0,offset:0,format:'float32x2'},{shaderLocation:1,offset:8,format:'float32x2'},{shaderLocation:2,offset:16,format:'float32x4'}]}]},fragment:{module:uiModule,targets:[{format:'rgba8unorm',blend:true}]}});
const group=gpu.createBindGroup({layout:gpu.getBindGroupLayout(pipeline),entries:[{binding:0,resource:{kind:'buffer',id:screen}},{binding:1,resource:{kind:'view',id:gpu.createView(atlas)}},{binding:2,resource:{kind:'sampler',id:gpu.createSampler()}}]});
let yaw=-0.8,pitch=0.52,distance=3.7,drag=null,auto=false,showGrid=true,buttons=[],dirty=true,depth=null,depthView=null,oldW=0,oldH=0;
function reset(){yaw=-0.8;pitch=0.52;distance=3.7;dirty=true;}
api.onEvent(e=>{
 if(e.type==='pointerdown'&&e.button===0){const b=buttons.find(b=>e.x>=b.x&&e.x<=b.x+b.w&&e.y>=b.y&&e.y<=b.y+34);if(b){b.fn();dirty=true;}else drag={x:e.x,y:e.y};}
 if(e.type==='pointermove'&&drag){yaw-=(e.x-drag.x)*0.008;pitch=Math.max(-1.4,Math.min(1.5,pitch+(e.y-drag.y)*0.008));drag={x:e.x,y:e.y};dirty=true;}
 if(e.type==='pointerup')drag=null;
 if(e.type==='wheel'){distance=Math.max(1.3,Math.min(12,distance*Math.exp(e.deltaY*0.001)));dirty=true;}
 if(e.type==='resize')dirty=true;
 if(e.type==='keydown'){if(e.key==='Home'||e.key==='r')reset();if(e.key===' '||e.key==='Space'){auto=!auto;dirty=true;}}
});
api.onFrame(({width:w,height:h,delta})=>{
 if(auto){yaw+=delta*0.25;dirty=true;}if(!dirty&&w===oldW&&h===oldH)return;dirty=false;
 if(w!==oldW||h!==oldH){if(depthView)gpu.destroy(depthView);if(depth)gpu.destroy(depth);depth=gpu.createTexture({size:[w,h],format:'depth24plus',usage:GPUTextureUsage.RENDER_ATTACHMENT});depthView=gpu.createView(depth);oldW=w;oldH=h;}
 const eye=[distance*Math.cos(pitch)*Math.cos(yaw),distance*Math.cos(pitch)*Math.sin(yaw),distance*Math.sin(pitch)];
 const forward=eye.map(v=>-v/distance),right=[-Math.sin(yaw),Math.cos(yaw),0],up=[-Math.sin(pitch)*Math.cos(yaw),-Math.sin(pitch)*Math.sin(yaw),Math.cos(pitch)];
 gpu.writeBuffer(camera,new Float32Array([...eye,0,...right,0,...up,0,...forward,0,w/h,h,2.1,0]));
 const data=[];buttons=[];
 function quad(x,y,w,h,u,v,uw,vh,color){for(const [a,b] of [[0,0],[1,0],[0,1],[0,1],[1,0],[1,1]])data.push(x+a*w,y+b*h,u+a*uw,v+b*vh,color[0],color[1],color[2],color[3]);}
 function rect(x,y,w,h,c){if(api.roundedRect)api.roundedRect(quad,x,y,w,h,c,12);else quad(x,y,w,h,-1,0,0,0,c);}
 function text(s,x,y,size=16,color=[0.16,0.21,0.25,1]){const scale=size/font.size;for(const ch of s){const g=font.glyphs[ch]||font.glyphs['?'];quad(x+g.xOffset*scale,y+g.yOffset*scale,g.width*scale,g.height*scale,g.x/font.width,g.y/font.height,g.width/font.width,g.height/font.height,color);x+=g.advance*scale;}}
 function button(label,x,y,width,fn,active=false){rect(x,y,width,34,active?[0.82,0.91,0.87,1]:[0.91,0.94,0.95,1]);text(label,x+12,y+23,14);buttons.push({x,y,w:width,fn});}
 rect(0,0,w,101,[1,1,1,0.96]);text('QUADRUPED',28,33,12,[0.19,0.43,0.35,1]);text('Robot.blend',26,70,30);
 text('13 bodies   /   12 joints   /   216,184 triangles',w>1200?280:28,w>1200?64:91,w>1200?15:12,[0.43,0.49,0.54,1]);
 button('Reset',w-393,36,78,reset);button('Top',w-303,36,64,()=>{pitch=1.5;yaw=-Math.PI/2;});button('Side',w-227,36,64,()=>{pitch=0;yaw=0;});button('Turntable',w-151,36,123,()=>auto=!auto,auto);
 rect(20,123,242,116,[1,1,1,0.94]);text('SOURCE MODEL',36,150,11,[0.44,0.51,0.56,1]);text('Authored Blender pose',36,176,16);text(meta.dimensions_mm.map(n=>Math.round(n)).join(' x ')+' mm',36,203,16);text('X / Y / Z dimensions',36,223,11,[0.44,0.51,0.56,1]);
 rect(0,h-60,w,60,[1,1,1,0.96]);text('Drag to orbit   /   Scroll to zoom   /   Home to reset   /   Space to rotate',28,h-34,14,[0.38,0.45,0.50,1]);text('robot-simulator-2/assets/Robot.blend',28,h-13,11,[0.45,0.52,0.57,1]);button(showGrid?'Grid on':'Grid off',w-115,h-48,90,()=>showGrid=!showGrid,showGrid);
 gpu.writeBuffer(uiVertices,new Float32Array(data));gpu.writeBuffer(screen,new Float32Array([w,h,0,0]));
 const cmds=[{op:'pipeline',id:scenePipeline},{op:'group',index:0,id:sceneGroup},{op:'vertex',slot:0,id:mesh},{op:'draw',count:meta.count}];
 if(showGrid)cmds.push({op:'pipeline',id:gridPipeline},{op:'group',index:0,id:gridGroup},{op:'vertex',slot:0,id:grid},{op:'draw',count:lines.length/9});
 gpu.submit([{op:'render',attachment:{view:0,clearValue:[0.95,0.965,0.98,1]},depth:{view:depthView},commands:cmds},{op:'render',attachment:{view:0,loadOp:'load'},commands:[{op:'pipeline',id:pipeline},{op:'group',index:0,id:group},{op:'vertex',slot:0,id:uiVertices},{op:'draw',count:data.length/8}]}]);
});
api.robotViewer={inspect:()=>({yaw,pitch,distance,auto,showGrid,triangles:meta.triangles})};

// Native GPU text and a locally handled button. No host text drawing on the canvas.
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
const vertices=gpu.createBuffer({size:262144,usage:GPUBufferUsage.VERTEX|GPUBufferUsage.COPY_DST});
const screen=gpu.createBuffer({size:16,usage:GPUBufferUsage.UNIFORM|GPUBufferUsage.COPY_DST});
const pipeline=gpu.createRenderPipeline({vertex:{module,buffers:[{arrayStride:32,attributes:[{shaderLocation:0,offset:0,format:'float32x2'},{shaderLocation:1,offset:8,format:'float32x2'},{shaderLocation:2,offset:16,format:'float32x4'}]}]},fragment:{module,targets:[{format:'rgba8unorm',blend:true}]}});
const group=gpu.createBindGroup({layout:gpu.getBindGroupLayout(pipeline),entries:[{binding:0,resource:{kind:'buffer',id:screen}},{binding:1,resource:{kind:'view',id:gpu.createView(atlas)}},{binding:2,resource:{kind:'sampler',id:gpu.createSampler()}}]});
let count=api.state.clicks||0,button={x:0,y:0,w:260,h:60};
api.onEvent(e=>{
 if(e.type==='pointerdown'&&e.x>=button.x&&e.x<=button.x+button.w&&e.y>=button.y&&e.y<=button.y+button.h){
   count++;api.save({clicks:count});api.emit('button',{id:'sdf-demo',clicks:count});
 }
});
api.onFrame(({width,height})=>{
 const data=[];
 function quad(x,y,w,h,u,v,uw,vh,color){for(const [a,b] of [[0,0],[1,0],[0,1],[0,1],[1,0],[1,1]])data.push(x+a*w,y+b*h,u+a*uw,v+b*vh,...color);}
 function text(s,x,baseline,size,color=[0.88,0.93,0.86,1]){const scale=size/font.size;for(const ch of s){const g=font.glyphs[ch]||font.glyphs['?'];quad(x+g.xOffset*scale,baseline+g.yOffset*scale,g.width*scale,g.height*scale,g.x/font.width,g.y/font.height,g.width/font.width,g.height/font.height,color);x+=g.advance*scale;}}
 const left=Math.max(24,width/2-260),top=Math.max(48,height/2-100);
 text('A native field',left,top,40);
 text('QuickJS + wgpu. Text from the SDF atlas.',left,top+45,20);
 button={x:left,y:top+76,w:260,h:60};
 quad(button.x,button.y,button.w,button.h,-1,0,0,0,[0.17,0.25,0.18,1]);
 text('Notify agent ('+count+')',button.x+20,button.y+38,24,[0.76,0.91,0.63,1]);
 const buffer=new Float32Array(data);gpu.writeBuffer(vertices,buffer);gpu.writeBuffer(screen,new Float32Array([width,height,0,0]));
 gpu.submit([{op:'render',attachment:{view:0,clearValue:[0.025,0.035,0.033,1]},commands:[{op:'pipeline',id:pipeline},{op:'group',index:0,id:group},{op:'vertex',slot:0,id:vertices},{op:'draw',count:data.length/8}]}]);
});

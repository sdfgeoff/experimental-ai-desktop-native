// Default canvas text: pixel-area coverage of original outlines, using 16 bands.
api.text={method:'banded-event-flux',
 createRenderer(options={}) { /* Create a banded event-flux renderer. Optional {gpu} facade. begin(width,height), draw(text,x,baseline,size,color,quad?), measure(text,size), box(x,y,w,h,color), commands(), render({view,clearValue}). GPU handles screen/vertices/pipeline/group allow custom batches. No event or frame callbacks are installed. Coordinates and sizes are physical pixels; glyphs fall back to ?. */
const {gpu: rendererGpu=api.gpu}=options;
const gpu=rendererGpu;
const glyphs=__outline_meta,height=Object.keys(glyphs).length;
const curves=gpu.createTexture({size:[256,height],format:'rgba16float',usage:GPUTextureUsage.COPY_DST|GPUTextureUsage.TEXTURE_BINDING});gpu.writeTexture(curves,api.files.read('@font/curves'));
const bytes=api.files.read('@font/bands');const bands=gpu.createBuffer({size:bytes.byteLength,usage:GPUBufferUsage.COPY_DST|GPUBufferUsage.STORAGE});gpu.writeBuffer(bands,bytes);
const module=gpu.createShaderModule({code:__text_shader});
let data=[];
function append(x,y,w,h,u,v,uw,vh,color){for(const [a,b] of [[0,0],[1,0],[0,1],[0,1],[1,0],[1,1]])data.push(x+a*w,y+b*h,u+a*uw,v+b*vh,...color);}
const vertices=gpu.createBuffer({size:2097152,usage:GPUBufferUsage.VERTEX|GPUBufferUsage.COPY_DST});
const screen=gpu.createBuffer({size:16,usage:GPUBufferUsage.UNIFORM|GPUBufferUsage.COPY_DST});
const pipeline=gpu.createRenderPipeline({vertex:{module,buffers:[{arrayStride:32,attributes:[{shaderLocation:0,offset:0,format:'float32x2'},{shaderLocation:1,offset:8,format:'float32x2'},{shaderLocation:2,offset:16,format:'float32x4'}]}]},fragment:{module,targets:[{format:'rgba8unorm',blend:true}]}});
const group=gpu.createBindGroup({layout:gpu.getBindGroupLayout(pipeline),entries:[{binding:0,resource:{kind:'buffer',id:screen}},{binding:1,resource:{kind:'view',id:gpu.createView(curves)}},{binding:2,resource:{kind:'buffer',id:bands}}]});
function draw(s,x,y,size=16,color=[.88,.93,.86,1],quad=append){
 for(const ch of String(s)){
  const g=glyphs[ch]||glyphs['?'];if(g.count){const [a,b,c,d]=g.bounds,pad=1/size;
   quad(x+(a-pad)*size,y-(d+pad)*size,(c-a+2*pad)*size,(d-b+2*pad)*size,g.row*4+1+a-pad,d+pad,c-a+2*pad,-(d-b+2*pad),color);
  }
  x+=g.advance*size;
 }
}return {module,vertices,screen,pipeline,group,draw,
 method:'banded-event-flux',
 measure(s,size=16){return [...String(s)].reduce((n,ch)=>n+(glyphs[ch]||glyphs['?']).advance*size,0);},
 begin(width=api.width,height=api.height){data=[];gpu.writeBuffer(screen,new Float32Array([width,height,0,0]));},
 box(x,y,w,h,color){append(x,y,w,h,-1,0,0,0,color);},
 commands(){gpu.writeBuffer(vertices,new Float32Array(data));return [{op:'pipeline',id:pipeline},{op:'group',index:0,id:group},{op:'vertex',slot:0,id:vertices},{op:'draw',count:data.length/8}];},
 render(options={}){gpu.submit([{op:'render',attachment:{view:options.view??0,clearValue:options.clearValue??[15/255,21/255,18/255,1]},commands:this.commands()}]);}
};
}};

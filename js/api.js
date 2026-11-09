'use strict';
// Native host functions are intentionally private. Everything below is inspectable JavaScript.
const unwrap = text => { const r=JSON.parse(text); if(r.error) throw Error(r.error); return r.value; };
const call = (op, descriptor={}) => unwrap(__gpu(op, JSON.stringify(descriptor)));
const bytes = data => data instanceof ArrayBuffer ? data : data.buffer.slice(data.byteOffset, data.byteOffset+data.byteLength);
globalThis.GPUBufferUsage = Object.freeze({MAP_READ:1,MAP_WRITE:2,COPY_SRC:4,COPY_DST:8,INDEX:16,VERTEX:32,UNIFORM:64,STORAGE:128,INDIRECT:256});
globalThis.GPUTextureUsage = Object.freeze({COPY_SRC:1,COPY_DST:2,TEXTURE_BINDING:4,STORAGE_BINDING:8,RENDER_ATTACHMENT:16});
let frameHandler=null, eventHandler=null, legacyFontPixels=null;
const gpu = {
  // GPU work is queued without waiting for validation. Errors available now throw;
  // deferred validation errors are reported in the virtual console by the host.
  createBuffer(d) { /* {size,usage}: returns numeric resource handle. Sizes rounded to 4 bytes. */ return call('buffer',d); },
  createTexture(d) { /* {size:[width,height],format:'rgba8unorm'|'r8unorm'|'rgba16float'|'depth24plus'|'depth32float',usage}. One 2D layer, one mip. */ return call('texture',d); },
  createView(texture) { /* Create a texture view. Handle 0 always means the current canvas view. */ return call('view',{texture}); },
  createSampler(d={}) { /* {magFilter:'linear'|'nearest'}, clamped edges. */ return call('sampler',d); },
  createShaderModule(d) { /* {code:WGSL}. Immediate shader errors throw; deferred validation errors go to the console. No GLSL/WebGL compatibility. */ return call('shader',d); },
  createRenderPipeline(d) { /* WebGPU-shaped descriptor with numeric module handles. vertex:{module,entryPoint,buffers:[{arrayStride,stepMode,attributes:[{format,offset,shaderLocation}]}]}, fragment:{module,entryPoint,targets:[{format:'rgba8unorm',blend:true}]}, primitive:{topology,cullMode}, optional depthStencil:{format,depthWriteEnabled,depthCompare}. Auto layout; one color attachment. */ return call('renderPipeline',d); },
  createComputePipeline(d) { /* {compute:{module,entryPoint:'main'}}. Auto layout. */ return call('computePipeline',d); },
  getBindGroupLayout(pipeline,index=0,kind='render') { /* kind='render'|'compute'; derives layout from pipeline. */ return call('layout',{pipeline,index,kind}); },
  createBindGroup(d) { /* {layout,entries:[{binding,resource:{kind:'buffer'|'view'|'sampler',id,offset?,size?}}]}. */ return call('bindGroup',d); },
  writeBuffer(id,data,offset=0) { /* Upload ArrayBuffer or typed array directly to GPU; 4-byte aligned. Buffer must have COPY_DST usage. */ unwrap(__upload('buffer',id,bytes(data),JSON.stringify({offset}))); },
  writeTexture(id,data,options={}) { /* Upload entire 2D texture from ArrayBuffer/typed array; options.bytesPerRow defaults to tightly packed. Texture must have COPY_DST. */ unwrap(__upload('texture',id,bytes(data),JSON.stringify(options))); },
  readBuffer(id) { /* Synchronous GPU readback to ArrayBuffer. Buffer requires COPY_SRC. */ __readBuffer(id); return __binary; },
  submit(commands) { /* Batched encoder commands. Render: {op:'render',attachment:{view:0,clearValue:[r,g,b,a],loadOp:'clear'|'load'},depth?:{view,depthClearValue:1},commands:[{op:'pipeline',id},{op:'vertex',slot:0,id,offset:0},{op:'index',id,format:'uint32'},{op:'group',index:0,id},{op:'draw',count:3,instances:1,firstVertex:0,firstInstance:0},{op:'drawIndexed',count,instances:1,firstIndex:0,baseVertex:0,firstInstance:0},{op:'scissor',x,y,width,height}]}. Compute: {op:'compute',commands:[{op:'pipeline',id},{op:'group',index:0,id},{op:'dispatch',x,y:1,z:1}]}. Copy: {op:'copyBuffer',source,destination,size,sourceOffset:0,destinationOffset:0}. */ return call('submit',{commands}); },
  destroy(resource) { /* Release a resource handle. Replacing the renderer releases all its resources. */ return call('destroy',{resource}); },
};
const files = {
  read(path) { /* Read any local file as ArrayBuffer. Relative paths use the workspace. '@font/curves' and '@font/bands' are the default event-flux font; '@font/atlas' is the legacy SDF atlas. */ return __readFile(String(path)); },
  text(path) { /* Read UTF-8 text. */ return unwrap(__io('text',JSON.stringify({path}))); },
  json(path) { /* Parse a UTF-8 JSON file. */ return JSON.parse(this.text(path)); },
  list(path='.') { /* List directory entries as {name,directory}. */ return unwrap(__io('list',JSON.stringify({path}))); },
  write(path,data) { /* Write ArrayBuffer/typed array, creating parent directories. */ unwrap(__writeFile(String(path),bytes(data))); },
  writeText(path,text) { /* Write UTF-8 text, creating parents. */ return unwrap(__io('writeText',JSON.stringify({path,text:String(text)}))); },
  image(path) { /* Decode PNG/JPEG/WebP from disk to {width,height,pixels:Uint8Array} RGBA8. */ const d=unwrap(__io('image',JSON.stringify({path}))); return {width:d.width,height:d.height,pixels:new Uint8Array(__binary)}; },
};
globalThis.api = {
  // api.text (installed from text.js) is the default text renderer. api.font preserves legacy SDF compatibility.
  gpu, files, font:{...__font_meta, get pixels(){return legacyFontPixels||(legacyFontPixels=new Uint8Array(__readFile('@font/atlas')));}},
  width:__width,height:__height,pixelRatio:1,state:JSON.parse(__initialState),
  onFrame(fn) { /* Replace the frame callback. fn({time,delta,width,height}); seconds, canvas pixels. Synchronous or immediately resolved promises only. */ frameHandler=fn; },
  onEvent(fn) { /* Replace the local input callback. Events: pointerdown/up/move {x,y,button,buttons}, wheel {x,y,deltaX,deltaY}, keydown/up {key,code,repeat}, resize {width,height}. This does not notify Codex. */ eventHandler=fn; },
  emit(type,payload={}) { /* Explicitly notify Codex of meaningful actions, e.g. api.emit('button',{id:'save'}). Raw input never wakes it. */ __emit(JSON.stringify({type,payload})); },
  save(state=api.state) { /* Persist serializable state to .local/state.json. Also updates api.state. */ api.state=state; files.writeText('.local/state.json',JSON.stringify(state)); },
  fetch(url) { /* Blocking native HTTP GET (20s timeout), returns ArrayBuffer. Use Codex terminal for longer downloads/data preparation. */ return __fetch(String(url)); },
  readConsole(options={}) { /* Read virtual console history without draining it. {after_id:0,limit:100} returns {entries:[{id,timestamp,level,message,message_truncated}],next_id,latest_id,oldest_id,history_truncated}. Retains 256 entries across renderer replacements. Errors prompt an idle model to check the console. */ return unwrap(__readConsole(JSON.stringify(options))); },
  help(path='api') { /* Return source-attached docs. api.help('gpu.submit'), api.help('files'), function.toString(). Read .local/field/api.js for the complete contract. */ let obj=path==='api'?api:path.replace(/^api\./,'').split('.').reduce((o,k)=>o?.[k],api); if(obj===undefined)throw Error('Unknown API path: '+path); return typeof obj==='function'?obj.toString():Object.entries(obj).map(([k,v])=>typeof v==='function'?v.toString():k+': '+(typeof v==='object'?'object':v)).join('\n\n'); },
};
const formatLogArg = x => { if(typeof x==='string')return x; if(x instanceof Error)return String(x)+(x.stack?'\n'+x.stack:''); try{return JSON.stringify(x)??String(x);}catch{return String(x);} };
globalThis.console = Object.fromEntries(['log','info','debug','warn','error'].map(level=>[level,(...args)=>__log(level,args.map(formatLogArg).join(' '))]));
let lastTime=0;
globalThis.__frame = t => { const delta=lastTime?Math.min(t-lastTime,0.1):0; lastTime=t; return frameHandler?.({time:t,delta,width:api.width,height:api.height}); };
globalThis.__event = text => { const e=JSON.parse(text); if(e.type==='resize'){api.width=e.width;api.height=e.height;} return eventHandler?.(e); };

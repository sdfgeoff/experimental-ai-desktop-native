// The default desktop: a single shader, no DOM and no text renderer.
const module=api.gpu.createShaderModule({code:`
struct Screen { size:vec2f, time:f32, pad:f32 }
@group(0) @binding(0) var<uniform> screen:Screen;
@vertex fn vs(@builtin(vertex_index) i:u32)->@builtin(position) vec4f {
  let p=array<vec2f,3>(vec2f(-1,-1),vec2f(3,-1),vec2f(-1,3));return vec4f(p[i],0,1);
}
@fragment fn fs(@builtin(position) p:vec4f)->@location(0) vec4f {
  let center=screen.size*0.5;var color=vec3f(0.025,0.035,0.033);
  for(var i=0;i<12;i++) {
    let a=f32(i)*6.2831853/12.0-screen.time*0.8;
    let point=center+vec2f(cos(a),sin(a))*28.0;
    let d=length(p.xy-point);let bright=0.15+0.85*f32(i+1)/12.0;
    let alpha=1.0-smoothstep(2.6,3.8,d);
    color=mix(color,vec3f(0.70,0.84,0.54)*bright,alpha);
  }
  return vec4f(color,1);
}`});
const uniform=api.gpu.createBuffer({size:16,usage:GPUBufferUsage.UNIFORM|GPUBufferUsage.COPY_DST});
const pipeline=api.gpu.createRenderPipeline({vertex:{module},fragment:{module,targets:[{format:'rgba8unorm'}]}});
const group=api.gpu.createBindGroup({layout:api.gpu.getBindGroupLayout(pipeline),entries:[{binding:0,resource:{kind:'buffer',id:uniform}}]});
api.onFrame(({time,width,height})=>{
  api.gpu.writeBuffer(uniform,new Float32Array([width,height,time,0]));
  api.gpu.submit([{op:'render',attachment:{view:0},commands:[{op:'pipeline',id:pipeline},{op:'group',index:0,id:group},{op:'draw',count:3}]}]);
});

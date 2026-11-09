// Five dotted orbits, with softly filtered subpixel dots rendered as GPU instances.
const module=api.gpu.createShaderModule({code:`
struct Screen { size:vec2f, time:f32, pad:f32 }
struct Dot { @builtin(position) position:vec4f, @location(0) color:vec4f, @location(1) offset:vec2f }
@group(0) @binding(0) var<uniform> screen:Screen;
@vertex fn vs(@builtin(vertex_index) vertex:u32,@builtin(instance_index) instance:u32)->Dot {
  let orbit=f32(instance/110u);
  let sample=f32(instance%110u);
  let angle=sample/110.0*6.28318530718+screen.time*0.035;
  let radius=min(screen.size.x*0.28,screen.size.y*0.34)*(0.50+orbit*0.12);
  let tilt=orbit*0.61;
  let x=cos(angle)*radius;
  let y=sin(angle)*radius*0.3;
  let center=screen.size*0.5+vec2f(x*cos(tilt)-y*sin(tilt),x*sin(tilt)+y*cos(tilt));
  let corners=array<vec2f,6>(vec2f(0,0),vec2f(1,0),vec2f(0,1),vec2f(0,1),vec2f(1,0),vec2f(1,1));
  // Pad the quad so the filtered dot fades out before its triangle edges.
  let offset=(corners[vertex]-vec2f(0.5))*5.0;
  let p=center+offset;
  var dot:Dot;
  dot.position=vec4f(p.x/screen.size.x*2-1,1-p.y/screen.size.y*2,0,1);
  dot.offset=offset;
  dot.color=select(vec4f(0.22,0.34,0.20,1),vec4f(0.55,0.72,0.4,1),instance/110u==2u);
  return dot;
}
@fragment fn fs(input:Dot)->@location(0) vec4f {
  // A 0.65 px Gaussian keeps the 1.6 px visual core while distributing coverage
  // continuously over neighboring pixels as the dot crosses pixel boundaries.
  let coverage=exp(-dot(input.offset,input.offset)/(2.0*0.65*0.65));
  return vec4f(input.color.rgb,input.color.a*coverage);
}
`});
const uniform=api.gpu.createBuffer({size:16,usage:GPUBufferUsage.UNIFORM|GPUBufferUsage.COPY_DST});
const pipeline=api.gpu.createRenderPipeline({vertex:{module},fragment:{module,targets:[{format:'rgba8unorm',blend:true}]}});
// Match the host prompt bar: #0f1512. Canvas colors are displayed as sRGB.
const background=[15/255,21/255,18/255,1];
const group=api.gpu.createBindGroup({layout:api.gpu.getBindGroupLayout(pipeline),entries:[{binding:0,resource:{kind:'buffer',id:uniform}}]});
api.onFrame(({time,width,height})=>{
  api.gpu.writeBuffer(uniform,new Float32Array([width,height,time,0]));
  api.gpu.submit([{op:'render',attachment:{view:0,clearValue:background},commands:[{op:'pipeline',id:pipeline},{op:'group',index:0,id:group},{op:'draw',count:6,instances:550}]}]);
});

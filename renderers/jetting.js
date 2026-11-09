// Pneumatic liquid-metal jetting: conceptual learning diagrams.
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
const vertices=gpu.createBuffer({size:2097152,usage:GPUBufferUsage.VERTEX|GPUBufferUsage.COPY_DST});
const screen=gpu.createBuffer({size:16,usage:GPUBufferUsage.UNIFORM|GPUBufferUsage.COPY_DST});
const pipeline=gpu.createRenderPipeline({vertex:{module,buffers:[{arrayStride:32,attributes:[{shaderLocation:0,offset:0,format:'float32x2'},{shaderLocation:1,offset:8,format:'float32x2'},{shaderLocation:2,offset:16,format:'float32x4'}]}]},fragment:{module,targets:[{format:'rgba8unorm',blend:true}]}});
const group=gpu.createBindGroup({layout:gpu.getBindGroupLayout(pipeline),entries:[{binding:0,resource:{kind:'buffer',id:screen}},{binding:1,resource:{kind:'view',id:gpu.createView(atlas)}},{binding:2,resource:{kind:'sampler',id:gpu.createSampler()}}]});
const ink=[0.15,0.22,0.27,1],muted=[0.40,0.48,0.53,1],blue=[0.20,0.47,0.69,1],paleBlue=[0.88,0.94,0.98,1],heat=[0.77,0.36,0.16,1],paleHeat=[0.99,0.92,0.85,1],metal=[0.54,0.63,0.68,1],green=[0.20,0.45,0.35,1],paleGreen=[0.87,0.94,0.90,1],white=[1,1,1,1];
let page=0,phase=0,detail=0,dirty=true,buttons=[],scale=1,ox=0,oy=0,oldW=0,oldH=0;
const details=[
 'Gas path: a regulator limits supply pressure; the relief device protects the heated vessel.',
 'Pulse valve: switches the headspace between gas supply and a controlled exhaust path.',
 'Reservoir: contains the melt; temperature and pressure ratings apply to the whole assembly.',
 'Heated nozzle: must stay molten at the exit. Oxide, wetting and geometry affect release.',
 'Collection: use a dry tray inside a splash enclosure; add an XY stage after repeatable drops.'
];
api.onEvent(e=>{
 if(e.type==='resize')dirty=true;
 if(e.type==='pointerdown'&&e.button===0){const x=(e.x-ox)/scale,y=(e.y-oy)/scale;const b=buttons.slice().reverse().find(b=>x>=b.x&&x<=b.x+b.w&&y>=b.y&&y<=b.y+b.h);if(b){b.fn();dirty=true;}}
 if(e.type==='keydown'){if(e.key==='ArrowRight')page=(page+1)%3;if(e.key==='ArrowLeft')page=(page+2)%3;dirty=true;}
});
api.onFrame(({width:w,height:h})=>{
 if(!dirty&&w===oldW&&h===oldH)return;dirty=false;oldW=w;oldH=h;
 scale=Math.min((w-36)/1360,(h-28)/690);ox=(w-1360*scale)/2;oy=(h-690*scale)/2;
 const data=[];buttons=[];
 function vertex(x,y,u,v,c){data.push(ox+x*scale,oy+y*scale,u,v,c[0],c[1],c[2],c[3]);}
 function quad(x,y,w,h,u,v,uw,vh,c){for(const [a,b] of [[0,0],[1,0],[0,1],[0,1],[1,0],[1,1]])vertex(x+a*w,y+b*h,u+a*uw,v+b*vh,c);}
 function rect(x,y,w,h,c,r=10){if(api.roundedRect)api.roundedRect(quad,x,y,w,h,c,r);else quad(x,y,w,h,-1,0,0,0,c);}
 function tri(a,b,c,color){for(const p of [a,b,c])vertex(p[0],p[1],-1,0,color);}
 function poly(points,c){for(let i=1;i<points.length-1;i++)tri(points[0],points[i],points[i+1],c);}
 function line(x1,y1,x2,y2,c=muted,thickness=2){const len=Math.hypot(x2-x1,y2-y1),dx=-(y2-y1)/len*thickness/2,dy=(x2-x1)/len*thickness/2;poly([[x1+dx,y1+dy],[x2+dx,y2+dy],[x2-dx,y2-dy],[x1-dx,y1-dy]],c);}
 function arrow(x1,y1,x2,y2,c=blue){line(x1,y1,x2,y2,c,3);const a=Math.atan2(y2-y1,x2-x1);tri([x2,y2],[x2-12*Math.cos(a-0.45),y2-12*Math.sin(a-0.45)],[x2-12*Math.cos(a+0.45),y2-12*Math.sin(a+0.45)],c);}
 function ellipse(x,y,rx,ry,c){const points=[];for(let i=0;i<=40;i++){const a=i/40*Math.PI*2;points.push([x+rx*Math.cos(a),y+ry*Math.sin(a)]);}poly(points,c);}
 function text(s,x,y,size=20,c=ink){const k=size/font.size;for(const ch of s){const g=font.glyphs[ch]||font.glyphs['?'];quad(x+g.xOffset*k,y+g.yOffset*k,g.width*k,g.height*k,g.x/font.width,g.y/font.height,g.width/font.width,g.height/font.height,c);x+=g.advance*k;}}
 function lines(ss,x,y,size=20,c=muted){ss.forEach((s,i)=>text(s,x,y+i*(size+9),size,c));}
 function button(label,x,y,w,fn,active=false){rect(x,y,w,40,active?paleGreen:[0.93,0.95,0.96,1]);text(label,x+15,y+27,19,active?green:muted);buttons.push({x,y,w,h:40,fn});}
 function hit(x,y,w,h,id){buttons.push({x,y,w,h,fn:()=>detail=id});}
 function drop(x,y,r=13){ellipse(x,y,r,r*1.15,metal);tri([x-r*0.7,y-r*0.5],[x,y-r*2],[x+r*0.7,y-r*0.5],metal);}
 function nozzle(x,y,variant=0){
  rect(x-52,y-66,104,67,paleBlue,4);rect(x-52,y-33,104,34,metal,2);
  poly([[x-61,y-66],[x-52,y-66],[x-52,y],[x-12,y+28],[x-12,y+57],[x-22,y+57],[x-22,y+34],[x-61,y+5]],ink);
  poly([[x+61,y-66],[x+52,y-66],[x+52,y],[x+12,y+28],[x+12,y+57],[x+22,y+57],[x+22,y+34],[x+61,y+5]],ink);
  poly([[x-52,y],[x+52,y],[x+12,y+28],[x+12,y+57],[x-12,y+57],[x-12,y+28]],metal);
  if(variant===0)ellipse(x,y+57,12,3,metal);
  if(variant===1)ellipse(x,y+66,12,16,metal);
  if(variant===2){rect(x-4,y+52,8,16,metal,2);ellipse(x,y+86,17,20,metal);}
  if(variant===3)drop(x,y+109,16);
 }
 text('Liquid metal jetting',20,43,34);text('Pneumatic drop-on-demand  /  low-melting alloy learning route',20,76,20,muted);
 button('1  Apparatus',20,99,188,()=>page=0,page===0);button('2  Droplet cycle',220,99,215,()=>page=1,page===1);button('3  Build sequence',447,99,236,()=>page=2,page===2);
 text('Concept schematics - not to scale',1015,125,18,muted);
 if(page===0){
  text('Gas pushes on the melt; only metal passes through the nozzle.',20,181,23);
  rect(30,225,92,150,paleBlue,24);rect(59,209,34,17,blue,3);text('Gas',54,291,22);text('supply',43,321,20);arrow(123,274,195,274);
  rect(197,241,155,67,paleBlue);text('Regulator',215,282,22);ellipse(273,223,23,23,white);ellipse(273,223,19,19,paleBlue);line(273,223,282,213,blue,3);
  arrow(353,274,420,274);rect(423,241,163,67,paleBlue);text('Pulse valve',438,282,22);hit(423,241,163,67,1);
  line(507,240,507,214,blue,3);arrow(507,214,570,214,blue);text('Exhaust',511,194,18,blue);
  line(587,274,733,274,blue,3);line(733,274,733,309,blue,3);arrow(733,309,785,309,blue);
  line(653,274,653,230,blue,2);text('Relief',629,211,18,blue);line(642,231,664,231,blue,3);hit(190,196,224,120,0);
  // Cutaway of the head: warm wall, gas headspace and a separately heated outlet.
  rect(780,263,201,204,paleHeat,15);rect(796,277,169,175,ink,8);rect(806,288,149,145,paleBlue,3);rect(806,357,149,76,metal,2);
  text('Gas',854,325,21,blue);text('Melt',852,399,21,white);
  poly([[806,430],[955,430],[893,474],[893,490],[868,490],[868,474]],metal);
  poly([[794,430],[806,430],[868,474],[868,495],[856,495],[856,480],[794,441]],ink);
  poly([[967,430],[955,430],[893,474],[893,495],[905,495],[905,480],[967,441]],ink);
  rect(846,466,70,17,paleHeat,6);drop(881,519,10);
  rect(766,551,229,14,[0.71,0.76,0.79,1],4);line(779,565,779,575,muted,3);line(981,565,981,575,muted,3);
  text('Heated reservoir',774,244,21,heat);hit(778,265,204,185,2);hit(842,459,80,44,3);hit(763,510,236,70,4);
  text('Dry collection tray / later XY stage',696,602,18,muted);
  text('WARM ZONE',1050,248,18,heat);lines(['Heater + temperature sensor','at reservoir and nozzle.'],1050,281,19);
  line(1031,302,983,330,heat,2);text('CONTROL',1050,370,18,green);lines(['Temperature feedback','Independent overheat cutoff','Timed gas pulse'],1050,403,19);
  text('138 C melting point',1050,526,21);lines(['58Bi / 42Sn example alloy','Operating settings need testing.'],1050,554,18);
  rect(20,626,1320,47,[0.93,0.95,0.96,1]);text(details[detail],36,656,19);text('Click a component to inspect it.',20,697,18,muted);
 }
 if(page===1){
  text('One pressure pulse, one detached drop',20,182,25);
  const titles=['1  Rest','2  Push out','3  Neck down','4  Release'];
  const captions=[['Melt stays at the exit.','No continuous flow.'],['Pressure rises.','The meniscus extends.'],['Pressure is reduced.','A narrow neck develops.'],['Drop separates.','The meniscus recovers.']];
  for(let i=0;i<4;i++){
   const x=185+i*330;
   if(i===phase)rect(x-148,211,298,340,[0.95,0.97,0.98,1],18);
   text(titles[i],x-118,244,24);nozzle(x,332,i);
   if(i===1)arrow(x,266,x,302,blue);
   if(i===2)arrow(x+85,304,x+85,268,blue);
   lines(captions[i],x-118,500,19);
   if(i<3)arrow(x+119,354,x+193,354,[0.66,0.73,0.77,1]);
   buttons.push({x:x-148,y:211,w:298,h:340,fn:()=>phase=i});
  }
  text('Pressure at the headspace',24,569,19,blue);
  line(290,618,1298,618,[0.72,0.78,0.82,1],1);text('Time',1290,644,18,muted);
  const pts=[[299,612],[467,612],[491,562],[665,562],[721,599],[924,612],[1279,612]];for(let i=1;i<pts.length;i++)line(...pts[i-1],...pts[i],blue,4);
  const markers=[366,561,766,1105];ellipse(markers[phase],phase===1?562:phase===2?603:612,7,7,heat);
  text('Illustrative waveform: timing, baseline pressure and venting are head-specific.',24,677,19,muted);
 }
 if(page===2){
  text('Earn each next step with a measurable result',20,181,25);
  const xs=[30,370,710,1050];
  const labels=['1  Single drops','2  Repeatable drops','3  A continuous track','4  Bonded layers'];
  const notes=[['Fixed head + dry catch tray.','Observe drop detachment.'],['Collect and measure drops.','Check size and repeatability.'],['Add controlled XY motion.','Tune overlap and wetting.'],['Add Z motion and heat control.','Check bonding and porosity.']];
  for(let i=0;i<4;i++){
   const x=xs[i];text(labels[i],x,243,23);
   rect(x,270,286,208,[0.95,0.97,0.98,1]);
   if(i===0){nozzle(x+143,328,0);drop(x+143,418,10);rect(x+39,452,208,9,[0.72,0.78,0.82,1],3);}
   if(i===1){for(let k=0;k<5;k++){ellipse(x+48+k*45,370,14+(k%2),14,metal);}line(x+43,414,x+242,414,muted,2);text('Measure spread',x+57,447,19,muted);}
   if(i===2){for(let k=0;k<8;k++)ellipse(x+45+k*28,369,20,12,metal);arrow(x+53,420,x+230,420,blue);}
   if(i===3){for(let row=0;row<4;row++)for(let k=0;k<7;k++)ellipse(x+51+k*29,411-row*23,20,12,metal);arrow(x+248,430,x+248,301,blue);}
   lines(notes[i],x,517,19);if(i<3)arrow(x+297,370,x+327,370,blue);
  }
  rect(20,591,1320,90,paleHeat,14);
  text('The two milestones are different: make a drop, then make a sound bond.',40,624,23,ink);
  text('Across every stage: dry tooling, splash enclosure, rated vessel, pressure relief and independent heater cutoff.',40,656,18,muted);
 }
 gpu.writeBuffer(vertices,new Float32Array(data));gpu.writeBuffer(screen,new Float32Array([w,h,0,0]));
 gpu.submit([{op:'render',attachment:{view:0,clearValue:[0.99,0.992,0.995,1]},commands:[{op:'pipeline',id:pipeline},{op:'group',index:0,id:group},{op:'vertex',slot:0,id:vertices},{op:'draw',count:data.length/8}]}]);
});
api.jetting={inspect:()=>({page,phase,detail}),setPage(p){page=Math.max(0,Math.min(2,p));dirty=true;}};

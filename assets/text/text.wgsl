
struct Screen {size:vec2f,pad:vec2f}
@group(0) @binding(0) var<uniform> screen:Screen;
@group(0) @binding(1) var curves:texture_2d<f32>;
struct Out {@builtin(position) p:vec4f,@location(0) uv:vec2f,@location(1) color:vec4f,@location(2) @interpolate(flat) row:i32}
@vertex fn vs(@location(0) p:vec2f,@location(1) uv:vec2f,@location(2) color:vec4f)->Out{
 var o:Out;o.p=vec4f(p.x/screen.size.x*2.-1.,1.-p.y/screen.size.y*2.,0,1);o.color=color;
 o.row=select(i32(floor(uv.x/4.)),-1,uv.x<0.);o.uv=vec2f(uv.x-f32(max(o.row,0))*4.-1.,uv.y);return o;
}
// WGSL adaptation of the user's text-rendering event-flux.frag.
// Closed-form signed-winding area; same half-float outlines as other lab columns.
const EF_EMPTY=vec2f(1.,0.);
const EF_NONE=vec4f(1.,0.,1.,0.);
fn ef_roots(a:f32,b:f32,c:f32,discriminant:f32)->vec2f{
 let radical=sqrt(max(discriminant,0.));
 let q=-.5*(b+select(-radical,radical,b>=0.));
 if(q==0.){return vec2f(-b/(2.*a));}
 let pair=vec2f(q/a,c/q);return vec2f(min(pair.x,pair.y),max(pair.x,pair.y));
}
fn ef_slab(ai:f32,bi:f32,ci:f32,loweri:f32,upperi:f32)->vec4f{
 var a=ai;var b=bi;var c=ci;var lower=loweri;var upper=upperi;
 if(abs(a)<1e-6){
  if(abs(b)<1e-8){if(c>=lower&&c<=upper){return vec4f(0.,1.,EF_EMPTY);}return EF_NONE;}
  let pair=(vec2f(lower,upper)-c)/b;
  return vec4f(max(min(pair.x,pair.y),0.),min(max(pair.x,pair.y),1.),EF_EMPTY);
 }
 if(a<0.){a=-a;b=-b;c=-c;let old=lower;lower=-upper;upper=-old;}
 let du=b*b-4.*a*(c-upper);if(du<=0.){return EF_NONE;}
 var span=ef_roots(a,b,c-upper,du);span=vec2f(max(span.x,0.),min(span.y,1.));
 if(span.x>=span.y){return EF_NONE;}
 let dl=b*b-4.*a*(c-lower);if(dl<=0.){return vec4f(span,EF_EMPTY);}
 let hole=ef_roots(a,b,c-lower,dl);
 return vec4f(span.x,min(span.y,hole.x),max(span.x,hole.y),span.y);
}
fn ef_above(a:f32,b:f32,ci:f32,threshold:f32)->vec4f{
 let c=ci-threshold;
 if(abs(a)<1e-6){
  if(abs(b)<1e-8){if(c>=0.){return vec4f(0.,1.,EF_EMPTY);}return EF_NONE;}
  let t=-c/b;if(b>0.){return vec4f(max(t,0.),1.,EF_EMPTY);}return vec4f(0.,min(t,1.),EF_EMPTY);
 }
 let d=b*b-4.*a*c;
 if(d<=0.){if(a>0.){return vec4f(0.,1.,EF_EMPTY);}return EF_NONE;}
 let pair=ef_roots(a,b,c,d);
 if(a>0.){return vec4f(0.,min(pair.x,1.),max(pair.y,0.),1.);}
 return vec4f(max(pair.x,0.),min(pair.y,1.),EF_EMPTY);
}
fn ef_integral(p0:vec2f,p1:vec2f,p2:vec2f,interval:vec2f,right:bool)->f32{
 let width=interval.y-interval.x;if(width<=0.){return 0.;}
 let midpoint=.5*(interval.x+interval.y);
 let tangent=2.*mix(p1-p0,p2-p1,midpoint);
 if(right){return width*tangent.y;}
 let point=mix(mix(p0,p1,midpoint),mix(p1,p2,midpoint),midpoint);
 let a=p0-2.*p1+p2;
 return width*((point.x+.5)*tangent.y+width*width/12.*(a.x*tangent.y+2.*a.y*tangent.x));
}
fn ef_intersect(a:vec2f,b:vec2f)->vec2f{return vec2f(max(a.x,b.x),min(a.y,b.y));}
fn ef_pairs(p0:vec2f,p1:vec2f,p2:vec2f,x:vec4f,y:vec4f,right:bool)->f32{
 return ef_integral(p0,p1,p2,ef_intersect(x.xy,y.xy),right)
 +ef_integral(p0,p1,p2,ef_intersect(x.xy,y.zw),right)
 +ef_integral(p0,p1,p2,ef_intersect(x.zw,y.xy),right)
 +ef_integral(p0,p1,p2,ef_intersect(x.zw,y.zw),right);
}
fn ef_segment(p0:vec2f,p1:vec2f,p2:vec2f)->f32{
 let low=min(p0,min(p1,p2));let high=max(p0,max(p1,p2));
 if(high.y<=-.5||low.y>=.5||high.x<=-.5){return 0.;}
 let a=p0-2.*p1+p2;let b=2.*(p1-p0);
 var ys=vec4f(0.,1.,EF_EMPTY);
 if(low.y<-.5||high.y>.5){ys=ef_slab(a.y,b.y,p0.y,-.5,.5);}
 if(low.x>=.5){return ef_integral(p0,p1,p2,ys.xy,true)+ef_integral(p0,p1,p2,ys.zw,true);}
 if(low.x>=-.5&&high.x<=.5){return ef_integral(p0,p1,p2,ys.xy,false)+ef_integral(p0,p1,p2,ys.zw,false);}
 let xs=ef_slab(a.x,b.x,p0.x,-.5,.5);
 var flux=ef_pairs(p0,p1,p2,xs,ys,false);
 if(high.x>.5){flux+=ef_pairs(p0,p1,p2,ef_above(a.x,b.x,p0.x,.5),ys,true);}
 return flux;
}
fn ef_line(p0:vec2f,p2:vec2f)->f32{
 let delta=p2-p0;let low_y=min(p0.y,p2.y);let high_y=max(p0.y,p2.y);
 if(high_y<=-.5||low_y>=.5||delta.y==0.){return 0.;}
 var interval=vec2f(0.,1.);
 if(low_y<-.5||high_y>.5){let cross=(vec2f(-.5,.5)-p0.y)/delta.y;interval=vec2f(max(min(cross.x,cross.y),0.),min(max(cross.x,cross.y),1.));if(interval.x>=interval.y){return 0.;}}
 let width=interval.y-interval.x;let dy=width*delta.y;
 let mid=mix(p0.x,p2.x,.5*(interval.x+interval.y));let half_span=.5*width*abs(delta.x);
 let lo=mid-half_span+.5;let hi=mid+half_span+.5;
 if(hi<=0.){return 0.;}if(lo>=1.){return dy;}if(lo>=0.&&hi<=1.){return dy*(mid+.5);}
 let rl=clamp(lo,0.,1.);let rh=clamp(hi,0.,1.);
 return dy*(.5*(rh-rl)*(rh+rl)+max(hi-max(lo,1.),0.))/(hi-lo);
}
fn event_flux(pos:vec2f,row:i32,count:i32,px:f32)->f32{
 var flux=0.;
 for(var i=0;i<count;i++){
  let ab=textureLoad(curves,vec2i(i*2,row),0);let c=textureLoad(curves,vec2i(i*2+1,row),0).xy;
  let p0=(ab.xy-pos)*px;let p1=(ab.zw-pos)*px;let p2=(c-pos)*px;
  if(all(ab.zw==c)){flux+=ef_line(p0,p2);}else{flux+=ef_segment(p0,p1,p2);}
 }
 return clamp(abs(flux),0.,1.);
}

// Unit-pixel event integration uses the same conservative horizontal bands as the lab.
struct GlyphBands { bounds:vec4f, masks:array<vec4u,16> }
@group(0) @binding(2) var<storage,read> bands:array<GlyphBands>;
fn ui_flux(pos:vec2f,row:i32,px:vec2f)->f32{
 let bounds=bands[row].bounds;let radius=.5/px.y;
 let lo=i32(clamp(floor((pos.y-radius-bounds.y)/bounds.w*16.),0.,15.));
 let hi=i32(clamp(floor((pos.y+radius-bounds.y)/bounds.w*16.),0.,15.));
 var mask=vec4u(0u);for(var b=lo;b<=hi;b++){mask|=bands[row].masks[b];}
 var flux=0.;
 for(var word=0u;word<4u;word++){
  var bits=mask[word];while(bits!=0u){
   let i=i32(word*32u+firstTrailingBit(bits));bits&=bits-1u;
   let ab=textureLoad(curves,vec2i(i*2,row),0);let c=textureLoad(curves,vec2i(i*2+1,row),0).xy;
   if(max(max(ab.x,ab.z),c.x)<pos.x-.5/px.x){continue;}
   let p0=(ab.xy-pos)*px;let p1=(ab.zw-pos)*px;let p2=(c-pos)*px;
   if(all(ab.zw==c)){flux+=ef_line(p0,p2);}else{flux+=ef_segment(p0,p1,p2);}
  }
 }
 return clamp(abs(flux),0.,1.);
}

@fragment fn fs(o:Out)->@location(0) vec4f{
 let px=1./max(fwidth(o.uv),vec2f(1e-8));var cov=1.;
 if(o.row>=0){cov=ui_flux(o.uv,o.row,px);}
 return vec4f(o.color.rgb,o.color.a*cov);
}
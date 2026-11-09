@group(0) @binding(0) var image:texture_2d<f32>;
@group(0) @binding(1) var sampler_:sampler;
struct Out {@builtin(position) p:vec4f,@location(0) uv:vec2f}
@vertex fn vs(@location(0) p:vec2f,@location(1) uv:vec2f)->Out {var o:Out;o.p=vec4f(p,0,1);o.uv=uv;return o;}
@fragment fn fs(o:Out)->@location(0) vec4f {return textureSample(image,sampler_,o.uv);}

// Default Field text: original outlines, analytic pixel coverage, conservative bands.
const text=api.text.createRenderer();
let count=api.state.clicks||0;
api.onEvent(e=>{if(e.type==='pointerdown'&&e.x>=24&&e.x<280&&e.y>=244&&e.y<288){count++;api.save({...api.state,clicks:count});api.emit('button',{id:'text-demo',clicks:count});}});
api.onFrame(({width,height})=>{
 text.begin(width,height);
 text.draw('Field',24,64,48);
 text.draw('Banded event-flux text',24,108,24);
 text.draw('Analytic pixel area, from tiny labels to large headings.',24,143,16);
 text.draw('6 px: Hamburgefonts 0123456789',24,176,6);
 text.draw('8 px: Hamburgefonts 0123456789',24,199,8);
 text.draw('12 px: Hamburgefonts 0123456789',24,226,12);
 text.box(24,244,256,44,[.13,.21,.14,1]);text.draw('Notify agent ('+count+')',40,273,18);
 text.render();
});

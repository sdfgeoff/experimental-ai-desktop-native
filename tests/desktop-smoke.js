// Run with: target/debug/field-native --render tests/desktop-smoke.js --output .local/desktop-test.png
// Use memory-only persistence so verification does not alter the user's history.
let desktopFrame,desktopEvent,submissions=0;
const countedGpu={...api.gpu,submit(commands){submissions++;api.gpu.submit(commands);}};
const desktopApi={...api,gpu:countedGpu,state:{desktop:{history:['photos','robot'],cursor:1}},save(state){this.state=state;},onFrame(fn){desktopFrame=fn;},onEvent(fn){desktopEvent=fn;}};
new Function('api',api.files.text('renderers/desktop.js'))(desktopApi);
const desktop=desktopApi.desktop;
function check(condition,message){if(!condition)throw Error(message);}
function frame(){desktopFrame({width:960,height:640,delta:0.016,time:1});}
function click(x,y){desktopEvent({type:'pointerdown',button:0,x,y});desktopEvent({type:'pointerup',button:0,x,y});}
check(desktop.inspect().current==='robot','Start on latest view');
frame();const beforeIdle=submissions;frame();check(submissions===beforeIdle,'Static desktop submits no idle GPU frames');
desktopEvent({type:'pointerdown',button:0,x:700,y:400});
desktopEvent({type:'pointermove',x:740,y:420});
desktopEvent({type:'pointerup',button:0,x:740,y:420});
frame();
const camera=desktop.inspect().viewStates.robot;
click(50,35); // Taskbar Back.
check(desktop.inspect().current==='photos','Back opens photos');
for(let i=0;i<6;i++)frame();
click(390,300);frame();
check(desktop.inspect().viewStates.photos.selected===0,'Photo selection receives translated input');
click(165,35); // Taskbar Forward.
frame();
check(desktop.inspect().current==='robot','Forward opens robot');
check(desktop.inspect().viewStates.robot.yaw===camera.yaw,'Robot orbit survives navigation');
desktop.back();frame();
check(desktop.inspect().viewStates.photos.selected===0,'Photo selection survives navigation');
desktop.back();check(desktop.inspect().cursor===0,'Back stops at beginning');
desktop.forward();desktop.open('photos');desktop.back();desktop.back();desktop.open('robot');
check(desktop.inspect().history.length===2,'New navigation discards forward branch');
check(desktopApi.state.desktop.cursor===1,'History cursor persists');
desktopEvent({type:'keydown',key:'ArrowLeft',altKey:true});
check(desktop.inspect().current==='photos','Alt-Left navigates back');
desktopEvent({type:'keydown',key:'ArrowRight',altKey:true});frame();
check(desktop.inspect().current==='robot','Alt-Right navigates forward');
check(/^\d\d:\d\d$/.test(desktop.inspect().clock),'Clock shows local hour and minute');
desktop.open('jetting');frame();
check(desktop.inspect().viewStates.jetting.page===0,'Jetting opens apparatus diagram');
const s=Math.min((936-36)/1360,(548-28)/690),ox=(936-1360*s)/2,oy=(548-690*s)/2;
function diagramClick(x,y){click(12+ox+x*s,80+oy+y*s);frame();}
diagramClick(460,270);
check(desktop.inspect().viewStates.jetting.detail===1,'Apparatus component detail responds');
diagramClick(300,119);
check(desktop.inspect().viewStates.jetting.page===1,'Droplet cycle tab responds');
diagramClick(1180,360);
check(desktop.inspect().viewStates.jetting.phase===3,'Droplet phase responds');
diagramClick(530,119);
check(desktop.inspect().viewStates.jetting.page===2,'Build sequence tab responds');
desktop.back();frame();desktop.forward();frame();
check(desktop.inspect().viewStates.jetting.page===2,'Diagram selection survives history navigation');
console.log('Desktop smoke checks passed');
api.onFrame(desktopFrame);api.onEvent(desktopEvent);

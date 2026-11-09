// Run with: target/debug/field-native --render tests/desktop-smoke.js --output .local/desktop-test.png
// Use memory-only persistence so verification does not alter the user's history.
let desktopFrame,desktopEvent;
const desktopApi={...api,state:{},save(state){this.state=state;},onFrame(fn){desktopFrame=fn;},onEvent(fn){desktopEvent=fn;}};
new Function('api',api.files.text('renderers/desktop.js'))(desktopApi);
const desktop=desktopApi.desktop;
function check(condition,message){if(!condition)throw Error(message);}
function frame(){desktopFrame({width:960,height:640,delta:0.016,time:1});}
function click(x,y){desktopEvent({type:'pointerdown',button:0,x,y});desktopEvent({type:'pointerup',button:0,x,y});}
check(desktop.inspect().current==='robot','Start on latest view');
frame();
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
console.log('Desktop smoke checks passed');
api.onFrame(desktopFrame);api.onEvent(desktopEvent);

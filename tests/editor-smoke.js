// Native integration check; writes only a dedicated scratch file under .local.
const scratch='.local/editor-test.txt';api.files.writeText(scratch,'one\ntwo\n');
let render,input;
const testApi={...api,files:{...api.files,json(path){if(path==='.local/editor-session.json')throw Error('isolated session');return api.files.json(path);},writeText(path,text){if(path!=='.local/editor-session.json')api.files.writeText(path,text);}},onFrame(fn){render=fn;},onEvent(fn){input=fn;}};
new Function('api',api.files.text('renderers/editor.js'))(testApi);
function check(condition,message){if(!condition)throw Error(message);}
function frame(){render({width:960,height:640,time:0,delta:0});}
function key(key,extra={}){input({type:'keydown',key,...extra});}
const editor=testApi.editor;editor.open(scratch);frame();
key('End',{ctrlKey:true});input({type:'textinput',text:'three'});frame();
check(editor.inspect().dirty&&editor.inspect().text==='one\ntwo\nthree','Typing changes buffer');
check(api.files.text(scratch)==='one\ntwo\n','Typing does not write original');
key('Z',{ctrlKey:true});check(!editor.inspect().dirty,'Undo restores clean state');
key('Y',{ctrlKey:true});check(editor.inspect().dirty,'Redo restores edit');
key('S',{ctrlKey:true});check(api.files.text(scratch)==='one\ntwo\nthree','Ctrl-S writes scratch file');
input({type:'textinput',text:'!'});api.files.writeText(scratch,'external edit\n');key('S',{ctrlKey:true});
check(editor.inspect().modal==='conflict','External modification opens conflict dialog');
check(api.files.text(scratch)==='external edit\n','Conflict does not overwrite disk');
key('Escape');editor.open('README.md');editor.open(scratch);
check(editor.inspect().text.endsWith('three!'),'Switching files preserves unsaved buffer');
editor.revert();check(editor.inspect().text==='external edit\n'&&!editor.inspect().dirty,'Revert reloads disk');
key('F',{ctrlKey:true});input({type:'textinput',text:'edit'});key('Enter');
check(editor.inspect().text.slice(...editor.inspect().selection)==='edit','Find selects matching text');
frame();console.log('Editor native smoke checks passed');
api.onFrame(render);api.onEvent(input);

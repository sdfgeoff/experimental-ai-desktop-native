// Text operations are independent of GPU rendering and filesystem access.
class TextDocument {
 constructor(path,text='') {this.path=path;this.text=text;this.original=text;this.caret=0;this.anchor=0;this.scroll=0;this.horizontal=0;this.undoStack=[];this.redoStack=[];this._lines=null;this.preferred=null;}
 get dirty(){return this.text!==this.original;}
 get lines(){if(!this._lines){const strings=this.text.split('\n'),starts=[];let n=0;for(const line of strings){starts.push(n);n+=line.length+1;}this._lines={strings,starts};}return this._lines;}
 location(index=this.caret){const starts=this.lines.starts;let lo=0,hi=starts.length;while(lo+1<hi){const mid=(lo+hi)>>1;if(starts[mid]<=index)lo=mid;else hi=mid;}return {line:lo,column:index-starts[lo]};}
 index(line,column){line=Math.max(0,Math.min(this.lines.strings.length-1,line));return this.lines.starts[line]+Math.max(0,Math.min(this.lines.strings[line].length,column));}
 get range(){return [Math.min(this.caret,this.anchor),Math.max(this.caret,this.anchor)];}
 snapshot(){return {text:this.text,caret:this.caret,anchor:this.anchor,scroll:this.scroll,horizontal:this.horizontal};}
 restore(state){Object.assign(this,state);this._lines=null;this.preferred=null;}
 replace(start,end,insert){this.undoStack.push(this.snapshot());if(this.undoStack.length>150)this.undoStack.shift();this.redoStack=[];this.text=this.text.slice(0,start)+insert+this.text.slice(end);this.caret=this.anchor=start+insert.length;this._lines=null;this.preferred=null;}
 insert(text){this.replace(...this.range,text);}
 erase(back=true){let [a,b]=this.range;if(a===b){if(back){a=Math.max(0,a-1);if(a>0&&/[\uDC00-\uDFFF]/.test(this.text[a]))a--;}else{b=Math.min(this.text.length,b+1);if(b<this.text.length&&/[\uD800-\uDBFF]/.test(this.text[b-1]))b++;}}if(a!==b)this.replace(a,b,'');}
 move(index,select=false){this.caret=Math.max(0,Math.min(this.text.length,index));if(!select)this.anchor=this.caret;this.preferred=null;}
 horizontalMove(direction,select=false,word=false){if(!select&&this.caret!==this.anchor&&!word){this.move(this.range[direction<0?0:1]);return;}let i=this.caret;if(word){if(direction<0){while(i>0&&/\s/.test(this.text[i-1]))i--;while(i>0&&/[\w$]/.test(this.text[i-1]))i--;if(i===this.caret)i--;}else{while(i<this.text.length&&/[\w$]/.test(this.text[i]))i++;while(i<this.text.length&&/\s/.test(this.text[i]))i++;if(i===this.caret)i++;}}else{i+=direction;if(direction>0&&/[\uDC00-\uDFFF]/.test(this.text[i]||''))i++;if(direction<0&&/[\uDC00-\uDFFF]/.test(this.text[i]||''))i--;}this.move(i,select);}
 verticalMove(delta,select=false){const p=this.location(),column=this.preferred??p.column;this.move(this.index(p.line+delta,column),select);this.preferred=column;}
 newline(){const p=this.location(),prefix=this.lines.strings[p.line].slice(0,p.column).match(/^\s*/)[0];this.insert('\n'+prefix);}
 undo(){if(this.undoStack.length){this.redoStack.push(this.snapshot());this.restore(this.undoStack.pop());}}
 redo(){if(this.redoStack.length){this.undoStack.push(this.snapshot());this.restore(this.redoStack.pop());}}
 find(query,back=false){if(!query)return false;const lower=this.text.toLowerCase(),q=query.toLowerCase();let i=back?(this.range[0]===0?-1:lower.lastIndexOf(q,this.range[0]-1)):lower.indexOf(q,this.range[1]);if(i<0)i=back?lower.lastIndexOf(q):lower.indexOf(q);if(i<0)return false;this.anchor=i;this.caret=i+query.length;return true;}
}

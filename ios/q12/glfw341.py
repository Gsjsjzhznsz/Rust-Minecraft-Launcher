"""Generate the 3.4.1 adapter without putting 3.4-only types on the legacy class path."""
from pathlib import Path
import sys
src=Path("ios/q6j/GLFW.java").read_text()
def insert(before,code):
    global src
    assert src.count(before)==1, before
    src=src.replace(before,code+'\n'+before)
insert('    private GLFW()',Path('ios/q12/GLFW341.inc').read_text())
insert('        if(!NativeWindow.inputMode','        if(input341(id,mode,value)) return;')
insert('        if(kind==5 && chars','        if(kind==5 && committed!=null){ committed.invoke(window,(int)a); return; }')
insert('        keys=null;', '        preedit=null; imeStatus=null; committed=null; ime=0; cursorMode=0x34001;')
insert('        if(!NativeWindow.hint(hint,value))','        if(hint==0x20004 || hint==0x20010) return; // UIKit already presents the surface')
Path(sys.argv[1]).write_text(src)

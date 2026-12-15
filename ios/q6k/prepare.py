"""Package Amethyst's StikDebug script with the bundled JRE 17 mapping callback."""
from pathlib import Path
from hashlib import sha256
import sys

def checked(name, digest):
    data = (Path(sys.argv[1]) / name).read_bytes()
    if sha256(data).hexdigest() != digest:
        raise ValueError(name)
    return data.decode()

base = checked("UniversalJIT26.js", "1a95cbed641cd8502ce32ba0f5c70458dbff7d1075dc36667a917d7ebf7a00a1")
ext = checked("UniversalJIT26Extension.js", "650d66c8e185e9608ecb5aa4b9686613ccee5f4d0dbc58438f06ed4595f1905e")
# The renderer uses in-bundle libraries. No library patching extension is needed.
handler = ext[:ext.index("// JIT26SetDetachAfterFirstBr")]
anchor = "let pid = get_pid();"
assert base.count(anchor) == 1 and "legacyCommands[0x69]" in handler
note = "// Quartz JRE 17 / Amethyst-iOS f98c413 (GPL), with legacy mapping handler preloaded.\n"
Path(sys.argv[2]).write_text(note + base.replace(anchor, handler + anchor))

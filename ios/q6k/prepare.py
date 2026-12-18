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

def once(source, anchor, replacement):
    if source.count(anchor) != 1:
        raise ValueError("Upstream script changed: " + anchor)
    return source.replace(anchor, replacement)

# Match the upstream default for the single bundled VM. A failed handoff
# must not be reported as a successful detach or spin on a closed session.
handler = once(handler, "let detachAfterFirstBr = false;", """
const detachAfterFirstBr = true;
const quartzStart = Date.now();
log("Quartz Q10F-r2 JRE17 single mapping");
""")
handler = once(handler, "JIT26PrepareRegion(brkResponse);", """
    if (!x1 || !JIT26PrepareRegion(brkResponse)) {
        log("Quartz Q10F-r2 mapping incomplete; no automatic detach");
        return;
    }
    log("Quartz Q10F-r2 mapping acknowledged elapsed_ms=" + (Date.now()-quartzStart));""")
before, region = base.split("function JIT26PrepareRegion(brkResponse) {")
region, after = region.split("function littleEndianHexStringToNumber(hexStr) {")
region = once(region, 'log(`putX0Response = ${putX0Response}`);\n}',
            'log(`putX0Response = ${putX0Response}`);\n    return prepareJITPageResponse !== false && putX0Response === "OK";\n}')
base = before + "function JIT26PrepareRegion(brkResponse) {" + region + "function littleEndianHexStringToNumber(hexStr) {" + after
base = once(base, 'log_verbose(`detachResponse = ${detachResponse}`);',
            'log("Quartz Q10F-r2 detach=" + detachResponse);')
base = once(base, 'let brkResponse = send_command(`c`);', '''
    let brkResponse = send_command("c");
    if (!brkResponse || /^(W|X|E)/.test(brkResponse)) {
        log("Quartz Q10F-r2 session ended before mapping");
        break;
    }''')
note = "// Quartz JRE 17 / Amethyst-iOS f98c413 (GPL), one-shot JVM session.\n"
anchor = "let pid = get_pid();"
Path(sys.argv[2]).write_text(note + once(base, anchor, handler + anchor))

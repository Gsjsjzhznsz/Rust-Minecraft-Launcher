"""Package Amethyst's StikDebug script for Quartz Q11E's iOS 26 JIT26 bypass."""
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

def once(source, anchor, replacement):
    if source.count(anchor) != 1:
        raise ValueError("Upstream script changed: " + anchor)
    return source.replace(anchor, replacement)

# Q11E must stay attached after mapping: the mirrored dyld path asks for
# command 4 before JLI, and a later hooked_mmap may ask for command 1 again.
handler = ext
handler = once(handler, "let detachAfterFirstBr = false;", """
let detachAfterFirstBr = false;
const quartzStart = Date.now();
log("Quartz Q11E JIT script started");
""")
handler = once(handler, "JIT26PrepareRegion(brkResponse);", """
    if (!x1 || !JIT26PrepareRegion(brkResponse)) {
        log("Quartz Q11E mapping incomplete; no automatic detach");
        return;
    }
    log("Quartz Q11E map_region len=0x" + x1.toString(16) +
        " acknowledged elapsed_ms=" + (Date.now()-quartzStart));""")
handler = once(handler, """commands[3] = function(brkResponse) {
    detachAfterFirstBr = x0 != 0;
    log(`JIT26SetDetachAfterFirstBr(${detachAfterFirstBr}) called`);
};""", """commands[3] = function(brkResponse) {
    detachAfterFirstBr = x0 != 0;
    log(`Quartz Q11E set_detach_after_first_br=${detachAfterFirstBr}`);
};""")
handler = once(handler, """commands[4] = function(brkResponse) {
    let x0str = x0.toString(16);
    let x1str = x1.toString(16);
    let bytes = send_command(`m${x0str},${x1str}`);
    send_command(`M${x0str},${x1str}:${bytes}`);
};""", """commands[4] = function(brkResponse) {
    let addr = x0.toString(16);
    let len = x1.toString(16);
    log(`Quartz Q11E patch_region addr=0x${addr} len=0x${len}`);
    let bytes = send_command(`m${addr},${len}`);
    if (!bytes || /^(W|X|E)/.test(bytes)) {
        log(`Quartz Q11E patch_region read_failed=${bytes}`);
        return;
    }
    let written = send_command(`M${addr},${len}:${bytes}`);
    log(`Quartz Q11E patch_region write=${written}`);
};""")

before, region = base.split("function JIT26PrepareRegion(brkResponse) {")
region, after = region.split("function littleEndianHexStringToNumber(hexStr) {")
region = once(region, 'log(`putX0Response = ${putX0Response}`);\n}',
              'log(`putX0Response = ${putX0Response}`);\n    return prepareJITPageResponse !== false && putX0Response === "OK";\n}')
region = once(region, '    let jitPageAddress = x0;', '    log(`Quartz Q11E prepare_region addr=0x${x0.toString(16)} len=0x${x1.toString(16)}`);\n    let jitPageAddress = x0;')
base = before + "function JIT26PrepareRegion(brkResponse) {" + region + "function littleEndianHexStringToNumber(hexStr) {" + after
base = once(base, 'log_verbose(`detachResponse = ${detachResponse}`);',
            'log("Quartz Q11E detach=" + detachResponse);')
base = once(base, 'let brkResponse = send_command(`c`);', '''
    let brkResponse = send_command("c");
    if (!brkResponse || /^(W|X|E)/.test(brkResponse)) {
        log("Quartz Q11E session ended before mapping");
        break;
    }''')
note = "// Quartz JRE 17 / Q11E / Amethyst-iOS f98c413 (GPL), persistent JIT26 session.\n"
anchor = "let pid = get_pid();"
Path(sys.argv[2]).write_text(note + once(base, anchor, handler + anchor))

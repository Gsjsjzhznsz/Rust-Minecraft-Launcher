#!/usr/bin/env python3
"""解析 Mach-O 主二进制：导出 trie（LC_DYLD_INFO_ONLY / LC_DYLD_EXPORTS_TRIE）+ 符号表中 _main 状态。

用法: python3 macho_exports.py <binary>
"""
import struct
import sys

MH_MAGIC_64 = 0xFEEDFACF
LC_SEGMENT_64 = 0x19
LC_SYMTAB = 0x2
LC_DYLD_INFO = 0x22
LC_DYLD_INFO_ONLY = 0x80000022
LC_DYLD_EXPORTS_TRIE = 0x80000033  # LC_DYLD_EXPORTS_TRIE | LC_REQ_DYLD
LC_MAIN = 0x28


def read_uleb(buf, off):
    result = 0
    shift = 0
    while True:
        b = buf[off]
        off += 1
        result |= (b & 0x7F) << shift
        if not (b & 0x80):
            break
        shift += 7
    return result, off


def walk_trie(buf, start, node_off, end, prefix, out):
    # terminal node info
    terminal_size, p = read_uleb(buf, node_off)
    children_off = p + terminal_size
    if terminal_size > 0:
        flags, p2 = read_uleb(buf, p)
        if not (flags & 0x08):  # not reexport
            sym_off, _ = read_uleb(buf, p2)
        name = prefix
        if name and not name.endswith("_"):
            pass
        out.append(name)
    n_children = buf[children_off] if children_off < len(buf) else 0
    p = children_off + 1
    for _ in range(n_children):
        # edge string
        s = p
        while buf[s] != 0:
            s += 1
        edge = buf[p:s].decode("utf-8", "replace")
        child_off, q = read_uleb(buf, s + 1)
        walk_trie(buf, start, node_off + child_off, end, prefix + edge, out)
        p = q


def main(path):
    data = open(path, "rb").read()
    magic = struct.unpack_from("<I", data, 0)[0]
    if magic != MH_MAGIC_64:
        # try big-endian? arm64 is LE
        print(f"magic=0x{magic:08x} not MH_MAGIC_64")
        return
    ncmds, = struct.unpack_from("<I", data, 16)
    off = 32
    trie_off = trie_size = 0
    symtab_off = symtab_nsyms = symtab_stroff = 0
    for _ in range(ncmds):
        cmd, cmdsize = struct.unpack_from("<II", data, off)
        if cmd in (LC_DYLD_INFO, LC_DYLD_INFO_ONLY):
            export_off, export_size = struct.unpack_from("<II", data, off + 40)
            if export_size:
                trie_off, trie_size = export_off, export_size
        elif cmd == LC_DYLD_EXPORTS_TRIE:
            export_off, export_size = struct.unpack_from("<II", data, off + 8)
            if export_size:
                trie_off, trie_size = export_off, export_size
        elif cmd == LC_SYMTAB:
            symtab_off, ns, st, ss = struct.unpack_from("<IIII", data, off + 8)
            symtab_nsyms, symtab_stroff = ns, st
        off += cmdsize

    print(f"exports trie: off=0x{trie_off:x} size=0x{trie_size:x}")
    if trie_off:
        out = []
        try:
            walk_trie(data, trie_off, trie_off, trie_off + trie_size, "", out)
        except Exception as e:
            print("trie walk error:", e)
        out = [s for s in out if s]
        print(f"exported symbols count: {len(out)}")
        mains = [s for s in out if s.lstrip("_") in ("main", "mh_execute_header") or "main" in s]
        print("main-related exports:", mains[:10])
        if len(out) <= 40:
            for s in out:
                print("   ", s)
    # 符号表 _main
    print(f"symtab: nsyms={symtab_nsyms}")
    if symtab_nsyms:
        found_main = False
        # nlist_64: strx(4) type(1) sect(1) desc(2) value(8)
        for i in range(symtab_nsyms):
            base = symtab_off + i * 16
            strx, ntype, nsect, ndesc = struct.unpack_from("<IBBH", data, base)
            value, = struct.unpack_from("<Q", data, base + 8)
            s = data[symtab_stroff + strx: data.index(b"\0", symtab_stroff + strx)].decode("utf-8", "replace")
            if s in ("_main", "__mh_execute_header"):
                ntype_name = {
                    0x0E: "N_SECT|N_EXT(global defined)", 0x0F: "N_EXT|N_PEXT",
                    0x00: "N_UNDF", 0x1E: "N_SECT|N_EXT|N_PEXT",
                }.get(ntype & 0x0F, hex(ntype))
                print(f"  symtab[{i}] {s} type=0x{ntype:02x} ({ntype_name}) value=0x{value:x}")
                if s == "_main":
                    found_main = True
        if not found_main:
            print("  symtab: NO _main")


if __name__ == "__main__":
    main(sys.argv[1])

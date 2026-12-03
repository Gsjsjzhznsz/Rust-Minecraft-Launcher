#!/usr/bin/env python3
"""极简 JVM class 方法表解析（build_lwjgl33_pack 契约自检用）。

返回 [(name, descriptor, flags)]，flags: 'N'=native, 'S'=static, '-'=普通。
"""
import struct


def parse_methods(buf: bytes):
    r = struct.unpack
    assert buf[:4] == b"\xca\xfe\xba\xbe"
    off = 8
    n = r(">H", buf[off:off + 2])[0]
    off += 2
    pool = [None]
    i = 1
    while i < n:
        tag = buf[off]
        off += 1
        if tag == 1:
            ln = r(">H", buf[off:off + 2])[0]
            pool.append(buf[off + 2:off + 2 + ln].decode("utf-8", "replace"))
            off += 2 + ln
        elif tag in (3, 4):
            off += 4
            pool.append(None)
        elif tag in (5, 6):
            off += 8
            pool.append(None); pool.append(None); i += 1
        elif tag in (7, 8, 16, 19, 20):
            off += 2
            pool.append(("idx", r(">H", buf[off - 2:off])[0]))
        elif tag in (9, 10, 11, 12, 17, 18):
            off += 4
            pool.append(("ref", None))
        elif tag == 15:
            off += 3
            pool.append(("mh", None))
        else:
            raise ValueError(f"tag {tag}")
        i += 1
    access, this, sup = r(">HHH", buf[off:off + 6])
    off += 6
    icnt = r(">H", buf[off:off + 2])[0]
    off += 2 + 2 * icnt

    def skip_members():
        nonlocal off
        cnt = r(">H", buf[off:off + 2])[0]
        off += 2
        out = []
        for _ in range(cnt):
            af, ni, di = r(">HHH", buf[off:off + 6])
            off += 6
            acnt = r(">H", buf[off:off + 2])[0]
            off += 2
            for _ in range(acnt):
                off += 2
                alen = r(">I", buf[off:off + 4])[0]
                off += 4 + alen
            out.append((pool[ni], pool[di], af))
        return out

    skip_members()  # fields
    ms = skip_members()
    out = []
    for name, desc, af in ms:
        f = "N" if af & 0x0100 else ("S" if af & 0x0008 else "-")
        out.append((name, desc, f))
    return out

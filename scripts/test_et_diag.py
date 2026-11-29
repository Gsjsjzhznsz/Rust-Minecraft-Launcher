#!/usr/bin/env python3
"""逐步诊断：A 监听是否真的可达（TCP 握手），再跑 B 连接。"""
import socket
import subprocess
import time
from pathlib import Path

ET = "/tmp/et_x64/easytier-linux-x86_64/easytier-core"
LOG_A = Path("/tmp/et_A2.log")

a = subprocess.Popen(
    [ET, "--no-tun", "--network-name", "t2", "--network-secret", "pw",
     "-i", "10.144.144.1", "-l", "tcp://127.0.0.1:31010",
     "--instance-name", "quartzA", "--hostname", "hostA"],
    stdout=open(LOG_A, "w"), stderr=subprocess.STDOUT,
)
time.sleep(2)

# 1) TCP 握手测试
try:
    s = socket.create_connection(("127.0.0.1", 31010), timeout=3)
    print("handshake to A: OK, peer =", s.getpeername())
    s.close()
except Exception as e:
    print("handshake to A FAILED:", e)

# 2) ss 查看监听（如果可用）
r = subprocess.run(["ss", "-tlnp"], capture_output=True, text=True)
for line in r.stdout.splitlines():
    if "31010" in line or "25565" in line:
        print("ss:", line.strip())

a.terminate()

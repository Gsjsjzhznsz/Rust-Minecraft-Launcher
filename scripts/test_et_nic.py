#!/usr/bin/env python3
"""用真实网卡 IP 替代 loopback 重试双节点组网（怀疑 easytier 过滤 127.x 目标）。"""
import socket
import subprocess
import threading
import time
from pathlib import Path

ET = "/tmp/et_x64/easytier-linux-x86_64/easytier-core"
LOG_A = Path("/tmp/et_A4.log")
LOG_B = Path("/tmp/et_B4.log")
HOST_IP = "21.0.5.230"

srv = socket.socket()
srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
srv.bind(("127.0.0.1", 25565))
srv.listen(5)


def serve():
    while True:
        try:
            c, _ = srv.accept()
            try:
                c.sendall(b"QUARTZ-MC-OK\n")
            finally:
                c.close()
        except OSError:
            return


threading.Thread(target=serve, daemon=True).start()

base = ["--no-tun", "--network-name", "t4", "--network-secret", "pw"]
a = subprocess.Popen(
    [ET, *base, "-i", "10.144.144.1", "-l", "tcp://0.0.0.0:31010",
     "--instance-name", "quartzA", "--hostname", "hostA"],
    stdout=open(LOG_A, "w"), stderr=subprocess.STDOUT,
)
time.sleep(2)
b = subprocess.Popen(
    [ET, *base, "-p", f"tcp://{HOST_IP}:31010",
     "--port-forward", "tcp://127.0.0.1:35565/10.144.144.1:25565",
     "--instance-name", "quartzB", "--hostname", "guestB"],
    stdout=open(LOG_B, "w"), stderr=subprocess.STDOUT,
)
time.sleep(12)

ok = False
try:
    with socket.create_connection(("127.0.0.1", 35565), timeout=5) as c:
        data = c.recv(32)
        ok = b"QUARTZ-MC-OK" in data
        print("forward result:", data)
except Exception as e:
    print("forward error:", e)
print("E2E FORWARD:", "PASS" if ok else "FAIL")

for name, p in (("A", LOG_A), ("B", LOG_B)):
    t = p.read_text()
    idx = t.find("------------")
    print(f"=== {name} 日志（去配置头）===")
    print(t[idx + 12:][:1200])

a.terminate()
b.terminate()
srv.close()

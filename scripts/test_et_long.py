#!/usr/bin/env python3
"""长窗口重试：15 秒等待 + 全量日志 dump，检查 B 是否最终连上 A。"""
import socket
import subprocess
import threading
import time
from pathlib import Path

ET = "/tmp/et_x64/easytier-linux-x86_64/easytier-core"
LOG_A = Path("/tmp/et_A3.log")
LOG_B = Path("/tmp/et_B3.log")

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

base = ["--no-tun", "--network-name", "t3", "--network-secret", "pw"]
a = subprocess.Popen(
    [ET, *base, "-i", "10.144.144.1", "-l", "tcp://127.0.0.1:31010",
     "--instance-name", "quartzA", "--hostname", "hostA"],
    stdout=open(LOG_A, "w"), stderr=subprocess.STDOUT,
)
time.sleep(2)
b = subprocess.Popen(
    [ET, *base, "-p", "tcp://127.0.0.1:31010",
     "--port-forward", "tcp://127.0.0.1:35565/10.144.144.1:25565",
     "--instance-name", "quartzB", "--hostname", "guestB"],
    stdout=open(LOG_B, "w"), stderr=subprocess.STDOUT,
)
time.sleep(15)

ok = False
try:
    with socket.create_connection(("127.0.0.1", 35565), timeout=5) as c:
        data = c.recv(32)
        ok = b"QUARTZ-MC-OK" in data
        print("forward result:", data)
except Exception as e:
    print("forward error:", e)
print("E2E FORWARD:", "PASS" if ok else "FAIL")

print("=== A 全量日志 ===")
print(LOG_A.read_text())
print("=== B 日志（去配置头）===")
t = LOG_B.read_text()
idx = t.find("------------")
print(t[idx + 12:][:3000])

a.terminate()
b.terminate()
srv.close()

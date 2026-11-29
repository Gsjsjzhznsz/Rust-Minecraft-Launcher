#!/usr/bin/env python3
"""EasyTier 双节点端到端验证（沙箱）：节点A(虚拟IP 10.144.144.1, no-tun) +
节点B(no-tun, port-forward 127.0.0.1:35565 -> 10.144.144.1:25565) +
本机 TCP 服务伪装 MC 服务器，验证转发链路真实可达。
同时打印各节点关键日志行，用于设计状态解析规则。"""
import socket
import subprocess
import threading
import time
from pathlib import Path

ET = "/tmp/et_x64/easytier-linux-x86_64/easytier-core"
LOG_A = Path("/tmp/et_A.log")
LOG_B = Path("/tmp/et_B.log")

# 伪装 MC 服务
srv = socket.socket()
srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
srv.bind(("127.0.0.1", 25565))
srv.listen(5)


def handle(c):
    try:
        c.sendall(b"QUARTZ-MC-OK\n")
    except Exception:
        pass
    finally:
        c.close()


def serve():
    while True:
        try:
            c, _ = srv.accept()
            handle(c)
        except OSError:
            return


threading.Thread(target=serve, daemon=True).start()

env_args = ["--no-tun", "--network-name", "quartztest", "--network-secret", "pw123"]
a = subprocess.Popen(
    [ET, *env_args, "-i", "10.144.144.1", "-l", "tcp://127.0.0.1:31010",
     "--instance-name", "quartzA", "--hostname", "hostA"],
    stdout=open(LOG_A, "w"), stderr=subprocess.STDOUT,
)
time.sleep(1.2)
b = subprocess.Popen(
    [ET, *env_args, "-p", "tcp://127.0.0.1:31010",
     "--port-forward", "tcp://127.0.0.1:35565/10.144.144.1:25565",
     "--instance-name", "quartzB", "--hostname", "guestB"],
    stdout=open(LOG_B, "w"), stderr=subprocess.STDOUT,
)
time.sleep(7)

ok = False
try:
    with socket.create_connection(("127.0.0.1", 35565), timeout=4) as c:
        data = c.recv(32)
        ok = b"QUARTZ-MC-OK" in data
        print("forward result:", data)
except Exception as e:
    print("forward error:", e)
print("E2E FORWARD:", "PASS" if ok else "FAIL")

print("--- A 关键日志:")
for line in LOG_A.read_text().splitlines():
    if any(k in line for k in ("Connection", "conn", "peer", "ERROR", "error", "TUN", "tun")):
        print(" ", line[:200])
print("--- B 关键日志:")
for line in LOG_B.read_text().splitlines():
    if any(k in line for k in ("Connection", "conn", "peer", "ERROR", "error", "forward", "FORWARD")):
        print(" ", line[:200])

a.terminate()
b.terminate()
srv.close()

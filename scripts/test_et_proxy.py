#!/usr/bin/env python3
"""完整链路沙箱验证：A(--no-tun --proxy-networks 127.0.0.0/8) 把本机回环网段
代理进虚拟网络，B(--no-tun --port-forward tcp://127.0.0.1:35565/127.0.0.1:25565)
转发本地端口 → A 的真实 MC 服务。同时验证 UDP 转发。"""
import socket
import subprocess
import threading
import time
from pathlib import Path

ET = "/tmp/et_x64/easytier-linux-x86_64/easytier-core"
LOG_A = Path("/tmp/et_A5.log")
LOG_B = Path("/tmp/et_B5.log")
HOST_IP = "21.0.5.230"

srv = socket.socket()
srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
srv.bind(("127.0.0.1", 25565))
srv.listen(5)

udp = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
udp.bind(("127.0.0.1", 25565))


def serve_tcp():
    while True:
        try:
            c, _ = srv.accept()
            try:
                c.sendall(b"QUARTZ-MC-OK\n")
            finally:
                c.close()
        except OSError:
            return


def serve_udp():
    while True:
        try:
            data, addr = udp.recvfrom(2048)
            udp.sendto(b"QUARTZ-UDP-OK:" + data[:8], addr)
        except OSError:
            return


threading.Thread(target=serve_tcp, daemon=True).start()
threading.Thread(target=serve_udp, daemon=True).start()

base = ["--no-tun", "--network-name", "t5", "--network-secret", "pw",
        "--use-smoltcp", "true"]
a = subprocess.Popen(
    [ET, *base, "-i", "10.144.144.1", "-l", f"tcp://0.0.0.0:31010",
     "--proxy-networks", "127.0.0.0/8",
     "--instance-name", "quartzA", "--hostname", "hostA"],
    stdout=open(LOG_A, "w"), stderr=subprocess.STDOUT,
)
time.sleep(2)
b = subprocess.Popen(
    [ET, *base, "-p", f"tcp://{HOST_IP}:31010",
     "--port-forward", "tcp://127.0.0.1:35565/127.0.0.1:25565",
     "--port-forward", "udp://127.0.0.1:35565/127.0.0.1:25565",
     "--instance-name", "quartzB", "--hostname", "guestB"],
    stdout=open(LOG_B, "w"), stderr=subprocess.STDOUT,
)
time.sleep(12)

ok = oku = False
try:
    with socket.create_connection(("127.0.0.1", 35565), timeout=5) as c:
        data = c.recv(32)
        ok = b"QUARTZ-MC-OK" in data
        print("tcp forward:", data)
except Exception as e:
    print("tcp forward error:", e)
try:
    u = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    u.settimeout(5)
    u.sendto(b"PING", ("127.0.0.1", 35565))
    data, _ = u.recvfrom(2048)
    oku = b"QUARTZ-UDP-OK" in data
    print("udp forward:", data)
except Exception as e:
    print("udp forward error:", e)
print("TCP FORWARD:", "PASS" if ok else "FAIL", "| UDP FORWARD:", "PASS" if oku else "FAIL")

for name, p in (("A", LOG_A), ("B", LOG_B)):
    t = p.read_text()
    idx = t.find("------------")
    print(f"=== {name} ===")
    print(t[idx + 12:][:1500])

a.terminate()
b.terminate()
srv.close()
udp.close()

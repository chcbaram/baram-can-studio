#!/usr/bin/env python3
"""stm32g4-fdcan 보드 흉내. 보드 없이 baram-can-studio 를 시험할 때 쓴다 (macOS · Linux).

    python3 tools/fake_fdcan.py            # pty 경로를 찍는다. 예) /dev/ttys012
    BARAM_CAN_PORT=/dev/ttys012 cargo run  # 장치 목록 맨 아래에 나온다
    BARAM_CAN_PORT=/dev/ttys012,/dev/ttys013 cargo run  # 여러 개 띄워 여러 채널로 시험

응답하는 명령: BOOT_VERSION, BOOT_LED, CAN_OPEN/CLOSE, CAN_SET/GET_FILTER.
CAN 이 열려 있으면 0.5 초마다 RX 프레임(ID 0x100, 카운터)을 보내고,
LOOPBACK 모드면 받은 CAN_DATA 를 그대로 돌려준다.

    FAKE_FDCAN_RATE=20000 python3 tools/fake_fdcan.py   # 고부하 시험

FAKE_FDCAN_RATE 를 주면 CAN 이 열려 있는 동안 초당 그만큼 ID 0x200 프레임을 보낸다.
데이터 앞 4 바이트가 0 부터 1 씩 늘어나는 카운터라, 받는 쪽에서 빠진 프레임을 찾을 수 있다.
"""
import os
import pty
import select
import struct
import time
import tty

STX0, STX1 = 0x02, 0xFD
T_CMD, T_RESP, T_LOG, T_CAN = 0x00, 0x01, 0x03, 0x05
BOOT_VERSION, BOOT_LED = 0x0001, 0x0010
CAN_OPEN, CAN_CLOSE, CAN_DATA = 0x0110, 0x0111, 0x0112
CAN_SET_FILTER, CAN_GET_FILTER = 0x0114, 0x0115


def packet(ptype, cmd, err, data=b""):
    b = bytes([STX0, STX1, ptype]) + struct.pack("<HHH", cmd, err, len(data)) + data
    return b + bytes([(-sum(b)) & 0xFF])


def firmver(ver, name, addr):
    return struct.pack("<I32s32sI", 0x56455220, ver.encode(), name.encode(), addr)


class Parser:
    def __init__(self):
        self.buf = bytearray()

    def feed(self, data):
        self.buf += data
        out = []
        while True:
            i = self.buf.find(bytes([STX0, STX1]))
            if i < 0:
                self.buf = self.buf[-1:]
                return out
            del self.buf[:i]
            if len(self.buf) < 9:
                return out
            ptype = self.buf[2]
            cmd, err, n = struct.unpack("<HHH", self.buf[3:9])
            if len(self.buf) < 10 + n:
                return out
            pkt = bytes(self.buf[: 10 + n])
            del self.buf[: 10 + n]
            if sum(pkt) & 0xFF != 0:
                print("checksum error")
                continue
            out.append((ptype, cmd, pkt[9 : 9 + n]))


def main():
    master, slave = pty.openpty()
    tty.setraw(slave)
    print(os.ttyname(slave), flush=True)
    p = Parser()
    can_open, mode = False, 0
    flt = struct.pack("<BBII", 0, 0, 0, 0)
    counter, next_rx = 0, time.time()
    rate = int(os.environ.get("FAKE_FDCAN_RATE", "0"))
    flood_n, flood_t0 = 0, None
    while True:
        r, _, _ = select.select([master], [], [], 0.001 if rate and can_open else 0.05)
        if r:
            try:
                data = os.read(master, 4096)
            except OSError:
                return
            for ptype, cmd, d in p.feed(data):
                if ptype == T_CMD:
                    resp, err = b"", 0
                    if cmd == BOOT_VERSION:
                        resp = (firmver("B1.0.0", "STM32G4-FDCAN-BOOT", 0x08000000)
                                + firmver("V1.0.0", "STM32G4-FDCAN-FW", 0x08008000)
                                + firmver("", "", 0))
                    elif cmd == CAN_OPEN:
                        mode = d[0]
                        can_open = True
                    elif cmd == CAN_CLOSE:
                        can_open = False
                    elif cmd == CAN_SET_FILTER:
                        flt = d[:10]
                    elif cmd == CAN_GET_FILTER:
                        resp = flt
                    elif cmd == BOOT_LED:
                        os.write(master, packet(T_LOG, 0, 0, b"led toggled\n"))
                    else:
                        err = 0x0023  # ERR_CMD_NO_CMD
                    os.write(master, packet(T_RESP, cmd, err, resp))
                elif ptype == T_CAN and cmd == CAN_DATA and can_open and mode == 2:
                    os.write(master, packet(T_CAN, CAN_DATA, 0, d))
        if rate and can_open:
            # 지금까지 보냈어야 할 개수만큼 한 번에 써서 초당 rate 를 맞춘다.
            if flood_t0 is None:
                flood_t0 = time.time()
            due = int((time.time() - flood_t0) * rate) - flood_n
            if due > 0:
                out = bytearray()
                for _ in range(min(due, 2000)):
                    hdr = struct.pack("<HBBBIB", flood_n & 0xFFFF, 0, 0, 8, 0x200, 8)
                    out += packet(T_CAN, CAN_DATA, 0, hdr + struct.pack("<I", flood_n & 0xFFFFFFFF) + b"\x00" * 4)
                    flood_n += 1
                view = memoryview(out)
                while view:
                    try:
                        view = view[os.write(master, view):]
                    except BlockingIOError:
                        select.select([], [master], [], 0.01)
        if not can_open:
            flood_n, flood_t0 = 0, None
        if can_open and time.time() >= next_rx:
            next_rx = time.time() + 0.5
            counter = (counter + 1) & 0xFFFFFFFF
            body = struct.pack("<I", counter) + b"\x00" * 4
            hdr = struct.pack("<HBBBIB", counter & 0xFFFF, 0, 0, 8, 0x100, 8)
            os.write(master, packet(T_CAN, CAN_DATA, 0, hdr + body))


if __name__ == "__main__":
    main()

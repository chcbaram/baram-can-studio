#!/usr/bin/env python3
"""stm32g4-fdcan 보드 흉내. 보드 없이 baram-can-studio 를 시험할 때 쓴다 (macOS · Linux).

    python3 tools/fake_fdcan.py            # pty 경로를 찍는다. 예) /dev/ttys012
    BARAM_CAN_PORT=/dev/ttys012 cargo run  # 장치 목록 맨 아래에 나온다
    BARAM_CAN_PORT=/dev/ttys012,/dev/ttys013 cargo run  # 여러 개 띄워 여러 채널로 시험

응답하는 명령: BOOT_VERSION, BOOT_LED, CAN_OPEN/CLOSE, CAN_SET/GET_FILTER,
펌웨어 업데이트 FW_BEGIN/ERASE/WRITE/VERIFY/END/UPDATE (받아 둔 이미지를 검사하고, UPDATE 하면 그 판으로 바뀐다.
실제 보드처럼 다시 시작하지는 않는다 — 다시 연결하면 BOOT_VERSION 이 새 판을 돌려준다).
CAN 이 열려 있으면 0.5 초마다 RX 프레임(ID 0x100, 카운터)을 보내고,
LOOPBACK 모드면 받은 CAN_DATA 를 그대로 돌려준다.

    FAKE_FDCAN_RATE=20000 python3 tools/fake_fdcan.py   # 고부하 시험

FAKE_FDCAN_V2=1 이면 프로토콜 판 2 보드처럼: DEV_INFO 에 답하고(기능 비트에 RX2), CAN_OPEN 옵션 비트 2 로 열면
받은 프레임을 µs 시각 레코드 묶음 CAN_RX(0x0121)로 보내고 1 초마다 CAN_STAT(0x0122)을 보낸다.
고부하(FAKE_FDCAN_RATE) 프레임의 시각은 n / rate 초 (간격이 정확해서 받는 쪽이 시각을 시험할 수 있다).
보드 주기 송신 슬롯 8 개(CAN_PERIODIC_SET/STOP, 1 초마다 CAN_PERIODIC_STAT): 보낸 프레임은 TX 레코드(정한 시각 그대로),
LOOPBACK 이면 받은 레코드로도 돌려준다.
송신 확인(기능 비트 9): RX2 로 열면 PC 가 보낸 CAN_DATA 도 TX 레코드로 돌려준다 (흉내라 늘 나간 것으로 본다).
슬롯이 보낸 TX 레코드는 flags bit6 과 id 의 bit 29..31 에 슬롯 번호.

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
T_CMD, T_RESP, T_EVENT, T_LOG, T_CAN = 0x00, 0x01, 0x02, 0x03, 0x05
DEV_INFO, CAN_RX, CAN_STAT = 0x0120, 0x0121, 0x0122
P_SET, P_STOP, P_STAT = 0x0123, 0x0124, 0x0125
T_SET, T_GET, T_CONST = 0x0126, 0x0127, 0x0128
# 비트 타이밍 (규격 8.5): STM32G4 FDCAN 범위 · 80 MHz, 펌웨어 표와 같은 값
T_CONST_BODY = struct.pack("<I22H", 80_000_000, 2, 256, 2, 128, 128, 1, 512, 1,
                           1, 32, 1, 16, 16, 1, 32, 1, 0, 127, 0, 127, 0, 0)
NOMINAL_TBL = [(50, 13, 2, 2), (40, 13, 2, 2), (20, 13, 2, 2), (10, 13, 2, 2), (5, 13, 2, 2)]  # brp seg1 seg2 sjw
DATA_TBL = [(40, 14, 5, 5), (32, 14, 5, 5), (16, 14, 5, 5), (8, 14, 5, 5), (4, 14, 5, 5), (2, 14, 5, 5),
            (1, 13, 6, 6), (1, 10, 5, 5)]


def timing_rec(n, d, tdc=(1, 0, 0)):
    return struct.pack("<HHBBBBBBBBB3x", n[0], n[1], n[2], n[3], d[0], d[1], d[2], d[3], *tdc)


def timing_ok(b):
    nb, n1, n2, nj, db, d1, d2, dj, tm, to, tf = struct.unpack("<HHBBBBBBBBB", b[:13])
    return (1 <= nb <= 512 and 2 <= n1 <= 256 and 2 <= n2 <= 128 and 1 <= nj <= n2 and 1 <= db <= 32
            and 1 <= d1 <= 32 and 1 <= d2 <= 16 and 1 <= dj <= d2 and tm <= 2 and to <= 127 and tf <= 127)
V2 = os.environ.get("FAKE_FDCAN_V2", "0") not in ("", "0")
DLC_TO_LEN = [0, 1, 2, 3, 4, 5, 6, 7, 8, 12, 16, 20, 24, 32, 48, 64]
BOOT_VERSION, BOOT_LED = 0x0001, 0x0010
CAN_OPEN, CAN_CLOSE, CAN_DATA = 0x0110, 0x0111, 0x0112
CAN_SET_FILTER, CAN_GET_FILTER = 0x0114, 0x0115
FW_ERASE, FW_WRITE, FW_VERIFY, FW_UPDATE, FW_BEGIN, FW_END = 0x0007, 0x0008, 0x000A, 0x000B, 0x000D, 0x000E


def crc16(data):
    # CRC-16, 다항식 0x8005, 초기값 0, 반사 없음 (보드 utilUpdateCrc 와 같다)
    crc = 0
    for b in data:
        crc ^= b << 8
        for _ in range(8):
            crc = ((crc << 1) ^ 0x8005) if crc & 0x8000 else (crc << 1)
            crc &= 0xFFFF
    return crc


def packet(ptype, cmd, err, data=b""):
    b = bytes([STX0, STX1, ptype]) + struct.pack("<HHH", cmd, err, len(data)) + data
    return b + bytes([(-sum(b)) & 0xFF])


def dev_info():
    # FD MODES HW_FILTER LED FW_UPDATE OPEN_FLAGS RX2 PERIODIC TX_CONFIRM BIT_TIMING
    feats = 0x01 | 0x02 | 0x04 | 0x10 | 0x20 | 0x40 | 0x80 | 0x100 | 0x200 | 0x400
    return (struct.pack("<HBBII", 2, 1, 8, feats, 80_000_000) + bytes(range(12))
            + b"STM32G4-FDCAN".ljust(32, b"\0") + b"V-FAKE-2".ljust(32, b"\0") + struct.pack("<I", 97280))


def record(t_us, can_data, tx=False, slot=None):
    # CAN_DATA(판 1) 몸체 <HBBBIB + data> → RX2 레코드 <IIBB + data> (tx 면 flags bit4, 슬롯이면 bit6 + id 위 3 비트)
    _, frame, id_type, dlc, cid, length = struct.unpack("<HBBBIB", can_data[:10])
    flags = (1 if id_type else 0) | (2 if frame else 0) | (4 if frame == 2 else 0) | (0x10 if tx else 0)
    if slot is not None:
        flags |= 0x40
        cid |= slot << 29
    return struct.pack("<IIBB", t_us & 0xFFFFFFFF, cid, flags, dlc) + can_data[10:10 + length]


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
    firm = ("V1.0.0", "STM32G4-FDCAN-FW")
    staging = bytearray()
    rx2, t0, stat_t, rx_n = False, time.time(), 0.0, 0
    us = lambda: int((time.time() - t0) * 1e6)
    slots = {}  # slot -> dict(period, count, sent, next, body, active, report)
    timing_set, timing_now = None, None  # CAN_TIMING_SET 으로 맡긴 것 · 지금 들어간 것 (16 B)
    pstat_t = 0.0

    def send_rx(bodies_with_t, tx=False, slot=None):
        # 판 1 이면 CAN_DATA 하나씩, RX2 면 480 B 까지 묶어서
        nonlocal rx_n
        rx_n += len(bodies_with_t)
        out = bytearray()
        if not rx2:
            for _, b in bodies_with_t:
                out += packet(T_CAN, CAN_DATA, 0, b)
        else:
            batch = b""
            for t, b in bodies_with_t:
                r = record(t, b, tx, slot)
                if len(batch) + len(r) > 480:
                    out += packet(T_CAN, CAN_RX, 0, batch)
                    batch = b""
                batch += r
            if batch:
                out += packet(T_CAN, CAN_RX, 0, batch)
        view = memoryview(bytes(out))
        while view:
            try:
                view = view[os.write(master, view):]
            except BlockingIOError:
                select.select([], [master], [], 0.01)

    while True:
        busy = can_open and (rate or any(v["active"] for v in slots.values()))
        r, _, _ = select.select([master], [], [], 0.0005 if busy else 0.05)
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
                                + firmver(firm[0], firm[1], 0x08006400)
                                + firmver("", "", 0))
                    elif cmd in (FW_BEGIN, FW_END):
                        pass
                    elif cmd == FW_ERASE:
                        addr, n = struct.unpack("<II", d[:8])
                        staging = bytearray(b"\xff" * (addr + n))
                    elif cmd == FW_WRITE:
                        addr, n = struct.unpack("<II", d[:8])
                        if n != len(d) - 8 or addr + n > len(staging):
                            err = 0x000D  # ERR_BOOT_WRONG_RANGE
                        else:
                            staging[addr:addr + n] = d[8:]
                    elif cmd == FW_VERIFY:
                        magic, fw_addr, size, crc, _ = struct.unpack("<IIIII", bytes(staging[:20]))
                        if magic != 0x54414720 or size >= 98 * 1024:
                            err = 0x0010  # ERR_BOOT_INVALID_FW
                        elif crc16(staging[fw_addr:fw_addr + size]) != crc:
                            err = 0x0011  # ERR_BOOT_FW_CRC
                    elif cmd == FW_UPDATE:
                        _, fw_addr, _, _, _ = struct.unpack("<IIIII", bytes(staging[:20]))
                        _, ver, name, _ = struct.unpack("<I32s32sI", bytes(staging[fw_addr + 1024:fw_addr + 1096]))
                        firm = (ver.rstrip(b"\0").decode(), name.rstrip(b"\0").decode())
                    elif cmd == DEV_INFO and V2:
                        resp = dev_info()
                    elif cmd == P_SET and V2:
                        slot, _, period, count, cid, flags, dlc = struct.unpack("<BBIIIBB", d[:16])
                        n = DLC_TO_LEN[dlc]
                        frame = (2 if flags & 4 else 1) if flags & 2 else 0
                        body = struct.pack("<HBBBIB", 0, frame, flags & 1, dlc, cid, n) + d[16:16 + n]
                        if not can_open:
                            err = 0x0040
                        elif slot >= 8:
                            err = 0x0005
                        else:
                            old = slots.get(slot)
                            if old and old["active"] and old["period"] == period:
                                old.update(body=body, count=count)
                            else:
                                slots[slot] = dict(period=period, count=count, sent=0, next=us(), body=body,
                                                   active=True, report=False)
                    elif cmd == P_STOP and V2:
                        for k, v in slots.items():
                            if d[0] in (0xFF, k):
                                v["active"] = False
                    elif cmd == T_CONST and V2:
                        resp = T_CONST_BODY
                    elif cmd == T_SET and V2:
                        if len(d) < 13 or not timing_ok(d):
                            err = 0x0041  # ERR_CAN_BAD_PARAM
                        else:
                            timing_set = bytes(d[:13]) + b"\0\0\0"
                            resp = timing_set
                    elif cmd == T_GET and V2:
                        if not can_open:
                            err = 0x0040
                        else:
                            # 되읽기: TDC 를 켰으면 직접(2) + 실제 offset (펌웨어와 같게)
                            t = bytearray(timing_now)
                            # 자동이면 data 2M 이상에서만 켬 (펌웨어와 같음)
                            if t[10] == 1 and 80_000_000 // (t[6] * (1 + t[7] + t[8])) >= 2_000_000:
                                t[10], t[11] = 2, t[6] * t[7]
                            elif t[10] == 1:
                                t[10] = 0
                            resp = bytes(t)
                    elif cmd == CAN_OPEN and V2 and len(d) >= 5 and d[4] & 0x08 and timing_set is None:
                        err = 0x0041
                    elif cmd == CAN_OPEN:
                        mode = d[0]
                        can_open = True
                        if V2 and len(d) >= 5 and d[4] & 0x08:
                            timing_now = timing_set
                        else:
                            timing_now = timing_rec(NOMINAL_TBL[min(d[2], 4)], DATA_TBL[min(d[3], 7)])
                        rx2 = V2 and len(d) >= 5 and bool(d[4] & 0x04)
                        rx_n, stat_t = 0, 0.0
                    elif cmd == CAN_CLOSE:
                        can_open = False
                        slots.clear()
                    elif cmd == CAN_SET_FILTER:
                        flt = d[:10]
                    elif cmd == CAN_GET_FILTER:
                        resp = flt
                    elif cmd == BOOT_LED:
                        os.write(master, packet(T_LOG, 0, 0, b"led toggled\n"))
                    else:
                        err = 0x0023  # ERR_CMD_NO_CMD
                    os.write(master, packet(T_RESP, cmd, err, resp))
                elif ptype == T_CAN and cmd == CAN_DATA and can_open:
                    t = us()
                    if rx2:
                        send_rx([(t, d)], tx=True)
                    if mode == 2:
                        send_rx([(t + 130, d)])
        if rate and can_open:
            # 지금까지 보냈어야 할 개수만큼 한 번에 써서 초당 rate 를 맞춘다.
            if flood_t0 is None:
                flood_t0 = time.time()
            due = int((time.time() - flood_t0) * rate) - flood_n
            if due > 0:
                base = int((flood_t0 - t0) * 1e6)
                items = []
                for _ in range(min(due, 2000)):
                    hdr = struct.pack("<HBBBIB", flood_n & 0xFFFF, 0, 0, 8, 0x200, 8)
                    body = hdr + struct.pack("<I", flood_n & 0xFFFFFFFF) + b"\x00" * 4
                    items.append((base + flood_n * 1_000_000 // rate, body))
                    flood_n += 1
                send_rx(items)
        if not can_open:
            flood_n, flood_t0 = 0, None
        if can_open and time.time() >= next_rx:
            next_rx = time.time() + 0.5
            counter = (counter + 1) & 0xFFFFFFFF
            body = struct.pack("<I", counter) + b"\x00" * 4
            hdr = struct.pack("<HBBBIB", counter & 0xFFFF, 0, 0, 8, 0x100, 8)
            send_rx([(us(), hdr + body)])
        # 보드 주기 송신: 정한 시각 그대로 TX 레코드, LOOPBACK 이면 받은 것으로도
        if can_open and slots:
            now = us()
            for k, v in slots.items():
                while v["active"] and now >= v["next"]:
                    t = v["next"]
                    if rx2:
                        send_rx([(t, v["body"])], tx=True, slot=k)
                    if mode == 2:
                        send_rx([(t + 130, v["body"])])
                    v["sent"] += 1
                    v["next"] += v["period"]
                    if v["count"] and v["sent"] >= v["count"]:
                        v["active"], v["report"] = False, True
            if time.time() >= pstat_t or any(v["report"] for v in slots.values()):
                pstat_t = time.time() + 1.0
                out = b"".join(struct.pack("<BBI", k, 1 if v["active"] else 0, v["sent"])
                               for k, v in slots.items() if v["active"] or v["report"])
                for v in slots.values():
                    v["report"] = False
                if out:
                    os.write(master, packet(T_EVENT, P_STAT, 0, out))
        if can_open and rx2 and time.time() >= stat_t:
            stat_t = time.time() + 1.0
            os.write(master, packet(T_EVENT, CAN_STAT, 0, struct.pack("<7I", us() & 0xFFFFFFFF, rx_n, 0, 0, 0, 0, 0)))


if __name__ == "__main__":
    main()

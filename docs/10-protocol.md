# 10. stm32g4-fdcan USB CDC 프로토콜 (판 1, 원본에서 읽은 기록)

> **보드를 새로 만들거나 펌웨어를 고칠 때는 `15-device-protocol.md`(규격, 판 2)를 본다.** 이 문서는 원본 GUI 가 쓰던 판 1 을 읽어 낸 기록이다.

> 원본 Python(`fdcan-gui/lib/*.py`)에서 읽어 낸 것. 코드는 `crates/proto`. 펌웨어 쪽 정의는
> `stm32g4-fdcan/firmware/stm32g4-fdcan-fw/src/` 의 cmd 관련 파일에서 확인할 수 있다 (아직 대조하지 않았다).

## 1. 프레임

```text
offset  0     1     2     3..4     5..6     7..8     9..9+N-1   9+N
        STX0  STX1  TYPE  CMD      ERR      LEN      DATA       CHECKSUM
        0x02  0xFD        u16 LE   u16 LE   u16 LE   N bytes
```

- CHECKSUM = STX0 부터 DATA 끝까지 바이트 합의 2의 보수 (하위 8비트). 받은 쪽은 전체 합이 0 인지로 확인할 수 있다.
- 모든 정수는 little-endian.
- PC 쪽 DATA 최대 4096 바이트.

| TYPE | 값 | 방향 | 용도 |
|---|---|---|---|
| CMD | 0x00 | PC → 보드 | 명령. 보드는 같은 CMD 번호로 RESP 를 보낸다 |
| RESP | 0x01 | 보드 → PC | 응답. ERR 가 0 이면 성공 |
| EVENT | 0x02 | 보드 → PC | (원본 GUI 에서 쓰지 않음) |
| LOG | 0x03 | 보드 → PC | 로그 문자열 |
| PING | 0x04 | | (원본 GUI 에서 쓰지 않음) |
| CAN | 0x05 | 양방향 | CAN 프레임. 응답 없음 |
| UART | 0x06 | 양방향 | RS485 데이터. 응답 없음. **이 앱은 쓰지 않는다** (CAN 전용) |

## 2. 명령

| CMD | 이름 | 요청 DATA | 응답 DATA |
|---|---|---|---|
| 0x0001 | BOOT_VERSION | 없음 | `FirmVer` × 3 (boot, firm, update) = 216 B |
| 0x0003 | BOOT_FLASH_ERASE | | |
| 0x0004 | BOOT_FLASH_WRITE | | |
| 0x0005 | BOOT_FLASH_READ | | |
| 0x0006 | BOOT_FW_VER | | |
| 0x0007 | BOOT_FW_ERASE | `<II` addr, len | 없음 |
| 0x0008 | BOOT_FW_WRITE | `<II` addr, len + data | 없음 |
| 0x0009 | BOOT_FW_READ | | |
| 0x000A | BOOT_FW_VERIFY | 없음 | 없음 |
| 0x000B | BOOT_FW_UPDATE | 없음 | 없음 |
| 0x000C | BOOT_FW_JUMP | | |
| 0x000D | BOOT_FW_BEGIN | `64s` 파일 이름 + `<I` 크기 | 없음 |
| 0x000E | BOOT_FW_END | 없음 | 없음 |
| 0x0010 | BOOT_LED | 없음 | 없음 |
| 0x0100 | RS485_OPEN | `<I` baud | 없음 |
| 0x0101 | RS485_CLOSE | 없음 | 없음 |
| 0x0102 | RS485_DATA | (TYPE=UART) 원시 바이트 | — |
| 0x0110 | CAN_OPEN | `BBBB` mode, frame, baud, baud_data | 없음 |
| 0x0111 | CAN_CLOSE | 없음 | 없음 |
| 0x0112 | CAN_DATA | (TYPE=CAN) CAN 프레임 | — |
| 0x0113 | CAN_ERR_INFO | | |
| 0x0114 | CAN_SET_FILTER | `<BBII` type, id_type, id1, id2 | 없음 |
| 0x0115 | CAN_GET_FILTER | 없음 | `<BBII` |

빈칸은 원본 GUI 가 쓰지 않아 형식을 모르는 것. 펌웨어 소스에서 확인한다.

## 3. CAN 값

| 필드 | 값 |
|---|---|
| mode | 0 NORMAL, 1 MONITOR, 2 LOOPBACK |
| frame | 0 CLASSIC, 1 FD (BRS 없음), 2 FD + BRS |
| baud / baud_data | 0 100K, 1 125K, 2 250K, 3 500K, 4 1M, 5 2M, 6 4M, 7 5M (nominal 은 1M 까지) |
| id_type | 0 STD, 1 EXT |
| filter type | 0 MASK (id1 = ID, id2 = 마스크), 1 RANGE (id1 ~ id2) |

CAN 프레임 DATA: `<HBBBIB` + 데이터

| off | 크기 | 필드 |
|---|---|---|
| 0 | 2 | timestamp (보드 값, 단위는 펌웨어 확인 필요) |
| 2 | 1 | frame |
| 3 | 1 | id_type |
| 4 | 1 | dlc 코드 (0~15) |
| 5 | 4 | id |
| 9 | 1 | length (바이트) |
| 10 | length | data |

DLC → 길이: 0–8 그대로, 9→12, 10→16, 11→20, 12→24, 13→32, 14→48, 15→64.

## 4. 부트 구조체

- `FirmVer` `<I32s32sI` 72 B: magic(`"VER "` = 0x56455220), version, name, addr
- 펌웨어 파일 안 오프셋 1024 에 `FirmVer` 가 있다
- 태그(주소 0) `<IIIII` 20 B: magic(`"TAG "` = 0x54414720), fw_addr(1024), fw_size, fw_crc, tag_crc(0)
- CRC: CRC-16 다항식 0x8005, 초기값 0, 반사 없음 (`proto::crc::crc16`)

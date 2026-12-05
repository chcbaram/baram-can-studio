# 15. 장치 프로토콜 규격 — baram-can-studio 를 지원하는 보드 만들기

> 작성: 2026-12-05. 판(protocol version) **2** 초안.
> 이 문서만 보고 보드 펌웨어를 만들 수 있게 쓴다. stm32g4-fdcan 펌웨어가 첫 구현이다.
> PC 쪽 코드는 `crates/proto` (no_std, Rust 펌웨어는 그대로 가져다 써도 된다). 아래 바이트 예시는 `proto` 시험과 같아야 한다.
> 원본 Python 에서 읽어 낸 기록은 `10-protocol.md`, 앞으로 넣을 기능 목록은 `50-firmware.md`.

## 0. 한눈에

- 바이트 흐름 하나 위에 **패킷**을 주고받는다 (USB CDC · UART · TCP 어느 것이든).
- PC 가 **명령(CMD)** 을 보내면 보드는 같은 번호로 **응답(RESP)** 한다. CAN 프레임(CAN)과 알림(EVENT) · 로그(LOG)는 응답 없이 보낸다.
- 보드는 **`DEV_INFO`** 로 자기가 할 수 있는 일(기능 비트)을 알린다. 앱은 그것만 보고 메뉴를 켜고 끈다 — 보드 종류로 분기하지 않는다.
- **필수**는 4 가지뿐이다: `DEV_INFO` · `CAN_OPEN` · `CAN_CLOSE` · CAN 프레임 송수신. 나머지는 기능 비트로 알리는 **선택**.

## 1. 전송

| 전송 | 규칙 |
|---|---|
| USB CDC | 시리얼 설정(baud · 패리티)과 상관없이 패킷을 받는 게 좋다. 앱은 **600 baud** 로 열고 **DTR 을 켠다** (stm32g4-fdcan 은 baud 로 USB 쓰임새를 고르고, DTR 이 켜져 있을 때만 보낸다). VID/PID 는 아무거나 — 앱은 장치 목록에서 사용자가 고른다 |
| UART | 8N1. 기본 115200 (앱에서 바꿀 수 있게 할 예정) |
| TCP | 연결 하나 = 채널 하나. 포트는 보드가 정한다 |

- 보드는 PC 가 연결하자마자 패킷을 보내도 된다 (LOG 등). PC 는 연결 뒤 100 ms 기다렸다가 첫 명령을 보낸다.
- 패킷 사이에 쓰레기 바이트가 끼어도 받는 쪽은 다음 `02 FD` 에서 다시 맞춘다.

### 1.1 장치 구분

같은 프로토콜을 쓰는 보드가 여러 종류여도 앱은 보드 종류로 분기하지 않는다. 단계마다 쓰는 값이 다르다:

| 단계 | 무엇으로 | 쓰는 곳 |
|---|---|---|
| 1. 목록에 올리기 | USB VID/PID · 제품 문자열 (장치를 열지 않고 OS 에서 읽음) | 장치 목록. 앱이 아는 VID/PID 표에 있으면 바로, 없으면 "모든 포트 보기" 로 |
| 2. 이 프로토콜인가 | 붙인 뒤 `DEV_INFO` 응답 | 판 2 인지, 판 1 인지, 아예 아닌지 |
| 3. 어떤 보드인가 | `DEV_INFO.model` | 장치 칸에 보이는 이름, 펌웨어 이미지가 맞는지 (7 절) |
| 4. 어느 한 대인가 | `DEV_INFO.uid` (+ USB 일련번호) | 채널 이름(CAN1 …)을 그 보드에 묶기 — 포트 경로가 바뀌어도 |
| 5. 무엇을 할 수 있나 | `DEV_INFO.features` | 메뉴 · 설정 칸 켜고 끄기 (`Caps`) |

보드를 새로 만들 때:

- **model** 은 보드마다 다르게, 영문 대문자 · 숫자 · `-` 로 (예: `STM32G4-FDCAN`, `ESP32-CAN`). 펌웨어 이미지 이름은 `model` 로 시작한다 → 다른 보드의 이미지는 앱이 거절한다.
- **USB**: 가능하면 제품 문자열을 `model` 과 같게. VID/PID 는 보드마다 따로 두는 것이 좋다 (같은 VID/PID 를 써도 2 · 3 단계로 구분된다).
  새 VID/PID 는 앱의 표(`backend/fdcan.rs`)에 더한다. 표에 넣기 전에는 사용자가 "모든 포트 보기" 를 켜고 고른다.
- 앱은 목록을 만들 때 **아무 포트에나 명령을 보내 보지 않는다** (다른 장치에 엉뚱한 바이트를 보내지 않게). 확인은 사용자가 붙인 뒤에만.
- **uid** 는 칩 고유 번호처럼 보드마다 다르고 바뀌지 않는 값. 없으면 0 (앱은 포트 경로로 구분한다).

## 2. 패킷

```text
offset  0     1     2     3..4     5..6     7..8     9..9+N-1   9+N
        STX0  STX1  TYPE  CMD      ERR      LEN      DATA       CHECKSUM
        0x02  0xFD  u8    u16      u16      u16      N 바이트    u8
```

- 정수는 모두 **little-endian**.
- `CHECKSUM` = STX0 부터 DATA 끝까지 바이트 합의 2 의 보수(하위 8 비트). 패킷 전체를 더하면 0 이다.
- `LEN` 은 DATA 의 길이. PC 가 보내는 DATA 는 **최대 264 B** (`FW_WRITE` 256 + 8). 보드가 보내는 DATA 는 **최대 1024 B**.
- 체크섬이 틀리면 **실행하지 않고** 버린다 (응답하지 않거나 `ERR_CMD_CHECKSUM`). 길이가 받을 수 있는 것보다 크면 실행하지 않고 `ERR_CMD_MAX_LENGTH` 로 응답하거나 버린다.
- 보드는 받는 버퍼와 보내는 버퍼를 따로 둔다 (명령을 받는 도중에 CAN 프레임을 보내도 받던 패킷이 깨지지 않게).
- PC 가 읽지 않아 보낼 자리가 없으면 패킷을 **통째로** 버린다 (반쪽만 보내지 않는다). 버린 수는 A2 에서 알린다.

| TYPE | 값 | 방향 | 뜻 |
|---|---|---|---|
| CMD | 0x00 | PC → 보드 | 명령. `ERR` = 0 |
| RESP | 0x01 | 보드 → PC | 응답. `CMD` 는 받은 명령 번호, `ERR` 는 결과 (0 = 성공) |
| EVENT | 0x02 | 보드 → PC | 알림 (요청 없이). `CMD` 는 무엇에 대한 알림인지 |
| LOG | 0x03 | 보드 → PC | 사람이 읽는 로그 글자 (ASCII · UTF-8). 앱은 로그 창에 `dev:` 로 찍는다 |
| CAN | 0x05 | 양방향 | CAN 프레임 하나. `CMD` = 0x0112. 응답 없음 |
| PING · UART | 0x04 · 0x06 | | 쓰지 않는다 (예약) |

### 응답 규칙

- 명령 하나에 응답 하나. 보드는 명령을 받은 순서대로 응답한다.
- 모르는 명령은 `ERR_CMD_NO_CMD`(0x0023) 로 응답한다. **응답하지 않으면 PC 는 시간 초과(기본 500 ms)로 본다** — 판 1 보드가 `DEV_INFO` 에 응답하지 않는 것도 이렇게 알아본다.
- 응답을 기다리는 동안에도 CAN · EVENT · LOG 패킷은 끼어 올 수 있다. PC 는 그것들을 따로 처리하고 응답을 계속 기다린다.

### 오류 번호 (`ERR`)

| 값 | 이름 | 언제 |
|---|---|---|
| 0x0000 | OK | 성공 |
| 0x0001 | MEMORY | 메모리 부족 |
| 0x0002 | FULL | 큐가 꽉 참 (송신 등) |
| 0x0005 | INVALID_INDEX | 범위 밖 값 (bitrate 번호 등) |
| 0x000C | BOOT_FLASH_ERASE | 지우기 실패 |
| 0x000D | BOOT_WRONG_RANGE | 주소 · 길이가 영역 밖 |
| 0x000E | BOOT_FLASH_WRITE | 쓰기 · 다시 읽기 실패 |
| 0x000F | BOOT_BUF_OVF | 데이터가 버퍼보다 큼 |
| 0x0010 | BOOT_INVALID_FW | 이미지 · 태그가 맞지 않음 |
| 0x0011 | BOOT_FW_CRC | CRC 가 다름 |
| 0x0020 | CMD_MAX_LENGTH | 패킷이 너무 김 |
| 0x0021 | CMD_CHECKSUM | 체크섬 오류 |
| 0x0023 | CMD_NO_CMD | 모르는 명령 |
| 0x0040 | CAN_NOT_OPEN | (판 2) 버스가 닫혀 있어 할 수 없음 · 열기 실패 |
| 0x0041 | CAN_BAD_PARAM | (판 2) 값이 틀림 (모드 · 형식 · 비트레이트 조합) |

새 오류 번호는 0x0042 부터 이 표에 더한다 (0x0030 대는 stm32g4-fdcan 이 다른 데 쓴다).

## 3. 명령 번호

| 번호 | 이름 | 필수 | 기능 비트 | 절 |
|---|---|---|---|---|
| 0x0001 | BOOT_VERSION | | `FW_UPDATE` | 7 |
| 0x0007 · 0x0008 · 0x000A · 0x000B · 0x000D · 0x000E | FW_ERASE · WRITE · VERIFY · UPDATE · BEGIN · END | | `FW_UPDATE` | 7 |
| 0x0010 | BOOT_LED | | `LED` | 6.3 |
| 0x0110 | CAN_OPEN | **필수** | | 5.1 |
| 0x0111 | CAN_CLOSE | **필수** | | 5.2 |
| 0x0112 | CAN_DATA (TYPE=CAN) | **필수** | | 5.3 |
| 0x0113 | CAN_BUS_STATUS (요청 · EVENT) | | `BUS_STATUS` | 6.2 |
| 0x0114 · 0x0115 | CAN_SET_FILTER · CAN_GET_FILTER | | `HW_FILTER` | 6.1 |
| 0x0120 | DEV_INFO | **필수** (판 2) | | 4 |
| 0x0121 | CAN_RX (TYPE=CAN, 보드 → PC) | | `RX2` | 8.1 |
| 0x0122 | CAN_STAT (TYPE=EVENT) | | `RX2` | 8.1 |
| 0x0123 | CAN_PERIODIC_SET | | `PERIODIC` | 8.2 |
| 0x0124 | CAN_PERIODIC_STOP | | `PERIODIC` | 8.2 |
| 0x0125 | CAN_PERIODIC_STAT (TYPE=EVENT) | | `PERIODIC` | 8.2 |
| 0x0126 | CAN_TIMING_SET | | `BIT_TIMING` | 8.5 |
| 0x0127 | CAN_TIMING_GET | | `BIT_TIMING` | 8.5 |
| 0x0128 | CAN_TIMING_CONST | | `BIT_TIMING` | 8.5 |
| 0x0129 ~ 0x012F | 판 2 확장 | | 예약 | 8 |

쓰지 않는 번호(0x0000 · 0x0003 ~ 0x0006 · 0x0009 · 0x000C · 0x0100 ~ 0x0102)는 판 1 에서 왔거나 버린 것이다. 새 보드는 구현하지 않아도 된다 (`ERR_CMD_NO_CMD`).

## 4. DEV_INFO (0x0120) — 장치 알아보기

연결하면 PC 가 가장 먼저 보낸다. 요청 DATA 없음. 응답 DATA (92 B 이상, PC 는 뒤에 더 붙은 것을 무시한다):

| off | 크기 | 필드 | 뜻 |
|---|---|---|---|
| 0 | 2 | proto | 프로토콜 판. 이 문서는 **2** |
| 2 | 1 | channels | CAN 채널 수 (지금은 1. 여러 채널은 나중 판) |
| 3 | 1 | periodic_slots | 보드 주기 송신 슬롯 수 (`PERIODIC` 이 없으면 0) |
| 4 | 4 | features | 기능 비트 (아래 표) |
| 8 | 4 | can_clock | CAN 커널 클럭 Hz (예: 80000000). 비트 타이밍 · 샘플 포인트 표시에 |
| 12 | 12 | uid | 칩 고유 번호 (없으면 0). 앱이 채널 이름을 장치에 묶을 때 |
| 24 | 32 | model | 보드 모델 이름, ASCII, 남는 자리는 0 (예: `STM32G4-FDCAN`). 펌웨어 이미지 이름이 이것으로 시작해야 한다 (7 절) |
| 56 | 32 | version | 펌웨어 판 글자, ASCII, 0 채움 (예: `V251205R1`) |
| 88 | 4 | fw_max | 펌웨어 이미지 최대 크기 (바이트). `FW_UPDATE` 가 없으면 0 |

**기능 비트 (`features`)**

| 비트 | 이름 | 켜면 |
|---|---|---|
| 0 | FD | CAN FD (frame 1 · 2) 를 연다 |
| 1 | MODES | MONITOR · LOOPBACK 모드 |
| 2 | HW_FILTER | `CAN_SET_FILTER` · `CAN_GET_FILTER` (6.1) |
| 3 | BUS_STATUS | `CAN_BUS_STATUS` 요청 · EVENT (6.2) |
| 4 | LED | `BOOT_LED` (6.3) |
| 5 | FW_UPDATE | 펌웨어 업데이트 명령 (7) |
| 6 | OPEN_FLAGS | `CAN_OPEN` 다섯째 바이트 옵션 (5.1) |
| 7 | RX2 | 정밀 수신: µs 시각 · 묶음 `CAN_RX` · 상태 `CAN_STAT` (8.1) |
| 8 | PERIODIC | 보드 주기 송신 (8.2). 슬롯 수는 `DEV_INFO` 오프셋 3 |
| 9 | TX_CONFIRM | 송신 확인 (8.4): RX2 로 열면 실제로 나간 프레임만 TX 레코드로 |
| 10 | BIT_TIMING | 비트 타이밍 직접 정하기 · 되읽기 · 범위 (8.5), `CAN_OPEN` 옵션 bit3 |
| 11 ~ 15 | 예약 | 판 2 확장이 정해지면 차례로: 필터 여러 개(B3) |
| 16 ~ 31 | 보드 전용 | 앱은 보지 않는다 |

**판 1 보드 (DEV_INFO 응답 없음 · `ERR_CMD_NO_CMD`)**: 앱은 원본 stm32g4-fdcan 으로 보고 `FD · MODES · HW_FILTER · LED · FW_UPDATE` 를 켠다.
`BOOT_VERSION` 이 되면 그 이름 · 판을 보인다.

## 5. CAN (필수)

### 5.1 CAN_OPEN (0x0110)

요청 DATA 4 B `mode, frame, nominal, data` (모두 u8), `OPEN_FLAGS` 보드는 5 B (다섯째 = 옵션). 응답 DATA 없음.

| 옵션 비트 | 뜻 | 4 B 로 열면 |
|---|---|---|
| 0 RETRANSMIT | 자동 재전송 (ACK 를 못 받거나 중재에 지면 다시 보냄). 0 = one-shot | 보드 기본 (stm32g4-fdcan: one-shot) |
| 1 MANUAL_RECOVERY | bus-off 를 알아서 복구하지 않는다 (CLOSE → OPEN 으로 복구) | 보드 기본 (stm32g4-fdcan: 자동 복구) |
| 2 RX2 | 받은 프레임을 `CAN_RX`(µs 시각 · 묶음)로, 1 초마다 `CAN_STAT` (8.1). `RX2` 보드만 | 예전 `CAN_DATA` (ms 16 비트) |

앱은 기본으로 재전송 켬 · 자동 복구로 연다 (CAN 규격과 다른 도구의 기본).

| 필드 | 값 |
|---|---|
| mode | 0 NORMAL, 1 MONITOR (듣기만, ACK 도 안 함), 2 LOOPBACK (보낸 것이 자기에게만, 버스로 안 나감) |
| frame | 0 CLASSIC, 1 FD (BRS 없음), 2 FD + BRS |
| nominal · data | 0 100K, 1 125K, 2 250K, 3 500K, 4 1M, 5 2M, 6 4M, 7 5M. nominal 은 1M 까지. `data` 는 frame 2 일 때만 쓴다 |

- 값이 범위 밖이면(mode ≥ 3, frame ≥ 3, nominal ≥ 5, data ≥ 8) 열지 않고 `CAN_BAD_PARAM`. 컨트롤러 설정이 실패하면 OK 가 아니라 오류로 응답한다.
- 이미 열려 있으면 닫고 새 설정으로 연다.
- 열면 오류 카운터는 0, 하드웨어 필터는 모두 받기로 시작한다. (stm32g4-fdcan 은 저장해 둔 필터를 다시 건다 — 앱은 열 때마다 필터를 다시 보내므로 어느 쪽이든 된다.)
- 샘플 포인트는 보드가 정한다 (권장: nominal 80 %, data 75 %). FD 의 data 구간이 1M 를 넘으면 TDC 를 켠다.

### 5.2 CAN_CLOSE (0x0111)

요청 · 응답 DATA 없음. 닫혀 있어도 OK. 닫으면 컨트롤러가 **실제로 버스에서 빠진다** (ACK 도 하지 않는다).
받아 두고 아직 보내지 않은 프레임은 버린다 (다시 열었을 때 지난 프레임이 오지 않게). USB 가 끊겨도(DTR 꺼짐) 닫는다.

### 5.3 CAN 프레임 (TYPE=CAN, CMD=0x0112)

PC → 보드는 보내기, 보드 → PC 는 받은 프레임. 응답은 없다. DATA = 헤더 10 B + 데이터 `length` B:

| off | 크기 | 필드 | 뜻 |
|---|---|---|---|
| 0 | 2 | timestamp | 받은 시각, ms 아래 16 비트 (65.5 s 마다 0 으로). PC → 보드는 0. A1 이 들어오면 µs 로 바뀐다 |
| 2 | 1 | frame | 0 CLASSIC, 1 FD, 2 FD + BRS |
| 3 | 1 | id_type | 0 STD (11 비트), 1 EXT (29 비트) |
| 4 | 1 | dlc | DLC 코드 0 ~ 15 |
| 5 | 4 | id | u32 |
| 9 | 1 | length | 데이터 바이트 수 = DLC → 길이 (0–8 그대로, 9→12, 10→16, 11→20, 12→24, 13→32, 14→48, 15→64). CLASSIC 은 8 까지 |
| 10 | length | data | |

- 보드는 값을 확인하고 틀리면 보내지 않고 버린다: `length` 가 패킷에 다 있는지, dlc ≤ 15 (CLASSIC 은 ≤ 8), frame ≤ 2, id_type ≤ 1,
  id 가 STD 는 0x7FF, EXT 는 0x1FFFFFFF 이하 (넘는 비트가 컨트롤러의 RTR · XTD 비트로 새면 엉뚱한 프레임이 나간다).
- 원격 프레임(RTR)은 이 판에 없다. 보드는 받은 원격 프레임을 PC 로 보내지 않는다.
- 보드는 받은 프레임을 **받은 순서대로** 보낸다. PC 가 USB 를 못 읽어 넘치면 오래된 것부터 버린다 (버린 수는 A2 에서 알린다).
- 보내기: 지금 판은 결과를 알리지 않는다 (one-shot 이든 재전송이든 보드 마음). 버스가 닫혀 있으면 버린다. 실제로 나갔는지는 A4 에서.
- **PASSIVE 에서도 보낸다** (CAN 규격상 보낼 수 있다). BUS-OFF 에서만 버린다. PASSIVE 에서 보내기를 막으면 TEC 가 내려올 길이 없어 버스를 다시 열 때까지 아무것도 못 보낸다.
- 송신 FIFO 가 차 있으면 잠깐(수 ms) 자리가 나기를 기다렸다가 넣는다.
- LOOPBACK 이면 보낸 프레임이 받은 프레임으로 돌아온다. NORMAL 에서는 자기가 보낸 것을 돌려보내지 않는다.

## 6. 선택 기능

### 6.1 하드웨어 필터 (0x0114 · 0x0115, `HW_FILTER`)

DATA 10 B `type u8, id_type u8, id1 u32, id2 u32`.

| type | 뜻 |
|---|---|
| 0 MASK | `(id & id2) == (id1 & id2)` 이면 받는다. id2 = 0 이면 모두 받기 |
| 1 RANGE | `id1 ≤ id ≤ id2` 이면 받는다 |

- STD 와 EXT 에 하나씩 따로 걸린다 (`id_type` 이 어느 쪽인지). 안 걸린 프레임은 버린다.
  앱은 필터를 하나만 쓰므로, 한쪽에 걸 때 다른 쪽에 모두 받기(MASK, id2 = 0)를 먼저 보낸다.
- id1 · id2 도 5.3 처럼 범위를 넘는 비트를 지운다 (컨트롤러의 필터 설정 비트로 새지 않게).
- `CAN_SET_FILTER` 는 버스가 열려 있을 때 받는다 (닫혀 있으면 `CAN_NOT_OPEN`). `CAN_GET_FILTER` 는 마지막으로 바꾼 쪽을 돌려준다.

### 6.2 버스 상태 (0x0113, `BUS_STATUS`)

요청 DATA 없음 → 응답 DATA 16 B. 같은 16 B 를 **EVENT**(TYPE 0x02, CMD 0x0113)로도 보낸다.

| off | 크기 | 필드 | 뜻 |
|---|---|---|---|
| 0 | 1 | state | 0 ACTIVE, 1 WARNING (TEC 또는 REC ≥ 96), 2 PASSIVE (≥ 128), 3 BUS-OFF |
| 1 | 1 | lec | 마지막 오류 (nominal 구간): 0 없음, 1 stuff, 2 form, 3 ack, 4 bit1, 5 bit0, 6 CRC (FDCAN `PSR.LEC` 와 같다. 7 "바뀌지 않음" 은 보내지 않고 앞 값을 둔다) |
| 2 | 1 | dlec | 마지막 오류 (FD data 구간), 값은 lec 와 같음 |
| 3 | 1 | reserved | 0 |
| 4 | 2 | tec | 송신 오류 카운터 0 ~ 255 |
| 6 | 2 | rec | 수신 오류 카운터 0 ~ 127, passive 면 128 |
| 8 | 4 | bus_off | 버스를 연 뒤 bus-off 가 된 횟수 |
| 12 | 4 | errors | 버스를 연 뒤 프로토콜 오류 수 (lec 가 0 이 아니었던 횟수) |

- **EVENT 를 보내는 때**: 버스를 열면 한 번 (ACTIVE), `state` 가 바뀌면 바로, 카운터만 바뀌면 **100 ms 에 한 번까지**.
  닫혀 있으면 보내지 않는다.
- bus-off 복구: 지금 판은 보드 마음 (자동이면 복구되면서 ACTIVE 로 EVENT). 앱은 BUS-OFF 이면 "버스 다시 열기"(CLOSE → OPEN)를 보인다.
  복구 정책을 PC 가 고르는 것은 확장(B5)에서.

### 6.3 BOOT_LED (0x0010, `LED`)

요청 · 응답 DATA 없음. 보드의 LED 를 잠깐 깜박여 어느 보드인지 보인다.

## 7. 펌웨어 업데이트 (`FW_UPDATE`)

앱이 **실행 중인 펌웨어**에 새 이미지를 보내고, 보드가 확인한 뒤 스스로 바꿔 끼운다.
어디에 받아 두는지(외부 플래시 · 내부 다른 영역)와 바꿔 끼우는 방법(부트로더 · 이중 뱅크)은 보드 마음이다.
**바꿔 끼우기 전에 받은 이미지를 반드시 검사**하고, 검사를 통과하지 않은 이미지로는 지금 펌웨어를 지우지 않는다.

### 7.1 이미지 파일

- 펌웨어 `.bin` 그대로. 파일 오프셋 **1024** 에 판 정보 `FirmVer` 72 B (`<I32s32sI`): magic `"VER "`(0x56455220), version, name, addr.
- `name` 은 `DEV_INFO.model` 로 시작해야 한다 (예: model `STM32G4-FDCAN` → 이미지 `STM32G4-FDCAN-FW`). 판 1 보드는 `STM32G4-FDCAN-FW` 를 담고 있어야 한다.
- 크기는 `DEV_INFO.fw_max` 이하. 앱이 먼저 확인하고, 보드도 다시 확인한다.

### 7.2 순서 (PC 가 하는 일)

| # | 명령 | 요청 DATA | 시간 초과 |
|---|---|---|---|
| 1 | FW_BEGIN 0x000D | `64s` 파일 이름 + `u32` 크기 (68 B) | 0.5 s |
| 2 | FW_ERASE 0x0007 | `u32 addr = 0, u32 len = 1024 + 크기` | **10 s** |
| 3 | FW_WRITE 0x0008 | `u32 addr = 1024 + off, u32 n` + 데이터 n B (n ≤ 256) — 끝까지 되풀이 | 0.5 s 씩 |
| 4 | FW_WRITE 0x0008 | addr 0 에 태그 20 B `<IIIII`: magic `"TAG "`(0x54414720), fw_addr = 1024, fw_size = 크기, fw_crc, tag_crc = 0 | 0.5 s |
| 5 | FW_VERIFY 0x000A | 없음. 보드가 태그 · 크기 · CRC 를 검사 | 2 s |
| 6 | FW_END 0x000E | 없음 | 0.5 s |
| 7 | FW_UPDATE 0x000B | 없음. **5 가 OK 일 때만 보낸다.** 보드는 응답한 뒤 다시 시작해 바꿔 끼운다 | 1 s |
| 8 | (다시 연결) | 장치가 USB 에서 빠졌다 다시 나타나면 붙고, `DEV_INFO`/`BOOT_VERSION` 의 판이 이미지와 같은지 본다 | 20 s |

- `addr` 은 받아 두는 영역 안의 위치다 (0 = 태그, 1024 = 이미지 처음). 보드는 `addr + n` 이 영역 안인지, `n` 이 패킷 길이와 맞는지 확인한다 (`BOOT_WRONG_RANGE` · `BOOT_BUF_OVF`).
- CRC: CRC-16, 다항식 0x8005, 초기값 0, 반사 없음, 이미지 `.bin` 전체 (`proto::crc::crc16`).
- 보드는 쓴 것을 다시 읽어 비교하고, 다르면 `BOOT_FLASH_WRITE`.
- 1 ~ 6 중에 끊기면(뽑힘 · 전원) 지금 펌웨어는 그대로다. 처음부터 다시 하면 된다.

### 7.3 BOOT_VERSION (0x0001)

요청 없음 → 응답 216 B = `FirmVer` × 3: 부트로더, 지금 펌웨어, 받아 둔 이미지. magic 이 맞지 않는 칸은 0.
앱은 장치 정보 칸과 업데이트 창에 보인다.

### 7.4 보드가 지켜야 할 것

- 바꿔 끼우는 도중 전원이 꺼져도 **USB 로 다시 살릴 수 있어야** 한다: 부트로더가 받아 둔 이미지로 다시 바꿔 끼우기를 시도하거나, 부트로더가 USB 로 이 절의 명령을 받는다.
- 펌웨어가 차지하는 영역 밖(설정 저장 영역 등)을 지우지 않는다 (`fw_max` 를 실제 영역 크기로).

## 8. 판 2 확장

### 8.1 정밀 수신 `RX2` (A1 시각 · A2 놓친 수 · A5 묶음)

`CAN_OPEN` 옵션 비트 2 로 켠다. 켜면 보드는 받은 프레임을 `CAN_DATA`(0x0112) 대신 `CAN_RX` 로만 보내고, 버스가 열려 있는 동안
`CAN_STAT` 을 보낸다. 보내기(PC → 보드)는 5.3 그대로.

**시각**: µs, u32 (71.6 분마다 0 으로). 보드가 켜진 뒤 흐른 시간. **프레임 시작(SOF)** 순간 (하드웨어가 잡을 수 있으면).
PC 가 이어 붙여 64 비트로 쓴다 — 버스가 조용해도 `CAN_STAT` 이 1 초마다 오므로 되돌아감을 놓치지 않는다.

**`CAN_RX`** (TYPE=CAN, CMD 0x0121): DATA = 레코드 N 개 (N ≥ 1). 레코드:

| off | 크기 | 필드 |
|---|---|---|
| 0 | 4 | t_us (SOF) |
| 4 | 4 | id (STD 11 비트 · EXT 29 비트) |
| 8 | 1 | flags: bit0 EXT, bit1 FD, bit2 BRS, bit3 ESI, bit4 TX (보드가 보낸 것, 8.2 · 8.4), bit5 ERR (오류 레코드, 8.3), bit6 SLOT (주기 송신 슬롯이 보낸 것, 8.4), 나머지 0 |
| 9 | 1 | dlc 0 ~ 15 (데이터 길이는 5.3 의 표) |
| 10 | 길이 | data |

- 묶는 규칙: 첫 레코드를 넣은 뒤 **1 ms** 가 지났거나 다음 레코드가 들어가지 않으면 보낸다. 레코드는 받은 순서대로.
- 보드는 USB 로 보낼 자리가 없으면 묶음을 통째로 버리고 `lost_usb` 에 센다 (반쪽만 보내지 않는다).
- stm32g4-fdcan 은 묶음 DATA 를 480 B 까지 (USB 송신 큐 1 KB 에 둘이 들어가게).

**`CAN_STAT`** (TYPE=EVENT, CMD 0x0122): 1 초마다, 그리고 놓친 수가 늘면 바로 (100 ms 에 한 번까지). 수는 버스를 연 뒤로:

| off | 크기 | 필드 |
|---|---|---|
| 0 | 4 | t_us (보낸 순간) |
| 4 | 4 | rx: 받은 프레임 |
| 8 | 4 | tx: 보낸 프레임 (송신 확인이면 실제로 나간 것, 아니면 송신 FIFO 에 넣은 것) |
| 12 | 4 | lost_hw: 컨트롤러 RX FIFO 가 넘쳐 잃음 |
| 16 | 4 | lost_queue: 보드 큐가 넘쳐 버림 |
| 20 | 4 | lost_usb: USB 로 보낼 자리가 없어 버림 |
| 24 | 4 | tx_drop: 못 보낸 것 — 송신 FIFO 가 참 · bus-off · 취소 · one-shot 실패 |
| 28 | 4 | err_dropped: 한도를 넘어 기록하지 않은 오류 (8.3, 없으면 0. 28 B 만 보내는 보드도 있다) |

**PC 쪽** (참고): 보드 시각을 PC 시간 축으로 옮길 때 "받은 시각 − 보드 시각" 의 최솟값(USB 지연이 가장 짧았던 때)을 기준으로 하고,
발진기 오차(±50 ppm)는 10 초마다 고친다. 프레임 사이 간격은 보드 시각 그대로라 µs 단위로 정확하다.

### 8.2 보드 주기 송신 `PERIODIC` (B1)

PC 가 보내면 OS · USB 때문에 주기가 ±수 ms 흔들린다. 보드가 자기 시계로 보내면 µs 단위로 맞는다.
슬롯 수는 `DEV_INFO.periodic_slots` (stm32g4-fdcan: 8). 슬롯이 모자라면 PC 가 보낸다.

**`CAN_PERIODIC_SET`** (0x0123): `slot u8, 0 u8, period_us u32, count u32` + 프레임 레코드 `id u32, flags u8, dlc u8, data`
(`CAN_RX` 레코드에서 시각을 뺀 것). 응답 DATA 없음.

- `count` 0 이면 멈출 때까지, n 이면 n 번 보내고 스스로 멈춘다. `period_us` 는 100 이상.
- 실행 중인 슬롯에 다시 보내면 데이터는 다음 송신부터, 주기가 바뀌면 지금부터 새 주기로 센다.
- 오류: 슬롯 밖 `INVALID_INDEX`, 버스가 닫힘 `CAN_NOT_OPEN`, 값이 틀림 `CAN_BAD_PARAM`.
- 버스를 닫거나 USB 가 끊기면 모든 슬롯이 멈춘다. BUS-OFF 이면 그 차례를 건너뛰고 `CAN_STAT.tx_drop` 에 센다.
- 밀렸으면 몰아서 보내지 않고 다음 주기부터 맞춘다.

**`CAN_PERIODIC_STOP`** (0x0124): `slot u8` (0xFF = 모두). 응답 DATA 없음. 멈춘 뒤 켜진 슬롯이 하나도 없으면 아직 나가지 못한 송신 대기 프레임도 취소한다 (자동 재전송이면 ACK 가 없을 때 하드웨어가 끝없이 다시 보내므로).

**보낸 것 알리기**:
- RX2 를 켰으면 슬롯 프레임마다 `CAN_RX` 에 TX 레코드를 넣는다 (flags bit4 TX). PC 는 TX 줄로 쓴다.
  `TX_CONFIRM` 이 없는 보드는 송신 FIFO 에 넣은 시각으로, 있는 보드는 실제로 나간 시각으로 (8.4).
- **`CAN_PERIODIC_STAT`** (TYPE=EVENT, 0x0125): 슬롯이 하나라도 돌면 1 초마다, 슬롯이 스스로 멈추면 바로.
  DATA = 슬롯마다 `slot u8, active u8, sent u32` (6 B), 돌고 있거나 막 멈춘 슬롯만.
  `sent` 는 `TX_CONFIRM` 이면 실제로 나간 수. `count` 로 멈추는 것은 넣은 수로 센다.

### 8.3 오류 레코드 (B7)

RX2 를 켰고 보드가 할 수 있으면, 프로토콜 오류가 날 때마다 그 시각으로 `CAN_RX` 에 **오류 레코드** 를 섞어 보낸다
(프레임 레코드와 시각 순서대로). 헤더는 프레임 레코드와 같고 flags bit5 ERR, dlc 0:

| off | 크기 | 필드 |
|---|---|---|
| 0 | 4 | t_us (오류를 알아챈 순간) |
| 4 | 1 | 종류: 1 stuff, 2 form, 3 ack, 4 bit1, 5 bit0, 6 CRC (0 = 알 수 없음) |
| 5 | 1 | 구간: 0 nominal (중재 · classic), 1 FD data |
| 6 | 1 | TEC (255 에서 멈춤) |
| 7 | 1 | REC |
| 8 | 1 | flags = 0x20 (ERR) |
| 9 | 1 | dlc = 0 |

- 한도: 초당 1,000 개 (짧게 몰리면 16 개까지). 넘는 것은 `CAN_STAT.err_dropped` 에 센다 — 비트레이트가 틀리면 초당 수만 개가 난다.
- 어느 프레임에서 났는지는 컨트롤러가 알려 주지 않는다.
- PC 는 트레이스에 오류 줄로 보인다 (ID 없음: 찾기 · ID 목록 · ID 별 보기에서는 빠진다).

### 8.4 송신 확인 `TX_CONFIRM` (A4)

RX2 로 열었고 `TX_CONFIRM` 을 알리는 보드는, 보낸 프레임을 **실제로 버스에 나간 뒤에** 그 프레임의 시작(SOF) 시각으로
`CAN_RX` 에 TX 레코드(flags bit4)를 넣는다. PC 가 `CAN_DATA` 로 보낸 것도, 주기 송신 슬롯이 보낸 것도.

- 주기 송신 슬롯이 보낸 것은 flags bit6 SLOT 을 켜고 id 의 bit 29..31 에 슬롯 번호를 넣는다 (id 는 29 비트까지라 겹치지 않는다).
  PC 가 보낸 것은 bit6 이 없다. PC 는 슬롯 번호로 개수를 맞춘다 (같은 ID 를 PC 가 보내도 슬롯 개수에 섞이지 않게).
- ACK 를 받지 못해 계속 다시 보내는 동안에는 레코드가 없다. 나가지 못하고 끝난 것(취소 · one-shot 실패 · bus-off 에서 버림 ·
  송신 FIFO 가 참)은 `CAN_STAT.tx_drop` 에 센다.
- 받은 것 · 보낸 것 · 오류 레코드는 인터럽트 순서로 넣으므로 µs 단위로 앞뒤가 바뀔 수 있다. PC 는 묶음 안에서 시각 순으로 늘어놓는다.
- 이때 PC 는 보낸 순간을 따로 기록하지 않는다 (TX 줄은 장치의 레코드로만).
- 예: 슬롯 5 가 보낸 확장 ID `1ABCDEF`, 데이터 `AA BB`, 시각 1000 µs →
  `E8 03 00 00` `EF CD AB A1` (0x1ABCDEF | 5 << 29) `51` (EXT · TX · SLOT) `02` `AA BB`

### 8.5 비트 타이밍 `BIT_TIMING` (B2)

장치는 **날값만 받고 계산은 PC 가 한다** (리눅스 SocketCAN · gs_usb 와 같은 방식). 장치는 자기 클럭과 범위를 알려 주므로
PC 에 컨트롤러별 숫자가 없다 — 어느 MCU 의 CAN 컨트롤러든 이 절대로 구현하면 붙는다.

**`CAN_TIMING_CONST`** (0x0128) 응답 48 B. 범위는 리눅스 `struct can_bittiming_const` · `can_tdc_const` 와 같은 항목:

| off | 크기 | 필드 |
|---|---|---|
| 0 | 4 | clock: CAN 커널 클럭 Hz (`DEV_INFO.can_clock` 과 같다) |
| 4 | 16 | nominal: u16 × 8 = tseg1_min, tseg1_max, tseg2_min, tseg2_max, sjw_max, brp_min, brp_max, brp_inc |
| 20 | 16 | data: 같은 순서 (FD 가 없으면 모두 0) |
| 36 | 12 | TDC: u16 × 6 = offset_min, offset_max, filter_min, filter_max, 0, 0 (offset_max 0 = TDC 없음) |

tseg1 = prop_seg + phase_seg1 (tq), 동기 1 tq 는 빼고. STM32G4 FDCAN: nominal 2 ~ 256 · 2 ~ 128 · 128 · 1 ~ 512 · 1, data 1 ~ 32 · 1 ~ 16 · 16 · 1 ~ 32 · 1, TDC 0 ~ 127.

**타이밍 레코드** (16 B, `SET` · `GET` 공통):

| off | 크기 | 필드 |
|---|---|---|
| 0 | 2 | nominal prescaler |
| 2 | 2 | nominal seg1 |
| 4 | 1 | nominal seg2 |
| 5 | 1 | nominal SJW (≤ seg2) |
| 6 | 1 | data prescaler |
| 7 | 1 | data seg1 |
| 8 | 1 | data seg2 |
| 9 | 1 | data SJW (≤ seg2) |
| 10 | 1 | TDC: 0 끔, 1 자동 (장치가 정함), 2 직접 |
| 11 | 1 | TDC offset (직접일 때) |
| 12 | 1 | TDC filter (직접일 때) |
| 13 | 3 | 0 |

비트레이트 = clock ÷ (prescaler × (1 + seg1 + seg2)), 샘플 포인트 = (1 + seg1) ÷ (1 + seg1 + seg2).

- **`CAN_TIMING_SET`** (0x0126): 범위를 검사해 맡아 둔다 (지금 열린 버스에는 영향 없음). 넘으면 `CAN_BAD_PARAM`. 응답은 맡은 레코드.
- **`CAN_OPEN`** 옵션 bit3: 속도 바이트 대신 맡긴 값으로 연다. 맡긴 것이 없으면 `CAN_BAD_PARAM`. bit3 이 없으면 장치의 표로.
- **`CAN_TIMING_GET`** (0x0127): 지금 들어간 값 (레지스터). 표로 열었어도. TDC 가 켜져 있으면 2 (직접) + 실제 offset 으로 알린다. 닫혀 있으면 `CAN_NOT_OPEN`.
- 예: 1M 87.5 % (÷5, 1 + 13 + 2, SJW 2) · data 2M 75 % (÷2, 1 + 14 + 5, SJW 5) · TDC 자동 →
  `05 00 0D 00 02 02 02 0E 05 05 01 00 00 00 00 00`

**PC 쪽** (참고): 비트레이트 + 샘플 포인트(비우면 nominal 87.5 %, data 75 % · 4M 부터 70 %)로 받아, 범위 안에서
비트레이트 오차 → 샘플 포인트 오차 → tq 가 많은 쪽 순으로 고른다 (오차 1 % 를 넘으면 못 만듦). 장치 표에 없는 흔한 속도
(10K · 20K · 50K · 83.333K · 800K, data 8M)도 이 계산으로 연다.

### 8.6 앞으로 (예약)

`50-firmware.md` 의 A · B 항목을 정하면 이 절에 명령 번호 · 형식 · 기능 비트를 적는다. 정하는 규칙:

- 기존 패킷의 바이트 형식은 바꾸지 않는다. 새 형식은 새 명령 번호(0x0121 ~)로, 켜는 것은 기능 비트로.
- 판 1 보드와 앱은 계속 붙어야 한다.
- 형식을 정하면 `crates/proto` 에 인코더 · 디코더와 아래 같은 바이트 예시 시험을 먼저 넣는다.

## 9. 바이트 예시

| 무엇 | 바이트 |
|---|---|
| DEV_INFO 요청 | `02 FD 00 20 01 00 00 00 00 E0` |
| 판 1 보드의 응답 (모르는 명령) | `02 FD 01 20 01 23 00 00 00 BC` |
| CAN_OPEN NORMAL · FD+BRS · 500K · 2M | `02 FD 00 10 01 00 00 04 00 00 02 03 05 E2` |
| 같은 것 + 자동 재전송 (판 2) | `02 FD 00 10 01 00 00 05 00 00 02 03 05 01 E0` |
| 그 응답 (OK) | `02 FD 01 10 01 00 00 00 00 EF` |
| 보내기 STD 0x123 `11 22 33` | `02 FD 05 12 01 00 00 0D 00 00 00 00 00 03 23 01 00 00 03 11 22 33 4C` |
| 받음 EXT 0x18DAF110 FD+BRS 12 B (00 ~ 0B), 시각 0x1234 | `02 FD 05 12 01 00 00 16 00 34 12 02 01 09 10 F1 DA 18 0C 00 01 … 0B 40` |
| CAN_OPEN 판 2 + 자동 재전송 + RX2 | `02 FD 00 10 01 00 00 05 00 00 02 03 05 05 DC` |
| CAN_RX 레코드 2 개: t 1000 µs STD 0x123 `11 22`, t 1500 µs EXT 0x18DAF110 FD+BRS 12 B (00 ~ 0B) | `02 FD 05 21 01 00 00 22 00 E8 03 00 00 23 01 00 00 00 02 11 22 DC 05 00 00 10 F1 DA 18 07 09 00 01 … 0B 4E` |
| 버스 상태 EVENT: PASSIVE, lec ack, TEC 128, bus-off 1 번, 오류 37 | `02 FD 02 13 01 00 00 10 00 02 03 00 00 80 00 00 00 01 00 00 00 25 00 00 00 30` |
| BOOT_VERSION 요청 | `02 FD 00 01 00 00 00 00 00 00` |

## 10. 맞는지 확인하기 (적합성)

새 보드를 만들면 아래를 차례로 확인한다. 앱에 `baram-can-studio conform PORT` 로 넣을 예정이다 (할 일).

1. `DEV_INFO` 응답 길이 ≥ 92, proto = 2, 모르는 명령(예: 0x0FFF)에 `ERR_CMD_NO_CMD`
2. 체크섬이 틀린 패킷은 무시하고, 다음 패킷은 정상 처리
3. LOOPBACK 으로 열고 STD · EXT · (FD 면) 64 B FD+BRS 를 보내 같은 것이 돌아오는지, 닫으면 안 오는지
4. MONITOR 에서 보내기가 버스로 나가지 않는지 (`MODES`)
5. 필터: STD MASK 하나를 걸고 맞는 것만 오는지, 모두 받기로 되돌리면 다 오는지 (`HW_FILTER`)
6. 버스 상태: 열면 ACTIVE EVENT, NORMAL 로 혼자 보내면 ack 오류로 PASSIVE EVENT (`BUS_STATUS`)
7. 초당 수천 프레임을 받아도 순서가 맞고 응답이 막히지 않는지
8. 업데이트: 망가진 이미지(CRC 틀림)에 `FW_VERIFY` 가 실패하고, `FW_UPDATE` 를 보내지 않으면 지금 펌웨어가 그대로인지 (`FW_UPDATE`)

본보기 구현: 보드 흉내 `tools/fake_fdcan.py` (파이썬, pty), 가상 장치 `crates/app/src/backend/virtual_dev.rs` (규칙 흉내).

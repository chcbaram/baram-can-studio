# 30. 백엔드 (장치 종류 늘리기)

## 1. 붙이는 방법

1. `crates/app/src/backend/<name>.rs` 에 `Device` trait 를 구현한다.
2. `scan()` 이 `Target { kind, name, desc }` 목록을 돌려준다.
3. `open()` 이 수신 스레드를 띄우고, 받은 프레임을 읽은 묶음마다 `Emitter::rx(&frames)` 로 기록에 넣고 `wake()` 로 화면을 깨운다.
4. `caps()` 로 할 수 있는 일을 알린다. 화면은 `Caps` 만 보고 모드 · FD · 필터 · 업데이트 UI 를 켜고 끈다.
5. `backend/mod.rs` 의 `Kind` 와 `connect()` 에 한 줄씩 더한다.

| `Caps` | fdcan | slcan (예상) | SocketCAN (예상) |
|---|---|---|---|
| fd | O | 펌웨어에 따라 | 인터페이스에 따라 |
| hw_filter | O | X (화면 필터로 대신) | 소켓 필터로 가능 |
| modes (monitor/loopback) | O | listen-only(`L`) 정도 | `ip link` 설정 |
| firmware_update · led | O | X | X |

## 2. 프레임 타입

지금은 `baram_can_proto::can::Frame` 을 모든 백엔드가 같이 쓴다. 필드(id, id_type, FD/BRS, dlc, len, data[64], timestamp)는
일반 CAN-FD 프레임과 같아서 변환만 하면 된다. 단점은 fdcan 프로토콜 크레이트에 일반 타입이 들어 있다는 것.
slcan 을 붙이면서 어색하면 `core` 에 `CanFrame` 을 두고 `proto` 는 변환 함수만 갖게 바꾼다 (00-handoff 8절).

## 3. slcan (S5)

- 대상: CANable · CANtact 등 Lawicel ASCII 펌웨어. USB 시리얼.
- 목록: VID/PID 로 거른다 (예: CANable `1D50:606F`). 모르면 Channel > Device list > All serial ports 로 바꾸고 시리얼 포트를 고르게 한다 — 그러려면 `Target` 에 kind 를 고르는 UI 가 필요하다.
- 시리얼 baud: USB 가상 시리얼(CANable 등)은 보통 무시하지만, 진짜 UART 장치(Lawicel CAN232 출고값 57600, USB-시리얼 + 아두이노 · ESP32 등)는
  장치와 맞아야 한다. 기본 115200 + 장치마다 고칠 수 있게 (8절).
- 열기: `C\r` → `S0`~`S8\r` (10K~1M) → `O\r`. FD 지원 펌웨어는 데이터 비트레이트 명령이 따로 있다 (펌웨어마다 다르니 문서 확인).
- 송신: `t<III><L><DD..>\r` (STD), `T<IIIIIIII><L><DD..>\r` (EXT). FD 는 `d`/`D`, BRS 는 `b`/`B` 를 쓰는 펌웨어가 많다.
- 수신: 같은 형식을 `\r` 단위로 파싱. 응답 `\r`(OK) / `\a`(오류).
- 비트레이트 표는 fdcan 과 다르다 (`S0`=10K … `S8`=1M). `Bitrate` 를 그대로 쓰지 말고 매핑한다.
- ASCII 파서는 `core` 에 `no_std` 로 두면 MCU 에서도 쓸 수 있다.

## 4. SocketCAN (S6)

- Linux 전용. `[target.'cfg(target_os = "linux")'.dependencies] socketcan = "3"`.
- 목록: `/sys/class/net/*/type` 이 280(ARPHRD_CAN) 인 인터페이스.
- 열기: `CanFdSocket::open("can0")`. 비트레이트는 보통 `ip link set can0 type can bitrate 500000 dbitrate 2000000 fd on` 으로 미리 정한다.
  앱에서 바꾸려면 netlink 와 CAP_NET_ADMIN 이 필요하다 — 처음에는 「설정은 밖에서」 로 두고 화면에 안내만 한다.
- 시험: `sudo modprobe vcan && sudo ip link add vcan0 type vcan && sudo ip link set vcan0 up`, 다른 터미널에서 `candump vcan0` / `cansend vcan0 123#11223344`.
- macOS · Windows 빌드에서는 목록이 비고 `open` 이 오류를 돌려준다 (지금 자리만 있는 코드가 그렇게 되어 있다).

## 5. 가상 장치 (`virtual_dev`)

장치 없이 시험하는 백엔드. 장치 목록에 늘 `Virtual 1` · `Virtual 2` 가 나온다.
가상 버스(전역)를 같이 쓰고, 가짜 ECU 가 주기 프레임을 흘리고 OBD 요청(7DF 02 01 xx)에 7E8 로 답한다.
모드 · 하드웨어 필터는 stm32g4-fdcan 펌웨어와 같은 규칙. 새 백엔드를 만들 때 본보기로 볼 만하다 (수신 묶음 · `Emitter::rx`).

버스 상태도 흉내 낸다 (`Caps::bus_state`). 오류 카운터를 ISO 11898-1 규칙대로 세는데, 가짜 ECU 가 늘 ACK 하므로
오류는 `ctl fault CH ...` 로 건 고장에서만 난다:

| 고장 | 보낼 때 | 받을 때 | 결과 |
|---|---|---|---|
| `noack` (버스에 혼자) | 프레임이 안 나가고 TEC +8 | 그대로 | 96 Warning → 128 Passive 에서 멈춤 (passive 의 ACK 오류는 세지 않는 ISO 예외) |
| `noise` (선 · 비트레이트) | 프레임이 안 나가고 TEC +8 | 모두 오류로 버리고 REC +1 | 보내면 256 에서 Bus-off. 받기만 하면 REC 128 Passive |
| `off` | 잘 나가면 TEC −1 | 잘 받으면 REC −1 | 내려와 Active (Bus-off 는 다시 열어야) |

보내기는 지금 펌웨어처럼 one-shot 이고 성공으로 돌려준다 (송신 확인은 펌웨어 A4 뒤). Bus-off 면 보내기 실패.

## 6. candleLight (gs_usb) — 후보

CANable 등은 펌웨어에 따라 slcan(시리얼) 또는 candleLight(gs_usb, USB bulk) 로 동작한다 (canable.io, 2026-11-29 확인).
candleLight 는 시리얼 포트가 아니므로 `serialport` 로는 안 되고 USB 직접 통신(`nusb` · `rusb`)이 필요하다.
Linux 는 커널 gs_usb 드라이버가 SocketCAN 으로 보여 주므로 S6 으로 된다. macOS · Windows 는 별도 백엔드.
S5(slcan) 다음 후보.

## 7. 이더넷 장치 — 후보

`Device` trait 는 전송 방식을 가리지 않는다 (화면은 `Target` · `Caps` 만 본다). 이더넷 장치는
`backend/<name>.rs` 에 소켓(UDP · TCP)으로 `Device` 를 구현하면 된다. 할 일:

- **찾기**: USB 처럼 열거되지 않는다. UDP 브로드캐스트로 찾거나, 사용자가 주소(IP:포트)를 넣는 칸이 필요하다
  (`Target.name` 에 주소를 둔다). 주소 넣는 곳은 Devices 팝업 (8절).
- **수신**: 소켓을 읽는 수신 스레드에서 프레임을 묶음으로 `Emitter::rx` — 지금 백엔드와 같다.
- **시각**: 네트워크 지연이 들쭉날쭉해서 PC 시각은 더 부정확하다. 장치가 보내는 시각을 쓰는 게 좋다.
- 후보 프로토콜: socketcand(TCP, Linux SocketCAN 을 네트워크로), cannelloni(UDP), 제조사 게이트웨이 프로토콜.

## 8. 장치 연결 값과 Devices 팝업 (설계, 2026-12-01)

### 장치마다 다른 연결 값

| 장치 | 연결 | PC 가 정하는 값 |
|---|---|---|
| stm32g4-fdcan | USB 가상 시리얼 | baud **600 고정**. 펌웨어가 baud 로 USB 쓰임새를 고른다 (RS485 모드면 600 일 때만 패킷, CLI 모드면 115200 이 CLI). 화면에 보이지 않는다 |
| slcan, USB 가상 시리얼 (CANable · USBtin) | USB 가상 시리얼 | baud 는 보통 무시. 관례 115200 |
| slcan, 진짜 UART (CAN232 · USB-시리얼 + MCU) | RS232 · UART | baud 가 장치와 맞아야 한다 (CAN232 출고 57600, 그 밖은 115200 · 460800 · 1M 등 제각각) |
| slcan over TCP (ESP32 WiFi · ser2net) | 네트워크 | 주소 · 포트 |
| socketcand · cannelloni · 게이트웨이 | 네트워크 | 주소 · 포트 (+ 원격 인터페이스 이름) |
| SocketCAN (can0) · gs_usb | 시리얼 아님 | 인터페이스 이름 |

python-can 의 slcan 도 기본 115200 에 사용자가 바꿀 수 있게 둔다 (`tty_baudrate` 또는 채널 이름 뒤 `@115200`).

### 화면: 빠른 목록은 그대로, Devices 팝업은 "더 할 때"

```
DEVICE [ Virtual 2 [virtual]               ▼]  2/3  [Scan]
        │ /dev/cu.usbmodem…  [stm32g4-fdcan]        [Add] │
        │ Virtual 1 [virtual]               CAN2 [Remove] │
        │ ───────────────────────────────────────────── │
        │ Devices...                                      │  ← 팝업

┌─┤ Devices ├─────────────────────────────────────────────────┐
│ Interface   Address              Params        Channel       │
│ USB serial  /dev/cu.usbmodem…    (자동)         CAN1 [Remove] │
│ slcan UART  /dev/cu.usbserial…   baud 57600     -    [Add]    │
│ slcan TCP   192.168.0.50:23                     -    [Add]    │
│ SocketCAN   can0                                -    [Add]    │
│ [+ Add device ▼]  (인터페이스 고르기 → 그 인터페이스의 칸)          │
│                          [ Close ]                           │
└──────────────────────────────────────────────────────────────┘
```

- 빠른 목록(DEVICE 칸): Scan 으로 찾은 것 + 팝업에 저장한 것. 평소엔 여기서 바로 붙이고 뗀다 (꽂고 Add 가 가장 흔한 경우라 팝업을 거치지 않는다).
- Devices 팝업(`theme::dialog`): 찾지 못하는 장치(네트워크 · 진짜 UART slcan)를 직접 넣기, 장치마다 연결 값 고치기, 저장한 장치 지우기.
- **연결 값과 버스 설정을 나눈다**: 팝업은 "장치에 어떻게 닿나"(baud · 주소 · 포트 · 인터페이스 이름, 장치에 딸림).
  CAN 비트레이트 · FD · 모드는 "버스를 어떻게 여나"(채널에 딸림)라 지금처럼 왼쪽 BUS 칸.
- **화면은 장치 종류를 모른다**: 백엔드가 받는 값 목록을 내준다 — 예: `fn params() -> &[Param]`,
  `Param { key, label, kind: Int | Text | Choice(&[..]), default }`. 팝업은 그 목록대로 칸을 그린다
  (`Kind` 로 분기하지 않는다, CLAUDE.md 규칙). 새 인터페이스를 넣어도 화면 코드는 그대로.
- 값이 없는 장치(stm32g4-fdcan 의 baud 600)는 목록에 넣지 않는다 — 고칠 수 없는 값은 보이지 않는다.
- 저장: 장치마다 `{interface, address, params, alias}`. 지금 채널 이름을 장치 경로로 저장하는 것(`settings`)을 넓힌다.
- 나중: 시리얼 baud 자동 찾기 (몇 가지 baud 로 `V\r` 를 보내 답이 오는 값으로).

### 언제

slcan 백엔드(S5)와 같이 한다. 그때 baud 라는 실제 값이 생기고, slcan TCP 는 같은 slcan 코드에 전송 방식만 더하면 된다.
그 전에 만들면 칸 하나짜리 팝업이 된다.

## 9. 버스 열기 옵션 — 장치마다 (2026-12-05 조사)

| 옵션 | stm32g4-fdcan (판 2) | SocketCAN (`ip link … type can`) | slcan (Lawicel) | slcan (CANable 2.0 FD) | gs_usb (candleLight) |
|---|---|---|---|---|---|
| 비트레이트 | 정한 표 | 아무 값 또는 tq · seg · sjw | `S0`–`S8` (S7 = 800K), `sxxyy` BTR | `S0`–`S9` (**S7 = 750K**, S9 83.3K) | 호스트가 tq · seg 계산 |
| 샘플 포인트 | 없음 | `sample-point`, `dsample-point` | `sxxyy` 로만 | 없음 | 있음 (호스트 계산) |
| FD data 속도 | 정한 표 | `dbitrate` 등 | FD 없음 | `Y2` · `Y5` 만 | `DATA_BITTIMING` |
| TDC | 2M 이상 자동 | `tdc-mode`, `tdcv/tdco/tdcf` | 없음 | 없음 | candleLight `FEATURE_TDC` |
| 듣기 전용 | MONITOR | `listen-only on` | `L` | `M1` | `LISTEN_ONLY` |
| 루프백 | LOOPBACK (내부) | `loopback on` | 없음 | 없음 | `LOOP_BACK` (FDCAN 은 LISTEN+LOOP = 내부) |
| one-shot | 옵션 비트 0 | `one-shot on` | 없음 | `A0` / `A1` | `ONE_SHOT` |
| bus-off 복구 | 자동 / 수동 | `restart-ms N` (0 = 수동), `restart` | 닫고 다시 열기 | 못 찾음 | 펌웨어가 100 ms 뒤 자동 (리눅스에서는 늘) |
| 상태 · TEC/REC | 0x0113 + EVENT | `ip -details -statistics`: state, berr-counter, 재시작 · 오류 · 중재 패배 수 | `F` 플래그 (경고 · passive · 버스 오류), 카운터 없음 | `E` (펌웨어 내부 오류) | `GET_STATE` + 오류 프레임 |
| 오류마다 알림 | 마지막 오류만 | `berr-reporting on` → 오류 프레임 | 없음 | 없음 | `BERR_REPORTING` |
| 종단 저항 | 없음 | `termination 0\|120` | 없음 | 없음 | `SET_TERMINATION` |
| 그 밖 | | `presume-ack`, `cc-len8-dlc`, `fd-non-iso`, `triple-sampling` | `M`/`m` 필터, `Z` 시각 | 명령 응답 없음 | HW 시각, `IDENTIFY`, 필터 |

- 화면은 옵션마다 `Caps` 비트로 켜고 끈다. slcan 은 펌웨어(Lawicel / CANable)마다 Caps 와 속도 표가 다르다.
- 출처: iproute2 `ip/iplink_can.c`, 커널 문서 networking/can, 리눅스 `gs_usb.c` · `slcan-core.c`, candleLight_fw `gs_usb.h`, canable2-fw README · `slcan.c`, Lawicel CANUSB 설명서.
- 확인 못 한 것: Lawicel `L` 외 CAN232 전용 명령, 어느 slcan 펌웨어가 상태(`s…`) 프레임을 보내는지.

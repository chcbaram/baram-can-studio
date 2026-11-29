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

## 6. candleLight (gs_usb) — 후보

CANable 등은 펌웨어에 따라 slcan(시리얼) 또는 candleLight(gs_usb, USB bulk) 로 동작한다 (canable.io, 2026-11-29 확인).
candleLight 는 시리얼 포트가 아니므로 `serialport` 로는 안 되고 USB 직접 통신(`nusb` · `rusb`)이 필요하다.
Linux 는 커널 gs_usb 드라이버가 SocketCAN 으로 보여 주므로 S6 으로 된다. macOS · Windows 는 별도 백엔드.
S5(slcan) 다음 후보.

## 7. 이더넷 장치 — 후보

`Device` trait 는 전송 방식을 가리지 않는다 (화면은 `Target` · `Caps` 만 본다). 이더넷 장치는
`backend/<name>.rs` 에 소켓(UDP · TCP)으로 `Device` 를 구현하면 된다. 할 일:

- **찾기**: USB 처럼 열거되지 않는다. UDP 브로드캐스트로 찾거나, 사용자가 주소(IP:포트)를 넣는 칸이 필요하다
  (`Target.name` 에 주소를 둔다). 장치 목록 옆에 "주소로 추가" 입력이 하나 생긴다.
- **수신**: 소켓을 읽는 수신 스레드에서 프레임을 묶음으로 `Emitter::rx` — 지금 백엔드와 같다.
- **시각**: 네트워크 지연이 들쭉날쭉해서 PC 시각은 더 부정확하다. 장치가 보내는 시각을 쓰는 게 좋다.
- 후보 프로토콜: socketcand(TCP, Linux SocketCAN 을 네트워크로), cannelloni(UDP), 제조사 게이트웨이 프로토콜.


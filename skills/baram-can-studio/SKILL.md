---
name: baram-can-studio
description: Read CAN / CAN-FD traffic, send frames, decode signals with a DBC and replay log files through a running baram-can-studio window (baram-can-ctl / baram-can-studio ctl). Use when you need to look at what is on a CAN bus the user has open in baram-can-studio, send a frame and check the reply (e.g. an OBD or diagnostic request), read decoded signal values, find timing or value problems in the traffic, or drive a replay of a recorded log.
---

# baram-can-studio 로 CAN 버스 보기 · 보내기

사용자가 baram-can-studio 창으로 CAN 장치를 열어 두고 있으면 장치를 직접 열지 않는다. 창을 거쳐 보내고 읽는다.
한 일은 사용자 화면(트레이스 · 신호 창 · 그래프)에도 그대로 보이고, 상태 줄에 `CTL` 이 뜬다.

## 명령 이름

- `baram-can-ctl` — 이 플러그인이 PATH 에 넣는 명령. 아래 예시는 모두 이것을 쓴다.
- PATH 에 없으면 `"${CLAUDE_SKILL_DIR}/../../bin/baram-can-ctl"`, 또는 `baram-can-studio ctl`.
- `--json` 을 붙이면 응답 JSON 을 그대로 찍는다. 값을 계산 · 비교할 때는 `--json` 이 편하다.
- `read` · `wait` · `send` 는 stderr 에 `[mark N]` 을 찍는다: 기록 순번. 그 뒤에 온 것만 `read --since N` 으로 이어 읽는다.

## 1. 창과 채널 — 항상 먼저

```bash
baram-can-ctl list
# pid 4242  CAN1 OPEN /dev/cu.usbmodem1234 · CAN2 CLOSED Virtual 2
baram-can-ctl status          # 채널(이름 · 포트 · 상태 · 비트레이트 · 부하), RX/TX 수, mark, 리플레이, DBC
```

- 창이 여럿이면 `--pid N` 또는 `--match 글자`(채널 이름 · 포트 · 파일)로 고른다. 모호하면 아무것도 하지 않고 종료 코드 5.
- 채널은 이름(CAN1 …)으로 가리킨다. 이름은 사용자가 바꿀 수 있으니 `status` 로 확인한다.
- 장치가 없어도 시험할 수 있다: `Virtual 1` · `Virtual 2` 는 늘 있다 (가짜 ECU 트래픽, OBD 응답).

```bash
baram-can-ctl devices                 # 붙일 수 있는 장치
baram-can-ctl add "Virtual 1"         # 채널로 붙이기 (이름은 응답의 ch)
baram-can-ctl open CAN1               # 버스 열기 (status 의 state 가 OPEN 이 되는지 확인)
```

- 실제 장치의 버스를 열고 닫는 것, 채널을 지우는 것은 사용자가 쓰는 중일 수 있으니 **먼저 묻는다**.

## 2. 읽기

```bash
baram-can-ctl read --last 20                    # 최근 20 프레임
baram-can-ctl read --last 50 --id 210 --decode  # ID 0x210 만, 신호 값과 함께 (DBC 가 있을 때)
baram-can-ctl read --since 18231                # mark 뒤에 온 전부
baram-can-ctl ids --decode                      # ID 마다 한 줄: 개수 · 주기(ms) · 마지막 데이터 · 신호
baram-can-ctl signals                           # 신호마다 마지막 값
```

- ID 는 16진 (`210`, `18DAF110`). 시각 `t` 는 초 (앱이 시작한 뒤, 리플레이면 파일 처음부터).
- 트레이스가 일시정지면(`status` 의 `paused`) 새 프레임이 기록에 들어오지 않는다. `resume` 이 필요한지 사용자에게 묻는다.
- 많이 읽을 때는 `--json` 으로 받아 직접 세거나 거른다 (한 번에 최대 100,000 프레임).
- 주기 흔들림 · 값 범위 같은 분석은 `read --json --id X` 로 받아 `t` 간격이나 신호 값을 계산한다.

## 3. 보내기와 응답 기다리기

cansend 표기를 쓴다: `ID#DATA`. ID 가 3 자리 이하면 표준, 더 길면 확장. FD 는 `ID##<플래그><DATA>` (플래그 1 = BRS).

```bash
baram-can-ctl send CAN1 123#11223344
baram-can-ctl send CAN1 7DF#02010D0000000000 --reply 7E8 --timeout 1   # OBD 차속 요청 → 7E8 응답까지
baram-can-ctl send CAN1 2A0##1000102030405060708090A0B                  # FD + BRS
baram-can-ctl wait --id 7E8 --timeout 2                                # 보내지 않고 기다리기
```

- `--reply ID` 는 보낸 순간 뒤에 그 ID 가 받힐 때까지 기다린다. 오지 않으면 종료 코드 3 (`timeout`).
- 채널이 열려 있어야 한다 (`not_open` 이면 `open`).
- **실제 차량 · 장비 버스에 보내는 프레임은 사용자에게 먼저 확인받는다.** 제어 명령(액추에이터, 진단 쓰기 · 리셋 등)은
  위험할 수 있다. 가상 장치(Virtual)는 묻지 않아도 된다.

## 4. 신호 정의 (DBC)

```bash
baram-can-ctl dbc /path/to/vehicle.dbc          # 불러와 합친다 (--replace 면 바꾼다)
baram-can-ctl signals --id 210
```

예제 DBC (가상 ECU 용): 저장소의 `examples/virtual-ecu.dbc`.

## 5. 기록 · 리플레이

```bash
baram-can-ctl save /tmp/trace.log               # 지금 기록을 파일로 (.log candump · .asc · .csv)
baram-can-ctl record /tmp/run.asc               # 받는 대로 파일에 (끝나면 record stop)
baram-can-ctl replay open /tmp/run.asc          # 파일을 리플레이로 (화면 아래 진행바)
baram-can-ctl replay seek 12.5                  # 그 시각으로: 트레이스 · 신호 · 그래프가 그 시각의 모습
baram-can-ctl replay play | stop | speed 2 | close
```

- 리플레이 중에는 `read` · `signals` · `ids` 가 커서 시각까지의 기록을 본다. `seek` 으로 옮기며 그 시각의 값을 읽는다.
- `replay close` 하면 라이브 수신으로 돌아간다 (리플레이로 열었던 기록은 비워진다).

## 종료 코드

0 성공, 1 오류, 2 인자 오류, 3 시간 초과, 4 창이 없거나 외부 제어가 꺼짐 (View > External control), 5 창을 하나로 고르지 못함.

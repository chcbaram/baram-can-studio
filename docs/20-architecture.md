# 20. 구조

## 1. 크레이트

```text
crates/
  proto/   baram-can-proto   #![no_std], 할당 없음, 의존성 없음
                             패킷 파서·인코더, 명령 번호, 오류 코드, CAN · 부트 payload, CRC16
  core/    baram-can-core    #![no_std] + alloc. 의존: proto (+ 선택 serde)
                             메시지 기록(링 버퍼), 화면용 포맷, 송신 목록 한 줄 → 프레임
  app/     baram-can-studio  std. eframe/egui, serialport
                             backend/ (장치), app.rs (화면), theme.rs, settings.rs
                             assets/fonts (BaramCanMono = D2Coding 서브셋, tools/subset_font.py)
tools/fake_fdcan.py          보드 흉내 (pty)
```

규칙
- `proto` 에 의존성을 추가하지 않는다. `core` 는 `alloc` 까지만 쓴다.
- 지키는 방법: CI 가 `cargo build -p baram-can-proto -p baram-can-core --target thumbv7em-none-eabihf` 를 돌린다. std 를 끌어오면 여기서 깨진다.
- 화면 문자열 포맷처럼 MCU 에서도 쓸 만한 것은 `core` 에, egui 에 묶인 것은 `app` 에 둔다.

## 2. 스레드

장치(채널) 하나마다 작업 스레드 하나. 드문 일(상태 · 로그)은 채널 번호(`ChId`)를 붙여 `Event` 로,
수신 프레임은 수신 스레드가 공유 기록(`recorder::Shared`)에 바로 넣는다.

```text
 화면 (egui)  ── Job ──▶  작업 스레드 (채널마다)  ── Device trait ──▶  백엔드 (fdcan / slcan / socketcan)
     ▲  ▲                      │                                             │
     │  └── (ChId, Event) ─────┴──────────────────── 수신 스레드 ◀────────────┤
     │                                                   │ 읽은 묶음마다 시각 찍고 넣기
     └── 보이는 줄만 읽기 ──── Recorder (Mutex: MsgLog + IdStats) ◀───────────┘
```

- 기록은 화면과 상관없이 계속된다. 창이 가려져 화면 갱신이 멈춰도 쌓이지 않고 링 버퍼에 들어간다.
- 시각은 읽은 순간 (앱 시작 기준 µs, 모든 장치 같은 기준). 보드 timestamp 가 정밀해지면(펌웨어 A1) 그쪽을 쓴다.
- 잠금은 수신 묶음마다 한 번, 화면은 프레임마다 짧게 (보이는 줄만 그리는 동안).
- 화면 필터는 `RowCache` 가 걸린 줄의 순번을 들고, 새로 들어온 줄만 검사한다.
- 기록 필터(`capfilter`)는 기록기 안에서 버스 부하를 센 다음, 파일 · 링 버퍼 · ID 통계에 넣기 전에 건다 (채널 이름으로 판정, 채널마다 버린 수).
- 기록 줄은 프레임(`Dir::Rx` · `Tx`)과 표시 줄(`Dir::Err` 버스 오류 · `Dir::Lost` 장치가 놓친 수)이 같은 링 버퍼에 시각 순으로 섞인다. 표시 줄은 내용을 프레임 칸에 담고(`ErrInfo::frame` · `lost_frame`), 통계 · 그래프 · 신호 해석은 `Dir::is_frame` 으로 거른다.

측정 (2026-11-29, Apple Silicon, release):
- 수신: 가짜 장치 둘 × 초당 10 만 프레임, 3 초, 빠진 것 0 (`two_channels_flood`). debug 빌드도 초당 5 만 × 2 에서 0.
- 화면: 기록 100 만 줄에서 프레임당 CPU 평균 1.2 ms (Find 필터 켜면 1.7 ms). `BARAM_CAN_SCREENSHOT_DEMO=1000000` 으로 잰다.

| 스레드 | 하는 일 |
|---|---|
| 화면 | `Job` 을 보내고, 매 프레임 `Event` 를 비워서 상태를 바꾼다. 블로킹 I/O 없음 |
| 작업 (`worker`, 채널마다) | `Job` 을 하나씩. 응답을 기다리는 명령(`request`)은 여기서만. 한 장치가 기다려도 다른 장치는 안 막힌다. `Job` 보내는 쪽(`Sender`)을 버리면 장치를 닫고 끝난다 |
| 수신 (백엔드가 띄움) | 포트를 읽어 패킷으로 자른다. RESP 는 작업 스레드로(mpsc), CAN 프레임은 묶음마다 기록에, 로그는 `Event` 로 화면에 |

- 화면 깨우기: `Emitter` 가 `ctx.request_repaint()` 를 부른다. 수신은 읽은 묶음마다 한 번만 깨운다.
- 주기 송신은 작업 스레드의 타이머가 보낸다 (`Job::Periodic`). 화면이 느려져도 주기가 흔들리지 않는다.
- 버스 열기 `Job::CanOpen(opt, filter)`: 연 뒤에 하드웨어 필터를 보낸다 (펌웨어는 열려 있을 때만 받고, 보드를 다시 꽂으면 잊는다).
- 자동 다시 연결: 장치가 뜻하지 않게 끊기면(뽑힘) 화면이 1 초마다 `Job::Reconnect` 를 보낸다. 작업 스레드가 조용히 붙어 보고,
  붙으면 `Event::Connected` → 화면이 끊기기 전 상태(버스 열림)를 되살린다. 화면 스레드는 기다리지 않는다.
- 펌웨어 업데이트 `Job::FwUpdate`: 작업 스레드가 버스를 닫고 규격 7.2 순서로 보낸다 (`Event::FwProgress` 로 진행, `FwDone`).
  보드가 다시 시작하면 연결이 끊기고 자동 다시 연결로 붙는다. 화면(`app/fw_ui.rs`)은 그동안 채널을 UPDATING 으로 두고,
  다시 붙으면 `BOOT_VERSION` 의 판이 파일의 판과 같은지 본다 (30 초 안에 안 붙으면 실패).
- 정밀 수신 (RX2, `Caps::rx2`): 보드가 프레임 시작 시각(µs)을 찍어 묶어 보내면 수신 스레드가 이어 붙여(u32 → u64) 앱 시간 축으로
  옮긴다 (`BoardClock`: 받은 시각 − 보드 시각의 최솟값, 10 초마다 고침) → `Recorder::record_rx_at`. 기록은 시각 순이어야 하므로
  마지막 시각보다 앞선 것은 마지막 시각으로 올린다 (여러 장치 · PC 시각 TX 줄과 섞일 때, 1 ms 안쪽). 놓친 수는 `Event::Stat`.
- 펌웨어 릴리스 받기 (`release.rs`): 업데이트 창에서 누를 때만 따로 띄운 스레드가 GitHub API 를 부르고, 결과를
  `Arc<Mutex<Fetch>>` 에 넣고 화면을 깨운다. 앱을 켤 때 묻지 않는다 (인터넷 없는 곳에서도 그대로).
- 버스 상태: `Caps::bus_state` 인 장치는 상태(active · warning · passive · bus-off)와 TEC · REC · 마지막 오류 종류가
  바뀌면 `Event::BusStatus` 를 보낸다 (열면 Active 부터). 화면은 채널 줄 · 상태 줄의 OPEN 자리에 나쁜 상태를 보이고
  (WARNING · PASSIVE 는 Warn, BUS-OFF 는 Err), 상태가 바뀔 때만 로그에 남긴다. Bus-off 면 채널 메뉴에 "다시 열기"
  (닫고 같은 설정으로 연다). 지금은 가상 장치만 보낸다 — stm32g4-fdcan 은 펌웨어 A3 뒤에 켠다.

## 3. MCU 로 넓힐 때

지금 할 일은 `proto` · `core` 를 no_std 로 지키는 것까지다. 실제 MCU 화면은 대상이 정해지면 만든다.

- MCU 가 PC 와 같은 프로토콜로 말할 때: `proto` 를 그대로 쓴다 (파서 버퍼는 `Parser<256>` 처럼 작게).
- MCU + LCD 단독 CAN 분석기: `core` 의 `MsgLog` · `fmt` · `txlist` 를 쓰고, 화면은 `embedded-graphics` 로 따로 만든다.
  레트로 테마(검정 배경 · 고정폭 · 1px 테두리 · 반전 선택)는 embedded-graphics 로 그리기 쉽다.
- PC 와 MCU 화면을 한 코드로 묶고 싶으면 Slint 를 검토한다. 단, 임베디드 사용은 GPLv3 또는 유료 라이선스다.

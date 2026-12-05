# 외부 제어 (`baram-can-studio ctl`)

떠 있는 창을 다른 프로그램(Claude Code 같은 AI 도구 · 스크립트)이 다룬다. 사용자가 화면을 쓰는 중에도
AI 가 트레이스를 읽고, 프레임을 보내 응답을 확인하고, 신호 값을 계산하고, 리플레이를 옮겨 가며 볼 수 있다.
한 일은 사용자 화면에 그대로 보이고, 상태 줄에 `CTL` 이 뜬다 (마지막 요청 뒤 3 초).

- 켜고 끄기: **View > External control (ctl)**. 기본은 켜짐 (설정 `control`). 끄면 요청에 `denied`.
- 방식은 baram-term 의 `baram-term ctl` 과 같다 (창마다 소켓, JSON 한 줄 요청 · 응답, 같은 종료 코드).

## 명령

```bash
baram-can-studio ctl list                          # 떠 있는 창
baram-can-studio ctl status                        # 채널 · 수 · mark · 리플레이 · DBC
baram-can-studio ctl devices [--scan]              # 붙일 수 있는 장치
baram-can-studio ctl add "Virtual 1"               # 장치를 채널로
baram-can-studio ctl remove CAN1
baram-can-studio ctl open CAN1 | close CAN1        # 버스 열기 · 닫기
baram-can-studio ctl open CAN1 --mode loopback [--nominal 1M --data 5M --fd on --brs on]
                                                   # 비트 타이밍 장치: --nominal 800K@80 · 83.333K · 500K@75 (속도@샘플포인트%, 없으면 자동)
                                                   # 채널 설정을 바꿔 열기 (화면 설정과 같이 저장, 열려 있으면 닫았다 다시 연다)
baram-can-studio ctl periodic CAN1 123#112233 --ms 10   # 주기 송신 (송신 표의 줄로 두고 켬, 같은 줄이 있으면 그 줄)
baram-can-studio ctl periodic stop [all | LINE]    # 켜진 주기 송신 끄기
baram-can-studio ctl update CAN1 FILE              # 펌웨어 업데이트 (업데이트 창과 같음). 새 판으로 다시 붙을 때까지 기다린다 (90 s)
baram-can-studio ctl filter "CAN1:100-1FF,~7DF"   # 기록 필터 (받을 때 거름, 저장됨). filter off · on, 인자 없으면 지금 규칙 · 버린 수
baram-can-studio ctl fault CAN1 noack|noise|off    # 가상 장치에 고장 걸기 (버스 상태 시험)
baram-can-studio ctl send CAN1 7DF#02010D --reply 7E8 --timeout 1
baram-can-studio ctl send CAN1 101#55 --count 3      # 연달아 N 개 (송신 FIFO 를 채워 쉬지 않고: 비트레이트 재기)
baram-can-studio ctl read --last 20 [--id 210] [--ch CAN1] [--dir rx|tx|err|lost] [--decode]   # err · lost 는 표시 줄 (JSON `err`:{kind,phase,tec,rec} · `lost`:n)
baram-can-studio ctl read --since 18231            # mark 뒤에 온 것
baram-can-studio ctl wait --id 7E8 --timeout 2
baram-can-studio ctl ids [--decode]                # By ID: ID 마다 한 줄
baram-can-studio ctl log [--last 30] [--level warn|err]   # 로그 칸 (PC 시각, 최근 2000 줄). warn = 주의 · 실패만
baram-can-studio ctl signals [--id 210] [--ch CAN1]
baram-can-studio ctl pause | resume | clear
baram-can-studio ctl dbc FILE [--replace]
baram-can-studio ctl save FILE                     # .log candump · .asc · .csv
baram-can-studio ctl record FILE | record stop
baram-can-studio ctl replay open FILE | seek SEC | play | stop | speed X | close
```

- `status` 에는 채널마다 버스 상태 · 장치 통계(`stat`) · 되읽은 비트 타이밍(`timing`: 속도 · 샘플 포인트 · tq · prescaler · SJW · TDC)과, 켜진 주기 송신 줄 `periodic` (채널 · 주기 · `by` board/pc · 보낸 수)이 있다.
- 공통 옵션: `--json` (응답 그대로), `--pid N`, `--match 글자` (채널 이름 · 포트 · 리플레이 파일에서 찾는다).
- 송신은 cansend 표기: `123#1122`, 확장 ID 는 4 자리 이상(`18DAF110#…`), FD 는 `123##<플래그><데이터>` (플래그 1 = BRS).
- **mark**: 기록 순번 (다음에 들어올 프레임의 `seq`). 순번은 1 부터, 앱이 켜져 있는 동안 늘 커진다 (Clear 해도 이어진다). 트레이스의 Seq 열과 같은 번호. `read --since mark` 로 그 뒤에 온 것만 이어 읽는다.
  기록은 Max rows(기본 100 만)까지 두므로 더 오래된 mark 를 주면 남은 것만 주고 `truncated`.
- 상대 경로는 명령을 실행한 폴더 기준으로 바꿔 보낸다 (창은 다른 폴더에서 떠 있을 수 있다).

종료 코드: 0 성공, 1 오류, 2 인자 오류, 3 시간 초과, 4 창이 없거나 외부 제어가 꺼짐, 5 대상 창을 하나로 고르지 못함
(후보를 보여 주고 아무것도 하지 않는다 — 엉뚱한 버스에 보내지 않게).

## 소켓과 보안

| OS | 위치 | 보호 |
|---|---|---|
| macOS · Linux | `~/.baram-can-studio/ctl/<pid>.sock` (유닉스 소켓) | 소켓 0600, 폴더 0700: 같은 사용자만 |
| Windows | 127.0.0.1 의 임의 TCP 포트. 포트와 토큰은 `~/.baram-can-studio/ctl/<pid>.json` | 로컬 주소만 듣고, 요청마다 토큰 확인 |

- 주인 pid 가 없는 소켓은 창이 켜질 때와 `ctl` 이 훑을 때 지운다.
- `BARAM_CAN_CTL_DIR` 로 폴더를 바꾼다 (시험용). 유닉스 소켓 경로는 짧아야 한다 (macOS 104 자).
- 개발용 캡처 모드에서는 열지 않는다.

## 프로토콜

연결 하나에 JSON 한 줄 요청 → JSON 한 줄 응답 (여러 번 주고받을 수 있다). Windows 는 요청에 `"token"`.

```json
{"cmd": "send", "ch": "CAN1", "id": "7DF", "data": "02010D", "reply": {"id": "7E8"}, "timeout": 1}
{"ok": true, "cmd": "send", "sent": {"id": "7DF", "ch": "CAN1", "dir": "tx", ...}, "frame": {"seq": 913, "t": 12.53, "ch": "CAN1", "dir": "rx", "id": "7E8", "data": "03 41 0D 2A 00 00 00 00", ...}, "mark": 914}
```

프레임: `{seq, t, ch, dir, id, ext, fd, brs, len, data, name?, signals?}`. `id` 는 16진 글자, `t` 는 초,
`signals` 는 `decode` 일 때 `{신호: 값}` (값 이름표가 있으면 "1 RUN" 같은 글자).

| cmd | 요청 | 응답 |
|---|---|---|
| `status` | | `pid, version, control, channels[{name, port, kind, state, nominal, data, fd, brs, mode, load_pct, fps, bus?{state, tec, rec, last}, firmware, boot, model?, proto?, updating?}], rx, tx, kept, mark, paused, recording, replay, dbc` |
| `devices` | `scan?` | `devices[{port, kind, desc, added}]` |
| `add` / `remove` | `port` / `ch` | `ch, port` / `removed` |
| `open` / `close` | `ch` | `requested` (끝났는지는 `status`) |
| `fault` | `ch, fault` (`noack` · `noise` · `off`) | `ch, fault`. 가상 장치만 (실제 장치는 로그에 거절) |
| `send` | `ch, id, data, ext?, fd?, brs?, reply?{id, ch?}, timeout?, decode?` | `sent, mark, frame?` |
| `read` | `since?` 또는 `last?`(기본 50), `id?, ch?, dir?, decode?, limit?`(기본 1000, 최대 10 만) | `frames, mark, paused, truncated?` |
| `wait` | `id?, ch?, dir?`(기본 rx), `since?`(기본 지금), `timeout?`(기본 1, 최대 60), `decode?` | `frame, mark` |
| `ids` | `decode?` | `ids[{id, ch, dir, count, cycle_ms, last_t, len, data, name?, signals?}]` |
| `signals` | `id?, ch?` | `signals[{ch, dir, id, message, signal, value, raw, unit, label, text, t}]` |
| `pause` / `resume` / `clear` | | |
| `dbc` | `path, replace?` | `messages, signals, unreadable_lines` |
| `save` | `path` | `path, frames` |
| `record` | `path` 또는 `stop` | `recording` |
| `replay` | `open?, seek?, play?, speed?, close?` | `file, at, end, playing, speed, frames, mark` |

실패하면 `{"ok": false, "error": 코드, "message": …}`. 코드: `bad_request, denied, timeout, busy, no_channel,
not_open, not_connected, no_device, ambiguous, no_dbc, no_replay, replay, io, internal`.

## 구현

- `crates/app/src/ctl.rs` — 소켓 서버, 경로, 클라이언트(`ctl` 하위 명령). 연결마다 스레드 하나.
- `crates/app/src/app/ctl_api.rs` — 요청 처리. **화면 스레드**에서 한다 (`App::ctl_poll`, 매 화면): 화면이 쓰는 기록 ·
  채널 · 신호 정의를 그대로 써서 따로 맞출 상태가 없다. 서버는 요청을 넘기고 화면을 깨운다 (`request_repaint`).
- 기다리는 요청(`wait`, `send` 의 `reply`)은 연결 스레드가 15 ms 마다 `read {since, first}` 를 물어 본다. 화면 스레드를
  붙잡지 않는다.
- Claude Code 플러그인: `.claude-plugin/`, `skills/baram-can-studio/SKILL.md`, `bin/baram-can-ctl`.

# 00. 인수인계 — 여기서부터 이어서 작업한다

> 작성: 2026-11-29. Claude(채팅)에서 저장소 뼈대를 만들고, 이후 작업은 VS Code(Claude Code)에서 이어 간다.
> 이 문서를 먼저 읽고, 「4. 다음 작업」의 맨 위 항목부터 진행한다. 끝낸 항목은 이 문서에서 체크하고 날짜를 적는다.

## 1. 무엇을 만드나

`stm32g4-fdcan/software/fdcan-gui`(Python · PySide6 · pandas, 약 3,100줄)를 **Rust + egui 단일 실행 파일**로 다시 만든다.

- 겉모습은 baram-term(retro-ui)과 같은 레트로 테마. 색 값은 `retro-ui/src/retroui/theme.py` 를 그대로 옮겼다.
- 첫 대상은 stm32g4-fdcan 보드. 뒤에 **slcan · SocketCAN** 장치도 같은 화면으로 다룬다.
- `proto` · `core` 크레이트는 `no_std` 로 유지해서, 나중에 MCU + LCD 화면을 만들 때 그대로 가져간다.
- 이름: 저장소·실행 파일 `baram-can-studio`, 라이브러리 `baram-can-proto` · `baram-can-core`.

원본 위치(같은 Mac): `~/hdd/git/stm32g4-fdcan/software/fdcan-gui/`

## 2. 현재 상태

| 항목 | 상태 | 확인 방법 |
|---|---|---|
| `proto`: 패킷 인코딩·파서, 명령 번호, 오류 코드, CAN · 부트 payload, CRC16 | 완료 | 단위 테스트 14개. CRC 테이블은 원본 `util.py` 테이블과 SHA1 일치 |
| `core`: 메시지 기록(링 버퍼 · 되감기), ID 통계, 표시 포맷, 송신 줄, 버스 부하, 기록 파일(CSV · candump · ASC), DBC 읽기 · 쓰기 · 신호 해석 | 완료 | 단위 테스트 29개 (DBC 해석은 python cantools 값과 맞춤) |
| 여러 장치 동시 연결 (U1): 채널마다 작업 스레드, 채널 목록 · 이름 · 채널별 설정, Trace 의 Ch 열, 송신 줄마다 채널 | 동작 (2026-11-29) | `cargo test -p baram-can-studio -- --ignored`: 가짜 장치 둘로 동시 연결 → LOOPBACK → 각 채널 에코가 제 채널 번호로 오는지. 화면은 실행만 확인 |
| 앱: 장치 검색 · 연결 · 버전 표시 · CAN 열기/닫기(모드·FD·BRS·비트레이트) · 필터 Set/Get · 수신 표 · 송신 목록(Send · Repeat) · 로그 · 상태 줄 · 테마 Dark/Light · 설정 저장 | 동작 | Linux + Xvfb + `tools/fake_fdcan.py` 로 연결 → 버전 → LOOPBACK 열기 → 송신 → 에코 수신까지 확인 (화면: `docs/images/screenshot.png`, 캡처 모드 `BARAM_CAN_SCREENSHOT_DEMO=1` 로 찍음) |
| 백엔드 구조 (`Device` trait, `Caps`) | 완료 | fdcan · 가상 장치(Virtual 1 · 2, 가짜 ECU · OBD 응답) 구현, slcan · socketcan 은 자리만 |
| 트레이스 · 송신 · 상태 줄 (U2 · U3 · U4) | 동작 | By time · By ID, 찾기 · ID 숨기기, 100 만 줄; 송신 표(데이터 칸이 남는 폭) · 줄 편집 칸(바이트 · 신호 값, FD 64) · 주기 송신; 채널별 버스 부하 |
| 기록 파일 · 리플레이 (U5 · U6-4) | 동작 | 저장 · 열기 · 파일로 바로 기록; 리플레이 진행바를 끌면 모든 창이 그 시각 (100 만 프레임에서 한 걸음 0.2 ms) |
| 신호 · 그래프 (U6) | 동작 | DBC · 신호 편집기 · 신호 창 · By ID 펼치기; 그래프(띠 · 한 줄 요약, TRACE 와 서로 강조, 별도 창은 자기 주기) |
| 외부 제어 `ctl` | 동작 (가짜 화면 스레드로 시험) | `baram-can-studio ctl …`, Claude Code 플러그인 · 스킬. `docs/60-external-control.md` |
| RS485 | 빼기로 함 (2026-11-29) | CAN 전용 분석기로 간다. 보드가 보내는 UART 패킷은 버린다 |
| 펌웨어 업데이트 탭 | 안 함 | `proto::boot` 에 payload 는 준비됨 |
| CI (`.github/workflows/ci.yml`) | 동작 | PR · 손으로(`gh workflow run ci`)만 돈다 (push 마다 안 돎). 2026-11-29 첫 실행 통과: Linux 검사 · macOS · Windows 빌드 |

**아직 확인하지 못한 것**
- [x] 실제 stm32g4-fdcan 보드로 동작 (2026-12-01): 연결 · 버전 · LOOPBACK 송수신 · 하드웨어 필터 · 뽑았다 꽂기(자동 다시 연결). 남은 것: 다른 CAN 노드와 NORMAL 송수신, 1 ms 반복 송신 부하
- [x] macOS 빌드 · 테스트 · clippy 통과 (2026-11-29, Apple Silicon, rustc 1.100.1). 화면 실행은 S1 에서
- [x] Windows 빌드 (2026-11-29, GitHub Actions windows-latest). 실행은 아직
- [ ] Windows 에서 실행
- [x] (2026-12-06 정리: 실제 창에 ctl 로 보드를 끝까지 다룸 — add · open · send · periodic · update) `ctl` 을 실제로 띄운 창에 붙여 끝까지 (`ctl add "Virtual 1"` → `open` → `send 7DF#02010D --reply 7E8`)
- [ ] 별도 그래프 창의 모습 · 조작 (캡처는 메인 창만 찍는다), 마우스로만 생기는 동작(가리키기 · 끌기 · 오른쪽 클릭)은 사용자 확인으로
- [x] README 화면을 신호 · 그래프가 보이게 새로 찍음 (2026-11-30): `BARAM_CAN_SCREENSHOT=docs/images/screenshot.png BARAM_CAN_SCREENSHOT_THEME=dark BARAM_CAN_SCREENSHOT_SIZE=1440x900 BARAM_CAN_SCREENSHOT_VIRTUAL=1 BARAM_CAN_SCREENSHOT_SIGNALS=1 BARAM_CAN_SCREENSHOT_VIEW=byid BARAM_CAN_SCREENSHOT_LOG=0 BARAM_CAN_SCREENSHOT_WAIT=11 cargo run --release -p baram-can-studio`
- [x] `thumbv7em-none-eabihf` 로 `proto` · `core` 빌드 (2026-11-29, macOS 로컬)

## 3. 실행

**처음 한 번:** ~~`tools/dotfiles/` 를 `.vscode` · `.github` 로 옮기기~~ — 2026-11-29 완료, 스크립트와 `tools/dotfiles/` 는 지웠다.

```bash
cargo run -p baram-can-studio            # 앱
cargo test --workspace                    # 테스트
cargo clippy --workspace --all-targets    # 경고 0 유지

# 보드 없이 시험: 앱의 장치 목록에 늘 있는 Virtual 1 · 2 를 Add → Open (모든 OS)
# 보드 프로토콜까지 시험하려면 보드 흉내 (macOS · Linux). 여러 개를 띄우면 여러 채널로
python3 tools/fake_fdcan.py               # 찍힌 경로를 복사. 예) /dev/ttys012
BARAM_CAN_PORT=/dev/ttys012,/dev/ttys013 cargo run -p baram-can-studio   # 쉼표로 여러 개
cargo test -p baram-can-studio --release -- --ignored --nocapture   # 가짜 장치 둘로 백엔드 · 고부하 시험 (python3 필요)

# 화면 캡처: 앱이 자기 화면을 PNG 로 저장하고 끝난다 (OS 화면 녹화 권한 필요 없음)
BARAM_CAN_SCREENSHOT=/tmp/s.png cargo run -p baram-can-studio
#   _THEME=dark|light  _MENU=File|Channel|View|Help (펼쳐 둘 메뉴)  _SIZE=900x560   (변수 이름 앞에 BARAM_CAN_SCREENSHOT)
```

VS Code: `Terminal > Run Task` 에 위 명령들이 있고, `F5` 는 가짜 장치 포트를 물어본 뒤 디버거로 실행한다 (CodeLLDB 확장 필요).

## 4. 다음 작업 (위에서부터)

### S1. 실제 보드로 확인
- [x] (2026-12-01 실제 보드) macOS 에서 `cargo run`, 보드 연결 → 목록에 `/dev/cu.usbmodem*` 가 `[stm32g4-fdcan]` 으로 나오는지 (`/dev/cu.usbmodemFDCAN1_D56501`)
- [x] (2026-12-01 실제 보드) Connect → 왼쪽에 boot · firm 이름과 버전이 나오는지 (baud 600 으로 고친 뒤)
- [ ] Open(NORMAL, 500K/2M 등) → 다른 CAN 노드와 송수신
- [x] (2026-12-01 실제 보드) LOOPBACK 으로 송신 → 에코 수신 (ctl send 로 STD · EXT)
- [x] (2026-12-01 실제 보드) 필터: STD 123 / MASK 7FF 적용 → LOOPBACK 으로 123 · 124 · 456 · EXT 18DAF110 을 보내 123 · 18DAF110 만 되돌아옴. 뽑았다 꽂은 뒤에도 같음 (다시 열 때 필터를 다시 보냄)
- [ ] Repeat 1 ms 로 돌려서 수신 표가 버티는지 (원본 대비 CPU 사용량)
- [x] (2026-12-01 실제 보드) 보드를 뽑으면 OFFLINE + `disconnected (reconnects when the device is back)`, 다시 꽂으면 `reconnected` 후 같은 설정(LOOPBACK 1M/5M) · 필터로 다시 OPEN
- 문제가 나오면 원본 Python 과 같은 바이트가 나가는지부터 본다 (`proto` 테스트에 원본 바이트를 추가).

### S2. 화면 재구성 → `docs/40-ui-design.md` (2026-11-29 계획)
여러 장치 동시 연결 + 시중 CAN 분석 도구식 화면. 예전 S2(수신 표 보강) 항목은 U2 · U3 · U5 에 들어갔다.
- [x] 구역 제목 강조 (`theme::section`) (2026-11-29). 처음엔 흰 반전 막대였다가 눈 피로 때문에 은은한 막대로 바꿨다
- [x] 풀다운 메뉴 (File · Device · View · Help), 패널 여백 (2026-11-29)
- [x] 테마를 Dark · Light 두 가지로 줄임 (2026-11-29)
- [x] 눈 피로 완화: 검정 → 짙은 회색, 글자 대비 12.6 → 10.4 : 1, 흰 반전 제목 막대 → 은은한 막대 + 왼쪽 강조선, 선택은 청회색, 영역은 바탕 명도로, 선은 흐리게 (2026-11-29)
- [x] 메뉴 정렬: 모든 항목 앞에 표시 칸 두 칸, 체크 · 라디오는 `√` (`theme::menu_check` · `menu_radio`). 글꼴에 수학 기호 범위 추가. 「FDCAN only」 → Channel > Device list ▶ Supported only / All serial ports (기본 Supported only, slcan · SocketCAN 검색과 무관) (2026-11-29)
- [x] 메뉴를 터미널 메뉴처럼: 열린 메뉴 이름 표시, 얇은 메뉴 막대, 촘촘한 줄 · 끝까지 닿는 구분선, 폭은 가장 긴 항목에 맞추고 좌우 여백 같게, 표시 칸(√)은 체크 · 라디오가 있는 메뉴에만 (`theme::Menu`). 상자 없는 글자(표 · 로그 · 제목)를 버튼 글자 위치(`theme::TEXT_INSET`)에 맞춤. 아래 패널 최대 높이 제한 (2026-11-29)
- [x] 개발용 화면 캡처 `BARAM_CAN_SCREENSHOT` (`crates/app/src/dev.rs`) (2026-11-29)
- [x] OS 다크/라이트 설정과 무관하게 같은 화면 (`ctx.set_theme` 고정 + 두 스타일 모두에 적용) (2026-11-29)
- [x] 패널을 줄였을 때 내용이 아래 패널 위로 넘쳐 그려지던 것: 왼쪽 패널을 스크롤 영역으로, 패널 최소 크기 (2026-11-29)
- [x] U1. 여러 장치 구조 + 채널 목록 패널 + Ch 열 (2026-11-29)
- [x] 상태 색(ok 초록 · info 청록 · warn 노랑 · error 빨강), 채널 ●/○ 표시, 상태 줄 `│` 구분 · 단축키 안내, 로그 색, 흐린 대문자 항목 이름, 버튼 누름 반전, 단축키 F5 scan · Cmd/Ctrl+Enter send (2026-11-29)
- [x] U2. 수신 표: Chronological/By ID, Δt · Count · Cycle, 바뀐 바이트 강조(1 초), Pause(Space), Find · ID 목록으로 숨기기, 보드 timestamp 열(기본 숨김), Trace 메뉴 (2026-11-29). 시각은 아직 PC 가 받은 시각 (펌웨어 A1 전)
- [x] 성능 (2026-11-29): 수신 스레드가 기록에 바로 넣기(시각은 읽은 순간), 화면은 보이는 줄만, 필터는 새 줄만 검사, 문자열 안 만드는 Find, 기록 기본 100 만 줄(Trace > Max rows). 가짜 장치 고속 모드 `FAKE_FDCAN_RATE` 와 `two_channels_flood` 시험. 측정은 `20-architecture.md` 2절
- [x] 언어 선택 (2026-11-29): 보기 > 언어 > English / 한국어. 문구는 `i18n.rs` (빠진 번역은 컴파일 오류). CAN 용어 · 상태 글자 · 로그는 영문. 캡처 `BARAM_CAN_SCREENSHOT_LANG=ko`
- 다른 도구 조사: `45-reference-tools.md` 5절의 R · T · S · L · D · H 항목을 각 단계에서 함께 본다 (높음: R1 오류 줄, R2 놓침 줄, R3 채널 · Rx/Tx 거르기, T1 · T2, S1 · S2, L1 · L2 · L3, H2)
- [x] 대화상자 틀 `theme::dialog` (2026-11-29): 위 테두리에 박힌 제목, 아래 가운데 닫기 단추, Enter · Esc · 바깥 클릭으로 닫기, 뒤 화면 어둡게. About 창부터 적용. 보기 이름 Chronological → By time
- [x] U3. 송신 표 (2026-11-29): 줄별 주기(ms) · 켬 · 보낸 수 · ▶ 한 번 보내기, Stop all. 주기 송신은 채널 작업 스레드의 타이머(실행 중 데이터 · 주기 바꾸기), TX 는 실제로 보낸 순간 기록. Trace 줄 오른쪽 클릭 → 송신 목록에 추가. 목록 저장/불러오기 CSV (원본 can_send.csv 7 열 + Ch, Cycle, 원본 파일도 읽음). 시험 `periodic_send`: 10 ms × 1 s → 101 개, TX 기록 · 에코 같음. 남은 것: 보낼 때마다 값 증가(45 문서 T3), 보드 주기 송신(펌웨어 B1)
- [x] U4. 상태 줄 (2026-11-29): 채널별 버스 부하 % · 초당 프레임 수 (최근 1 초, 70 % 넘으면 노랑, 툴팁에 최대값 · 계산 방식). 부하는 core `busload`: 스터핑 포함 실제 비트 수(Classic 은 CRC-15 까지 계산, FD 는 BRS 구간을 데이터 속도로) ÷ 채널 비트레이트. 시험: CRC-15 검증값, 손 계산 프레임, `bus_load_from_flood`(2000 fps · 1 Mbit/s → 24.7 %)
- [x] 가상 장치 (2026-11-29): 장치 목록의 `Virtual 1` · `Virtual 2` — 앱 안의 가상 버스 · 가짜 ECU(주기 프레임, OBD 7DF→7E8 응답), NORMAL · LOOPBACK · MONITOR · 하드웨어 필터를 펌웨어와 같은 규칙으로. 장치 없이 모든 OS 에서 시험. 시험 `virtual_bus` (python 필요 없음, CI 에서도 돈다). 캡처 `BARAM_CAN_SCREENSHOT_VIRTUAL=1`
- [x] (2026-12-06 정리: 버스 상태 · TEC/REC · 놓친 수 모두 됨 (펌웨어 판 2)) U4 남은 것: 버스 상태(active · warning · passive · bus-off) · TEC/REC · 놓친 수 — 펌웨어 A2 · A3 후
- [ ] 채널 설정 다듬기 (2026-12-01 검토: 다른 도구는 하드웨어 필터 · 속도를 "연결 설정" 으로 다루고 버스 상태를 채널마다 늘 보인다)
  - [x] (2026-12-01) 하드웨어 필터: 버스를 열 때 저장된 필터를 자동으로 보낸다 (`Job::CanOpen(opt, Some(filter))`, 펌웨어는 열려 있을 때만 필터를 받고 보드를 다시 꽂으면 잊는다). 늘 고칠 수 있고(닫혀 있으면 "열 때 보낸다", 열려 있으면 "적용"), 보드에서 다시 읽은 필터와 다르면 "아직 적용 안 됨". 다른 ID 종류는 모두 받기로 되돌려 늘 필터 하나 (`apply_filter`). 칸 앞 `0x` · 폭은 ID 자리수, Ext 는 ID 칸 옆, 한 줄 요약(`settings::filter_summary`: "Only STD 0x100–0x1FF · EXT IDs: all pass" 등, 시험 있음), "모두 받기" 단추. Set/Get 은 뺌
- [x] (2026-12-01) 자동 다시 연결: 뽑혀서 끊긴 채널은 1 초마다 조용히 다시 붙어 본다 (`Job::Reconnect`, 실패해도 로그 없음, 작업 스레드). 다시 붙으면 로그 "reconnected", 끊기기 전에 버스가 열려 있었으면 같은 설정 · 필터로 다시 연다. 사용자가 Disconnect 한 채널은 다시 붙지 않는다. ⋯ > Reconnect 는 그대로. 실제 보드로 확인함
  - [x] (2026-12-05) 버스 상태 화면을 앱 쪽 먼저: 버스 상태 이벤트 + `Caps`, 채널 줄 · 상태 줄에 `OPEN · PASSIVE`(Warn) · `BUS-OFF`(Err), 가리키면 TEC · REC · 마지막 오류 종류, Bus-off 면 채널 메뉴에 다시 열기, 바뀔 때 로그. 가상 장치가 상태를 흉내 내서 화면 확인 → 펌웨어 A3(`CAN_ERR_INFO` 0x0113) 되면 연결
    - 된 것: `Event::BusStatus` + `Caps::bus_state`, 가상 장치가 TEC · REC 를 ISO 규칙으로 센다 (`ctl fault CH noack|noise|off`), 캡처 `_BUS`. 남은 것: fdcan 백엔드 연결(A3)
  - [x] (2026-12-06 정리: 실제 값 줄(B2)로 샘플 포인트를 보이고, 문구 대신 흐린 칸을 가리키면 설명) 속도 옆에 샘플 포인트(펌웨어 표 값)를 흐리게. 열린 채로 설정을 바꾸면 알아서 닫았다 다시 열기 (지금은 "Close the bus to change these")
- [x] (2026-12-06) SW 기록 필터: core `capfilter` (candump 표기 `123` · `100-1FF` · `7E0:7F0` · `~7DF` 버림 · `CAN1:` 그 채널만, 3 자리 이하 표준 · 이상 확장, 받을 것이 있으면 그중 하나에 맞아야 · 버릴 것이 이김, no_std, 시험). 기록기가 버스 부하 다음 · 파일 · 표 · ID 통계 앞에서 거르고 채널마다 버린 수 (표시 줄은 통과). Trace 메뉴 `기록 필터...` 창 (규칙 · 켜기 · 해석 결과 · 버린 수 · 표기 안내), 상태 줄 `FILTER n` (가리키면 규칙 · 채널마다, 누르면 창), 설정에 저장 (채널은 이름으로). ctl `filter [규칙 | on | off]`, status `filter`. 캡처 `_CAPTURE=규칙`. 실제 보드(ctl, LOOPBACK): `100-1FF, 7E0:7F0, ~7DF` → 200 · 7DF 버림 8, `~123` → TX · RX 123 버림 8, off → 모두, 부하(fr/s)는 세 경우 같음 (거르기 전). `ctl filter` 조회가 버린 수를 지우던 것 고침
  - [x] (2026-12-06) 기록 필터 창을 표로: 한 줄 = 규칙 하나 (켬 체크 · 채널 모두/CANn · 남김/버림 · ID 칸, 틀린 ID 칸은 빨갛고 빼고 건다), + 줄 · 본 ID 에서 더하기 (트레이스에 나온 ID, DBC 이름), 트레이스 · By ID 줄 오른쪽 클릭 "이 ID 빼기 / 이 ID 만 남기기". 저장은 줄 목록 (core `capfilter::Row`, 켠 줄만 글로 이어 엔진에), ctl 글 규칙은 줄로 바꿔 넣는다. TRACE 제목줄 오른쪽에 "기록 필터 켜짐 · 버림 n" (주의 색, 누르면 창). 창은 열 때마다 가운데 위쪽, Trace 메뉴에서는 Pause · Clear 아래
- [ ] (예전 계획) SW 기록 필터 (2026-12-01 검토): 받을 때 기록에 넣기 전에 버린다. 화면 필터(찾기 · ID 목록, 기록은 다 하고 보기만 거름)와 별개.
  하드웨어 필터는 하나뿐이고 slcan · SocketCAN 에는 없으니, 소프트웨어로 규칙 여럿 · 모든 장치에서. 링 버퍼 · 파일 기록도 아낀다
  - [ ] 규칙 목록은 전체에 하나 (BUSMASTER · SavvyCAN · CANalyzer 처럼 채널은 규칙의 조건). Trace 메뉴 "Capture filter..." 대화상자에서 한곳에
  - [ ] 표기는 candump 를 따른다: `100-1FF` 범위 · `7E0:7F0` ID:마스크 · `~100` 버림, 쉼표로 여럿, 앞에 `CAN1:` 을 붙이면 그 채널만 (없으면 모든 채널). 3 자리 이하는 표준, 더 길면 확장 (ctl 송신 표기와 같다). 파서는 core(no_std) + 시험
  - [ ] 버린 것이 보이게: 채널 줄 · 상태 줄에 `FILTER`, 버린 수 (가리키면). 버스 부하 % 는 거르기 전 기준
  - [ ] 저장은 채널 이름으로 (다시 붙여도 이름이 같으면 그대로)
  - [ ] 나중: 신호 값 조건(`rpm > 3000`)은 필터가 아니라 트리거(조건이 되면 기록 시작 · 멈춤)로 따로
  - [ ] 펌웨어 후 (`50-firmware.md`): 앱 쪽은 펌웨어가 되면 한다
    - [x] (2026-12-06) B2 비트 타이밍 (규격 8.5, 기능 비트 10): 장치는 클럭 · 범위(리눅스 can_bittiming_const 와 같은 항목)를 알리고 날값을 받으며 되읽어 준다, 계산은 core `bittiming` (다른 컨트롤러 범위로도 시험). BUS 칸: 속도 목록에 장치 표 + 추가 속도(10K · 20K · 50K · 83.333K · 800K, data 8M) + 직접 입력, 샘플 포인트(자동 · 60 ~ 90 %), 아래에 쓸 값 · 장치에서 되읽은 값 한 줄 (가리키면 tq · prescaler · SJW · TDC). ctl `open --nominal 800K@80`, status `timing`. FW V261206R3 (`studio-b2`, 푸시 · 릴리스 안 함): CAN_TIMING_SET · GET · CONST, 열기 옵션 bit3, data 기본 샘플 포인트 60 % → 75 % (4M 70 %, 5M 68.75 %), nominal SJW 8 → 2 (seg2 이하). 보드 흉내 · 시험 `bit_timing`
      - [x] (2026-12-06) 실제 보드 V261206R3 (ctl 로): 표(1M/5M · 500K/2M) · 직접(800K@80/2M@80 · 83.333K/1M · 1M/8M · 250K@75/4M@70) 모두 되읽은 값 = 계산 값. LOOPBACK `send --count` 로 연달아 보내 간격 = 비트 수 ÷ 속도: classic 0x55 8 B 는 250K ~ 1M · 83.333K 모두 114 비트, FD 64 B 는 data 1M ~ 8M 이 nominal 32 비트 + data 550 비트로 ±1 µs. 못 만드는 값(data 15M)은 앱이 거절. 찾아서 고친 것: FDCAN 클럭을 처음 열 때에야 골라 DEV_INFO · CONST 가 8 MHz 를 알림 → canInit 에서, TDC 자동을 data 2M 이상으로. 화면: 실제 값 줄을 BUS 표 안으로 (한국어도 같은 세로줄), "버스를 닫으라" 문구는 흐린 칸을 가리키면
    - [x] (2026-12-06) 펌웨어 릴리스 **V261206R3** (Latest): `studio-b2` 를 PR #26 으로 관리자 병합, main 에서 빌드 · .hex 는 objcopy, 노트에 바뀐 기본값(data 샘플 포인트 75 % · nominal SJW 2), 같은 날 V261206R2 릴리스 · 태그는 지움
    - [x] (2026-12-06) B7 → 트레이스에 오류 줄 (시각 + 종류: stuff · form · ack · bit · CRC, 다른 도구처럼 Err 색 줄). 보기 · 숨기기, 거르기 (`45-reference-tools.md` R1)
    - [x] (2026-12-06) A4 → 송신 확인 (규격 8.4, 기능 비트 9): FW V261206R2 (`studio-a4`, 푸시 · 릴리스 안 함) 가 TX 이벤트로 실제로 나간 프레임만 SOF 시각 TX 레코드로 (PC 가 보낸 것 포함, 슬롯은 flags bit6 + id bit 29..31 에 번호). 데이터는 넣을 때 둔 사본 4 개에서(MessageMarker). 못 나간 것(취소 · one-shot 실패 · bus-off · FIFO 참)은 tx_drop, 이전에는 PASSIVE 주기 송신 실패를 두 번 셌다. 앱: `Caps::tx_confirm` 이면 보낸 순간을 기록하지 않고 TX 레코드로만, 슬롯 개수는 슬롯 번호로(예전 펌웨어는 ID 로), 묶음 안을 시각 순으로, tx_drop 이 늘면 로그(10 초에 한 번). 보드 흉내 · 시험 `tx_confirm`, proto 바이트 시험
      - [x] (2026-12-06) 실제 보드 V261206R2 (ctl 로 끝까지: `update` 4.9 s → `open --mode normal` → `periodic … --ms 10` → `stop` → `open --mode loopback` → `periodic` → `close`): NORMAL 혼자 TX 줄 0 · tx_drop 로그 · 끄면 오류 멈춤, LOOPBACK 10 ms TX 500 · RX 500, RX − TX 0 µs (예전 6 ~ 7 µs), 간격 9.979 ~ 10.007 ms · 표준편차 1.3 µs
      - [x] (2026-12-06) 펌웨어 릴리스 **V261206R2** (Latest): `studio-a4` 를 PR #25 로 관리자 병합, main 에서 빌드 · .hex 는 objcopy, 같은 날 V261206R1 릴리스 · 태그는 지움 (오늘 것은 최신만)
      - [ ] 못 나간 프레임을 TX 줄로도 보일지 (지금은 로그 · 개수만, 대개 ACK 없이 재시도하다 취소된 것)
    - [x] (2026-12-06 정리: 채널 설정 OPTIONS 의 자동 재전송 · bus-off 자동 복구 (판 2 펌웨어)) B5 · B6 → 채널 설정에 Bus-off 복구(자동 / 수동, 수동이면 다시 열기) · 자동 재전송 켜기/끄기 (지금 펌웨어는 one-shot 고정)
- [x] U5. 기록 저장/불러오기 (2026-11-29): 파일 > 트레이스 저장 · 기록 파일 열기 · 파일로 기록. 형식 CSV · candump 로그(.log) · Vector ASC(.asc), 확장자로 고르고 열 때는 내용으로도 알아봄. 형식 코드는 core `logfile` (쓰기 · 읽기, 왕복 시험). 파일로 기록은 링 버퍼와 별개로 받는 대로 씀(일시정지와 무관, 1 초마다 내림, 상태 줄 REC n). 열면 라이브는 일시정지. 남은 것: PEAK TRC 읽기, 파일 나누기(45 문서 L6), 큰 파일을 작업 스레드에서 읽기
- [x] U6-1 신호 해석 (2026-11-29): core `signal` · `dbc` (Intel · Motorola 비트 번호, 부호, 배율 · 오프셋, 멀티플렉스, 값 이름표, DBC 읽기 · 쓰기). python cantools 와 18 개 값 대조 시험. 신호 메뉴: DBC 불러오기 · 예제(가상 ECU) · DBC 로 저장 · 신호 편집기(메시지 · 신호 표, 비트 배치도, 최근 프레임 해석) · 신호 창 · 신호 값 CSV. By ID 줄을 누르면 신호를 펼침, By time 줄에 마우스를 올리면 해석, 메시지 이름 열. 가상 ECU 에 MOTOR(0x210: 속도 · 위치 · 전류 · 상태 · 온도), 예제 `examples/virtual-ecu.dbc`. 캡처 `_SIGNALS=1`, `_MENU=Editor`
- [x] U6-2 그래프 (2026-11-29): 신호 창 · By ID 신호 줄을 누르면 그래프에 올림. 신호마다 띠(자기 Y 범위), 시간 축 공유, 구간 1 · 5 · 10 · 30 · 60 s · 전부. baram-term 과 같은 1-2-5 눈금 · 픽셀 열마다 최소/최대 · Y 자동 범위(좁히기는 1 초 유지 후). 마우스 세로 커서와 그 시각의 값, 일시정지 중 휠 확대 · 끌어 이동 · 따라가기, 띠 오른쪽 클릭 → 빼기. 고른 신호는 설정에 저장 (채널 이름 · ID · 신호 이름). 배치: 트레이스 → 그래프 → 송신
- [x] 패널 크기 끝까지 조절 점검 (2026-11-29): 트레이스 자리를 먼저 두는 크기 예산, 좌우 패널 최대 폭, 최소 크기는 내용 크기로, 그래프 한 줄 요약 모드, 신호 창 · 송신 표 가로 스크롤, 좁으면 상태 줄 단축키 안내 숨김, 스크롤바 늘 보이기, 그래프는 신호를 올릴 때 켜짐. 캡처 `_PANELS=min|max` 로 800×500 · 1280×800 확인
- [x] U6-4 리플레이 (2026-11-29): File > Open log 가 리플레이로 열린다. 아래 막대에 재생 · 속도(×0.1~×10) · 반복 · 진행바. 진행바를 누르거나 끌면 그 시각으로(영상 편집기 스크럽) — 트레이스 · By ID · 신호 창 · 그래프가 모두 그 시각의 모습. ←/→ 한 프레임, Shift+←/→ 1 초, Home/End. 뒤로 갈 때는 기록 끝을 잘라 내고(`MsgLog::rewind`) ID 통계는 16 384 프레임마다의 체크포인트에서 다시 센다 → 100 만 프레임에서 열기 40 ms, 끄는 한 걸음 최대 0.2 ms (`replay::scrub_speed`). 진행바 밑그림은 시간대별 프레임 수
  - [ ] 나중: 구간 고르기(A–B 반복), 리플레이하며 채널로 실제 송신(장치 재현 시험)
  - [x] (2026-12-01) 진행바를 휠로 확대 · 축소 (긴 파일에서 짧은 구간을 세밀하게 끌 수 있게, 확대한 구간은 진행바 위에 표시). 휠 = 마우스 자리 그대로 확대 · 축소, 가로 휠 · Shift+휠 = 옮기기, 끝까지 줄이면 전체. 밑그림은 보이는 구간을 픽셀 열마다 이진 탐색으로 센다. 위쪽 띠는 스크롤 막대처럼 파란 구간을 잡고 끌어 옮긴다 (잡히는 곳은 파란 구간뿐, 나머지는 진행바처럼 누르면 그 시각으로), 띠에 커서 자리(노란 선). 재생 · 화살표로 커서가 움직여 밖으로 나가면 구간이 따라가고(구간만 옮긴 때는 되돌리지 않음), 진행바 밖으로 끌면 그쪽으로 민다. 캡처 `_ZOOM=시작:끝`)
  - [x] (2026-12-01) 진행바에서 마우스를 옮길 때 커서 자리의 시각을 늘 보이는 곳에: 진행바 안 마우스 선 옆에 작은 글자로 바로 (오른쪽 끝이면 왼쪽에). 2 초보다 좁게 확대하면 µs 까지. 풍선 글에는 확대 구간과 사용법만. 캡처 `_POINTER=x,y` (마우스를 둔 자리)
- [x] (2026-12-01) 트레이스 줄 수: TRACE 도구 줄 오른쪽 끝에 흐린 글자로 지금 남은 줄 수 (`12,345 줄`), 찾기 · ID 숨기기로 거르면 `걸린 줄 / 전체` (`120 / 12,345`), Max rows 에 닿으면 강조색 (오래된 줄이 버려지는 중). 상태 줄의 RX · TX 는 누적이라 트레이스에 남은 줄 수와 다르다
- [x] 글자 크기 점검 (2026-11-29): 표 열 폭 · 패널 크기를 글자 크기 배율로(`theme::zoom`), 창이 모자라면 패널 최소를 같은 비율로 줄이고 패널 내용은 스크롤 영역에 넣어 넘쳐 그려지지 않게. 트레이스 · By ID 표 가로 스크롤(데이터 열은 본 프레임 중 가장 긴 길이만큼), 스크롤바 손잡이 늘 보이기, 글자가 바뀌는 버튼(Pause/Resume) 폭 고정. 캡처 `_FONT=12..20` 로 800×500 · 1200×760 확인. 캡처 모드는 저장된 화면 상태를 읽지도 쓰지도 않는다
- [x] U6-3 송신 편집 (2026-11-29): 목록 줄은 요약 그대로, 줄 번호(#)를 누르면 송신 패널 오른쪽에 편집 칸. 바이트 칸은 8 개씩 줄로(FD 64 바이트면 8 줄), 칸을 누르고 16진 두 자리를 치면 다음 칸으로. DBC 에 그 ID 가 있으면 신호마다 물리값(값 이름표가 있으면 고르기)을 고치고 바이트에 바로 써 넣는다(`Signal::write`, 멀티플렉서는 지금 mux 값의 신호만). DLC 는 데이터를 고치면 따라가고(FD 는 들어가는 가장 작은 길이로), DLC 를 고르면 데이터가 그 길이로(`TxLine::fit_dlc` · `fit_data`). 캡처 `_TX=n`
- [x] 채널 목록 정리 (2026-11-29): 줄마다 `● 이름 상태 포트 … [Open/Close] [⋯]`. 연결 끊기 · LED · 지우기는 ⋯ 메뉴(줄 오른쪽 클릭도 같음), LED 는 장치가 지원할 때만(`Caps::led`). 목록 아래 버튼 줄과 Bus 칸의 Open 버튼 · 상태 글자는 없앴다. Channel 메뉴에도 버스 열기 · 닫기
- [x] 스크롤바 다시 (2026-11-29): solid 는 손잡이를 입력칸 바탕색(= 막대 바탕색)으로 칠해서 눌러야 보였다. 폭 고정 floating + 글자색 손잡이로. 패널 최대 = 자기 최소 + 남는 자리 몫(합이 예산을 넘지 않게), 트레이스 최소 높이 220. 채널 ⋯ 메뉴도 메뉴 막대와 같은 여백
- [x] 송신 표 다듬기 (2026-11-29): 표를 TableBuilder 로 바꿔 데이터 열이 남는 폭을 채운다(편집 칸을 줄이면 같이 늘어남, 좁으면 가로 스크롤). 바이트 칸 위 열 번호 +0~+7, 편집 칸 머리에 지금 고치는 · 마우스를 올린 바이트 번호, 목록 데이터 글자 칸의 커서가 있는 바이트 번호를 도구 줄 · 편집 칸 머리에 보이고 그 바이트 칸 테두리를 강조. 반대로 바이트 칸에서 고치는(가리키는) 바이트는 목록 데이터 글자 칸에서 두 글자를 강조색 테두리로 — egui 한 줄 입력칸은 포커스가 없으면 늘 맨 앞부터 보이고 밖에서 스크롤할 수 없어서, 가리키는 동안은 같은 모양의 읽기 전용 그림을 그 바이트가 보이게 밀어 그린다(누르면 입력칸). 데이터 열 머리에 8 바이트마다 바이트 번호 눈금(십진수 8 16 24 …, 실제 글자 위치를 재서 맞춤 — 글자 칸이 밀리거나 빈칸 없이 쳐도). 바이트 칸 줄 번호도 십진수 서로 바뀔 때만 스크롤해서 손으로 스크롤할 수 있다
- [x] 그래프 별도 창 (2026-11-30): GRAPH 제목 막대 오른쪽 끝 아이콘(겹친 창 / 붙이기)으로 OS 창 하나로 떼고 되돌린다 — 창을 닫아도 붙는다 (설정 `graph_detached`). 떼면 메인 화면의 그래프 자리를 트레이스가 쓴다. 별도 주기로 그린다(`show_viewport_deferred`): 그래프 상태를 `graph_view::SharedGraph`(Arc<Mutex>)로 옮기고, 메인 화면은 매 화면 고른 신호 · 신호 정의 · 구간 · 일시정지 · 커서 · 강조를 넘기고 그래프가 한 일(`GraphOut`: 빼기 · 제목 줄 누르기 · 떼기/붙이기 · 구간 · 모두 빼기)을 가져간다. 그래프 창은 받는 중이면 30 번/초로 스스로 다시 그린다. (처음엔 immediate 창이라 메인 창이 그래프 창의 화면 동기까지 기다려 갱신이 절반으로 줄었다: 캡처 같은 시간 121 → 61 장, deferred 로 218 장 · 0.76 ms) 캡처 `_GRAPHWIN=1`
  - By time 가리키기 강조는 표가 흘러가는 중(자동 스크롤로 받는 중 · 리플레이 재생 중)에는 쉰다 — 마우스 아래 줄이 바뀌어 그래프 강조가 깜빡였다
- [x] 신호 편집기 (2026-11-30): Signals 메뉴의 "Signal editor..." 는 여는 동작(체크 항목이 아니다). 창 오른쪽 위 테두리에 제목 표시와 같은 모양의 × 칸으로 닫기 (`theme::window`, Esc 도)
  - 송신 창은 떼지 않는다 (2026-11-30 결정): 입력 창이라 떼어도 메인 화면 옆에서 같이 쓰고, 숨기기(View > Transmit panel) · 제목만까지 줄이기로 충분하다. 떼려면 메인 화면 속도를 지키려고 송신 경로를 공유 구조로 옮겨야 해서 비용 · 위험에 비해 얻는 것이 적다. 실제로 필요해지면 그때 deferred 창으로
  - [x] (2026-12-06 정리: DEV_INFO 기능 비트 LED 로) LED 지원을 펌웨어가 알려 주게 (지금은 stm32g4-fdcan 이면 켜 둠): `50-firmware.md`
- [x] (2026-12-01) 패널 켜고 끄기를 보기(View) 메뉴 한곳에 (ID 목록 · 신호 창 · 그래프 · 송신 창 · 로그 창, 전에는 트레이스 · 신호 메뉴에 나뉘어 있었음). 각 패널 제목 오른쪽 끝 × 로 바로 숨긴다 (`theme::section_closable`, 그래프는 떼기 아이콘 옆에 × — `section_with_icons`)
- [x] (2026-12-01) 메뉴: 체크 · 라디오 항목은 눌러도 메뉴가 닫히지 않는다 (보기 메뉴에서 패널 여럿을 이어서 켜고 끔). 동작 항목은 누르면 닫힘. `theme::menu_top` 이 바깥 클릭에만 닫히게 두고 안에서 누른 것을 가려 직접 닫는다
- [x] (2026-12-01) 로그 시각을 PC 시각(HH:MM:SS.mmm, `chrono::Local`)으로. 전에는 앱 시작부터의 시간이었다. 트레이스 Time 은 그대로 기록 시작부터
- [x] (2026-12-01) DEVICE 줄: 장치 고르는 칸 옆에 붙인 수 / 찾은 수 (예: 1/3). 더 붙일 수 있으면 Info 색, 아니면 흐리게, 가리키면 찾은 수 · 붙인 수
- [x] (2026-12-01) 장치 목록: 줄마다 오른쪽 끝에 Add(아직 채널이 아니면) · Remove(붙였으면). 단추를 눌러도 목록은 열려 있어 여럿을 이어서 붙인다. 줄을 누르면 고르고 닫힘 (붙인 장치면 채널 목록에서도 그 채널을 고름). 가리킴 · 고름 바탕은 단추까지 줄 전체. DEVICE 줄의 Add 단추는 뺌(채널 메뉴의 "고른 장치 추가" 는 남김). 이름에 "(added)" 를 붙이지 않고 단추 왼쪽 같은 열에 그 채널 이름만 `CAN1` (버스 상태는 채널 목록 · 상태 줄에, 열 폭은 가장 긴 채널 이름), Remove 는 가리키면 빨간 글자(`theme::remove_button`), 칸 폭은 가장 긴 이름 + 단추로 (붙이고 떼도 그대로, 창이 좁으면 … 로 줄임). 캡처 `_MENU=Device`
- [x] (2026-12-01) 트레이스: 줄을 가리키는 동안 도구 줄 오른쪽 줄 수 자리에 그 줄의 번호 (`#204 / 210 rows`, 보이는 목록 안 1 부터, 거르면 분모는 보이는 줄 수, By ID 는 `#3 / 6 IDs`). Trace 메뉴 "Seq column": 기록 순번 열 (기본 꺼짐, ctl mark 와 같은 번호). 순번은 1 부터라 거르지 않고 버려진 줄이 없으면 순번 = 줄 번호 (Clear · Max rows 를 넘어 버려진 뒤 · 거를 때는 다르다: 순번은 ctl `--since` 를 위해 늘 커지기만 한다). 캡처 `_VIEW=trace+seq`
- [x] (2026-12-02) 앱 아이콘: baram-term 과 같은 틀(둥근 창 · 위 막대 · 점 셋 · 테두리)에 CAN 차동 파형 도트 그림 (CAN_H 초록 위 · CAN_L 파랑 아래). 그림 파일 없이 코드로 그린다 (`crates/app/src/icon.rs`, 4 × 4 표본으로 가장자리 부드럽게). 창 · Dock 아이콘으로 붙임. `baram-can-studio icon DIR` 이 배포용 PNG(1024) · `.icns` · `.ico` 를 쓴다 (PNG 를 담는 형식이라 다른 도구 필요 없음)
- [ ] U6 나중: 단축키 더
- [ ] (낮음) 그래프 띠 접기 · 펴기 (2026-12-01 검토): 신호가 4 ~ 5 개 이상이라 띠가 얇을 때 잠깐 치워 두기 (빼면 다시 올리기 번거롭다). 접힌 띠는 제목 줄(이름 · 지금 값)만 남고, 남은 높이는 펼친 띠끼리 나눈다
  - 아이콘은 필요할 때만: 펼친 띠는 제목 줄을 가리킬 때만 오른쪽 끝 ▾, 접힌 띠는 ▸ 를 늘 (평소 화면은 지금과 같게). 최대/최소화(− □)는 창 동작(떼기 · 붙이기)과 헷갈려서 쓰지 않는다
  - 오른쪽 클릭 메뉴에 "이것만 보기"(나머지 접기) · "모두 펴기". 접힘 상태는 그래프 항목과 같이 저장. 한 줄 요약(칩) 모드에서는 아이콘 없음. 별도 창 그래프도 같은 코드
- [x] 외부 제어 `ctl` (2026-11-30): baram-term 과 같은 방식 — 창마다 로컬 소켓(유닉스 0600 / Windows 127.0.0.1+토큰), JSON 한 줄 요청 · 응답. 같은 실행 파일의 `baram-can-studio ctl` 하위 명령(cansend 표기 송신, `--reply` 로 응답 기다리기, read · wait · ids · signals · devices · add · open · dbc · save · record · replay). 요청 처리는 화면 스레드, 기다리기만 연결 스레드. View > External control, 상태 줄 `CTL`. Claude Code 플러그인(`.claude-plugin`, `skills/baram-can-studio`, `bin/baram-can-ctl`). `docs/60-external-control.md`
  - [x] (2026-12-06 정리: 실제 창에서 ctl 로 보드 시험을 끝까지) 실제 창으로 끝까지 시험 (지금은 소켓 왕복 · 기다리기를 가짜 화면 스레드로 시험: `ctl::tests`). 실행 중 창에 `ctl add "Virtual 1"` → `open` → `send 7DF#02010D --reply 7E8`
  - [ ] Windows 에서 TCP + 토큰 경로 시험
  - [ ] 그래프 신호 올리기 · 빼기 (`ctl graph add CH ID 신호` · `remove` · `clear` · `list`), 구간 바꾸기도. AI 가 "speed 와 position 을 그래프로 보여 줘" 같은 일을 할 수 있게
- [x] 화면 다듬기 (2026-11-30): 아래 패널(로그 · 송신 · 그래프)은 끝까지 줄이면 제목만, 아래 패널을 키우면 트레이스가 먼저 제목까지, 그다음 위 패널이 제목까지 밀린다(그리는 순서대로: 최대 = 자리 - 이미 그린 패널 높이 - 아직 안 그린 패널의 제목 높이). 밀린 패널은 사용자가 끌어 정한 높이(`panel_want`)를 기억했다가 자리가 생기면 되돌아온다 — 끄는 패널은 누른 자리가 그 패널 위쪽 경계 근처인지로 안다. 창 높이가 바뀌면 그 높이도 같은 비율로. 반대로 위 패널을 아래로 내려 제목만 남은 뒤에도 더 내리면 그 아래 패널(송신, 그다음 로그)을 밀어 줄이고, 끌기가 끝나면 줄어든 높이를 기억한다 (같은 끌기 안에서 다시 올리면 돌아온다). 창 높이가 바뀌면 같은 비율로. View > Transmit panel 로 송신 창 숨기기. DBC 를 불러오면 신호 창이 켜진다. 그래프에 올린 신호는 By ID · 신호 창에서 그 띠 색 ●. 그래프의 띠 제목 줄 · 한 줄 요약 칸에 마우스를 올리면 그 줄(칸) 전체가 선택색(메뉴가 열린 동안도), 오른쪽 클릭 메뉴로 빼기. 누르면 TRACE 에서 그 신호를 찾아 강조 — By ID 는 메시지를 펼쳐 메시지 · 신호 줄을 선택 표시하고 그 줄로 스크롤, By time 은 그 메시지 줄들, 신호 창은 그 신호 줄. 다시 누르면 해제. 띠는 제목 줄과 그림 사이를 띄우고 세로 눈금 숫자는 그림 영역 안으로. TRACE(By time · By ID 의 메시지 · 신호 줄) · 신호 창에서 마우스로 가리키면 그래프의 그 신호(메시지면 그 메시지의 모든 신호) 띠 제목 줄 전체를 선택색으로, 선을 굵게 (한 줄 요약은 같은 여백의 칸 전체). 캡처 `_HOVER=CAN1:210[:신호]`. 트레이스 표 칸 글자를 고를 수 없게(가리킨 줄 강조가 꺼지던 것)
- 펌웨어도 같이 고친다: `50-firmware.md` (A 꼭 필요 · B 있으면 좋음 · C 나중). 원본 펌웨어와의 호환을 지킨다
- [x] (2026-12-05) 장치 프로토콜 규격 `15-device-protocol.md` (판 2 초안): 패킷 · 필수(DEV_INFO · CAN_OPEN/CLOSE · CAN 프레임) · 선택(기능 비트) · 버스 상태 0x0113 · 펌웨어 업데이트 · 바이트 예시 · 적합성 확인 목록. 다른 보드도 이것만 보고 만들 수 있게
- [x] (2026-12-05) 펌웨어 문제 고치기 F1 ~ F9 · F11 (`50-firmware.md` 0.1): 펌웨어 저장소 `studio-v2` 브랜치 (푸시 안 함), FW V251205R1, 빌드 통과
- [x] (2026-12-05) 판 2 첫 단계: 펌웨어 `DEV_INFO`(0x0120) · 버스 상태(0x0113 요청 + EVENT) · `CAN_OPEN` 옵션 바이트. `proto::dev` (바이트 예시 시험), fdcan 백엔드가 DEV_INFO 로 `Caps` 를 켜고(판 1 은 그대로) EVENT 를 `Event::BusStatus` 로. 장치 칸에 모델(가리키면 프로토콜 판 · UID)
- [x] (2026-12-05) 오류 카운터 보이기: 상태 줄은 TEC/REC 가 0 이 아닐 때만 `128/0` (상태 색, 가리키면 설명), BUS 칸은 열려 있는 동안 흐린 구분선 아래 "상태" 줄 (상태 · TEC · REC / 마지막 오류 / bus-off · 오류 수)
- [x] (2026-12-05) 상태 줄이 채널이 많아도 넘치지 않게: 자리를 실제 글자 폭으로 재서, 모자라면 부하 · 초당을 빼고(이름을 가리키면), 그래도 모자라면 들어가는 데까지 + `+N` (가장 나쁜 상태 색, 가리키면 나머지 목록). 캡처 `_CHANNELS=n`
- [x] (2026-12-05) BUS 칸 옵션: 자동 재전송(기본 켬, 끄면 one-shot) · Bus-off 자동 복구(기본 켬). `Caps::open_flags` 장치만. 가상 장치도 따른다 (시험)
- [x] (2026-12-05) 실제 보드: 혼자 NORMAL 주기 송신 → TEC 104 WARNING → 128 PASSIVE (ack) 를 화면 · 로그로 확인. 이때 자동 재전송이면 송신 FIFO 가 안 비어 펌웨어가 프레임마다 10 ms 기다리며 USB 를 못 읽고, PC 쓰기(20 ms)가 시간 초과로 주기 송신이 멈췄다 → FW V251205R2: PASSIVE · BUS-OFF 면 기다리지 않고 버림, 앱: 쓰기 대기 500 ms (읽기와 따로), 시간 초과 문구
- [x] (2026-12-05) V251205R2 실제 보드: NORMAL 혼자 ctl 송신 60 개 실패 0, TEC 128 PASSIVE 에서 멈춤, 그 상태에서도 명령(close · open) 응답. 다시 열어도 PASSIVE(TEC 128) 가 남는 것을 찾음 → FW V251205R3: 열 때 FDCAN 주변장치 리셋. 실제 보드 확인: 25 개 → PASSIVE(TEC 128) → 닫고 열기 → ACTIVE · TEC 0
- [x] (2026-12-06 정리: NORMAL 혼자 → PASSIVE, 닫았다 열면 ACTIVE, LOOPBACK 은 확인. 재전송 켬/끔 차이는 다른 노드가 있어야 (71 줄)) 실제 보드(V251205R1 올림)로 확인: ~~연결 시 DEV_INFO · 모델 보임~~ (됨, ctl status: model STM32G4-FDCAN · proto 2 · LOOPBACK 송수신 · 버스 상태 ACTIVE), 버스 혼자 NORMAL 송신 → PASSIVE (재전송 켬/끔 차이), Close 하면 ACK 안 함, 2M nominal 거절, 필터 · LOOPBACK 그대로
- [x] (2026-12-05) 정밀 수신 RX2 (A1 µs 시각 · A2 놓친 수 · A5 묶음 + F10, 규격 8.1): FW V251205R4 (`studio-v2`, 릴리스 안 함) — TIM3 을 FDCAN 외부 시각으로 SOF µs, TIM2 로 32 비트, `CAN_RX` 레코드 묶음(1 ms · 480 B), `CAN_STAT` 1 초마다 + 놓치면 바로, USB 큐에 자리가 있을 때만 넣기. 앱: `proto::rx2` (레코드 · STAT · u32 이어 붙이기, 바이트 시험), fdcan 이 `Caps::rx2` 면 열 때 옵션 비트 2, 보드 시각 → 앱 시간 축(최소 지연 기준, 10 초마다 고침), 기록은 시각 순(앞선 시각은 마지막 시각으로 올림), 놓친 수는 로그 + 상태 줄 `LOST n` (가리키면 나눔) + ctl status `stat`. 보드 흉내 `FAKE_FDCAN_V2=1`, 시험 `rx2_board_timestamps` (2 만 / s, 빠짐 0, Δt 50 µs 99.9 %). 캡처 `_LOST=n`
- [x] (2026-12-05) 실제 보드에 V251205R4 올림 (업데이트 창 · 파일), 열면 CAN_STAT 이 온다 (RX2 켜짐)
- [x] (2026-12-06 정리: V261206R2 에서 LOOPBACK 10 ms 간격 표준편차 1.3 µs · 송수신 시각 차 0 µs, 놓친 수 0) 실제 보드 V251205R4 확인 남은 것: LOOPBACK 주기 송신 10 ms 의 수신 Δt 가 10.000 ms 근처인지 (SOF 시각, TIM3 이 FDCAN 외부 시각인지), 고부하에서 LOST
- [x] (2026-12-05) 보드 주기 송신 B1 (규격 8.2): FW V261205R1 (슬롯 8, 수신 큐 24 칸), `proto::rx2` (SET 인코드 · 슬롯 상태 · TX 레코드, 바이트 시험), 작업 스레드가 장치 슬롯에 먼저 맡기고 안 되면 PC 타이머 (`Device::periodic_start/stop`), 보드가 보낸 프레임은 TX 레코드로 TX 줄 · 개수, 슬롯 상태로 개수 맞춤 · 스스로 멈춤 알림. 송신 목록 개수 칸에 BOARD / PC. 보드 흉내 슬롯 · 시험 `board_periodic` (10 ms 간격 97 % 정확, 나머지는 시간 축 보정 때)
- [x] (2026-12-05) 실제 보드 V261205R1: LOOPBACK 주기 10 ms 가 BOARD 로, 간격 9.991 ~ 10.016 ms · 표준편차 5 µs (PC 가 보낼 때 1 ms), 루프백 6 ~ 7 µs, 놓친 수 0. 8 번에 한 번 +16 µs 는 보드 메인 루프의 다른 일 — 더 줄이려면 슬롯 확인을 타이머 인터럽트로
- [x] (2026-12-05) 펌웨어 CLI 크기 줄임 (RAM 약 850 B, 기능은 그대로) + cliPrintf 버퍼 넘침 고침. RAM 여유 약 1.1 KB
- [x] (2026-12-06) 트레이스 표시 줄 B7 (규격 8.3): 오류 줄 `ERR` (Err 색, 데이터 칸에 종류 · nominal/data · TEC · REC) 과 놓침 줄 `LOST` (Warn 색, "장치에서 프레임 N 개 놓침"). core `Dir::Err` · `Dir::Lost` (내용은 프레임 칸에 담음, `ErrInfo`), 통계 · 그래프 · 신호는 프레임 줄만. 보기 메뉴 `표시 줄` 로 보기 · 숨기기 (설정 저장). 파일: CSV `ERR`/`LOST`, ASC `ErrorFrame` 쓰기 · 읽기, candump 는 뺌. ctl `read --dir err|lost`, JSON `err`/`lost`. 가상 장치도 오류 줄을 냄. FW V261206R1 (`studio-b7`, 푸시 · 릴리스 안 함): PEA/PED 인터럽트 → 오류 레코드(1000 개/s, 한꺼번에 16), `CAN_STAT` 32 B 에 err_dropped, HAL ErrorCode 지움. 캡처 `_MARKS=1`
- [x] (2026-12-06) 실제 보드 V261205R2 로 B7 확인: NORMAL 혼자 FD BRS 주기 송신 → ack ERR 줄이 초당 1000 개(간격 0.99 ~ 1.05 ms)로 한도대로. BRS 프레임의 ack 오류는 FDCAN 이 PED(데이터 구간)로 알려 `data` 로 찍힌다. 0.5 % 가 `unknown` → 메인 루프의 버스 상태 읽기가 PSR 을 먼저 읽어 코드가 지워진 것, FW V261206R1 에서 남긴 마지막 코드로. ctl 글자 출력에 표시 줄, status `stat.err_dropped`
- [x] (2026-12-06) 주기 송신을 꺼도 오류가 계속됨: 슬롯은 멈췄지만 하드웨어 송신 FIFO 에 남은 프레임을 자동 재전송이 ACK 없이 끝없이 다시 보냄(오류 초당 약 15,000). FW: STOP 뒤 켜진 슬롯이 없으면 `canTxAbort` (규격 8.2). 앱: 상태 줄 부하 · 초당 프레임 수가 표시 줄(ERR)까지 세던 것 고침, 값은 다 찬 100 ms 칸으로만 셈하고 0.5 초마다 바꿈(그릴 때마다 흔들리던 것), 단위 `fr/s` + 툴팁 설명
- [x] (2026-12-06) 실제 보드 V261206R1: `unknown` 0 (1000 줄 모두 ack), 주기 송신을 끄면 ERR 줄이 바로 멈춤(끈 뒤 3 초 0 줄, 송신 대기 취소가 됨), 상태 줄 fr/s 0. ctl `log` · status `periodic` 추가
- [x] (2026-12-06) 펌웨어 릴리스 **V261206R1** (Latest): `studio-b7` 을 PR #24 로 main 에 관리자 병합, main 에서 빌드, `.bin` · `.hex`(빌드가 .hex 를 새로 만들지 않아 objcopy 로) + 노트. 사용자 요청으로 같은 날 만든 V261205R1 릴리스 · 태그는 지움. 앱에서 받기 확인 (83,292 B). 릴리스 날짜는 UTC 라 한국 시각 자정 지나 올리면 전날로 보인다
- [x] (2026-12-06) 사용 설명서 `docs/manual/README.md` (초보자용 15 절, 화면 17 장, 한국어 · Light), 루트 README 에 링크 · 기능 목록 · 상태 고침, README 화면 · About 새로 찍음. 그림은 `tools/manual_shots.py` 로 다시 만든다 (빈 설정에서 찍으려고 HOME 을 임시로, 캡처 모드는 장치 목록에 가상 장치만 → 실제 보드 경로가 찍히지 않음, 256 색으로 줄여 1.8 MB). 예제 기록 `examples/virtual-ecu.csv` (예제 DBC 와 맞는 10 초). 실행하면 창을 모니터 가운데로 (eframe `centered` 는 저장된 위치가 덮어써서 첫 화면에서 OuterPosition)
- [ ] `baram-can-studio conform PORT`: 규격 10 절 확인 목록을 돌려 표로 찍기

### S3. ~~RS485 탭~~ — 하지 않음 (2026-11-29). CAN 전용 분석기로 정했다. `proto::rs485` 도 지웠다

### S4. 펌웨어 업데이트
원본 `lib/down_firm.py` 순서를 그대로 따른다. 작업 스레드에서 돌리고 진행 막대를 `Event` 로 보낸다.
1. 파일을 읽어 오프셋 1024(`boot::SIZE_VER`)의 `FirmVer` 를 읽는다. magic `"VER "`, 이름에 `STM32G4-FDCAN-FW` 가 있어야 한다.
2. `FW_BEGIN(파일 이름, 크기)`
3. `FW_ERASE(0, 1024 + 크기)` — 타임아웃 5 s
4. `FW_WRITE(1024 + off, 256바이트씩)`
5. 태그를 주소 0 에: `FirmTag { fw_addr: 1024, fw_size, fw_crc: crc16(파일), tag_crc: 0 }`
6. `FW_VERIFY` (1 s) → `FW_END` → `FW_UPDATE` (5 s)
- [x] (2026-12-05) 구현: 장치 칸 펌웨어 줄의 `업데이트...` · 채널 메뉴 `펌웨어 업데이트...` → 창 (보드 판, 파일 고르기 → 판 · 크기 · 모델 검사 `proto::boot::check_image`, 단계 줄 지우기 → 쓰기 % → 확인 → 바꿔 끼우기, 얇은 진행 막대, 결과). 작업 스레드 `Job::FwUpdate` (쓰기 256 B, 한 번 다시 시도, 지우기 10 s, FW_VERIFY OK 일 때만 FW_UPDATE). 다시 붙으면 판 비교. 보드 흉내 `fake_fdcan.py` 가 업데이트 명령을 흉내 (시험 `firmware_update`, 80 KB 0.07 s). 캡처 `_FW=파일[:write|installing|done|failed]`
- [x] (2026-12-05) 실제 보드로 확인: V230807R1 → V251205R1, 다시 한 번 같은 판으로. 지우기 1 s · 쓰기 1 s · 다시 시작해 다시 붙기 3 s, 끝나면 "끝" 과 새 판. 첫 번째는 장치 칸 판이 안 바뀌었다는 보고가 있었는데 두 번째(ctl 로 0.3 s 마다 기록)는 정상 — 다시 나오면 기록으로 본다
- 2026-12-05 검토 (`50-firmware.md` 0.1 U1 ~ U5, `15-device-protocol.md` 7 절): 업데이트는 실행 중인 앱이 받아 외부 플래시에 두고, 다시 시작하면 부트로더가 바꿔 끼운다.
  같은 포트 경로로 다시 나타나므로 자동 다시 연결 뒤 `BOOT_VERSION` 으로 판을 확인한다. **FW_VERIFY 가 OK 일 때만 FW_UPDATE**, 97280 B 넘는 파일 거절, 지우기 시간 초과 10 s, 쓰기는 256 B 씩.
- [x] (2026-12-05) 펌웨어 저장소 GitHub 릴리스에서 받기 (`release.rs`): 업데이트 창 "가져오기" GitHub 릴리스 / 파일 (지난번 고른 것을 설정에 기억). 릴리스면 창을 열 때 목록(태그 · 날짜 · pre-release) · 릴리스 노트(오목한 칸, 스크롤), "업데이트" 를 누르면 받기 → 검사 → 바로 올리기 (따로 받기 단추 없음). 업데이트 창은 신호 편집기와 같은 모양의 창(`theme::window_centered`, 모달 아님): 열 때마다 가로 가운데 · 위 가장자리 자리로 옮김(`current_pos`, egui 가 저장한 지난 위치와 상관없이), 폭은 끌어 바꾸고 높이는 내용대로(아래쪽만 늘고 줆), 노트 칸은 10 줄(스크롤) · 창 아래 가장자리를 끌면 노트 칸 높이가 바뀜 + "GitHub 에서 보기" 링크. 실제 보드로 릴리스 업데이트 확인 (V251205R3). 인터넷이 없으면(이름 찾기 · 연결 실패 · 시간 초과, 연결 5 s) "인터넷에 연결할 수 없다 … 파일" + 다시 확인, GitHub 요청 한도(403 · 429)도 따로 알림. 누를 때만, 스레드에서. 모델 → 저장소 표(`REPOS`), 첨부는 모델(소문자)로 시작하는 `.bin` 중 boot 가 아닌 것. ureq + rustls(ring, C 빌드 도구 없이). 시험: 응답 해석 · 실제로 받기(`--ignored`). 캡처 `_FW=releases[:get|:offline]`
- 펌웨어 릴리스 **V261205R1** (2026-12-05, Latest): `studio-v2` 를 PR #23 으로 main 에 병합(저장소 규칙 리뷰 1 개 → 사용자 확인 뒤 관리자 병합) 뒤 main 에서 빌드, `.bin` · `.hex` + 노트. 날짜를 잘못 단 V251205R3 릴리스 · 태그는 지움. 앱 업데이트 창에서 받아지는 것 확인 (82,632 B). 공개 API 는 새 릴리스가 1 분쯤 늦게 보인다 (로그인 없는 요청의 캐시)
- [x] (2026-12-05) `recorder::tests::record_to_file_round_trip` 가끔 실패: 시험이 고정 시각(1 ms)으로 기록했는데, 기록 파일은 시작 순간 앞을 0 으로 자른다 → 시험 스레드가 늦으면 간격이 어긋남. 시각을 시작 뒤로 (코드 문제 아님)
- [x] (2026-12-06 정리: 업데이트 창으로 만듦 (S4 위 항목)) 화면 (안, 사용자와 정하기): 장치 칸의 펌웨어 줄 옆 `Update...` + 채널 메뉴 → 업데이트 창 (지금 판 · 파일 판 · 크기 · 이름 확인 → 단계별 진행 막대 → 다시 붙으면 새 판 확인)

### S5. slcan 백엔드 → `docs/30-backends.md`
- (2026-12-05 조사, `30-backends.md` 9 절) 버스 열기 옵션은 장치마다 다르다: one-shot 은 SocketCAN · gs_usb · CANable FD slcan(`A0/A1`)만, Lawicel slcan 은 듣기 전용(`L`)과 상태 플래그(`F`)뿐. slcan 은 펌웨어마다 `S7` 이 800K / 750K 로 달라 `Caps` 를 펌웨어별로
- [ ] 더할 만한 채널 옵션 (조사 결과 순서, 버스 오류 줄 B7 · 샘플 포인트 B2 · TDC 는 됨): 120 Ω 종단(C1) · TDC · bus-off 복구 지연(restart-ms) · 오류 · 중재 패배 · 재시작 카운터 · presume-ack · 내부/외부 루프백 구분
- [ ] slcan 백엔드 (USB 시리얼 · 진짜 UART). 시리얼 baud 는 기본 115200 + 장치마다 고칠 수 있게 (`30-backends.md` 8절 표)
- [ ] 장치 연결 값 구조: 백엔드가 받는 값 목록(`params()`)을 내주고 화면은 그대로 그린다 (`Kind` 분기 없이). stm32g4-fdcan 은 baud 600 고정이라 값 없음
- [ ] Devices 팝업 (빠른 목록 맨 아래 "Devices..."): 찾지 못하는 장치 직접 넣기(네트워크 · 진짜 UART), 장치마다 연결 값 · 저장 · 지우기. 빠른 목록에는 저장한 장치도 같이. 연결 값(팝업)과 버스 설정(BUS 칸)은 나눈다
- [ ] slcan over TCP (ESP32 WiFi · ser2net): 같은 slcan 코드에 전송 방식만 더해서
- [ ] 나중: 시리얼 baud 자동 찾기 (`V\r` 응답으로)
### S6. SocketCAN 백엔드 → `docs/30-backends.md`

### S7. 배포
- [x] (2026-12-06) 앱 **v1.0.0** 릴리스: `tools/package.sh macos|windows|linux` (macOS .app 은 Intel + Apple Silicon 한 파일 · ad-hoc 서명 · 아이콘, Windows 는 콘솔 없이 · ctl 은 터미널에 붙임), `.github/workflows/release.yml` (태그 v* → 세 OS 묶음 → 릴리스, 노트 `docs/release/<태그>.md`, 손으로 돌리면 묶음만). 받은 macOS 묶음 확인 (x86_64 + arm64, 서명 OK, 1.0.0). 남은 것: 코드 서명 · 공증, Windows exe 파일 아이콘
- [ ] Linux 는 udev 규칙(시리얼 권한) 안내, Windows 는 드라이버가 필요 없는지 확인

### S8. 나중에
- [ ] 레트로 테마를 baram-ecat 과 공용 크레이트로 분리 (`crates/app/src/theme.rs` 한 파일에 모아 둠)
- [x] 한글 글꼴: D2Coding 에서 영문·기호 + 현대 한글만 남긴 `BaramCanMono`(2.0 MB, OFL)를 넣었다 (2026-11-29). 화면은 영어 · 한국어 (2026-11-29)
- [ ] MCU 화면이 필요해지면 `core` 를 embedded-graphics 화면에서 쓰기 (`docs/20-architecture.md` 3절)

## 5. 원본과 대응

| 원본 (Python) | 여기 (Rust) |
|---|---|
| `lib/cmd.py` `Cmd.send` / `CmdThread.parsingPacket` | `proto/src/packet.rs` `encode` / `Parser` |
| `lib/cmd.py` `sendCmdRxResp` | `app/src/backend/fdcan.rs` `Fdcan::request` |
| `lib/err_code.py` | `proto/src/err.rs` |
| `lib/cmd_can.py` | `proto/src/can.rs` + `Fdcan` 의 `Device` 구현 |
| `lib/cmd_rs485.py` | 옮기지 않음 (CAN 전용). 명령 번호만 `proto/src/cmd.rs` 에 |
| `lib/cmd_boot.py`, `lib/down_firm.py` | `proto/src/boot.rs` (흐름은 S4) |
| `lib/util.py` `utilGetCrc` | `proto/src/crc.rs` |
| `tab/tab_can.py` 수신 표 (pandas) | `core/src/log.rs` `MsgLog` + `app.rs` `msg_table` |
| `tab/tab_can.py` 송신 표 | `core/src/txlist.rs` `TxLine` + `app.rs` `tx_list` |
| `fdcan-gui.py` btnScan · btnConnect | `backend/fdcan.rs` `scan` · `Fdcan::open` |
| config.ini | eframe persistence (`settings.rs`) |

## 6. 원본과 일부러 다르게 한 것

- 파서: `02 02 FD ...` 처럼 STX0 가 겹쳐 와도 동기를 잃지 않는다. LEN 이 버퍼(4096)보다 크면 버린다.
- 수신 루프: 1바이트씩이 아니라 최대 4 KB 씩 읽고, 묶음마다 화면을 한 번만 깨운다.
- 연결: 버전 응답이 세 번 다 없으면 연결하지 않는다 (원본은 로그만 찍고 닫았다).
- DLC: 송신 시 데이터가 DLC 길이보다 짧으면 0 으로 채운다 (원본과 같음). Classic 에서 DLC 9 이상은 거부.
- macOS 에서는 `/dev/tty.*` 를 숨기고 `/dev/cu.*` 만 보여 준다.
- macOS 에서 포트 열기가 실패하면 baud 0 으로 한 번 더 연다. serialport 가 baud 를 IOSSIOSPEED ioctl 로 넣는데 pty(가짜 장치)는 ENOTTY 로 실패하기 때문이다.
- 채널 이름(CAN1 …)은 장치 경로로 저장해 두고, 같은 장치를 다시 붙이면 되살린다. 송신 목록은 채널 번호가 아니라 이름으로 채널을 가리킨다.

## 7. 알아 둘 것

- **egui 0.37 API** 가 예전 예제와 다르다. `App::ui(&mut self, ui, frame)` 와 `App::logic(ctx, frame)` 으로 나뉘었고, 패널은 `egui::Panel::top("id").show(ui, ..)` 처럼 `ui` 를 받는다. 인터넷 예제의 `TopBottomPanel` · `SidePanel` · `update()` 는 그대로 쓰면 안 된다.
- 테마에서 `override_text_color` 를 쓰지 않는다. 쓰면 선택 항목 글자가 반전되지 않는다. 또 egui 는 `widgets.active` 글자색을 strong 글자색으로도 쓰므로 반전색(검정)을 넣으면 제목이 안 보인다.
- 화면 스레드에서 블로킹 I/O 금지. 응답이 필요한 명령은 `Job` 으로 작업 스레드에 보낸다.
- 시리얼: Linux 는 `libudev-dev` 가 있어야 빌드된다 (`serialport` 의 USB 정보).
- **보드는 늘 baud 600 으로 연다.** USB CDC 지만 펌웨어가 PC 가 정한 baud 로 USB 쓰임새를 고른다 (`stm32g4-fdcan-fw/src/ap/thread/manage/mode.cpp`): 보드 모드가 RS485 면 600 일 때만 패킷이고 아니면 RS485 로 그대로, CLI 모드면 115200 이 CLI 터미널. 예전에 115200 으로 열어서 보드 모드에 따라 버전 응답이 없어 연결이 안 됐다 (2026-12-01 고침). 열고 0.1 초 기다린 뒤 묻는다 (원본과 같음)
- `Event::Connected` 의 `version` 은 `Box` 다 (clippy `large_enum_variant`).

## 8. 정해야 할 것

- [ ] 원본 fdcan-gui 는 stm32g4-fdcan 저장소에 그대로 두고, README 에 이 저장소 링크만 걸지
- [ ] `proto::can::Frame` 을 모든 백엔드의 공용 프레임 타입으로 계속 쓸지, `core` 에 일반 `CanFrame` 을 두고 백엔드마다 변환할지 (slcan 들어갈 때 결정. `docs/30-backends.md` 2절)
- [x] 수신 표 최대 행 수 기본값: 100 만 (Max rows, 설정 `trace_rows`)

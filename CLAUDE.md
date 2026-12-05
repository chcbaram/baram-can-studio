# baram-can-studio — Claude Code 작업 규칙

작업을 시작하면 `docs/00-handoff.md` 를 먼저 읽고, 「4. 다음 작업」 의 체크되지 않은 맨 위 항목부터 한다.
항목을 끝내면 그 문서에 체크하고 날짜를 적는다. 구조를 바꾸면 `docs/20-architecture.md` 도 고친다.

## 명령

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
cargo build -p baram-can-proto -p baram-can-core --target thumbv7em-none-eabihf   # no_std 확인
python3 tools/fake_fdcan.py   # 보드 흉내. 찍힌 경로를 BARAM_CAN_PORT 로

# 화면 캡처 (앱이 자기 화면을 PNG 로 저장하고 끝남. OS 권한 필요 없음. 자세한 변수는 crates/app/src/dev.rs)
BARAM_CAN_SCREENSHOT=/tmp/s.png BARAM_CAN_SCREENSHOT_THEME=dark BARAM_CAN_SCREENSHOT_MENU=View cargo run -p baram-can-studio

# 사용 설명서(docs/manual) 그림 · README 화면 다시 만들기 (화면을 크게 바꿨을 때)
python3 tools/manual_shots.py
```

변경 후에는 test · clippy(경고 0) · no_std 빌드 세 가지를 통과시킨다. 화면을 고쳤으면 캡처로 Dark · Light 를 직접 보고 확인한다.

## 원칙

이 앱이 추구하는 것: **빠르고(속도 · 성능), 단순하고, 쓰기 쉽다.** 기능을 더할 때 이 셋을 먼저 따진다.
- 처음 화면은 단순하게: 자주 안 쓰는 패널(그래프 · 신호 창 · ID 목록)은 쓸 때 켜진다.
- 데이터가 많아도 느려지지 않게: 보이는 것만 그리고, 새로 들어온 것만 계산한다.
- 패널 크기: 가운데 트레이스 자리를 먼저 두고 나머지를 패널끼리 나눈다 (`App::ui` 의 예산).
  최소 크기는 내용이 실제로 필요한 크기로 둔다. 바꾸면 캡처 `_PANELS=min|max` 를 800×500 · 1280×800 에서 본다.

## 규칙

- `crates/proto`: `#![no_std]`, 힙 없음, 의존성 추가 금지. 원본 Python 과 바이트가 같아야 한다 — 형식을 고치면 원본 바이트로 테스트를 추가한다.
- `crates/core`: `#![no_std]` + `alloc` 까지만. egui · std 타입 금지.
- 화면 스레드에서 블로킹 I/O 금지. 응답을 기다리는 일은 `backend::Job` 으로 작업 스레드에 보낸다.
- 장치마다 다른 기능은 `Caps` 로 켜고 끈다. 화면 코드에서 장치 종류(`Kind`)로 분기하지 않는다.
- egui 는 0.37: `App::ui(ui, frame)` / `App::logic(ctx, frame)`, 패널은 `egui::Panel::top("id").show(ui, ..)`. 예전 `update()` · `TopBottomPanel` 예제를 따르지 않는다.
- 색과 글꼴은 `crates/app/src/theme.rs` 에서만 정한다. 테마는 Dark · Light 두 가지. 화면 코드는 색 값을 쓰지 않고 `theme::Tone`(Ok · Info · Warn · Err · Dim · Head)으로 받는다.
- `ui.strong()` 을 쓰지 않는다. egui 는 버튼 누름(active) 글자색을 strong 글자색으로도 쓴다. 제목 · 표 머리는 `theme::head`.
- 눈 피로 규칙(`theme.rs` 머리 주석): 완전한 검정 · 순백 금지, 글자 대비 10 : 1 안팎, 영역은 선 대신 바탕 명도로, 큰 밝은 면(흰 반전 막대 등) 금지.
- 장치 하나 = 채널 하나. 채널 번호(`ChId`)는 실행 중에만 쓰고, 저장할 때는 채널 이름(CAN1 …)이나 장치 경로를 쓴다.
- 화면 문구는 `crates/app/src/i18n.rs` 에 영어 · 한국어 둘 다 넣고 `self.t().이름` 으로 쓴다 (하나라도 빠지면 컴파일 안 됨). CAN 용어 · 상태 글자(OPEN 등) · 로그 문구는 영문. 주석과 문서는 한국어.
- 원본 Python: `~/hdd/git/stm32g4-fdcan/software/fdcan-gui/` — 동작이 애매하면 원본을 기준으로 한다.

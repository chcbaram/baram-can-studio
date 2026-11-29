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
```

변경 후에는 test · clippy(경고 0) · no_std 빌드 세 가지를 통과시킨다.

## 규칙

- `crates/proto`: `#![no_std]`, 힙 없음, 의존성 추가 금지. 원본 Python 과 바이트가 같아야 한다 — 형식을 고치면 원본 바이트로 테스트를 추가한다.
- `crates/core`: `#![no_std]` + `alloc` 까지만. egui · std 타입 금지.
- 화면 스레드에서 블로킹 I/O 금지. 응답을 기다리는 일은 `backend::Job` 으로 작업 스레드에 보낸다.
- 장치마다 다른 기능은 `Caps` 로 켜고 끈다. 화면 코드에서 장치 종류(`Kind`)로 분기하지 않는다.
- egui 는 0.37: `App::ui(ui, frame)` / `App::logic(ctx, frame)`, 패널은 `egui::Panel::top("id").show(ui, ..)`. 예전 `update()` · `TopBottomPanel` 예제를 따르지 않는다.
- 색과 글꼴은 `crates/app/src/theme.rs` 에서만 정한다. 값은 baram-term retro-ui `theme.py` 와 맞춘다.
- 화면 문구는 영문 (한글 글꼴을 넣기 전까지). 주석과 문서는 한국어.
- 원본 Python: `~/hdd/git/stm32g4-fdcan/software/fdcan-gui/` — 동작이 애매하면 원본을 기준으로 한다.

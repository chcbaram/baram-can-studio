# baram-can-studio

[stm32g4-fdcan](https://github.com/chcbaram/stm32g4-fdcan) 보드를 위한 레트로 GUI. CAN-FD 버스 분석기: 송수신, 필터, (예정) 여러 장치 동시 연결 · 펌웨어 업데이트.
원본 Python GUI(fdcan-gui)를 Rust + egui 단일 실행 파일로 다시 만든다. slcan · SocketCAN 장치도 붙일 예정이다.

![screenshot](docs/images/screenshot-mono.png)

| | |
|---|---|
| 상태 | **뼈대** — 연결 · CAN 열기 · 송수신 · 필터 동작 (가짜 장치로 확인, 실제 보드 확인 전) |
| 언어 | Rust (stable), egui 0.37 |
| 장치 | stm32g4-fdcan (USB CDC) · slcan / SocketCAN 은 예정 |
| OS | macOS · Windows · Linux |

## 실행

```bash
cargo run -p baram-can-studio
```

Linux 는 `libudev-dev` 가 필요하다. 보드 없이 시험하려면:

```bash
python3 tools/fake_fdcan.py                          # 찍힌 pty 경로를 아래에 넣는다
BARAM_CAN_PORT=/dev/ttys012 cargo run -p baram-can-studio   # 여러 개면 쉼표로
```

## 구성

```
crates/proto   baram-can-proto   보드 패킷 프로토콜 (no_std, 할당 없음)
crates/core    baram-can-core    메시지 기록 · 포맷 · 송신 목록 (no_std + alloc)
crates/app     baram-can-studio  egui 앱, 장치 백엔드
tools/         fake_fdcan.py     보드 흉내
docs/          개발 문서 — docs/00-handoff.md 부터
```

## 라이선스

MIT

# baram-can-studio

CAN · CAN-FD 버스 분석기. [stm32g4-fdcan](https://github.com/chcbaram/stm32g4-fdcan) 보드를 USB 로 붙여
버스의 프레임을 보고 보낸다. 장치 여러 대를 동시에 붙여 한 화면에서 볼 수 있다.
Rust + egui 로 만든 단일 실행 파일이고, 터미널 느낌의 레트로 화면(Dark · Light)을 쓴다.

**처음 쓴다면 → [사용 설명서](docs/manual/README.md)** (화면과 함께 단계별로)

![baram-can-studio](docs/images/screenshot.png)

| | |
|---|---|
| 상태 | **개발 중** — stm32g4-fdcan 보드(펌웨어 V261206R3)로 기능마다 확인 |
| OS | macOS · Windows · Linux (같은 화면) |
| 장치 | stm32g4-fdcan (USB CDC), 가상 장치(장치 없이 시험). slcan · SocketCAN 은 예정 |
| 화면 언어 | English · 한국어 |

## 할 수 있는 것

- **여러 장치 동시 연결**: 장치마다 채널(CAN1, CAN2 …). 송수신 기록은 한 표에서 시간 순으로, 줄마다 채널 표시
- **채널 설정**: 모드(NORMAL · MONITOR · LOOPBACK), 비트레이트, CAN-FD · BRS, 자동 재전송 · bus-off 복구, 하드웨어 필터
- **비트 타이밍**: 표에 없는 속도(83.333K · 800K · data 8M …)와 샘플 포인트를 정하고, 보드가 실제로 쓰는 값을 되읽어 보인다
- **버스 상태**: ACTIVE · WARNING · PASSIVE · BUS-OFF, TEC · REC. 버스 오류마다 트레이스에 오류 줄(종류 · 시각), 보드가 놓친 프레임은 놓친 줄
- **정밀 시각**: 보드가 프레임 시작 순간을 µs 로 찍는다. 보낸 프레임도 실제로 버스에 나간 시각으로 (송신 확인)
- **수신 표 (Trace)**
  - **By time**: 시간 순. 같은 ID 의 직전 프레임과의 간격(Δt)
  - **By ID**: ID 마다 한 줄. 개수 · 주기, 최근에 바뀐 바이트 강조
  - 일시정지(Space), 찾기(ID · 데이터), ID 목록에서 숨기기
  - 기록 100 만 줄까지 (설정에서 바꿈). 많이 쌓여도 화면이 느려지지 않는다
- **송신 목록**: 줄마다 채널 · ID · FD · DLC · 데이터. 한 번 보내기(⌘/Ctrl+Enter), 줄별 주기 송신(실행 중 수정, 보드가 자기 시계로 보내 µs 단위로 정확), 목록 저장/불러오기, Trace 줄에서 가져오기. 줄 번호를 누르면 바이트 칸(FD 64 바이트) · 신호 값으로 편집
- **기록 필터**: 받을 때 필요한 ID 만 남기거나 빼기 (표에서 줄마다 켜고 끔, 트레이스 줄 오른쪽 클릭). 걸려 있으면 트레이스 제목줄에 표시
- **상태 줄**: 채널별 상태 · 버스 부하 % · 초당 프레임 수, 오류 카운터 · 놓친 수, RX · TX 개수
- **신호 해석**: DBC 불러오기 · 저장, 신호 편집기(비트 배치도), By ID 에서 신호 값 펼치기, 신호 창, 신호 값 CSV
- **그래프**: 고른 신호를 시간 축으로 (신호마다 띠, 커서로 값 읽기, 일시정지 중 확대 · 이동)
- **가상 장치**: 장치 없이 시험 (가상 버스 · 가짜 ECU, 예제 DBC `examples/virtual-ecu.dbc`)

- **기록 파일**: 트레이스 저장 · 열기, 파일로 바로 기록 — CSV · candump 로그 · Vector ASC
- **리플레이**: 연 기록 파일을 재생 (속도 · 반복). 진행바를 끌면 트레이스 · 신호 · 그래프가 그 시각의 모습으로 (←/→ 한 프레임씩)

- **펌웨어 업데이트**: 보드 펌웨어를 GitHub 릴리스(노트 포함)나 파일로 앱에서 올린다
- **외부 제어**: 떠 있는 창을 스크립트 · AI 도구가 다룬다 (`baram-can-studio ctl`, Claude Code 플러그인)

자세한 계획은 [docs/00-handoff.md](docs/00-handoff.md).

<details>
<summary>대화상자 (About)</summary>

![About](docs/images/screenshot-about.png)

</details>

## 받기 · 실행

**[릴리스](https://github.com/chcbaram/baram-can-studio/releases/latest)** 에서 OS 에 맞는 파일을 받는다 (macOS `.app` · Windows `.exe` · Linux, 설치 없이 실행 파일 하나).
macOS 는 서명하지 않은 앱이라 처음 한 번은 오른쪽 클릭 > 열기, Windows 는 SmartScreen 에서 추가 정보 > 실행.

소스에서:

```bash
cargo run --release -p baram-can-studio
```

Linux 는 `libudev-dev` 가 필요하다. 배포 묶음은 `tools/package.sh macos|windows|linux` (태그 `v*` 를 올리면 CI 가 만들어 릴리스에 붙인다).

쓰는 법은 [사용 설명서](docs/manual/README.md) 에 단계별로 있다.

**장치 없이 써 보기**: 장치 목록에 늘 있는 `Virtual 1` · `Virtual 2` 를 Add 하고, 채널 줄의 Open 을 누른다 (모든 OS).
앱 안의 가상 버스에 가짜 ECU 트래픽이 흐르고, 한쪽에서 보낸 프레임을 다른 쪽이 받는다. OBD 요청 `7DF 02 01 0D` 를 보내면 `7E8` 로 답한다.

보드 프로토콜까지 시험하려면 보드 흉내를 띄운다 (macOS · Linux):

```bash
python3 tools/fake_fdcan.py                                    # 찍힌 pty 경로를 아래에
BARAM_CAN_PORT=/dev/ttys012 cargo run -p baram-can-studio      # 여러 개면 쉼표로
```


## Claude Code 와 함께 쓰기

창을 띄워 둔 채로 Claude Code 가 트레이스를 읽고, 프레임을 보내 응답을 확인하고, 신호 값을 계산하고, 리플레이를 옮겨 가며 볼 수 있다.
한 일은 화면에 그대로 보이고 상태 줄에 `CTL` 이 뜬다. 켜고 끄기는 **View > External control (ctl)**.

```bash
baram-can-studio ctl status
baram-can-studio ctl send CAN1 7DF#02010D --reply 7E8      # OBD 차속 요청 → 응답
baram-can-studio ctl read --last 20 --decode
```

이 저장소가 Claude Code 플러그인 마켓플레이스를 겸한다 (`skills/baram-can-studio`, `bin/baram-can-ctl`):

```
/plugin marketplace add chcbaram/baram-can-studio
/plugin install baram-can-studio@baram-can
```

명령과 프로토콜: [docs/60-external-control.md](docs/60-external-control.md).

## 구성

```
crates/proto   baram-can-proto   보드 패킷 프로토콜 (no_std, 할당 없음)
crates/core    baram-can-core    기록 · ID 별 통계 · 포맷 · 송신 목록 (no_std + alloc)
crates/app     baram-can-studio  egui 앱, 장치 백엔드
tools/         fake_fdcan.py     보드 흉내 (고부하 시험 모드 포함)
docs/          개발 문서 — docs/00-handoff.md 부터
```

## 라이선스

MIT. 글꼴 BaramCanMono 는 D2Coding(SIL OFL 1.1)에서 만든 것 — [crates/app/assets/fonts](crates/app/assets/fonts).

# 45. 참고 도구 조사 — CAN / CAN FD 분석 도구

> 작성: 2026-11-29. 다른 CAN 분석 도구가 무엇을 하는지 정리하고, 이 앱에 가져올 것을 고른다.
> `40-ui-design.md` 2절(참고한 도구)을 넓힌 문서다. 단계(U2 ~ U6)는 `40-ui-design.md` 9절, 펌웨어 항목(A · B · C)은 `50-firmware.md` 2절.

## 1. 목적 · 방법

- **목적**: 사람들이 이미 쓰는 도구에서 "당연히 있어야 하는 것"과 "작은 도구에도 쓸모 있는 것"을 가려낸다.
- **조사 날짜**: 2026-11-29.
- **방법**: 각 도구의 공식 제품 페이지 · 매뉴얼 · 도움말 · README · man 페이지만 읽었다. 7절의 URL 이 실제로 읽은 곳이다.
  상용 도구는 직접 실행해 보지 않았다. 문서에 없으면 "확인 못 함" 으로 적었다. 가격은 대부분 공개되어 있지 않다.
- **표의 기호**: ○ 있음, △ 일부 · 조건부, — 문서상 없음(또는 할 일 목록에만 있음), ? 확인 못 함.

## 2. 한눈에 보기

| 도구 | 종류 · 가격 | OS | 수신 보기 (시간 순 / ID 별) | Δt · 주기 · 개수 | 바뀐 바이트 | 주기 송신 | 여러 채널 | 부하 · 오류 | 기록 형식 | DBC · 그래프 | 재생 | 스크립트 |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| Vector CANalyzer | 상용 (Expert / Pro) | Win | ○ / ○ (Fixed Position) | ? | ? | ○ | ○ | ○ Statistics 창 | BLF · ASC · MDF · MF4 | ○ / ○ | ○ Offline 모드 | CAPL (Pro) |
| Vector CANoe | 상용 | Win (+ SIL 은 Linux) | CANalyzer 와 같음 | ? | ? | ○ | ○ | ○ | CANalyzer 와 같음 | ○ / ○ | ○ | CAPL · .NET, 시뮬레이션 · 시험 |
| PEAK PCAN-View | 무료 (PEAK 장치 번들) | Win | 수신 목록 (ID 별) | 주기 · 개수 ○ | ? | ○ 1 ms 해상도 | — 1 채널 | ○ 부하 · 오류 상태 · 넘침 | TRC | — | — | — |
| PEAK PCAN-Explorer 6 | 상용 (2027-01-28 까지 판매) | Win | ? | ? | ? | ○ | ○ 장치 종류 무관 | ? | 트레이스 파일 | SYM · DBC(add-in) / Plotter add-in | ○ | 매크로 · VBScript · COM |
| Kvaser CanKing 7 | 무료 | Win · Linux | ○ / ○ (Fixed Position) | Δt ○ | ? | ○ 실행 중 데이터 수정 | ○ 채널 거르기 | 부하 · on-bus ○ | ? | ○ / 확장 | ○ | — (CLI 있음) |
| Intrepid Vehicle Spy 3 | 상용 | ? | ○ scrolling / static | ? | ○ | ○ | ○ 네트워크 수 제한 없음 | 메시지 율 · 버스 이용률 ○ | "Excel 호환" | DBC · UEF / ○ | ○ (function block) | Function Block · C |
| TOSUN TSMaster | 기본 무료 + 유료 라이선스 | ? | ? | ? | ? | ○ | ? | 통계 창 · 부하 ○ | BLF (△) | DBC · ARXML 등 / ○ | ○ | C/C++ · Python · MATLAB |
| ZLG ZCANPRO | ZLG 장치 번들 | ? | ? | ? | ? | ? | ? | ? | ? | ? | ○ | ? |
| HMS Ixxat canAnalyser 3 | 상용 (Mini · Lite · Standard) | ? | ○ / ○ (Lite 부터) | ? | ? | ○ 자동 증가 | Standard 64 개 | ○ 부하 · 오류 프레임 (Lite 부터) | ? | CANdb 등 / ○ | ○ (Lite 부터) | C# · VB.NET (Lite 부터) |
| SavvyCAN | 오픈소스 MIT | Win · Linux · macOS | ○ / ○ (Overwrite) | ? | ○ Sniffer | ○ 조건 · 변형 규칙 | ○ Bus 열 | ? | 읽기 · 쓰기 다수 (3절) | ○ / ○ | ○ | ○ (host · can · isotp · uds) |
| cangaroo | 오픈소스 GPL-2.0 | Win · Linux | ○ / ? | Δt ○ | ? | ○ | ? | 상태 창 (△) | — (ASC · BLF · MDF 는 할 일) | ○ / — | — | — |
| BUSMASTER | 오픈소스 GPL-3.0 | Win | ○ append / overwrite | Δt ○ | ? | ○ 블록 · 주기 · 키 트리거 | △ 인스턴스 여러 개 | 통계 ○, 오류 프레임 빨강 | ? | 자체 DB · 편집기 / signal watch | ○ | ANSI C (DLL) |
| Wireshark | 오픈소스 GPL | 캡처는 Linux (SocketCAN) | 시간 순 | ? | — | — | △ bus_id | 오류 프레임 상세 필드 | pcap · pcapng | 프로토콜 해석기 / — | — | ? |
| can-utils | 오픈소스 | Linux | candump / cansniffer | Δt ○ (`-t d`) | ○ cansniffer | cangen · cansend | ○ `any` | canbusload, `-e` 오류 | candump log, ASC 변환 | — | canplayer | 셸 |
| python-can viewer | 오픈소스 | Win · Linux · macOS | ID 별 | 개수 · Δt ○ | ○ | — | — | 오류 프레임 빨강 줄 | asc · blf · csv · log · mf4 · trc · db | struct 해석 / — | can.player | Python |
| cantact-app | 오픈소스 GPL-3.0 | Java | ○ / ○ | ? | ? | 한 번 보내기 | — | — | candump | — | — | JavaScript |

## 3. 도구별 요약

### 3.1 Vector CANalyzer
- 상용. Windows 10/11 64 비트. Vector 인터페이스(VN 계열)가 필요하다. Expert 판은 CAPL 을 못 쓰고 Professional 판만 쓴다.
- **Measurement Setup**: 데이터 흐름을 블록으로 놓는다 (수신 → 필터 → 창 · 기록 블록). 기록 블록은 여러 갈래, 트리거로 시작 · 정지, 필터로 양을 줄인다.
- **Trace 창**: Chronological ↔ Fixed Position 두 보기. Fixed Position 에서는 메시지 아래에 신호 값을 펼친다. 열마다 Column Filter, 별도 Stop · Pass 필터를 측정 중에 켜고 끈다. 메시지와 오류 프레임을 같이 보여 준다.
- **Statistics 창**: 버스 부하, burst 수 · 시간, 프레임 수 · 율, 컨트롤러 상태, 버스별 오류 통계. 채널 하나 또는 전체.
- **Graphics 창**: 신호를 시간 축에. 측정 커서 · 차이 커서, 마커. 측정을 멈춘 뒤 Trace 와 동기: 그래프 커서를 옮기면 Trace 의 해당 줄이 표시된다.
- **기록 형식**: BLF(바이너리, 모든 버스), ASC(텍스트, 다른 프로그램과 교환), MDF · MF4.
- **Offline 모드**: 기록 파일을 데이터 원천으로 써서 모든 분석 창을 실시간과 똑같이 쓴다. 한 걸음씩, 느린 재생(animate).
- 데이터 이력: Trace · Graphics 데이터를 전역 버퍼에 두고, 디스크 swap 으로 최대 200 GB.
- DB: DBC · ARXML · FIBEX(CAN), LDF(LIN). Δt 열 · 바뀐 바이트 강조의 정확한 동작은 이번에 읽은 자료로 확인 못 함.

### 3.2 Vector CANoe
- CANalyzer 의 분석 기능 + 노드 · 네트워크 시뮬레이션(remaining bus), 자동 시험(test module, CAPL · .NET · XML), 시험 보고서.
- 실제 버스 모드와 가상 버스 모드(시간을 빠르게 · 느리게). Windows, SIL 실행은 Linux · Docker 도.
- 이 앱의 범위 밖 (6절). 분석 창 쪽만 참고한다.

### 3.3 PEAK PCAN-View
- PEAK 장치에 딸려 오는 무료 프로그램. Windows 10/11. **채널 하나만** 연결한다.
- 위 수신 목록, 아래 송신 목록. 둘 다 정렬된다 (Data · Cycle Time · Count 열로 정렬, v4.3.4). 열 제목에 마우스를 올리면 설명.
- 송신: 수동 · 주기, 주기 해상도 1 ms. 수신 해상도 100 µs. 송신 목록을 저장 · 불러오기.
- 상태: 수신 · 송신 · 오류 상태, 버스 오류, 하드웨어 메모리 넘침(overrun). 버스 부하 측정(제품 페이지 그림 설명). 컨트롤러 리셋.
- 기록: `.trc` 트레이스 파일, 오류 프레임 포함 선택.
- 그 밖: listen-only, 사용자 비트레이트(레지스터 자동 계산), ID 16/10 진, 데이터 16/10 진 · ASCII, v6 은 CAN XL.

### 3.4 PEAK PCAN-Explorer 6
- 상용 Windows. PEAK 는 v6 을 2027-01-28 까지만 판다(후속 v7). 가격 확인 못 함.
- 하드웨어 종류와 관계없이 여러 CAN 인터페이스에 동시 연결.
- symbol 파일(PEAK SYM)로 원시 데이터를 신호로. DBC 는 CANdb-Import add-in. PCAN-Symbol Editor 로 형식 변환.
- 트레이스 파일 기록 · 재생, 매우 큰 트레이스 파일 처리.
- 매크로 · VBScript · 콜백, COM 객체 모델로 외부 제어.
- add-in: Plotter(신호 시간 그래프, 실시간 · 기록), Instruments Panel(계기 · 스위치), J1939.
- 수신 목록 열, 버스 부하 표시는 이번 자료로 확인 못 함.

### 3.5 Kvaser CanKing 7
- 무료. Windows x64, Linux x64 · ARM. Kvaser 장치와 Kvaser 가상 버스. 다른 PC 의 CanKing Service 에 이더넷으로 원격 연결.
- **Message Trace**: 시각 · ID · flag · DLC 로 정렬. **Fixed Position** 버튼으로 ID 별 고정, DBC 가 있으면 펼쳐서 신호. Δt = 같은 ID 의 이전 프레임과의 간격. Channel 드롭다운으로 채널 하나만, 수신만 · 송신만 보기. **줄당 바이트 수** 조절(긴 FD 프레임용). Pause · Clear. 열 필터(7.6).
- **Periodic Send**: 트래픽 발생기처럼 쓴다. 실행 중에 데이터와 설정을 바꿀 수 있다.
- **Bus Statistics**: 채널별 버스 부하, on-bus 여부, 값 지우기. 오류 프레임 개수 표시는 확인 못 함.
- 오류 프레임 생성, 기록과 재생(파일 형식은 확인 못 함), DBC, J1939 해석기, 다크 모드, CLI. 그래프는 Signal Plot 확장.

### 3.6 Intrepid Vehicle Spy 3
- 상용. neoVI 장치. 판별 가격 · OS 는 확인 못 함.
- **Messages view**: scrolling(모든 프레임, 최신이 아래) ↔ static(메시지마다 마지막 값). 원형 버퍼 + **필터를 통과한 것만 모으는 별도 버퍼**. 네트워크 · 메시지 · 데이터 종류로 거르는 필터 막대, 열마다 패턴 필터. 네트워크 · 메시지별 색. 신호 해석이 있으면 펼쳐서 신호 목록. static 에서 바뀌는 바이트 강조.
- **활동 색**: 더 이상 오지 않는 신호는 회색, 받은 신호는 잠깐 진한 빨강으로 깜박인다.
- 네트워크 · 노드 통계: 메시지 율, 버스 이용률.
- **Function Block**: capture(식으로 정한 조건의 pre/post 트리거), playback, script(보내기 · 기다리기 · 값 넣기 · 점프). 블록끼리 시작 · 정지. 더 복잡한 것은 C Code Interface.
- 그래프 패널(X-Y, Y-T), 계기. DB 는 DBC · UEF. 메모리만큼 이력 (100 만 개 이상).

### 3.7 TOSUN TSMaster
- 라이선스: 대부분 기능 무료 + 유료 라이선스가 따로 있다. 자료마다 표현이 달라 조건은 확인 못 함. OS 확인 못 함.
- 하드웨어 폭이 넓다: TOSUN, Vector, PEAK, Kvaser, Intrepid, ZLG, 그리고 candleLight · CANable · cantact 같은 오픈 하드웨어.
- CAN 통계 창 · 버스 부하, 송신 mini program, 부하 발생, 기록, 온라인 재생(파일 끌어 놓기), 그래프, 패널.
- DB 변환기(DBC · ARXML · DBF · SYM · XLS …). 스크립트 C/C++ · Python · MATLAB.
- 수신 화면의 세부(보기 전환, Δt 등)는 확인 못 함.

### 3.8 ZLG ZCANPRO
- ZLG CAN/CANFD 장치용 프로그램. 장치 매뉴얼은 "원시 데이터 송수신, 데이터 재생, 상위 프로토콜 해석" 이라고만 적는다.
- 상세 매뉴얼(ZCANPRO 用户手册)은 찾지 못했다. 나머지는 모두 **확인 못 함**. DBC 신호 기록 기능은 비공식 글에만 있어 넣지 않았다.

### 3.9 HMS Ixxat canAnalyser 3
- 상용. Ixxat 인터페이스 필요. OS · 가격 확인 못 함 (14 일 체험판). 아래는 HMS 의 판 비교표를 읽은 것이고, 표가 읽기 어려워 칸이 어긋났을 수 있다.
- **Mini**: 수신은 scroll 보기만, 송신은 미리 정한 5 개, 디스크 기록 최대 1 GB.
- **Lite**: 수신 overwrite + scroll, 수신 필터, 통계(버스 부하 · 오류 프레임), 값 범위 넘침 기록, 빈도 히스토그램, 기록 중 필터 · 트리거, 재생, sequencer, C# · VB.NET 스크립트, 신호 5 개까지 표시 · 그래프.
- **Standard**: 컨트롤러 64 개, DB 기반 신호 송신, 신호 제한 없음.
- 송신 모듈: 한 번 · 주기, 보낼 때마다 ID 나 데이터를 자동 증가. DB 는 CANdb · FIBEX · LDF · DIM. 버스 없이 기록 파일 분석.

### 3.10 SavvyCAN
- MIT, Qt. Windows · Linux · macOS(10.15+). GVRET 장치, Qt SerialBus 드라이버(SocketCAN · Vector · PEAK · TinyCAN), LAWICEL(slcan) CAN FD(V220). 장치 없이 파일만 열어도 된다.
- **주 화면**: Timestamp · ID · Ext · Dir · **Bus** · Len · Data 열. 시각은 초 · µs · 시계. **Overwrite 모드**(ID 별 최신 한 줄) + **Interpret Frames**(DBC 해석, 줄을 누르면 신호 펼침). 받은 ID 전체 목록에 체크로 거르기(All · None, 저장 · 불러오기). 오른쪽에 전체 개수 · 평균 fps. 자동 스크롤은 초당 4 번.
- **Sniffer**: 비트 단위로 바뀐 곳 표시, 시끄러운 비트를 notch(무시) · mute, 사라지지 않는 ID, 쉬는 바이트를 흐리게, 비트 보기.
- **Flow view**: ID 하나의 바이트 변화를 시간 순으로. 기준 값, 원하는 값으로 찾아가기.
- 그래프(DBC 신호 또는 직접 정한 비트 범위, 실시간), Playback, Custom Sender(조건 규칙 + 프레임 변형), 스크립트(`host` · `can` · `isotp` · `uds` 객체), ISO-TP 해석, UDS 스캔, Bisector, Fuzzing, 파일 비교.
- **파일**: 읽기 · 쓰기 — BusMaster, Microchip, CRTD, GVRET, CSV, Vector Trace(ASC), IXXAT Minilog, CAN-DO, Vehicle Spy. 읽기만 — candump/Kayak, PCAN Viewer(TRC), Wireshark SocketCAN PCAP. Bus 를 담지 못하는 형식은 bus 0 으로 읽는다.
- 버스 부하 표시는 확인 못 함.

### 3.11 cangaroo
- GPL-2.0, Qt. Linux · Windows. CANable / CANable 2(slcan, FD), candleLight(Windows), SocketCAN(Linux), PCAN(Windows), CANblaster(UDP).
- 실시간 필터, 자동 스크롤, Δt 보기, DBC 해석(signed · big-endian · mux), 표준 · FD 송신. CAN 상태 창(v0.2.0).
- 할 일 목록에만 있는 것: 오류 프레임 표시, 인터페이스 · 메시지별 색, ASC · BLF · MDF 가져오기/내보내기, 그래프.
- 여러 인터페이스 동시 사용과 aggregated 보기는 이번에 읽은 README 로는 확인 못 함 (`40-ui-design.md` 2절에 적힌 내용).

### 3.12 BUSMASTER
- GPL-3.0. Windows(도움말에는 2000 · XP · 7). PCAN-USB, ETAS ES581 등. 저장소 마지막 push 2023-07. 도움말 기준 CAN 2.0A/B, 1 Mbit/s 까지 (FD 는 확인 못 함).
- **Message 창**: append ↔ overwrite 전환. 시각 세 가지: System(PC 시계) · Absolute(연결부터) · Relative(scroll 에서는 직전 줄, overwrite 에서는 같은 ID 의 이전 프레임). ID 에 이름과 색을 붙이면 ID 대신 이름이 나온다. overwrite 에서 메시지를 펼쳐 신호의 raw · physical 값. **줄을 골라 바로 Send**. 열 순서 끌기 · 숨기기. 오류는 빨간 줄. 16/10 진 전환.
- 송신: 메시지 블록을 한 번 · 주기로, 시간 또는 키 트리거.
- 기록과 재생: Tx · Rx · 전체를 골라 재생, 여러 기록을 한 재생으로 합치기, 반복 재생 + 지연. 소프트웨어 필터와 하드웨어 필터 둘 다.
- 네트워크 통계, signal watch(신호만 따로 시각과 함께). ANSI C 로 노드 시뮬레이션(DLL). DB 편집기. 장치 여러 개는 프로그램을 여러 개 띄워서.

### 3.13 Wireshark (SocketCAN 캡처)
- Linux 에서 libpcap 이 `can*` · `vcan*` 인터페이스를 PF_CAN raw 소켓으로 연다 (LINKTYPE_CAN_SOCKETCAN). CAN FD 지원, CAN XL 은 2024 년 기준 아님.
- CAN 오류 프레임을 자세한 필드로 나눈다: ack, bus-off, lost arbitration(비트 번호), 컨트롤러 상태(rx/tx warning · passive · overflow), 프로토콜 오류 종류(bit0 · bit1 · form · stuff) 와 위치, 트랜시버 CAN-H/L.
- `can.bus_id` 필드, CANopen 해석기. 전용 CAN 화면(ID 별 보기 · 송신)은 없다.

### 3.14 Linux can-utils
- **candump**: 시각 `-t a`(절대) · `d`(직전과 차이) · `z`(시작부터) · `A`(날짜 포함), `-H` 하드웨어 시각. `-l` 파일 기록, `-L` 기록 형식으로 출력. 필터 `id:mask`, `id~mask`(반대), `#err_mask`(오류 종류), `j`(AND). `-e` 오류 프레임을 읽기 좋게. `any` 로 모든 인터페이스.
- **cansniffer**: ID 별 한 화면, 바뀐 비트 표시. 정한 시간(기본 5 s) 동안 안 온 ID 는 사라진다. 바뀐 표시는 1 s 유지. 비트 notch(`#`), ID/mask 로 넣고 빼기, 설정 파일 읽기/쓰기, 2 진 보기.
- **cangen**: 간격, ID · DLC · 데이터를 무작위 · 증가 · 고정으로, FD · BRS, 개수, 묶음 수.
- **canbusload**: `can0@500000[,2000000]` 처럼 비트레이트를 주면 수신 프레임으로 부하 계산. bit stuffing 은 최악 추정(기본) · 정확 계산(`-e`) · 빼기(`-i`). 막대 그래프(`-b`), 16 개 인터페이스.
- **canplayer**(재생), **asc2log** · **log2asc**(ASC ↔ candump log), slcand(slcan), ISO-TP · J1939 도구.

### 3.15 python-can viewer (`can.viewer`)
- 터미널 화면. 줄마다 ID 별 개수 · 처음부터의 시각 · 이전 프레임과의 간격 · 길이 · 데이터. 오류 프레임은 맨 위 빨간 줄.
- 단축키: `h` 바뀐 바이트 강조(파랑) · Space 일시정지 · `c` 지우기 · `s` 정렬 · 위아래 스크롤.
- `-d "100:<BHL:1:10.0:100.0"` 처럼 ID 마다 struct 형식 + 배율로 간단히 해석 (DBC 없이).
- 같은 라이브러리: `can.logger`(파일 크기로 나누기), `can.player`(시각 무시 · 최소 간격 · 긴 빈틈 건너뛰기 · 오류 프레임 포함). 파일 형식 asc · blf · csv · db(SQLite) · log(candump) · mf4 · trc, `.gz` 압축.

### 3.16 CANable / cantact-app
- GPL-3.0, Java. CANtact 와 LAWICEL(slcan) 장치. 트레이스 + 프레임별 최신 값 보기, 간단한 송신, JavaScript 스크립트, ISO-TP, candump 형식 저장.

## 4. 공통으로 기대하는 기능

거의 모든 도구에 있는 것. 사용자는 이것이 있다고 생각하고 연다.

1. **두 가지 수신 보기**: 시간 순(scroll · append · chronological) ↔ ID 별 한 줄(overwrite · fixed position · static). 이 앱은 U2 에서 했다.
2. **Δt**: 같은 ID 의 이전 프레임과의 간격 (CanKing, BUSMASTER overwrite, python-can). 보기마다 기준이 다를 수 있다 (BUSMASTER 는 scroll 에서 직전 줄).
3. **ID 별 개수 · 주기** (PCAN-View, python-can).
4. **화면 필터**: ID 목록 체크 또는 ID/mask. 여기에 채널 · Rx/Tx 로 거르기 (CanKing, Vehicle Spy).
5. **주기 송신 목록**: 줄마다 주기 · 켜기, 목록 저장/불러오기 (PCAN-View, CanKing, BUSMASTER, Ixxat).
6. **오류 표시**: 오류 프레임을 수신 표에 빨간 줄로 (BUSMASTER, python-can, CANalyzer, PCAN-View 기록), 버스 상태 · 오류 상태.
7. **버스 부하 %** (CANalyzer, PCAN-View, CanKing, Ixxat, Vehicle Spy, TSMaster, canbusload).
8. **기록 · 불러오기 · 재생**: 텍스트 형식 하나 이상(ASC · TRC · candump · CSV). 상용은 BLF · MF4 도.
9. **DBC 해석**: ID 별 보기에서 메시지를 펼쳐 신호 값. 무료 도구(PCAN-View · can-utils)만 없다.
10. **Pause · Clear**.

## 5. 가져올 만한 것

"단계" 는 넣을 곳. 우선순위는 분석에 실제로 얼마나 쓸모 있는지로 정했다.

### 5.1 수신 표 (U2 보강)

| # | 할 것 | 단계 | 우선 | 이유 |
|---|---|---|---|---|
| R1 | 오류 프레임 · 버스 상태 변화를 Trace 에 줄로 (빨강). 종류(stuff · form · ack · bit0 · bit1 · CRC), TEC/REC 를 Data 자리에 | U2 + 펌웨어 A3 · B7 | 높음 | 상용 · 오픈소스 모두 한다. 문제가 언제 났는지 프레임 사이에서 보인다 |
| R2 | "놓침 N" 줄: 펌웨어가 넘침을 알리면 그 자리에 표시 | U2 + 펌웨어 A2 | 높음 | 분석기는 놓친 것을 알아야 한다. PCAN-View 도 넘침을 보여 준다 |
| R3 | 채널 · Dir(Rx/Tx) 로 거르기 | U2 | 높음 | 여러 장치를 한 표에 섞는 앱이라 꼭 필요. CanKing · Vehicle Spy 가 한다 |
| R4 | Time 표시 방식: 절대 · 측정 시작부터 · 직전 줄과 차이 (candump `-t a/z/d`, BUSMASTER) | U2 | 중간 | 시간 순 보기에서 "직전 줄과의 간격" 은 버스 밀도 · 응답 시간 볼 때 자주 쓴다 |
| R5 | By ID 에서 정한 시간 동안 안 오는 ID 를 흐리게 (cansniffer timeout, Vehicle Spy 회색, SavvyCAN fade) | U2 | 중간 | 노드가 죽었는지 바로 보인다. 지우지 말고 흐리게만 |
| R6 | 바뀐 비트 무시(notch): 카운터 · CRC 바이트처럼 늘 바뀌는 비트를 강조에서 빼기 (cansniffer, SavvyCAN Sniffer) | U2 (새 항목) | 중간 | 역분석 때 진짜 바뀌는 곳만 남긴다 |
| R7 | FD 64 바이트용 줄당 바이트 수 (8 · 16 · 32) 또는 줄 접기 (CanKing) | U2 | 중간 | 64 바이트를 한 줄에 두면 열이 너무 길다 |
| R8 | 필터를 통과한 것만 따로 모으는 버퍼 (Vehicle Spy) — 숨긴 ID 때문에 링 버퍼가 빨리 안 밀리게 | U2 | 낮음 | 고부하에서 관심 ID 의 이력을 오래 남긴다 |
| R9 | ID 에 이름 · 색 붙이기 (BUSMASTER, Vehicle Spy) | U2 또는 U6 | 낮음 | DBC 없이도 읽기 쉽다. DBC 가 오면 이름은 거기서 |
| R10 | 열 숨기기 · 순서 바꾸기, 설정에 저장 (BUSMASTER) | U2 | 낮음 | 좁은 화면에서 쓸모 있다 |

### 5.2 송신 표 (U3)

| # | 할 것 | 단계 | 우선 | 이유 |
|---|---|---|---|---|
| T1 | 줄별 주기 송신, 실행 중 데이터 · 주기 바꾸기 (CanKing) | U3 · 펌웨어 B1 | 높음 | 거의 모든 도구가 한다. 멈추지 않고 값을 바꿔 ECU 반응을 본다 |
| T2 | Trace 줄에서 "송신 목록에 넣기" (BUSMASTER Send) | U3 | 높음 | 받은 프레임을 그대로 다시 보내는 일이 잦다 |
| T3 | 보낼 때마다 ID 또는 데이터 바이트 증가 (Ixxat, cangen `-I i` · `-D i`) | U3 | 중간 | 스캔 · 카운터 흉내에 쓴다. 구현이 작다 |
| T4 | 송신 실패 · 실제 나간 시각 표시 | U3 + 펌웨어 A4 | 중간 | one-shot 실패를 사용자가 모르면 분석을 잘못한다 |
| T5 | 간단한 sequence: 줄 순서대로, 줄마다 지연 (BUSMASTER 블록, Ixxat sequencer) | U3 이후 (새 항목) | 낮음 | 스크립트 없이 초기화 순서 같은 것을 재현 |
| T6 | 키 트리거 송신 (BUSMASTER) | U3 | 낮음 | 손으로 시험할 때 편하다 |

### 5.3 상태 줄 · 통계 (U4)

| # | 할 것 | 단계 | 우선 | 이유 |
|---|---|---|---|---|
| S1 | 채널별 버스 부하 %: 프레임 비트 수로 계산, stuffing 은 최악 추정이라고 적기 (canbusload) | U4 | 높음 | 어느 도구에나 있다. 100 % 를 넘을 수 있음을 툴팁에 |
| S2 | 채널별 버스 상태(active · warning · passive · bus-off) · TEC/REC · 놓친 수 | U4 + 펌웨어 A2 · A3 | 높음 | PCAN-View 수준의 최소 정보. 지금은 펌웨어가 안 보낸다 |
| S3 | 작은 Statistics 창: 채널별 RX/TX 개수 · fps · 오류 프레임 수 · 부하 최대값, 지우기 (CANalyzer, CanKing, Ixxat) | U4 · 펌웨어 B4 | 중간 | 상태 줄에 다 못 넣는다. 최대 부하는 순간값보다 쓸모 있다 |
| S4 | ID 별 주기의 최소 · 최대 · 지터 (By ID 열 또는 툴팁) | U2/U4 (새 항목) | 중간 | 주기 흔들림은 흔한 문제. 펌웨어 A1 의 µs 시각이 있어야 의미가 있다 |

### 5.4 기록 · 재생 (U5 · U6)

| # | 할 것 | 단계 | 우선 | 이유 |
|---|---|---|---|---|
| L1 | 기록 파일을 열면 같은 Trace/By ID 화면으로 보기 (CANalyzer Offline 모드, SavvyCAN) | U5 | 높음 | 현장에서 받은 기록을 사무실에서 같은 도구로 본다 |
| L2 | 디스크로 바로 기록: 기록 링 버퍼(기본 100 만 줄)와 별개로 측정 전체를 파일에 | U5 (새 항목) | 높음 | 링 버퍼만으로는 긴 시험을 못 남긴다. 상용은 모두 디스크 기록 |
| L3 | 쓰기: candump log · Vector ASC · CSV. 읽기: 여기에 PEAK TRC 추가 | U5 | 높음 (TRC 중간) | ASC · candump 는 거의 모든 도구가 읽는다. TRC 는 PCAN-View 사용자가 많다 |
| L4 | 기록에 채널 · 오류 프레임 · 놓침 이벤트도 남기기 | U5 | 중간 | SavvyCAN 은 bus 를 못 담는 형식을 bus 0 으로 읽는다. ASC · candump 는 채널 · 오류 프레임을 담을 수 있다 |
| L5 | 재생: 채널 대응, Rx/Tx 골라서, 시각 무시 · 긴 빈틈 건너뛰기 · 반복 (can.player, BUSMASTER) | U6 · 펌웨어 C4 | 중간 | 버그 재현에 자주 쓴다. PC 재생 지터가 문제면 보드 재생(C4) |
| L6 | 파일 크기 · 시간으로 기록 나누기 (can.logger `-s`) | U5 | 낮음 | 밤새 기록할 때 |
| L7 | BLF · MF4 읽기 | 하지 않음 (6절) 또는 나중 | 낮음 | 바이너리 · 압축 형식이라 크다. 필요하면 python-can 으로 ASC 로 바꿔 쓰게 안내 |

### 5.5 신호 해석 · 그래프 (U6)

| # | 할 것 | 단계 | 우선 | 이유 |
|---|---|---|---|---|
| D1 | DBC 를 읽어 By ID 줄을 펼쳐 신호 값 (CANalyzer Fixed Position, BUSMASTER, SavvyCAN Interpret) | U6 | 중간 | 상용 도구의 핵심. FD 64 바이트 · mux · big-endian 까지 (cangaroo 기준) |
| D2 | DBC 없이 간단 해석: ID 마다 "바이트 범위 · 형식 · 배율" (python-can `-d`, SavvyCAN 수동 신호) | U6 (새 항목) | 중간 | 자기 보드를 개발할 때는 DBC 가 없는 경우가 많다 |
| D3 | 신호 그래프 + 측정 정지 후 그래프 커서 ↔ Trace 줄 동기 (CANalyzer) | U6 | 낮음 | 쓸모는 크지만 작업이 크다. D1 · D2 다음 |
| D4 | 바이트 흐름 보기: ID 하나의 바이트 값을 시간 순 그래프로 (SavvyCAN Flow view) | U6 (새 항목) | 낮음 | DBC 없이 역분석할 때 좋다. D3 의 단순판 |

### 5.6 장치 · 펌웨어

| # | 할 것 | 단계 | 우선 | 이유 |
|---|---|---|---|---|
| H1 | MONITOR 모드(이미 프로토콜에 있음)를 채널 설정에서 "Listen only" 로 잘 보이게 | U1 보강 | 중간 | PCAN-View · SavvyCAN 이 따로 둔다. 남의 버스에 ACK 를 안 내는 게 분석기의 기본 |
| H2 | 보드 µs 시각(A1)을 Δt · 주기 · 기록 시각에 쓰기, 기록에 "PC 시각 / 보드 시각" 표시 | 펌웨어 A1 → U2 · U5 | 높음 | 상용 도구는 모두 하드웨어 시각 (candump `-H`, PCAN-View 100 µs) |
| H3 | 오류 프레임 일부러 만들기 (CanKing, canerrsim) | 새 항목 (펌웨어 C) | 낮음 | 다른 노드의 오류 처리 시험용. 쓰는 사람이 적다 |

## 6. 하지 않을 것

| 기능 | 하는 도구 | 하지 않는 이유 |
|---|---|---|
| 노드 · 네트워크 시뮬레이션, 자동 시험 · 보고서 | CANoe, BUSMASTER(C DLL), TSMaster | 별도 제품 수준. 작은 분석기의 목적이 아니다 |
| 범용 스크립트 언어 (CAPL · VBScript · JS · Python · C#) | 상용 거의 전부, SavvyCAN | 인터프리터 · API 유지가 크다. 자동화가 필요하면 python-can 을 쓰게 하고, 이 앱은 candump · ASC 로 주고받는다 |
| 계기판 · 사용자 패널 | PCAN-Explorer, Vehicle Spy, TSMaster | 그리기 작업이 크고 분석 정확도에 보탬이 적다 |
| 진단 (UDS · OBD-II · XCP/CCP 보정) | CANalyzer, Vehicle Spy, TSMaster, SavvyCAN UDS 스캔 | 프로토콜 스택이 따로 필요. CAN 프레임 분석에 집중한다 |
| Fuzzing | SavvyCAN | 실제 차량 · 장비를 망가뜨릴 수 있다 (SavvyCAN 문서도 위험하다고 적는다) |
| LIN · FlexRay · Ethernet · CAN XL | CANalyzer, PCAN-View(XL), TSMaster | 보드가 CAN FD 만 한다 |
| ARXML · FIBEX · LDF · SYM 등 DBC 밖 DB 형식 | CANalyzer, TSMaster, PCAN-Explorer | DBC 하나로 충분하다. 다른 형식은 변환 도구가 있다 |
| BLF · MF4 쓰기 | CANalyzer, python-can | 바이너리 형식 구현 · 시험 부담. ASC 로 Vector 쪽과 주고받을 수 있다 |
| 오실로스코프 · 아이 다이어그램 | CANalyzer Scope 옵션 | 전용 하드웨어가 필요 |
| 원격 장치 연결 (이더넷) | CanKing Service, SavvyCAN canlogserver | 나중에 SocketCAN 백엔드에서 socketcand 로 대신할 수 있다 |
| 측정 데이터 100 GB 급 이력 | CANalyzer | 디스크 기록(L2) + 파일 열기(L1)로 충분하다 |

## 7. 출처

읽은 날짜는 모두 2026-11-29.

- Vector CANalyzer 제품 페이지: https://www.vector.com/int/en/products/products-a-z/software/canalyzer/
- Vector CANoe 제품 페이지: https://www.vector.com/int/en/products/products-a-z/software/canoe/
- Vector, "CANoe/CANalyzer — Tools for comprehensive CAN Network Analysis and Test" (V1.53, 2016, ESA 발표 자료): https://indico.esa.int/event/162/contributions/1184/attachments/1162/1375/Analysis_and_Test_of_CAN_Applications.pdf
- PEAK PCAN-View: https://www.peak-system.com/products/software/analysis-software/pcan-view/?L=1 , https://www.peak-system.com/PCAN-View.242.0.html?&L=1
- PEAK PCAN-View 버전 기록 (Cycle Time · Count 정렬): https://www.peak-system.com/Software.188.0.html?L=1
- PEAK PCAN-Explorer 6 릴리스 정보: https://www.peak-system.com/support/software-information/pcan-explorer-6/version-6-release/
- PEAK PE6 Plotter Add-in: https://www.peak-system.com/products/software/analysis-software/pe6-plotter-add-in-6/
- Kvaser CanKing: https://www.kvaser.com/canking/
- Kvaser, Message Trace: https://www.kvaser.com/lesson/can-trace/
- Kvaser, CAN Periodic Send: https://kvaser.com/lesson/can-periodic-send/
- Kvaser, CAN Bus Statistics: https://kvaser.com/lesson/can-bus-statistics/
- Intrepid VSpy 3 Messages View: https://docs.intrepidcs.com/vspy-3-documentation/vehicle-spy-main-menus/main-menu-spy-networks/messages-view
- Intrepid VSpy 3 Specifications: https://docs.intrepidcs.com/vspy-3-documentation/vehicle-spy-introduction/vehicle-spy-specifications
- Intrepid VSpy 3 Function Blocks: https://docs.intrepidcs.com/vspy-3-documentation/vehicle-spy-main-menus/main-menu-scripting-and-automation/function-blocks
- TOSUN TSMaster (GitHub): https://github.com/TOSUN-Shanghai/TSMaster
- ASAM 제품 목록 TSMaster: https://www.asam.net/members/product-directory/detail/tsmaster
- ZLG USBCANFD 매뉴얼 (ZCANPRO 소개 쪽): https://manualslib.com/manual/2688448/Zlg-Usbcanfd-Series.html?page=17
- HMS canAnalyser 개요 · 판 비교: https://www.hms-networks.com/sw/cananlyser-overview
- SavvyCAN: https://github.com/collin80/SavvyCAN , https://github.com/collin80/SavvyCAN/releases
- SavvyCAN 문서: https://www.savvycan.com/docs/ , https://www.savvycan.com/docs/mainscreen.html
- cangaroo: https://github.com/normaldotcom/cangaroo
- BUSMASTER: https://github.com/rbei-etas/busmaster , https://rbei-etas.github.io/busmaster/
- BUSMASTER 도움말 원본 (`Documents/4 Help/topics/introduction.dita`, `message_window.dita`): https://github.com/rbei-etas/busmaster/tree/master/Documents/4%20Help/topics
- Wireshark CAN 표시 필터 목록: https://www.wireshark.org/docs/dfref/c/can.html
- Wireshark SocketCAN · CAN FD 토론: https://bugs.wireshark.org/bugzilla/show_bug.cgi?id=12687 , https://lists.wireshark.org/archives/wireshark-dev/202402/msg00004.html
- can-utils: https://github.com/linux-can/can-utils
- man 페이지: https://manpages.debian.org/testing/can-utils/candump.1.en.html , https://manpages.debian.org/testing/can-utils/cansniffer.1.en.html , https://manpages.debian.org/testing/can-utils/cangen.1.en.html , https://manpages.debian.org/testing/can-utils/canbusload.1.en.html
- python-can 스크립트 (viewer · logger · player): https://python-can.readthedocs.io/en/stable/scripts.html
- python-can 파일 입출력: https://python-can.readthedocs.io/en/stable/file_io.html
- cantact-app: https://github.com/linklayer/cantact-app

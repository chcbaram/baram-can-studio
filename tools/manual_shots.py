#!/usr/bin/env python3
"""사용 설명서(docs/manual) 그림 · README 화면을 다시 만든다. 화면을 고친 뒤 돌린다.

    cargo build -p baram-can-studio && python3 tools/manual_shots.py

- 앱의 캡처 모드(crates/app/src/dev.rs)로 찍는다. 빈 설정에서 찍도록 HOME 을 임시 폴더로 바꾼다
  (사용자 설정 · 채널 이름이 섞이지 않게). 캡처 모드는 장치 목록에 가상 장치만 둔다.
- 설명서는 한국어 · 밝은 테마 1440x900, README 화면은 영어 · 어두운 테마.
- 전체 화면은 반으로 줄이고, 부분 화면은 잘라서, 256 색으로 줄여 저장한다 (저장소가 무거워지지 않게).
- 잘라 내는 자리(CROPS)는 1440x900 화면의 점 좌표. 화면 배치가 바뀌면 그림을 보고 고친다.
- 필요: Pillow (`pip install pillow`).
"""
import os
import shutil
import subprocess
import sys
import tempfile

from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
APP = os.path.join(ROOT, "target", "debug", "baram-can-studio")
MANUAL = os.path.join(ROOT, "docs", "manual", "images")
README_IMG = os.path.join(ROOT, "docs", "images")
DEMO = {"BARAM_CAN_SCREENSHOT_DEMO": "1"}

# 이름 → 캡처 변수
SHOTS = {
    "overview": DEMO,
    "virtual": {"BARAM_CAN_SCREENSHOT_VIRTUAL": "1", "BARAM_CAN_SCREENSHOT_WAIT": "4"},
    "menu-channel": {**DEMO, "BARAM_CAN_SCREENSHOT_MENU": "Channel"},
    "menu-trace": {**DEMO, "BARAM_CAN_SCREENSHOT_MENU": "Trace"},
    "menu-view": {**DEMO, "BARAM_CAN_SCREENSHOT_MENU": "View"},
    "byid": {**DEMO, "BARAM_CAN_SCREENSHOT_SIGNALS": "1", "BARAM_CAN_SCREENSHOT_VIEW": "byid", "BARAM_CAN_SCREENSHOT_LOG": "0"},
    "find": {**DEMO, "BARAM_CAN_SCREENSHOT_VIEW": "trace+ids", "BARAM_CAN_SCREENSHOT_FIND": "123"},
    "marks": {**DEMO, "BARAM_CAN_SCREENSHOT_MARKS": "1", "BARAM_CAN_SCREENSHOT_LOG": "0", "BARAM_CAN_SCREENSHOT_SIZE": "1440x1500"},
    "transmit": {**DEMO, "BARAM_CAN_SCREENSHOT_TX": "1"},
    "capture": {**DEMO, "BARAM_CAN_SCREENSHOT_CAPTURE": "CAN1:100-2FF, ~7DF, CAN2:7E0:7F0"},
    "editor": {**DEMO, "BARAM_CAN_SCREENSHOT_SIGNALS": "1", "BARAM_CAN_SCREENSHOT_MENU": "Editor"},
    "graph": {"BARAM_CAN_SCREENSHOT_VIRTUAL": "1", "BARAM_CAN_SCREENSHOT_SIGNALS": "1", "BARAM_CAN_SCREENSHOT_LOG": "0",
              "BARAM_CAN_SCREENSHOT_WAIT": "12", "BARAM_CAN_SCREENSHOT_HOVER": "CAN1:210:speed"},
    "replay": {"BARAM_CAN_SCREENSHOT_OPEN": os.path.join(ROOT, "examples", "virtual-ecu.csv"),
               "BARAM_CAN_SCREENSHOT_SEEK": "6.5", "BARAM_CAN_SCREENSHOT_SIGNALS": "1"},
    "fw": {**DEMO, "BARAM_CAN_SCREENSHOT_FW": "releases"},  # 저장소 릴리스를 받는다 (인터넷 필요)
    "passive": {**DEMO, "BARAM_CAN_SCREENSHOT_BUS": "passive", "BARAM_CAN_SCREENSHOT_LOST": "37"},
}
FULL = ["overview", "virtual", "byid", "editor", "graph", "replay"]
# 출력 이름 → (찍은 것, (x0, y0, x1, y1) 점 좌표, 줄이는 비율)
CROPS = {
    "bus": ("overview", (0, 170, 330, 640), 0.75),
    "menu-channel": ("menu-channel", (0, 0, 560, 470), 0.75),
    "menu-trace": ("menu-trace", (0, 0, 560, 470), 0.75),
    "menu-view": ("menu-view", (0, 0, 560, 470), 0.75),
    "find": ("find", (330, 70, 1440, 500), 0.75),
    "transmit": ("transmit", (330, 480, 1440, 740), 0.75),
    "capture": ("capture", (330, 60, 1100, 450), 0.75),
    "fw": ("fw", (270, 95, 930, 510), 0.75),
    "passive-state": ("passive", (0, 525, 330, 615), 0.75),
    "statusbar": ("passive", (0, 874, 840, 900), 1.0),
}


def save(im, path):
    im.convert("RGB").quantize(colors=256, method=Image.Quantize.MEDIANCUT, dither=Image.Dither.NONE).save(
        path, optimize=True
    )


def take(out, env, lang="ko", theme="light", size="1440x900"):
    home = tempfile.mkdtemp()
    try:
        e = dict(os.environ, HOME=home, BARAM_CAN_SCREENSHOT=out, BARAM_CAN_SCREENSHOT_LANG=lang,
                 BARAM_CAN_SCREENSHOT_THEME=theme, BARAM_CAN_SCREENSHOT_SIZE=size)
        e.update(env)
        subprocess.run([APP], env=e, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=False, timeout=60)
    finally:
        shutil.rmtree(home, ignore_errors=True)
    return Image.open(out)


def main():
    if not os.path.exists(APP):
        sys.exit("먼저 cargo build -p baram-can-studio")
    os.makedirs(MANUAL, exist_ok=True)
    tmp = tempfile.mkdtemp()
    shots = {}
    for name, env in SHOTS.items():
        print("shot", name)
        shots[name] = take(os.path.join(tmp, name + ".png"), env)
    for name in FULL:
        im = shots[name]
        save(im.resize((im.width // 2, im.height // 2), Image.LANCZOS), os.path.join(MANUAL, name + ".png"))
    for out, (src, box, scale) in CROPS.items():
        c = shots[src].crop(tuple(v * 2 for v in box))
        save(c.resize((int(c.width * scale), int(c.height * scale)), Image.LANCZOS), os.path.join(MANUAL, out + ".png"))
    # 오류 줄: 빨간 글자(ERR 줄)가 처음 나오는 곳 근처
    im = shots["marks"].convert("RGB")
    px = im.load()
    red = next((y for y in range(0, im.height, 2) for x in range(700, im.width, 6)
                if px[x, y][0] > 180 and px[x, y][1] < 90 and px[x, y][2] < 90), None)
    if red is not None:
        y0 = max(0, red // 2 - 150)
        c = im.crop((660, y0 * 2, 2880, (y0 + 300) * 2))
        save(c.resize((int(c.width * 0.75), int(c.height * 0.75)), Image.LANCZOS), os.path.join(MANUAL, "marks.png"))
    # README: 영어 · 어두운 테마
    print("shot readme")
    hero = take(os.path.join(tmp, "hero.png"), {"BARAM_CAN_SCREENSHOT_VIRTUAL": "1", "BARAM_CAN_SCREENSHOT_SIGNALS": "1",
                "BARAM_CAN_SCREENSHOT_LOG": "0", "BARAM_CAN_SCREENSHOT_WAIT": "12", "BARAM_CAN_SCREENSHOT_VIEW": "byid"},
                lang="en", theme="dark")
    save(hero, os.path.join(README_IMG, "screenshot.png"))
    about = take(os.path.join(tmp, "about.png"), {"BARAM_CAN_SCREENSHOT_VIRTUAL": "1", "BARAM_CAN_SCREENSHOT_MENU": "About",
                 "BARAM_CAN_SCREENSHOT_WAIT": "3"}, lang="en", theme="dark", size="1280x800")
    save(about, os.path.join(README_IMG, "screenshot-about.png"))
    shutil.rmtree(tmp, ignore_errors=True)
    print("done:", MANUAL)


if __name__ == "__main__":
    main()

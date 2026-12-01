//! 앱 아이콘을 코드로 그린다 (그림 파일 없이). baram-term 과 같은 틀 — 둥근 창 · 위 막대 · 점 셋 · 테두리 ·
//! 어두운 바탕 — 에, 안쪽은 CAN 차동 파형 도트 그림 (CAN_H 초록은 위로, CAN_L 파랑은 아래로 벌어진다).
//!
//! - 실행 중: `main` 이 창 · Dock 아이콘으로 붙인다 (`rgba`).
//! - 배포: `baram-can-studio icon DIR` 이 PNG · `.icns` · `.ico` 를 쓴다. 꺼져 있는 앱의 Finder · 탐색기
//!   아이콘은 파일에 박힌 것을 보이므로 묶을 때 쓴다. 두 형식 다 PNG 를 그대로 담을 수 있어 다른 도구가 필요 없다
//!   (baram-term `icon.py` 와 같은 방식).

use std::path::Path;

type Rgb = [u8; 3];

const BG: Rgb = [22, 22, 26];
const BAR: Rgb = [48, 48, 54];
const BORDER: Rgb = [110, 110, 118];
const DOTS: [Rgb; 3] = [[255, 95, 86], [255, 189, 46], [39, 201, 63]];
const CAN_H: Rgb = [80, 230, 150];
const CAN_L: Rgb = [100, 180, 240];

/// 비트: R 쉬는 비트(두 선이 가운데로 모임), D 우성 비트(위아래로 벌어짐).
const BITS: &[u8] = b"RRRDDDRRDDRRRDDDRR";
/// 도트 그림의 줄 수: CAN_H 는 0(우성) · 2(쉼), CAN_L 은 4(쉼) · 6(우성).
const ROWS: usize = 7;

/// 도트 그림: 칸마다 None / CAN_H / CAN_L.
fn wave() -> Vec<[Option<Rgb>; ROWS]> {
    let mut cols = Vec::with_capacity(BITS.len());
    let mut prev = None;
    for &b in BITS {
        let mut col = [None; ROWS];
        let dominant = b == b'D';
        let (h, l) = if dominant { (0, 6) } else { (2, 4) };
        col[h] = Some(CAN_H);
        col[l] = Some(CAN_L);
        // 비트가 바뀌는 칸은 세로로 잇는다
        if prev.is_some_and(|p| p != b) {
            col[0..=2].fill(Some(CAN_H));
            col[4..=6].fill(Some(CAN_L));
        }
        prev = Some(b);
        cols.push(col);
    }
    cols
}

/// 둥근 사각형 안인가.
fn in_rrect(x: f32, y: f32, (x0, y0, x1, y1): (f32, f32, f32, f32), r: f32) -> bool {
    if x < x0 || x > x1 || y < y0 || y > y1 {
        return false;
    }
    let cx = x.clamp(x0 + r, x1 - r);
    let cy = y.clamp(y0 + r, y1 - r);
    (x - cx).powi(2) + (y - cy).powi(2) <= r * r
}

/// `size` × `size` RGBA (투명 바탕). 가장자리는 4 × 4 표본으로 부드럽게.
pub fn rgba(size: u32) -> Vec<u8> {
    let s = size as f32;
    let m = (s * 0.09).round();
    let r = (s * 0.17).round();
    let body = (m, m, s - m, s - m);
    let bw = s - 2.0 * m;
    let bar_h = (bw * 0.17).round();
    let line = (s / 96.0).floor().max(1.0);
    let inner = (m + line, m + line, s - m - line, s - m - line);
    let dot_r = (bar_h * 0.16).round().max(1.0);
    let dots: Vec<(f32, f32, Rgb)> = DOTS
        .iter()
        .enumerate()
        .map(|(i, &c)| (m + (bar_h * 0.55).round() + i as f32 * (dot_r * 3.0).round(), m + bar_h / 2.0, c))
        .collect();
    // 도트 그림: 막대 아래 자리 가운데, 둘레에 3 칸 여백
    let art = wave();
    let (area_w, area_h) = (bw, s - m - (m + bar_h));
    let unit = (area_w / (art.len() + 3) as f32).min(area_h / (ROWS + 3) as f32).floor();
    let ox = m + ((area_w - unit * art.len() as f32) / 2.0).floor();
    let oy = m + bar_h + ((area_h - unit * ROWS as f32) / 2.0).floor();

    let paint = |x: f32, y: f32| -> Option<Rgb> {
        if !in_rrect(x, y, body, r) {
            return None;
        }
        if !in_rrect(x, y, inner, (r - line).max(0.0)) {
            return Some(BORDER);
        }
        for &(cx, cy, c) in &dots {
            if (x - cx).powi(2) + (y - cy).powi(2) <= dot_r * dot_r {
                return Some(c);
            }
        }
        if y < m + bar_h {
            return Some(BAR);
        }
        let (gx, gy) = (((x - ox) / unit).floor(), ((y - oy) / unit).floor());
        if gx >= 0.0 && gy >= 0.0 && (gx as usize) < art.len() && (gy as usize) < ROWS {
            if let Some(c) = art[gx as usize][gy as usize] {
                return Some(c);
            }
        }
        Some(BG)
    };

    const N: usize = 4;
    let mut out = vec![0u8; (size * size * 4) as usize];
    for py in 0..size {
        for px in 0..size {
            let (mut acc, mut hit) = ([0u32; 3], 0u32);
            for sy in 0..N {
                for sx in 0..N {
                    let x = px as f32 + (sx as f32 + 0.5) / N as f32;
                    let y = py as f32 + (sy as f32 + 0.5) / N as f32;
                    if let Some(c) = paint(x, y) {
                        for k in 0..3 {
                            acc[k] += c[k] as u32;
                        }
                        hit += 1;
                    }
                }
            }
            let i = ((py * size + px) * 4) as usize;
            for k in 0..3 {
                out[i + k] = acc[k].checked_div(hit).unwrap_or(0) as u8;
            }
            out[i + 3] = (hit * 255 / (N * N) as u32) as u8;
        }
    }
    out
}

/// PNG 바이트.
pub fn png(size: u32) -> Vec<u8> {
    let mut buf = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut buf, size, size);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().expect("png header");
        w.write_image_data(&rgba(size)).expect("png data");
    }
    buf
}

/// macOS `.icns`: 크기별 PNG 를 담는다. ic04/ic05(16 · 32 1 배)는 PNG 가 아니라 빼고, 그 크기는 macOS 가 줄여 쓴다.
pub fn icns() -> Vec<u8> {
    const TYPES: [(&[u8; 4], u32); 8] = [
        (b"ic11", 32),
        (b"ic12", 64),
        (b"ic07", 128),
        (b"ic13", 256),
        (b"ic08", 256),
        (b"ic14", 512),
        (b"ic09", 512),
        (b"ic10", 1024),
    ];
    let mut body = Vec::new();
    for (kind, size) in TYPES {
        let p = png(size);
        body.extend_from_slice(kind);
        body.extend_from_slice(&(8 + p.len() as u32).to_be_bytes());
        body.extend_from_slice(&p);
    }
    let mut out = b"icns".to_vec();
    out.extend_from_slice(&(8 + body.len() as u32).to_be_bytes());
    out.extend_from_slice(&body);
    out
}

/// Windows `.ico`: 크기별 PNG 를 담는다.
pub fn ico() -> Vec<u8> {
    const SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];
    let pngs: Vec<Vec<u8>> = SIZES.iter().map(|&s| png(s)).collect();
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(pngs.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * pngs.len() as u32;
    for (&size, p) in SIZES.iter().zip(&pngs) {
        let side = (size % 256) as u8; // 256 은 0 으로 적는다
        out.extend_from_slice(&[side, side, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(p.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += p.len() as u32;
    }
    for p in &pngs {
        out.extend_from_slice(p);
    }
    out
}

/// `baram-can-studio icon DIR`: 배포용 아이콘 파일을 쓴다.
pub fn write_files(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("baram-can-studio.png"), png(1024))?;
    std::fs::write(dir.join("baram-can-studio.icns"), icns())?;
    std::fs::write(dir.join("baram-can-studio.ico"), ico())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_clear_middle_drawn() {
        let n = 64;
        let px = rgba(n);
        let at = |x: u32, y: u32| &px[((y * n + x) * 4) as usize..((y * n + x) * 4 + 4) as usize];
        assert_eq!(at(0, 0)[3], 0, "바깥 모서리는 투명");
        assert_eq!(at(n / 2, n - 12)[3], 255, "창 안은 불투명");
        // 파형 색이 어딘가에 있다
        let has = |c: Rgb| px.chunks(4).any(|p| p[..3] == c && p[3] == 255);
        assert!(has(CAN_H) && has(CAN_L));
    }

    #[test]
    fn containers_are_well_formed() {
        let i = icns();
        assert_eq!(&i[..4], b"icns");
        assert_eq!(u32::from_be_bytes(i[4..8].try_into().unwrap()) as usize, i.len());
        let o = ico();
        assert_eq!(&o[..4], &[0, 0, 1, 0]);
        assert_eq!(u16::from_le_bytes([o[4], o[5]]), 7);
    }
}

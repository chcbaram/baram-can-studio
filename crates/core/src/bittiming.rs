//! 비트 타이밍 계산: 비트레이트 + 샘플 포인트 → prescaler · seg1 · seg2 · SJW.
//! 장치가 알려 준 클럭 · 범위(`TimingConst`, 리눅스 `can_bittiming_const` 와 같은 항목) 안에서 고르므로
//! 컨트롤러 종류를 몰라도 된다. 고르는 순서: 비트레이트 오차 → 샘플 포인트 오차 → tq 가 많은 쪽 (샘플 포인트를 잘게).

use baram_can_proto::timing::{Limits, Phase};

/// 기본 샘플 포인트 (‰). nominal 은 87.5 % (CANopen CiA 301 권장, 펌웨어 표와 같음),
/// data 는 CiA 601-3 권장 범위에서 4M 이상 70 %, 그 밖 75 % (펌웨어 표와 같음).
pub const fn default_sp(bitrate: u32, data: bool) -> u16 {
    if !data {
        875
    } else if bitrate >= 4_000_000 {
        700
    } else {
        750
    }
}

/// 계산 결과: 값과 실제 비트레이트 · 샘플 포인트.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Calc {
    pub phase: Phase,
    pub bitrate: u32,
    /// ‰
    pub sp: u16,
}

/// `sp` 는 ‰ (0 이면 `default_sp`). 범위 안에 맞는 것이 없거나 비트레이트 오차가 1 % 를 넘으면 None
/// (발진기 오차까지 더하면 통신이 안 된다). 1 % 안에서 딱 맞지 않을 수 있다: 결과의 `bitrate` 를 본다.
pub fn calc(clock: u32, bitrate: u32, sp: u16, data: bool, l: &Limits) -> Option<Calc> {
    if bitrate == 0 || clock == 0 || !l.usable() {
        return None;
    }
    let want_sp = if sp == 0 { default_sp(bitrate, data) } else { sp } as i64;
    let inc = l.brp_inc.max(1) as u64;
    let tq_min = 1 + l.tseg1_min as u64 + l.tseg2_min as u64;
    let tq_max = 1 + l.tseg1_max as u64 + l.tseg2_max as u64;
    let mut best: Option<(u64, i64, Calc)> = None;
    for tq in (tq_min..=tq_max).rev() {
        // prescaler: 가장 가까운 값을 증가 단위에 맞춰
        let div = bitrate as u64 * tq;
        let raw = (clock as u64 + div / 2) / div;
        if raw == 0 {
            continue;
        }
        let min = l.brp_min.max(1) as u64;
        let brp = min + (raw.saturating_sub(min) + inc / 2) / inc * inc;
        if brp < min || brp > l.brp_max as u64 {
            continue;
        }
        let rate = clock as u64 / (brp * tq);
        let rate_err = rate.abs_diff(bitrate as u64);
        // 샘플 포인트: 동기 + seg1 = sp × tq (반올림), 범위에 맞춘다
        let s = ((want_sp as u64 * tq + 500) / 1000).clamp(2, tq - 1);
        let mut seg2 = (tq - s).clamp(l.tseg2_min as u64, l.tseg2_max as u64);
        let mut seg1 = tq - 1 - seg2;
        if seg1 < l.tseg1_min as u64 || seg1 > l.tseg1_max as u64 {
            seg1 = seg1.clamp(l.tseg1_min as u64, l.tseg1_max as u64);
            seg2 = tq - 1 - seg1;
            if seg2 < l.tseg2_min as u64 || seg2 > l.tseg2_max as u64 {
                continue;
            }
        }
        let phase = Phase {
            brp: brp as u16,
            seg1: seg1 as u16,
            seg2: seg2 as u16,
            // 다시 맞추기 폭은 넓게: seg2 까지 (규격 상한)
            sjw: (seg2 as u16).min(l.sjw_max).max(1),
        };
        let sp_act = phase.sample_point();
        let sp_err = (sp_act as i64 - want_sp).abs();
        let c = Calc { phase, bitrate: phase.bitrate(clock), sp: sp_act };
        // tq 를 큰 쪽부터 보므로 같으면 먼저 본 것(tq 가 많은 것)을 둔다
        if best.as_ref().is_none_or(|(e, se, _)| (rate_err, sp_err) < (*e, *se)) {
            best = Some((rate_err, sp_err, c));
        }
    }
    best.filter(|(e, _, _)| e * 100 <= bitrate as u64).map(|(_, _, c)| c)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FDCAN_N: Limits = Limits {
        tseg1_min: 2,
        tseg1_max: 256,
        tseg2_min: 2,
        tseg2_max: 128,
        sjw_max: 128,
        brp_min: 1,
        brp_max: 512,
        brp_inc: 1,
    };
    const FDCAN_D: Limits = Limits {
        tseg1_min: 1,
        tseg1_max: 32,
        tseg2_min: 1,
        tseg2_max: 16,
        sjw_max: 16,
        brp_min: 1,
        brp_max: 32,
        brp_inc: 1,
    };
    /// 예전 STM32 bxCAN (36 MHz): seg1 1 ~ 16, seg2 1 ~ 8, SJW 4, prescaler 1 ~ 1024
    const BXCAN: Limits = Limits {
        tseg1_min: 1,
        tseg1_max: 16,
        tseg2_min: 1,
        tseg2_max: 8,
        sjw_max: 4,
        brp_min: 1,
        brp_max: 1024,
        brp_inc: 1,
    };

    #[test]
    fn fdcan_80mhz() {
        // 1M 기본 87.5 %: 80 tq (÷1), 1 + 69 + 10
        let c = calc(80_000_000, 1_000_000, 0, false, &FDCAN_N).unwrap();
        assert_eq!((c.bitrate, c.sp), (1_000_000, 875));
        assert_eq!(c.phase, Phase { brp: 1, seg1: 69, seg2: 10, sjw: 10 });
        // 500K 87.5 %
        let c = calc(80_000_000, 500_000, 0, false, &FDCAN_N).unwrap();
        assert_eq!((c.bitrate, c.sp), (500_000, 875));
        // 500K 를 80 % 로
        assert_eq!(calc(80_000_000, 500_000, 800, false, &FDCAN_N).unwrap().sp, 800);
        // 표에 없는 800K: 87.5 % 는 tq 가 8 의 배수여야 하는데 80 MHz ÷ 800K = 100 이라 88 % 가 가장 가깝다
        let c = calc(80_000_000, 800_000, 0, false, &FDCAN_N).unwrap();
        assert_eq!((c.bitrate, c.sp), (800_000, 880));
        // data 2M 75 %: 40 tq (÷1), 5M 은 16 tq 에서 70 % 에 가장 가까운 68.75 %
        let c = calc(80_000_000, 2_000_000, 0, true, &FDCAN_D).unwrap();
        assert_eq!((c.bitrate, c.sp, c.phase.brp, c.phase.tq()), (2_000_000, 750, 1, 40));
        let c = calc(80_000_000, 5_000_000, 0, true, &FDCAN_D).unwrap();
        assert_eq!((c.bitrate, c.sp, c.phase.tq()), (5_000_000, 688, 16));
        // 고른 값은 늘 범위 안
        for br in [100_000u32, 125_000, 250_000, 333_333, 500_000, 666_666, 800_000, 1_000_000] {
            let c = calc(80_000_000, br, 0, false, &FDCAN_N).unwrap();
            assert!(FDCAN_N.fits(&c.phase), "{br} {c:?}");
        }
    }

    /// 다른 컨트롤러(범위가 좁은 bxCAN 36 MHz) 도 같은 계산으로: 500K 87.5 % = ÷9, 8 tq (1 + 6 + 1).
    /// 24 tq(÷3) 로는 seg1 이 20 이어야 해서 bxCAN 범위(16)를 넘는다
    #[test]
    fn other_controller() {
        let c = calc(36_000_000, 500_000, 0, false, &BXCAN).unwrap();
        assert_eq!((c.bitrate, c.sp), (500_000, 875));
        assert!(BXCAN.fits(&c.phase), "{c:?}");
        assert_eq!((c.phase.brp, c.phase.tq()), (9, 8));
        // prescaler 가 짝수만 되는 장치
        let even = Limits { brp_min: 2, brp_inc: 2, ..BXCAN };
        let c = calc(36_000_000, 500_000, 0, false, &even).unwrap();
        assert_eq!(c.phase.brp % 2, 0);
        assert!(even.fits(&c.phase));
        // 범위로는 못 만드는 속도
        assert!(calc(36_000_000, 5_000_000, 0, false, &BXCAN).is_none());
        // FD 가 없는 장치 (data 범위 0)
        assert!(calc(36_000_000, 2_000_000, 0, true, &Limits::default()).is_none());
    }
}

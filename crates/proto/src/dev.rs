//! 프로토콜 판 2: 장치 정보(`DEV_INFO` 0x0120)와 버스 상태(`CAN_ERR_INFO` 0x0113).
//! 규격: `docs/15-device-protocol.md` 4 절 · 6.2 절. 바이트 예시 시험은 규격의 9 절과 같다.

use crate::{need, rd_u16, rd_u32, CodecError};

/// 이 크레이트가 아는 프로토콜 판.
pub const PROTO_VERSION: u16 = 2;

/// `DEV_INFO.features` 비트.
pub mod feature {
    pub const FD: u32 = 1 << 0;
    pub const MODES: u32 = 1 << 1;
    pub const HW_FILTER: u32 = 1 << 2;
    pub const BUS_STATUS: u32 = 1 << 3;
    pub const LED: u32 = 1 << 4;
    pub const FW_UPDATE: u32 = 1 << 5;
    /// `CAN_OPEN` 다섯째 바이트 (자동 재전송 · bus-off 복구).
    pub const OPEN_FLAGS: u32 = 1 << 6;
    /// 정밀 수신: µs 시각 · 묶음 `CAN_RX` · `CAN_STAT`.
    pub const RX2: u32 = 1 << 7;
    /// 보드 주기 송신 (`DevInfo::periodic_slots` 개).
    pub const PERIODIC: u32 = 1 << 8;
    /// 송신 확인: RX2 로 열면 실제로 나간 프레임만 TX 레코드로 (PC 가 보낸 것 포함, 8.4).
    pub const TX_CONFIRM: u32 = 1 << 9;
    /// 비트 타이밍 직접 정하기 · 되읽기 · 범위 (`CAN_TIMING_*`, 8.5).
    pub const BIT_TIMING: u32 = 1 << 10;
}

/// `DEV_INFO` 응답 (92 B 이상, 뒤에 더 붙은 것은 무시).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DevInfo {
    pub proto: u16,
    pub channels: u8,
    /// 보드 주기 송신 슬롯 수 (`PERIODIC` 이 없으면 0).
    pub periodic_slots: u8,
    pub features: u32,
    pub can_clock: u32,
    pub uid: [u8; 12],
    pub model: [u8; 32],
    pub version: [u8; 32],
    pub fw_max: u32,
}

fn cstr(b: &[u8]) -> &str {
    let n = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    core::str::from_utf8(&b[..n]).unwrap_or("")
}

impl DevInfo {
    pub const LEN: usize = 92;

    pub fn decode(b: &[u8]) -> Result<Self, CodecError> {
        need(b, Self::LEN)?;
        let mut uid = [0u8; 12];
        uid.copy_from_slice(&b[12..24]);
        let mut model = [0u8; 32];
        model.copy_from_slice(&b[24..56]);
        let mut version = [0u8; 32];
        version.copy_from_slice(&b[56..88]);
        Ok(Self {
            proto: rd_u16(b, 0),
            channels: b[2],
            periodic_slots: b[3],
            features: rd_u32(b, 4),
            can_clock: rd_u32(b, 8),
            uid,
            model,
            version,
            fw_max: rd_u32(b, 88),
        })
    }

    pub fn has(&self, f: u32) -> bool {
        self.features & f != 0
    }
    pub fn model_str(&self) -> &str {
        cstr(&self.model)
    }
    pub fn version_str(&self) -> &str {
        cstr(&self.version)
    }
}

/// 버스 상태 16 B (요청 응답 · EVENT 같은 형식).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BusStatus {
    /// 0 ACTIVE, 1 WARNING, 2 PASSIVE, 3 BUS-OFF.
    pub state: u8,
    /// 마지막 오류 (nominal): 0 없음, 1 stuff, 2 form, 3 ack, 4 bit1, 5 bit0, 6 CRC.
    pub lec: u8,
    /// 마지막 오류 (FD data 구간).
    pub dlec: u8,
    pub tec: u16,
    pub rec: u16,
    pub bus_off: u32,
    pub errors: u32,
}

impl BusStatus {
    pub const LEN: usize = 16;

    pub fn decode(b: &[u8]) -> Result<Self, CodecError> {
        need(b, Self::LEN)?;
        Ok(Self {
            state: b[0],
            lec: b[1],
            dlec: b[2],
            tec: rd_u16(b, 4),
            rec: rd_u16(b, 6),
            bus_off: rd_u32(b, 8),
            errors: rd_u32(b, 12),
        })
    }

    pub fn encode(&self, out: &mut [u8]) -> Result<usize, CodecError> {
        crate::room(out, Self::LEN)?;
        out[0] = self.state;
        out[1] = self.lec;
        out[2] = self.dlec;
        out[3] = 0;
        out[4..6].copy_from_slice(&self.tec.to_le_bytes());
        out[6..8].copy_from_slice(&self.rec.to_le_bytes());
        out[8..12].copy_from_slice(&self.bus_off.to_le_bytes());
        out[12..16].copy_from_slice(&self.errors.to_le_bytes());
        Ok(Self::LEN)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packet::{encode, PacketType, Parser};
    use crate::{cmd, err};

    fn hex(s: &str) -> [u8; 128] {
        let mut out = [0u8; 128];
        for (i, h) in s.split_whitespace().enumerate() {
            out[i] = u8::from_str_radix(h, 16).unwrap();
        }
        out
    }

    /// 규격 9 절의 바이트와 같다.
    #[test]
    fn spec_bytes() {
        let mut buf = [0u8; 64];
        let n = encode(&mut buf, PacketType::Cmd, cmd::DEV_INFO, 0, &[]).unwrap();
        assert_eq!(&buf[..n], &hex("02 FD 00 20 01 00 00 00 00 E0")[..n]);
        let n = encode(&mut buf, PacketType::Resp, cmd::DEV_INFO, err::CMD_NO_CMD, &[]).unwrap();
        assert_eq!(&buf[..n], &hex("02 FD 01 20 01 23 00 00 00 BC")[..n]);

        let st = BusStatus { state: 2, lec: 3, dlec: 0, tec: 128, rec: 0, bus_off: 1, errors: 37 };
        let mut d = [0u8; 16];
        st.encode(&mut d).unwrap();
        let n = encode(&mut buf, PacketType::Event, cmd::CAN_ERR_INFO, 0, &d).unwrap();
        let want = hex("02 FD 02 13 01 00 00 10 00 02 03 00 00 80 00 00 00 01 00 00 00 25 00 00 00 30");
        assert_eq!(&buf[..n], &want[..n]);
        // 다시 읽기
        let mut p: Parser<64> = Parser::new();
        let mut got = None;
        for &b in &buf[..n] {
            if let Some(Ok(pk)) = p.push(b) {
                got = Some(BusStatus::decode(pk.data).unwrap());
            }
        }
        assert_eq!(got, Some(st));
    }

    /// CAN_OPEN 판 2: NORMAL · FD+BRS · 500K · 2M · 자동 재전송 (규격 9 절).
    #[test]
    fn open_with_flags() {
        use crate::can::{Bitrate, FrameFormat, Mode, OpenOpt};
        let o = OpenOpt {
            mode: Mode::Normal,
            frame: FrameFormat::FdBrs,
            baud: Bitrate::K500,
            baud_data: Bitrate::M2,
            retransmit: true,
            manual_recovery: false,
            rx2: false,
            timing: None,
        };
        let mut d = [0u8; 5];
        assert_eq!(o.encode_flags(&mut d).unwrap(), 5);
        let mut buf = [0u8; 32];
        let n = encode(&mut buf, PacketType::Cmd, cmd::CAN_OPEN, 0, &d).unwrap();
        assert_eq!(&buf[..n], &hex("02 FD 00 10 01 00 00 05 00 00 02 03 05 01 E0")[..n]);
        // 판 1 은 4 B 그대로
        assert_eq!(o.encode(&mut d).unwrap(), 4);
        // 맡긴 비트 타이밍으로 (bit3)
        let o = OpenOpt { timing: Some(Default::default()), rx2: true, ..o };
        o.encode_flags(&mut d).unwrap();
        assert_eq!(d[4], 0x01 | 0x04 | 0x08);
    }

    #[test]
    fn dev_info_decode() {
        let mut b = [0u8; 96];
        b[0..2].copy_from_slice(&2u16.to_le_bytes());
        b[2] = 1;
        b[4..8].copy_from_slice(&0x7Fu32.to_le_bytes());
        b[8..12].copy_from_slice(&80_000_000u32.to_le_bytes());
        b[24..37].copy_from_slice(b"STM32G4-FDCAN");
        b[56..65].copy_from_slice(b"V251205R1");
        b[88..92].copy_from_slice(&97280u32.to_le_bytes());
        let d = DevInfo::decode(&b).unwrap();
        assert_eq!((d.proto, d.channels, d.can_clock, d.fw_max), (2, 1, 80_000_000, 97280));
        assert!(d.has(feature::BUS_STATUS) && d.has(feature::OPEN_FLAGS));
        assert_eq!((d.model_str(), d.version_str()), ("STM32G4-FDCAN", "V251205R1"));
        assert!(DevInfo::decode(&b[..91]).is_err());
    }
}

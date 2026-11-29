//! 패킷 프레이밍.
//!
//! ```text
//! 0     1     2     3..4      5..6      7..8      9..9+N   9+N
//! STX0  STX1  TYPE  CMD(LE)   ERR(LE)   LEN(LE)   DATA     CHECKSUM
//! 0x02  0xFD
//! ```
//! CHECKSUM = STX0 부터 DATA 끝까지 바이트 합의 2의 보수 (하위 8비트).
//! 원본: `lib/cmd.py` `Cmd.send()`, `CmdThread.parsingPacket()`.

pub const STX0: u8 = 0x02;
pub const STX1: u8 = 0xFD;
/// STX0 ~ LEN 까지 9바이트.
pub const HEADER_LEN: usize = 9;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PacketType {
    Cmd,
    Resp,
    Event,
    Log,
    Ping,
    Can,
    Uart,
    Unknown(u8),
}

impl PacketType {
    pub const fn to_u8(self) -> u8 {
        match self {
            PacketType::Cmd => 0x00,
            PacketType::Resp => 0x01,
            PacketType::Event => 0x02,
            PacketType::Log => 0x03,
            PacketType::Ping => 0x04,
            PacketType::Can => 0x05,
            PacketType::Uart => 0x06,
            PacketType::Unknown(v) => v,
        }
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            0x00 => PacketType::Cmd,
            0x01 => PacketType::Resp,
            0x02 => PacketType::Event,
            0x03 => PacketType::Log,
            0x04 => PacketType::Ping,
            0x05 => PacketType::Can,
            0x06 => PacketType::Uart,
            v => PacketType::Unknown(v),
        }
    }
}

/// 파서 버퍼를 빌려 보는 패킷. 다음 `push` 전까지만 유효하다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Packet<'a> {
    pub ptype: PacketType,
    pub cmd: u16,
    pub err: u16,
    pub data: &'a [u8],
}

pub const fn encoded_len(data_len: usize) -> usize {
    HEADER_LEN + data_len + 1
}

fn checksum(bytes: &[u8]) -> u8 {
    let sum = bytes.iter().fold(0u8, |acc, b| acc.wrapping_add(*b));
    sum.wrapping_neg()
}

/// 패킷 하나를 `out` 에 쓴다. 쓴 바이트 수를 돌려준다.
pub fn encode(out: &mut [u8], ptype: PacketType, cmd: u16, err: u16, data: &[u8]) -> Result<usize, crate::CodecError> {
    if data.len() > u16::MAX as usize {
        return Err(crate::CodecError::Range);
    }
    let total = encoded_len(data.len());
    crate::room(out, total)?;
    out[0] = STX0;
    out[1] = STX1;
    out[2] = ptype.to_u8();
    out[3..5].copy_from_slice(&cmd.to_le_bytes());
    out[5..7].copy_from_slice(&err.to_le_bytes());
    out[7..9].copy_from_slice(&(data.len() as u16).to_le_bytes());
    out[HEADER_LEN..HEADER_LEN + data.len()].copy_from_slice(data);
    out[total - 1] = checksum(&out[..total - 1]);
    Ok(total)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseError {
    /// 체크섬 불일치. 원본의 ERR_CMD_CHECKSUM 에 해당.
    Checksum { expected: u8, got: u8 },
    /// LEN 이 파서 버퍼(N)보다 크다. 원본의 ERR_CMD_MAX_LENGTH 에 해당.
    TooLong { len: u16 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Stx0,
    Stx1,
    Type,
    CmdL,
    CmdH,
    ErrL,
    ErrH,
    LenL,
    LenH,
    Data,
    Checksum,
}

/// 바이트를 하나씩 넣는 상태 머신 파서. `N` 은 DATA 최대 길이 (원본 PC 쪽은 4096).
pub struct Parser<const N: usize> {
    state: State,
    sum: u8,
    ptype: u8,
    cmd: u16,
    err: u16,
    len: u16,
    index: usize,
    buf: [u8; N],
}

impl<const N: usize> Default for Parser<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> Parser<N> {
    pub const fn new() -> Self {
        Self { state: State::Stx0, sum: 0, ptype: 0, cmd: 0, err: 0, len: 0, index: 0, buf: [0; N] }
    }

    pub fn reset(&mut self) {
        self.state = State::Stx0;
    }

    /// 바이트 하나를 넣는다. 패킷이 끝나면 `Some` 을 돌려준다.
    pub fn push(&mut self, b: u8) -> Option<Result<Packet<'_>, ParseError>> {
        match self.state {
            State::Stx0 => {
                if b == STX0 {
                    self.sum = b;
                    self.state = State::Stx1;
                }
            }
            State::Stx1 => {
                if b == STX1 {
                    self.sum = self.sum.wrapping_add(b);
                    self.state = State::Type;
                } else if b == STX0 {
                    // 02 02 FD ... 처럼 STX0 가 겹쳐 와도 동기를 잃지 않게 한다 (원본과 다른 점).
                    self.sum = b;
                } else {
                    self.state = State::Stx0;
                }
            }
            State::Type => {
                self.add(b);
                self.ptype = b;
                self.state = State::CmdL;
            }
            State::CmdL => {
                self.add(b);
                self.cmd = b as u16;
                self.state = State::CmdH;
            }
            State::CmdH => {
                self.add(b);
                self.cmd |= (b as u16) << 8;
                self.state = State::ErrL;
            }
            State::ErrL => {
                self.add(b);
                self.err = b as u16;
                self.state = State::ErrH;
            }
            State::ErrH => {
                self.add(b);
                self.err |= (b as u16) << 8;
                self.state = State::LenL;
            }
            State::LenL => {
                self.add(b);
                self.len = b as u16;
                self.state = State::LenH;
            }
            State::LenH => {
                self.add(b);
                self.len |= (b as u16) << 8;
                if self.len as usize > N {
                    let len = self.len;
                    self.state = State::Stx0;
                    return Some(Err(ParseError::TooLong { len }));
                }
                self.index = 0;
                self.state = if self.len > 0 { State::Data } else { State::Checksum };
            }
            State::Data => {
                self.add(b);
                self.buf[self.index] = b;
                self.index += 1;
                if self.index == self.len as usize {
                    self.state = State::Checksum;
                }
            }
            State::Checksum => {
                self.state = State::Stx0;
                let expected = self.sum.wrapping_neg();
                if expected != b {
                    return Some(Err(ParseError::Checksum { expected, got: b }));
                }
                return Some(Ok(Packet {
                    ptype: PacketType::from_u8(self.ptype),
                    cmd: self.cmd,
                    err: self.err,
                    data: &self.buf[..self.len as usize],
                }));
            }
        }
        None
    }

    fn add(&mut self, b: u8) {
        self.sum = self.sum.wrapping_add(b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(ptype: PacketType, cmd: u16, err: u16, data: &[u8]) {
        let mut out = [0u8; 128];
        let n = encode(&mut out, ptype, cmd, err, data).unwrap();
        let mut p = Parser::<64>::new();
        let mut got = None;
        for (i, b) in out[..n].iter().enumerate() {
            if let Some(r) = p.push(*b) {
                assert_eq!(i, n - 1, "packet ended early");
                let pk = r.unwrap();
                assert_eq!(pk.ptype, ptype);
                assert_eq!(pk.cmd, cmd);
                assert_eq!(pk.err, err);
                assert_eq!(pk.data, data);
                got = Some(());
            }
        }
        assert!(got.is_some());
    }

    #[test]
    fn roundtrip_empty_and_data() {
        roundtrip(PacketType::Cmd, 0x0001, 0, &[]);
        roundtrip(PacketType::Can, 0x0112, 0x0021, &[1, 2, 3, 4, 5]);
        roundtrip(PacketType::Resp, 0xFFFF, 0xFFFF, &[0xFF; 64]);
    }

    /// Python 원본 Cmd.send(PKT_TYPE_CMD, 0x0001, 0, None, 0) 와 같은 바이트.
    #[test]
    fn known_bytes_read_version() {
        let mut out = [0u8; 16];
        let n = encode(&mut out, PacketType::Cmd, 0x0001, 0, &[]).unwrap();
        // 합 = 02+FD+00+01+00+00+00+00+00 = 0x100 -> 하위 8비트 0x00 -> 2의 보수 0x00
        assert_eq!(&out[..n], &[0x02, 0xFD, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
    }

    #[test]
    fn checksum_error_then_resync() {
        let mut out = [0u8; 32];
        let n = encode(&mut out, PacketType::Cmd, 0x0110, 0, &[1, 2, 3, 4]).unwrap();
        let mut bad = out;
        bad[n - 1] ^= 0x55;
        let mut p = Parser::<64>::new();
        let mut errs = 0;
        let mut oks = 0;
        for b in bad[..n].iter().chain(out[..n].iter()) {
            match p.push(*b) {
                Some(Err(ParseError::Checksum { .. })) => errs += 1,
                Some(Ok(_)) => oks += 1,
                _ => {}
            }
        }
        assert_eq!((errs, oks), (1, 1));
    }

    #[test]
    fn too_long_is_rejected() {
        let mut out = [0u8; 64];
        let n = encode(&mut out, PacketType::Cmd, 1, 0, &[0u8; 20]).unwrap();
        let mut p = Parser::<8>::new();
        let mut hit = false;
        for b in &out[..n] {
            if let Some(Err(ParseError::TooLong { len: 20 })) = p.push(*b) {
                hit = true;
            }
        }
        assert!(hit);
    }

    #[test]
    fn garbage_before_stx_and_double_stx0() {
        let mut out = [0u8; 32];
        let n = encode(&mut out, PacketType::Event, 7, 0, &[9]).unwrap();
        let mut stream = [0u8; 40];
        stream[..3].copy_from_slice(&[0x55, 0x02, 0x02]);
        stream[3..3 + n - 1].copy_from_slice(&out[1..n]); // 앞의 0x02 를 겹쳐 둔다
        let mut p = Parser::<16>::new();
        let mut ok = false;
        for b in &stream[..3 + n - 1] {
            if let Some(Ok(pk)) = p.push(*b) {
                assert_eq!(pk.data, &[9]);
                ok = true;
            }
        }
        assert!(ok);
    }
}

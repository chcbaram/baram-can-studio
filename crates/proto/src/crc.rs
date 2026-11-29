//! 펌웨어 이미지 CRC. 원본: `lib/util.py` `utilGetCrc()`.
//!
//! 다항식 0x8005, 초기값 0, 반사 없음, 최종 XOR 없음 (CRC-16/UMTS, 다른 이름 BUYPASS).
//! 원본 테이블의 첫 값들(0x0000, 0x8005, 0x800F, 0x000A, ...)과 같은 결과를 낸다.

const fn make_table() -> [u16; 256] {
    let mut t = [0u16; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = (i as u16) << 8;
        let mut k = 0;
        while k < 8 {
            crc = if crc & 0x8000 != 0 { (crc << 1) ^ 0x8005 } else { crc << 1 };
            k += 1;
        }
        t[i] = crc;
        i += 1;
    }
    t
}

pub const TABLE: [u16; 256] = make_table();

/// 이어서 계산할 수 있게 이전 값을 받는다. 처음에는 0.
pub fn update(mut crc: u16, data: &[u8]) -> u16 {
    for &b in data {
        let i = ((crc >> 8) ^ b as u16) & 0xFF;
        crc = (crc << 8) ^ TABLE[i as usize];
    }
    crc
}

pub fn crc16(data: &[u8]) -> u16 {
    update(0, data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_matches_python_head_and_tail() {
        assert_eq!(&TABLE[..8], &[0x0000, 0x8005, 0x800F, 0x000A, 0x801B, 0x001E, 0x0014, 0x8011]);
        assert_eq!(&TABLE[253..], &[0x820D, 0x8207, 0x0202]);
    }

    #[test]
    fn check_value() {
        // CRC-16/UMTS check 값
        assert_eq!(crc16(b"123456789"), 0xFEE8);
    }
}

//! 부트로더 명령 payload. 원본: `lib/cmd_boot.py`, `lib/down_firm.py`.
//!
//! 원본 Python 의 `pack("II", ...)`, `pack("64sI", ...)` 는 네이티브 정렬·바이트 순서지만
//! PC(x86/ARM)가 little-endian 이고 필드가 이미 4바이트 정렬이라 결과는 아래와 같다.

use crate::{need, rd_u32, room, CodecError};

/// 이미지 앞 1KB 는 태그 자리. 펌웨어 본체는 그 뒤에 쓴다.
pub const SIZE_TAG: u32 = 1024;
/// 이미지 안 버전 구조체 위치 (파일 오프셋).
pub const SIZE_VER: usize = 1024;
pub const VERSION_MAGIC: u32 = 0x5645_5220; // "VER "
pub const TAG_MAGIC: u32 = 0x5441_4720; // "TAG "
/// 원본이 한 번에 쓰는 크기.
pub const WRITE_CHUNK: usize = 256;
/// 이 문자열이 펌웨어 이름에 들어 있어야 올린다.
pub const FW_NAME_MATCH: &str = "STM32G4-FDCAN-FW";

/// `<I32s32sI>` 72바이트. magic, version, name, addr.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FirmVer {
    pub magic: u32,
    pub version: [u8; 32],
    pub name: [u8; 32],
    pub addr: u32,
}

impl FirmVer {
    pub const LEN: usize = 72;

    pub fn decode(b: &[u8]) -> Result<Self, CodecError> {
        need(b, Self::LEN)?;
        let mut version = [0u8; 32];
        let mut name = [0u8; 32];
        version.copy_from_slice(&b[4..36]);
        name.copy_from_slice(&b[36..68]);
        Ok(Self { magic: rd_u32(b, 0), version, name, addr: rd_u32(b, 68) })
    }

    pub fn version_str(&self) -> &str {
        cstr(&self.version)
    }

    pub fn name_str(&self) -> &str {
        cstr(&self.name)
    }
}

/// BOOT_CMD_VERSION 응답: FirmVer 3개 (boot, firm, update).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VersionResp {
    pub boot: FirmVer,
    pub firm: FirmVer,
    pub update: FirmVer,
}

impl VersionResp {
    pub const LEN: usize = FirmVer::LEN * 3;
    pub fn decode(b: &[u8]) -> Result<Self, CodecError> {
        need(b, Self::LEN)?;
        Ok(Self {
            boot: FirmVer::decode(&b[0..72])?,
            firm: FirmVer::decode(&b[72..144])?,
            update: FirmVer::decode(&b[144..216])?,
        })
    }
}

/// BOOT_CMD_FW_BEGIN: `64sI` 파일 이름(널 패딩) + 크기.
pub fn encode_begin(file_name: &str, size: u32, out: &mut [u8]) -> Result<usize, CodecError> {
    room(out, 68)?;
    out[..64].fill(0);
    let n = file_name.len().min(64);
    out[..n].copy_from_slice(&file_name.as_bytes()[..n]);
    out[64..68].copy_from_slice(&size.to_le_bytes());
    Ok(68)
}

/// BOOT_CMD_FW_ERASE: `II` addr, length.
pub fn encode_erase(addr: u32, len: u32, out: &mut [u8]) -> Result<usize, CodecError> {
    room(out, 8)?;
    out[..4].copy_from_slice(&addr.to_le_bytes());
    out[4..8].copy_from_slice(&len.to_le_bytes());
    Ok(8)
}

/// BOOT_CMD_FW_WRITE: `II` addr, length + data.
pub fn encode_write(addr: u32, data: &[u8], out: &mut [u8]) -> Result<usize, CodecError> {
    let total = 8 + data.len();
    room(out, total)?;
    out[..4].copy_from_slice(&addr.to_le_bytes());
    out[4..8].copy_from_slice(&(data.len() as u32).to_le_bytes());
    out[8..total].copy_from_slice(data);
    Ok(total)
}

/// 주소 0 에 쓰는 태그: `IIIII` magic, fw_addr, fw_size, fw_crc, tag_crc.
/// 원본은 tag_crc 를 0 으로 둔다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FirmTag {
    pub fw_addr: u32,
    pub fw_size: u32,
    pub fw_crc: u32,
    pub tag_crc: u32,
}

impl FirmTag {
    pub const LEN: usize = 20;
    pub fn encode(&self, out: &mut [u8]) -> Result<usize, CodecError> {
        room(out, Self::LEN)?;
        for (i, v) in [TAG_MAGIC, self.fw_addr, self.fw_size, self.fw_crc, self.tag_crc].iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        Ok(Self::LEN)
    }
}

/// 판 1 보드(DEV_INFO 없음)의 모델 이름과 이미지 최대 크기 (앱 자리 0x08006400 ~ 0x0801E000).
pub const V1_MODEL: &str = "STM32G4-FDCAN";
pub const V1_FW_MAX: u32 = 97_280;

/// 펌웨어 이미지가 이 보드에 맞지 않는 까닭.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageError {
    /// 판 정보(오프셋 1024 의 72 B)도 담지 못할 만큼 작다.
    TooSmall,
    /// 판 정보의 magic 이 `"VER "` 가 아니다 (펌웨어 `.bin` 이 아님).
    NoVersion,
    /// 이미지 이름이 보드 모델로 시작하지 않는다 (다른 보드의 펌웨어).
    WrongModel,
    /// 보드가 받을 수 있는 크기보다 크다.
    TooBig,
}

/// 올리기 전에 이미지를 본다: 판 정보가 있고, 이름이 `model` 로 시작하고, `max` 바이트 이하인지.
/// 맞으면 이미지의 판 정보를 돌려준다. (보드도 받은 뒤 크기 · CRC 를 다시 본다.)
pub fn check_image(img: &[u8], model: &str, max: u32) -> Result<FirmVer, ImageError> {
    if img.len() < SIZE_VER + FirmVer::LEN {
        return Err(ImageError::TooSmall);
    }
    let v = FirmVer::decode(&img[SIZE_VER..]).map_err(|_| ImageError::TooSmall)?;
    if v.magic != VERSION_MAGIC {
        return Err(ImageError::NoVersion);
    }
    if model.is_empty() || !v.name_str().starts_with(model) {
        return Err(ImageError::WrongModel);
    }
    if img.len() as u64 > max as u64 {
        return Err(ImageError::TooBig);
    }
    Ok(v)
}

fn cstr(b: &[u8]) -> &str {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    core::str::from_utf8(&b[..end]).unwrap_or("?")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn firmver_decode() {
        let mut b = [0u8; 72];
        b[..4].copy_from_slice(&VERSION_MAGIC.to_le_bytes());
        b[4..9].copy_from_slice(b"V1.00");
        b[36..52].copy_from_slice(b"STM32G4-FDCAN-FW");
        b[68..72].copy_from_slice(&0x0800_8000u32.to_le_bytes());
        let v = FirmVer::decode(&b).unwrap();
        assert_eq!(v.version_str(), "V1.00");
        assert_eq!(v.name_str(), FW_NAME_MATCH);
        assert_eq!(v.addr, 0x0800_8000);
    }

    #[test]
    fn image_checks() {
        let mut img = [0u8; 2048];
        assert_eq!(check_image(&img[..1000], V1_MODEL, V1_FW_MAX), Err(ImageError::TooSmall));
        assert_eq!(check_image(&img, V1_MODEL, V1_FW_MAX), Err(ImageError::NoVersion));
        img[1024..1028].copy_from_slice(&VERSION_MAGIC.to_le_bytes());
        img[1028..1037].copy_from_slice(b"V251205R1");
        img[1060..1076].copy_from_slice(b"STM32G4-FDCAN-FW");
        assert_eq!(check_image(&img, V1_MODEL, V1_FW_MAX).unwrap().version_str(), "V251205R1");
        assert_eq!(check_image(&img, "ESP32-CAN", V1_FW_MAX), Err(ImageError::WrongModel));
        assert_eq!(check_image(&img, V1_MODEL, 2000), Err(ImageError::TooBig));
    }

    #[test]
    fn begin_layout() {
        let mut out = [0xFFu8; 68];
        encode_begin("fw.bin", 0x1234, &mut out).unwrap();
        assert_eq!(&out[..6], b"fw.bin");
        assert!(out[6..64].iter().all(|&c| c == 0));
        assert_eq!(&out[64..], &[0x34, 0x12, 0, 0]);
    }
}

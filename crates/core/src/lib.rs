//! 화면과 상관없는 모델. PC 앱과 (나중에) MCU 화면이 같이 쓴다.
//!
//! - [`log::MsgLog`]: 송수신 메시지를 개수 제한 링 버퍼로 보관
//! - [`fmt`]: ID · 형식 · 데이터를 화면용 문자열로
//! - [`txlist`]: 송신 목록 한 줄과 16진 문자열 파싱
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod fmt;
pub mod log;
pub mod txlist;

pub use baram_can_proto as proto;

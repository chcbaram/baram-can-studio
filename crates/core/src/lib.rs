//! 화면과 상관없는 모델. PC 앱과 (나중에) MCU 화면이 같이 쓴다.
//!
//! - [`log::MsgLog`]: 송수신 메시지를 개수 제한 링 버퍼로 보관
//! - [`fmt`]: ID · 형식 · 데이터를 화면용 문자열로
//! - [`txlist`]: 송신 목록 한 줄과 16진 문자열 파싱
//! - [`busload`]: 프레임 비트 수(스터핑 포함) · 버스 점유 시간 · 1 초 부하
//! - [`logfile`]: 기록 파일 형식 CSV · candump · Vector ASC 쓰기 · 읽기
//! - [`signal`] · [`dbc`]: 신호 정의(비트 위치 · 엔디언 · 배율)로 물리값 해석, DBC 읽기 · 쓰기
//! - [`stats`]: ID 별 개수 · 주기 · 바뀐 바이트 (By ID 보기, Δt)
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod bittiming;
pub mod busload;
pub mod capfilter;
pub mod dbc;
pub mod fmt;
pub mod log;
pub mod logfile;
pub mod signal;
pub mod stats;
pub mod txlist;

pub use baram_can_proto as proto;

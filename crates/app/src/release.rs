//! 펌웨어 릴리스 받기 (GitHub). 업데이트 창에서 누를 때만, 화면 스레드가 아닌 스레드에서 부른다 (막히는 I/O).
//!
//! - 모델 → 저장소는 아래 표 (`DEV_INFO.model`, 판 1 보드는 `STM32G4-FDCAN`).
//! - 릴리스마다 태그 · 제목 · 노트(본문) · 날짜 · pre-release 와, 첨부 중 이 모델의 펌웨어 `.bin` 하나를 고른다:
//!   이름이 모델(소문자)로 시작하고 `.bin` 으로 끝나며 `boot` 가 들어 있지 않은 것 (예: `stm32g4-fdcan-fw.bin`).
//! - 받은 파일도 직접 고른 파일과 똑같이 검사한다 (`boot::check_image`). 요청에 사용자 정보는 넣지 않는다.

use std::time::Duration;

use serde_json::Value;

/// 모델 → GitHub 저장소 (`owner/repo`).
const REPOS: &[(&str, &str)] = &[("STM32G4-FDCAN", "chcbaram/stm32g4-fdcan")];

/// 오류 대신 돌려주는 말: 인터넷에 닿지 않음 (이름 찾기 · 연결 · 시간 초과). 화면이 알아듣기 쉬운 글로 바꾼다.
pub const OFFLINE: &str = "offline";
/// GitHub 요청 한도에 걸림 (인증 없이 시간당 60 번).
pub const LIMIT: &str = "limit";

fn net_err(e: ureq::Error) -> String {
    match e {
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed | ureq::Error::Timeout(_) | ureq::Error::Io(_) => {
            OFFLINE.into()
        }
        ureq::Error::StatusCode(403 | 429) => LIMIT.into(),
        other => other.to_string(),
    }
}

/// 펌웨어 이미지 최대 크기보다 넉넉히 (이보다 크면 받지 않는다).
const MAX_DOWNLOAD: u64 = 4 * 1024 * 1024;

pub fn repo_for(model: &str) -> Option<&'static str> {
    REPOS.iter().find(|(m, _)| m.eq_ignore_ascii_case(model)).map(|(_, r)| *r)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub tag: String,
    pub title: String,
    pub notes: String,
    /// `2026-12-05` (발행일).
    pub date: String,
    pub prerelease: bool,
    /// 릴리스 페이지 (브라우저로 볼 때).
    pub page: String,
    /// 이 모델의 펌웨어. 없으면 목록에는 보이되 받을 수 없다.
    pub asset: Option<Asset>,
}

fn agent() -> ureq::Agent {
    // ring 을 암호 모듈로 (한 번만, 이미 있으면 그대로). ring 은 양자 내성 키 교환이 없어 deprecated 로
    // 표시되지만 공개 릴리스 정보를 받는 데는 문제가 없고, aws-lc 처럼 C 빌드 도구가 필요 없다.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        // 인터넷이 없으면 빨리 포기한다
        .timeout_connect(Some(Duration::from_secs(5)))
        .user_agent("baram-can-studio")
        .build()
        .into()
}

/// 저장소의 릴리스 목록 (최근 것부터, 최대 20 개).
pub fn fetch(repo: &str, model: &str) -> Result<Vec<Release>, String> {
    let url = format!("https://api.github.com/repos/{repo}/releases?per_page=20");
    let body = agent()
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(net_err)?
        .body_mut()
        .read_to_string()
        .map_err(net_err)?;
    parse(&body, model)
}

/// 첨부 파일 받기.
pub fn download(url: &str) -> Result<Vec<u8>, String> {
    agent()
        .get(url)
        .header("Accept", "application/octet-stream")
        .call()
        .map_err(net_err)?
        .body_mut()
        .with_config()
        .limit(MAX_DOWNLOAD)
        .read_to_vec()
        .map_err(net_err)
}

/// GitHub 응답(JSON 배열) → 릴리스 목록. 초안은 뺀다.
pub fn parse(json: &str, model: &str) -> Result<Vec<Release>, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let list = v.as_array().ok_or_else(|| v["message"].as_str().unwrap_or("unexpected reply").to_string())?;
    let model = model.to_ascii_lowercase();
    let s = |r: &Value, k: &str| r[k].as_str().unwrap_or("").to_string();
    Ok(list
        .iter()
        .filter(|r| r["draft"] != Value::Bool(true))
        .map(|r| {
            let asset = r["assets"].as_array().and_then(|a| {
                a.iter()
                    .find(|x| {
                        let n = x["name"].as_str().unwrap_or("").to_ascii_lowercase();
                        n.starts_with(&model) && n.ends_with(".bin") && !n.contains("boot")
                    })
                    .map(|x| Asset {
                        name: s(x, "name"),
                        url: s(x, "browser_download_url"),
                        size: x["size"].as_u64().unwrap_or(0),
                    })
            });
            Release {
                tag: s(r, "tag_name"),
                title: s(r, "name"),
                notes: s(r, "body").replace("\r\n", "\n"),
                date: s(r, "published_at").chars().take(10).collect(),
                prerelease: r["prerelease"] == Value::Bool(true),
                page: s(r, "html_url"),
                asset,
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 실제 GitHub 에서 받아 본다 (네트워크가 필요해서 기본으로는 건너뛴다).
    #[test]
    #[ignore = "network"]
    fn live_fetch_and_download() {
        let r = fetch("chcbaram/stm32g4-fdcan", "STM32G4-FDCAN").unwrap();
        for x in &r {
            eprintln!("  {} {} asset={:?}", x.tag, x.date, x.asset.as_ref().map(|a| &a.name));
        }
        let with_fw = r.iter().find(|x| x.asset.is_some()).expect("a release with firmware");
        eprintln!(
            "{} {} {} pre={}",
            with_fw.tag,
            with_fw.date,
            with_fw.asset.as_ref().unwrap().name,
            with_fw.prerelease
        );
        let img = download(&with_fw.asset.as_ref().unwrap().url).unwrap();
        let v = baram_can_proto::boot::check_image(&img, "STM32G4-FDCAN", baram_can_proto::boot::V1_FW_MAX).unwrap();
        eprintln!("downloaded {} bytes, image {}", img.len(), v.version_str());
    }

    #[test]
    fn picks_firmware_asset() {
        let json = r#"[
          {"tag_name":"V251205R3","name":"V251205R3","body":"펌웨어\r\n- V251205R3","published_at":"2026-12-05T13:41:24Z",
           "prerelease":true,"draft":false,"assets":[
             {"name":"stm32g4-fdcan-fw.hex","browser_download_url":"https://x/hex","size":2},
             {"name":"stm32g4-fdcan-boot.bin","browser_download_url":"https://x/boot","size":3},
             {"name":"stm32g4-fdcan-fw.bin","browser_download_url":"https://x/fw","size":80880}]},
          {"tag_name":"draft","draft":true,"assets":[]},
          {"tag_name":"FDCAN-GUI","name":"GUI","body":"","published_at":"2023-07-23T04:03:46Z","assets":[]}
        ]"#;
        let r = parse(json, "STM32G4-FDCAN").unwrap();
        assert_eq!(r.len(), 2, "draft is skipped");
        assert_eq!(r[0].date, "2026-12-05");
        assert!(r[0].prerelease);
        assert_eq!(r[0].notes, "펌웨어\n- V251205R3");
        let a = r[0].asset.as_ref().unwrap();
        assert_eq!((a.name.as_str(), a.size), ("stm32g4-fdcan-fw.bin", 80880));
        assert_eq!(r[1].asset, None);
        // 다른 모델의 파일은 고르지 않는다
        assert!(parse(json, "ESP32-CAN").unwrap()[0].asset.is_none());
        // 오류 응답 (예: 요청 한도)
        assert_eq!(parse(r#"{"message":"API rate limit exceeded"}"#, "x"), Err("API rate limit exceeded".into()));
        assert_eq!(repo_for("stm32g4-fdcan"), Some("chcbaram/stm32g4-fdcan"));
    }
}

//! 외부 제어 (`baram-can-studio ctl`): 떠 있는 창을 다른 프로그램(Claude Code 같은 AI · 스크립트)이 다룬다.
//!
//! 창마다 로컬 소켓을 하나 연다. 연결 하나에 JSON 한 줄 요청 → JSON 한 줄 응답 (여러 번 주고받을 수 있다).
//! 요청은 화면 스레드가 처리한다 (`app::ctl_api`): 화면이 쓰는 기록 · 채널 · 신호 정의를 그대로 쓰고, 한 일은
//! 사용자 화면에도 그대로 보인다. 기다리는 요청(`wait`, `send` 의 `reply`)만 연결 스레드가 짧게 나눠 묻는다.
//!
//! | OS | 위치 | 보호 |
//! |---|---|---|
//! | macOS · Linux | `~/.baram-can-studio/ctl/<pid>.sock` (유닉스 소켓) | 소켓 0600, 폴더 0700: 같은 사용자만 |
//! | Windows | 127.0.0.1 의 임의 TCP 포트. 포트와 토큰은 `~/.baram-can-studio/ctl/<pid>.json` | 로컬만 듣고 요청마다 토큰 확인 |
//!
//! `BARAM_CAN_CTL_DIR` 로 폴더를 바꾼다 (시험용). 자세한 것은 `docs/60-external-control.md`.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

/// 화면 스레드에 넘기는 요청 하나와 답을 돌려줄 곳.
pub struct Req {
    pub body: Value,
    pub reply: Sender<Value>,
}

/// 소켓 폴더.
pub fn dir() -> PathBuf {
    if let Some(d) = std::env::var_os("BARAM_CAN_CTL_DIR") {
        return PathBuf::from(d);
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).unwrap_or_default();
    PathBuf::from(home).join(".baram-can-studio").join("ctl")
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// 프로세스가 살아 있나 (남은 소켓을 지울 때). 알 수 없으면 살아 있다고 본다.
fn alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        // kill(pid, 0): 신호를 보내지 않고 있는지만 본다
        extern "C" {
            fn kill(pid: i32, sig: i32) -> i32;
        }
        // SAFETY: 신호 0 은 아무것도 하지 않는다
        unsafe { kill(pid as i32, 0) == 0 }
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        true
    }
}

/// 주인이 없는 소켓 · 정보 파일을 지운다.
pub fn clean_stale() {
    let Ok(rd) = std::fs::read_dir(dir()) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let pid = p.file_stem().and_then(|s| s.to_str()).and_then(|s| s.parse::<u32>().ok());
        if let Some(pid) = pid {
            if pid != std::process::id() && !alive(pid) {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
}

// ───────────────────────────── 서버 (창 쪽)

/// 창이 여는 서버. 지우면 소켓 파일도 지운다.
pub struct Server {
    pub rx: Receiver<Req>,
    /// 마지막 요청 시각 (유닉스 ms). 상태 줄의 `CTL` 표시.
    pub last: Arc<AtomicU64>,
    files: Vec<PathBuf>,
}

impl Drop for Server {
    fn drop(&mut self) {
        for f in &self.files {
            let _ = std::fs::remove_file(f);
        }
    }
}

impl Server {
    /// 최근 3 초 안에 외부 요청이 있었나.
    pub fn active(&self) -> bool {
        now_ms().saturating_sub(self.last.load(Ordering::Relaxed)) < 3000
    }
}

/// 소켓을 열고 듣기 시작한다. 실패하면 이유.
pub fn start(ctx: eframe::egui::Context) -> Result<Server, String> {
    let d = dir();
    std::fs::create_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700));
    }
    clean_stale();
    let (tx, rx) = channel::<Req>();
    let last = Arc::new(AtomicU64::new(0));
    let pid = std::process::id();
    #[cfg(unix)]
    let files = {
        use std::os::unix::fs::PermissionsExt;
        use std::os::unix::net::UnixListener;
        let path = d.join(format!("{pid}.sock"));
        let _ = std::fs::remove_file(&path);
        let l = UnixListener::bind(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        let (tx, last, ctx) = (tx.clone(), last.clone(), ctx.clone());
        std::thread::Builder::new()
            .name("ctl".into())
            .spawn(move || {
                for s in l.incoming().flatten() {
                    let (tx, last, ctx) = (tx.clone(), last.clone(), ctx.clone());
                    let r = s.try_clone();
                    std::thread::spawn(move || {
                        if let Ok(r) = r {
                            serve(BufReader::new(r), s, None, &tx, &last, &ctx);
                        }
                    });
                }
            })
            .map_err(|e| e.to_string())?;
        vec![path]
    };
    #[cfg(not(unix))]
    let files = {
        use std::net::TcpListener;
        let l = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        let port = l.local_addr().map_err(|e| e.to_string())?.port();
        // 토큰: 시각 · pid · 주소로 만든 64 비트 두 개 (같은 PC 의 다른 사용자가 맞히기 어렵게)
        let token = {
            use std::hash::{BuildHasher, Hasher};
            let mut out = String::new();
            for i in 0..2u64 {
                let mut h = std::collections::hash_map::RandomState::new().build_hasher();
                h.write_u64(now_ms() ^ i);
                h.write_u32(pid);
                out.push_str(&format!("{:016x}", h.finish()));
            }
            out
        };
        let path = d.join(format!("{pid}.json"));
        std::fs::write(&path, json!({"port": port, "token": token}).to_string())
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let (tx, last, ctx) = (tx.clone(), last.clone(), ctx.clone());
        std::thread::Builder::new()
            .name("ctl".into())
            .spawn(move || {
                for s in l.incoming().flatten() {
                    let (tx, last, ctx, token) = (tx.clone(), last.clone(), ctx.clone(), token.clone());
                    let r = s.try_clone();
                    std::thread::spawn(move || {
                        if let Ok(r) = r {
                            serve(BufReader::new(r), s, Some(token), &tx, &last, &ctx);
                        }
                    });
                }
            })
            .map_err(|e| e.to_string())?;
        vec![path]
    };
    Ok(Server { rx, last, files })
}

/// 화면 스레드에 묻고 답을 기다린다 (화면이 멈춰 있어도 깨운다).
fn ask(tx: &Sender<Req>, ctx: &eframe::egui::Context, body: Value) -> Value {
    let (rtx, rrx) = channel();
    if tx.send(Req { body, reply: rtx }).is_err() {
        return err("internal", "window is closing");
    }
    ctx.request_repaint();
    rrx.recv_timeout(Duration::from_secs(5)).unwrap_or_else(|_| err("busy", "the window did not answer in 5 s"))
}

pub fn err(code: &str, msg: impl Into<String>) -> Value {
    json!({"ok": false, "error": code, "message": msg.into()})
}

/// 연결 하나: 줄마다 요청 하나.
fn serve(
    r: impl BufRead,
    mut w: impl Write,
    token: Option<String>,
    tx: &Sender<Req>,
    last: &AtomicU64,
    ctx: &eframe::egui::Context,
) {
    for line in r.lines() {
        let Ok(line) = line else { return };
        if line.trim().is_empty() {
            continue;
        }
        last.store(now_ms(), Ordering::Relaxed);
        let resp = match serde_json::from_str::<Value>(&line) {
            Err(e) => err("bad_request", e.to_string()),
            Ok(req) if token.as_deref().is_some_and(|t| req["token"].as_str() != Some(t)) => err("denied", "bad token"),
            Ok(req) => handle(req, tx, ctx),
        };
        last.store(now_ms(), Ordering::Relaxed);
        if writeln!(w, "{resp}").and_then(|_| w.flush()).is_err() {
            return;
        }
    }
}

/// 기다리는 요청은 여기서 나눠 묻고, 나머지는 화면 스레드로 그대로.
fn handle(req: Value, tx: &Sender<Req>, ctx: &eframe::egui::Context) -> Value {
    let cmd = req["cmd"].as_str().unwrap_or("").to_string();
    match cmd.as_str() {
        "wait" => {
            let since = req["since"].as_u64();
            wait(&req, since, tx, ctx, json!({"cmd": "wait"}))
        }
        "send" if req.get("reply").is_some_and(|r| !r.is_null()) => {
            let sent = ask(tx, ctx, req.clone());
            if sent["ok"] != json!(true) {
                return sent;
            }
            let mut w = req["reply"].clone();
            if let Some(o) = w.as_object_mut() {
                o.entry("timeout").or_insert(req["timeout"].clone());
                o.entry("decode").or_insert(req["decode"].clone());
            }
            wait(&w, sent["mark"].as_u64(), tx, ctx, sent)
        }
        _ => ask(tx, ctx, req),
    }
}

/// `since` 뒤에 조건에 맞는 프레임이 올 때까지 (기본 1 초, 최대 60 초). `base` 에 결과를 덧붙여 돌려준다.
fn wait(req: &Value, since: Option<u64>, tx: &Sender<Req>, ctx: &eframe::egui::Context, base: Value) -> Value {
    let timeout = req["timeout"].as_f64().unwrap_or(1.0).clamp(0.0, 60.0);
    let end = Instant::now() + Duration::from_secs_f64(timeout);
    let mut since = since;
    loop {
        let mut q = json!({
            "cmd": "read", "first": true, "since": since,
            "id": req["id"], "ch": req["ch"], "dir": req.get("dir").cloned().unwrap_or(json!("rx")),
            "decode": req["decode"],
        });
        if since.is_none() {
            // 처음 묻기: 지금 끝부터 (이미 받은 것은 보지 않는다)
            q["since_now"] = json!(true);
        }
        let r = ask(tx, ctx, q);
        if r["ok"] != json!(true) {
            return r;
        }
        let mut out = base.clone();
        if let Some(f) = r["frames"].as_array().and_then(|a| a.first()) {
            out["ok"] = json!(true);
            out["frame"] = f.clone();
            out["mark"] = r["mark"].clone();
            return out;
        }
        since = r["mark"].as_u64();
        if Instant::now() >= end {
            let mut e = err("timeout", format!("no matching frame in {timeout} s"));
            e["mark"] = r["mark"].clone();
            if base.get("sent").is_some() {
                e["sent"] = base["sent"].clone();
            }
            return e;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

// ───────────────────────────── 클라이언트 (`baram-can-studio ctl ...`)

/// 열린 창 하나에 붙은 연결.
struct Conn {
    pid: u32,
    r: Box<dyn BufRead>,
    w: Box<dyn Write>,
    token: Option<String>,
}

impl Conn {
    fn call(&mut self, mut req: Value) -> Result<Value, String> {
        if let Some(t) = &self.token {
            req["token"] = json!(t);
        }
        writeln!(self.w, "{req}").and_then(|_| self.w.flush()).map_err(|e| e.to_string())?;
        let mut line = String::new();
        self.r.read_line(&mut line).map_err(|e| e.to_string())?;
        serde_json::from_str(&line).map_err(|e| format!("bad reply: {e}"))
    }
}

/// 폴더의 창들에 붙는다 (주인이 없는 것은 지운다).
fn connect_all() -> Vec<Conn> {
    clean_stale();
    let Ok(rd) = std::fs::read_dir(dir()) else { return Vec::new() };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        let Some(pid) = p.file_stem().and_then(|s| s.to_str()).and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        #[cfg(unix)]
        if p.extension().is_some_and(|x| x == "sock") {
            if let Ok(s) = std::os::unix::net::UnixStream::connect(&p) {
                let _ = s.set_read_timeout(Some(Duration::from_secs(70)));
                if let Ok(r) = s.try_clone() {
                    out.push(Conn { pid, r: Box::new(BufReader::new(r)), w: Box::new(s), token: None });
                }
            }
        }
        if p.extension().is_some_and(|x| x == "json") {
            let info: Option<Value> = std::fs::read_to_string(&p).ok().and_then(|t| serde_json::from_str(&t).ok());
            let (Some(port), Some(token)) =
                (info.as_ref().and_then(|v| v["port"].as_u64()), info.as_ref().and_then(|v| v["token"].as_str()))
            else {
                continue;
            };
            if let Ok(s) = std::net::TcpStream::connect(("127.0.0.1", port as u16)) {
                let _ = s.set_read_timeout(Some(Duration::from_secs(70)));
                if let Ok(r) = s.try_clone() {
                    out.push(Conn {
                        pid,
                        r: Box::new(BufReader::new(r)),
                        w: Box::new(s),
                        token: Some(token.to_string()),
                    });
                }
            }
        }
    }
    out.sort_by_key(|c| c.pid);
    out
}

const USAGE: &str = "\
baram-can-studio ctl — control a running baram-can-studio window

  ctl list                                  windows (pid, channels, replay)
  ctl status                                channels, counts, replay, mark
  ctl send CH ID#DATA [--count N] [--reply ID] [--timeout S]
                                            send a frame (cansend form: 123#1122, 18DAF110#.., FD: 123##1<data> = BRS)
  ctl read [--last N | --since MARK] [--id ID] [--ch CH] [--dir rx|tx] [--decode]
  ctl wait [--id ID] [--ch CH] [--since MARK] [--timeout S] [--decode]
  ctl ids [--decode]                        one line per ID (By ID view)
  ctl log [--last N] [--level warn|err]     the app log (last 30 lines; warn = warnings and errors)
  ctl periodic CH ID#DATA --ms N            send every N ms (a line in the send list, switched on)
  ctl periodic stop [all | LINE]            switch periodic lines off
  ctl update CH FILE                        firmware update from a file; waits until the board is back
  ctl filter [RULES | on | off]             capture filter: keep only matching frames (100-1FF, 7E0:7F0, ~7DF,
                                            CAN1:...); no argument = show it and the dropped counts
  ctl signals [--id ID] [--ch CH]           decoded signal values (needs a DBC)
  ctl devices [--scan]                      devices that can be added (Virtual 1 · 2 always)
  ctl add PORT | remove CH                  add a device as a channel / remove a channel
  ctl open CH | close CH                    open / close the bus
      [--mode normal|listen|loopback] [--nominal 500K] [--data 2M] [--fd on|off] [--brs on|off]
                                            change the channel settings (reopens if open)
  ctl fault CH noack|noise|off              virtual device only: make bus errors (test the bus state display)
  ctl pause | resume | clear                trace
  ctl dbc FILE [--replace]                  load signal definitions
  ctl save FILE                             save the trace (.log candump, .asc, .csv)
  ctl record FILE | record stop             record to a file as frames arrive
  ctl replay open FILE | seek SEC | play | stop | speed X | close

options: --json (raw reply), --pid N, --match TEXT (pick a window by channel / port / file)
exit: 0 ok, 1 error, 2 bad arguments, 3 timeout, 4 no window or control off, 5 window not unique";

/// `baram-can-studio ctl ...`. 종료 코드를 돌려준다.
pub fn cli(args: &[String]) -> i32 {
    let mut json_out = false;
    let mut pid: Option<u32> = None;
    let mut pick: Option<String> = None;
    let mut rest: Vec<String> = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--json" => json_out = true,
            "--pid" => pid = it.next().and_then(|s| s.parse().ok()),
            "--match" => pick = it.next().cloned(),
            "-h" | "--help" | "help" => {
                println!("{USAGE}");
                return 0;
            }
            _ => rest.push(a.clone()),
        }
    }
    let Some(cmd) = rest.first().cloned() else {
        eprintln!("{USAGE}");
        return 2;
    };
    let req = match build(&cmd, &rest[1..]) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("ctl: {e}\n\n{USAGE}");
            return 2;
        }
    };
    let mut conns = connect_all();
    if conns.is_empty() {
        eprintln!("ctl: no baram-can-studio window (is it running? control is on in File > Allow external control)");
        return 4;
    }
    // 창마다 status 를 받아 대상을 고른다
    let mut cands: Vec<(Conn, Value)> = Vec::new();
    for mut c in conns.drain(..) {
        if let Ok(st) = c.call(json!({"cmd": "status"})) {
            cands.push((c, st));
        }
    }
    if cmd == "list" {
        for (_, st) in &cands {
            if json_out {
                println!("{st}");
            } else {
                println!("{}", status_line(st));
            }
        }
        return 0;
    }
    let matches = |c: &Conn, st: &Value| {
        pid.is_none_or(|p| p == c.pid)
            && pick.as_ref().is_none_or(|m| st.to_string().to_lowercase().contains(&m.to_lowercase()))
    };
    let mut chosen: Vec<(Conn, Value)> = cands.into_iter().filter(|(c, st)| matches(c, st)).collect();
    if chosen.len() != 1 {
        eprintln!(
            "ctl: {} — pick one with --pid or --match",
            if chosen.is_empty() { "no window matches" } else { "several windows match" }
        );
        for (_, st) in &chosen {
            eprintln!("  {}", status_line(st));
        }
        return 5;
    }
    let (mut c, st) = chosen.remove(0);
    let resp = if cmd == "status" { Ok(st) } else { c.call(req) };
    // update: 보드가 받아 두고 다시 시작해 새 판으로 다시 붙을 때까지 기다린다 (status 의 updating)
    let resp = match resp {
        Ok(r) if cmd == "update" && r["ok"] == json!(true) => wait_update(&mut c, &r),
        r => r,
    };
    let resp = match resp {
        Ok(r) => r,
        Err(e) => {
            eprintln!("ctl: {e}");
            return 1;
        }
    };
    if json_out {
        println!("{resp}");
    } else {
        print_human(&cmd, &resp);
    }
    match resp["error"].as_str() {
        None => 0,
        Some("timeout") => 3,
        Some("denied") => 4,
        Some(_) => 1,
    }
}

/// `update` 가 끝날 때까지 (최대 90 s) status 를 본다. 끝나면 결과를 붙여 돌려준다.
fn wait_update(c: &mut Conn, r: &Value) -> Result<Value, String> {
    let ch = r["ch"].as_str().unwrap_or("").to_string();
    let until = std::time::Instant::now() + Duration::from_secs(90);
    let mut last = String::new();
    loop {
        std::thread::sleep(Duration::from_millis(300));
        let st = c.call(json!({"cmd": "status"}))?;
        let chan = st["channels"].as_array().and_then(|a| a.iter().find(|x| x["name"] == json!(ch))).cloned();
        let up = chan.as_ref().and_then(|x| x["updating"].as_str()).unwrap_or("").to_string();
        if up != last {
            eprintln!("  {up}");
            last = up.clone();
        }
        let done = up.ends_with("Done");
        if done || up.contains("Failed") {
            let mut out = r.clone();
            out["result"] = json!(up);
            out["firmware"] = chan.map(|x| x["firmware"].clone()).unwrap_or(Value::Null);
            if !done {
                out["ok"] = json!(false);
                out["error"] = json!("update");
                out["message"] = json!(up);
            }
            return Ok(out);
        }
        if std::time::Instant::now() > until {
            return Ok(json!({"ok": false, "error": "timeout", "message": format!("update still '{up}' after 90 s")}));
        }
    }
}

/// 인자 → 요청 JSON.
fn build(cmd: &str, a: &[String]) -> Result<Value, String> {
    let flag = |name: &str| a.iter().any(|x| x == name);
    let opt = |name: &str| a.iter().position(|x| x == name).and_then(|i| a.get(i + 1)).cloned();
    let pos: Vec<&String> = {
        // 값을 받는 옵션의 값은 위치 인자에서 뺀다
        let takes = [
            "--last",
            "--since",
            "--id",
            "--ch",
            "--dir",
            "--timeout",
            "--reply",
            "--level",
            "--mode",
            "--nominal",
            "--data",
            "--fd",
            "--brs",
            "--count",
            "--ms",
        ];
        let mut out = Vec::new();
        let mut skip = false;
        for x in a {
            if skip {
                skip = false;
            } else if takes.contains(&x.as_str()) {
                skip = true;
            } else if !x.starts_with("--") {
                out.push(x);
            }
        }
        out
    };
    let num = |s: Option<String>| s.and_then(|v| v.parse::<f64>().ok());
    let int = |s: Option<String>| s.and_then(|v| v.parse::<u64>().ok());
    Ok(match cmd {
        "log" => json!({"cmd": "log", "last": int(opt("--last")), "level": opt("--level")}),
        "list" | "status" | "pause" | "resume" | "clear" | "ids" => {
            json!({"cmd": cmd, "decode": flag("--decode")})
        }
        "send" => {
            let (Some(ch), Some(fr)) = (pos.first(), pos.get(1)) else {
                return Err("send needs CH and ID#DATA".into());
            };
            let mut r = parse_cansend(fr)?;
            r["cmd"] = json!("send");
            r["ch"] = json!(ch);
            if let Some(id) = opt("--reply") {
                r["reply"] = json!({"id": id, "ch": ch});
            }
            r["timeout"] = json!(num(opt("--timeout")).unwrap_or(1.0));
            r["decode"] = json!(flag("--decode"));
            r["count"] = json!(int(opt("--count")));
            r
        }
        "read" => json!({
            "cmd": "read", "last": int(opt("--last")), "since": int(opt("--since")),
            "id": opt("--id"), "ch": opt("--ch"), "dir": opt("--dir"), "decode": flag("--decode"),
        }),
        "wait" => json!({
            "cmd": "wait", "since": int(opt("--since")), "id": opt("--id"), "ch": opt("--ch"),
            "dir": opt("--dir"), "timeout": num(opt("--timeout")).unwrap_or(1.0), "decode": flag("--decode"),
        }),
        "signals" => json!({"cmd": "signals", "id": opt("--id"), "ch": opt("--ch")}),
        "devices" => json!({"cmd": "devices", "scan": flag("--scan")}),
        "add" => json!({"cmd": "add", "port": pos.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(" ")}),
        "remove" => json!({"cmd": "remove", "ch": pos.first().ok_or("remove needs CH")?}),
        "open" | "close" => {
            let ch = pos.first().ok_or(format!("{cmd} needs CH"))?;
            let onoff = |k: &str| -> Result<Option<bool>, String> {
                match opt(k).as_deref() {
                    None => Ok(None),
                    Some("on") => Ok(Some(true)),
                    Some("off") => Ok(Some(false)),
                    Some(v) => Err(format!("{k} {v}: on | off")),
                }
            };
            json!({
                "cmd": cmd, "ch": ch, "mode": opt("--mode"), "nominal": opt("--nominal"), "data": opt("--data"),
                "fd": onoff("--fd")?, "brs": onoff("--brs")?,
            })
        }
        "periodic" => match pos.first().map(|s| s.as_str()) {
            Some("stop") => match pos.get(1).map(|s| s.as_str()) {
                None | Some("all") => json!({"cmd": "periodic", "stop": "all"}),
                Some(n) => {
                    json!({"cmd": "periodic", "stop": n.parse::<u64>().map_err(|_| "periodic stop [all | LINE]")?})
                }
            },
            Some(ch) => {
                let fr = pos.get(1).ok_or("periodic needs CH ID#DATA --ms N")?;
                let mut r = parse_cansend(fr)?;
                r["cmd"] = json!("periodic");
                r["ch"] = json!(ch);
                r["ms"] = json!(int(opt("--ms")).ok_or("periodic needs --ms N")?);
                r
            }
            None => return Err("periodic needs CH ID#DATA --ms N, or stop".into()),
        },
        "filter" => match pos.first().map(|s| s.as_str()) {
            None => json!({"cmd": "filter"}),
            Some("off") => json!({"cmd": "filter", "on": false}),
            Some("on") => json!({"cmd": "filter", "on": true}),
            Some(_) => json!({"cmd": "filter", "text": pos.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(" ")}),
        },
        "update" => {
            let (Some(ch), Some(f)) = (pos.first(), pos.get(1)) else {
                return Err("update needs CH FILE".into());
            };
            json!({"cmd": "update", "ch": ch, "path": abs(f)})
        }
        "fault" => {
            let (Some(ch), Some(f)) = (pos.first(), pos.get(1)) else {
                return Err("fault needs CH and noack | noise | off".into());
            };
            crate::backend::Fault::parse(f).ok_or("fault is noack | noise | off")?;
            json!({"cmd": "fault", "ch": ch, "fault": f})
        }
        "dbc" => json!({"cmd": "dbc", "path": abs(pos.first().ok_or("dbc needs FILE")?), "replace": flag("--replace")}),
        "save" => json!({"cmd": "save", "path": abs(pos.first().ok_or("save needs FILE")?)}),
        "record" => match pos.first().map(|s| s.as_str()) {
            Some("stop") => json!({"cmd": "record", "stop": true}),
            Some(p) => json!({"cmd": "record", "path": abs(&p.to_string())}),
            None => return Err("record needs FILE or stop".into()),
        },
        "replay" => match (pos.first().map(|s| s.as_str()), pos.get(1)) {
            (Some("open"), Some(p)) => json!({"cmd": "replay", "open": abs(p)}),
            (Some("seek"), Some(s)) => {
                json!({"cmd": "replay", "seek": s.parse::<f64>().map_err(|_| "seek needs seconds")?})
            }
            (Some("speed"), Some(s)) => {
                json!({"cmd": "replay", "speed": s.parse::<f64>().map_err(|_| "speed needs a number")?})
            }
            (Some("play"), _) => json!({"cmd": "replay", "play": true}),
            (Some("stop"), _) => json!({"cmd": "replay", "play": false}),
            (Some("close"), _) => json!({"cmd": "replay", "close": true}),
            (None, _) => json!({"cmd": "replay"}),
            _ => return Err("replay open FILE | seek SEC | play | stop | speed X | close".into()),
        },
        _ => return Err(format!("unknown command '{cmd}'")),
    })
}

/// 상대 경로는 이 명령을 실행한 폴더 기준으로 (창은 다른 폴더에서 떠 있을 수 있다).
fn abs(p: &String) -> String {
    let path = std::path::Path::new(p);
    if path.is_absolute() {
        p.clone()
    } else {
        std::env::current_dir().map_or(p.clone(), |d| d.join(path).display().to_string())
    }
}

/// cansend 표기: `123#11223344`, `1F334455#`, FD `123##1112233` (## 뒤 한 자리 = 플래그, 1 = BRS).
/// ID 가 3 자리 이하면 표준, 그보다 길면 확장 (cansend 와 같다).
fn parse_cansend(s: &str) -> Result<Value, String> {
    let (id, rest) = s.split_once('#').ok_or("frame is ID#DATA (e.g. 123#1122)")?;
    if id.is_empty() || u32::from_str_radix(id, 16).is_err() {
        return Err(format!("bad id '{id}'"));
    }
    let ext = id.len() > 3;
    let (fd, brs, data) = match rest.strip_prefix('#') {
        Some(r) => {
            let mut c = r.chars();
            let flags = c.next().and_then(|f| f.to_digit(16)).ok_or("FD frame is ID##<flag><data>")?;
            (true, flags & 1 == 1, c.as_str().to_string())
        }
        None => (false, false, rest.to_string()),
    };
    let data: String = data.chars().filter(|c| *c != '.').collect();
    if data.len() % 2 != 0
        || u64::from_str_radix(if data.is_empty() { "0" } else { &data[..data.len().min(2)] }, 16).is_err()
    {
        return Err(format!("bad data '{data}'"));
    }
    Ok(json!({"id": id, "ext": ext, "fd": fd, "brs": brs, "data": data}))
}

fn status_line(st: &Value) -> String {
    let chans: Vec<String> = st["channels"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|c| {
                    format!(
                        "{} {} {}",
                        c["name"].as_str().unwrap_or("?"),
                        c["state"].as_str().unwrap_or(""),
                        c["port"].as_str().unwrap_or("")
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let mut s =
        format!("pid {}  {}", st["pid"], if chans.is_empty() { "no channel".into() } else { chans.join(" · ") });
    if let Some(r) = st["replay"].as_object() {
        s.push_str(&format!("  [replay {}]", r.get("file").and_then(|f| f.as_str()).unwrap_or("")));
    }
    if st["control"] == json!(false) {
        s.push_str("  (control off)");
    }
    s
}

/// 사람이 읽는 출력.
fn print_human(cmd: &str, r: &Value) {
    if r["ok"] != json!(true) {
        eprintln!("error: {} — {}", r["error"].as_str().unwrap_or("?"), r["message"].as_str().unwrap_or(""));
        if let Some(m) = r["mark"].as_u64() {
            eprintln!("[mark {m}]");
        }
        return;
    }
    let frame_line = |f: &Value| {
        let head = format!(
            "{:>12}  {:<6} {}",
            f["t"].as_f64().map_or(String::new(), |t| format!("{t:.6}")),
            f["ch"].as_str().unwrap_or("?"),
            f["dir"].as_str().unwrap_or("").to_uppercase(),
        );
        // 표시 줄: 버스 오류 · 장치가 놓친 수 (프레임 칸이 없다)
        if let Some(e) = f["err"].as_object() {
            return format!(
                "{head}  {} {} TEC {} REC {}",
                e["kind"].as_str().unwrap_or("?"),
                e["phase"].as_str().unwrap_or("?"),
                e["tec"],
                e["rec"]
            );
        }
        if let Some(n) = f["lost"].as_u64() {
            return format!("{head}  lost {n}");
        }
        let mut s = format!(
            "{:>12}  {:<6} {}  {:>8}  [{:>2}]  {}",
            f["t"].as_f64().map_or(String::new(), |t| format!("{t:.6}")),
            f["ch"].as_str().unwrap_or("?"),
            f["dir"].as_str().unwrap_or("").to_uppercase(),
            f["id"].as_str().unwrap_or(""),
            f["len"],
            f["data"].as_str().unwrap_or("")
        );
        if f["fd"] == json!(true) {
            s.push_str(if f["brs"] == json!(true) { "  FD BRS" } else { "  FD" });
        }
        if let Some(n) = f["name"].as_str() {
            s.push_str(&format!("  {n}"));
        }
        if let Some(sig) = f["signals"].as_object() {
            for (k, v) in sig {
                s.push_str(&format!(" {k}={}", v.as_str().map_or(v.to_string(), str::to_string)));
            }
        }
        s
    };
    match cmd {
        "status" => println!("{}", serde_json::to_string_pretty(r).unwrap_or_default()),
        "read" => {
            for f in r["frames"].as_array().into_iter().flatten() {
                println!("{}", frame_line(f));
            }
            if r["truncated"] == json!(true) {
                eprintln!("(older frames were dropped from the trace)");
            }
            eprintln!("[mark {}]", r["mark"]);
        }
        "wait" | "send" => {
            if let Some(s) = r.get("sent") {
                println!("sent {}", frame_line(s));
            }
            if let Some(f) = r.get("frame") {
                println!("{}", frame_line(f));
            }
            eprintln!("[mark {}]", r["mark"]);
        }
        "log" => {
            for l in r["lines"].as_array().into_iter().flatten() {
                println!(
                    "{:<4} {}",
                    l["level"].as_str().unwrap_or("").to_uppercase(),
                    l["text"].as_str().unwrap_or("")
                );
            }
        }
        "ids" => {
            for x in r["ids"].as_array().into_iter().flatten() {
                let mut s = format!(
                    "{:<6} {}  {:>8}  [{:>2}]  {:>8}  {:>9}  {}",
                    x["ch"].as_str().unwrap_or("?"),
                    x["dir"].as_str().unwrap_or("").to_uppercase(),
                    x["id"].as_str().unwrap_or(""),
                    x["len"],
                    x["count"],
                    x["cycle_ms"].as_f64().map_or("-".into(), |c| format!("{c:.1} ms")),
                    x["data"].as_str().unwrap_or("")
                );
                if let Some(n) = x["name"].as_str() {
                    s.push_str(&format!("  {n}"));
                }
                if let Some(sig) = x["signals"].as_object() {
                    for (k, v) in sig {
                        s.push_str(&format!(" {k}={}", v.as_str().map_or(v.to_string(), str::to_string)));
                    }
                }
                println!("{s}");
            }
        }
        "devices" => {
            for d in r["devices"].as_array().into_iter().flatten() {
                println!(
                    "{:<28} {:<14} {}{}",
                    d["port"].as_str().unwrap_or(""),
                    d["kind"].as_str().unwrap_or(""),
                    d["desc"].as_str().unwrap_or(""),
                    if d["added"] == json!(true) { "  (added)" } else { "" }
                );
            }
        }
        "signals" => {
            for x in r["signals"].as_array().into_iter().flatten() {
                println!(
                    "{:<6} {:<12} {:<16} {}",
                    x["ch"].as_str().unwrap_or("?"),
                    x["message"].as_str().unwrap_or(""),
                    x["signal"].as_str().unwrap_or(""),
                    x["text"].as_str().unwrap_or("")
                );
            }
        }
        _ => {
            let mut v = r.clone();
            if let Some(o) = v.as_object_mut() {
                o.remove("ok");
            }
            if v.as_object().is_some_and(|o| !o.is_empty()) {
                println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
            } else {
                println!("ok");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cansend_forms() {
        let s = parse_cansend("123#1122").unwrap();
        assert_eq!(
            (s["id"].as_str(), s["ext"].as_bool(), s["fd"].as_bool(), s["data"].as_str()),
            (Some("123"), Some(false), Some(false), Some("1122"))
        );
        let e = parse_cansend("18DAF110#02010D").unwrap();
        assert_eq!(e["ext"], json!(true));
        let fd = parse_cansend("2A0##1001122").unwrap();
        assert_eq!(
            (fd["fd"].as_bool(), fd["brs"].as_bool(), fd["data"].as_str()),
            (Some(true), Some(true), Some("001122"))
        );
        assert!(parse_cansend("123").is_err());
        assert!(parse_cansend("123#112").is_err());
        assert!(parse_cansend("XYZ#11").is_err());
        assert_eq!(parse_cansend("123#").unwrap()["data"], json!(""));
    }

    /// 소켓 → 화면 스레드(가짜) → 소켓. `send` + `reply` 는 보낸 뒤 맞는 프레임이 올 때까지 나눠 묻는다.
    #[test]
    fn server_round_trip_and_wait() {
        // 유닉스 소켓 경로는 짧아야 한다 (macOS 104 자)
        let d = std::env::temp_dir().join(format!("bcs{}", std::process::id()));
        std::env::set_var("BARAM_CAN_CTL_DIR", &d);
        let ctx = eframe::egui::Context::default();
        let srv = start(ctx).unwrap();
        // 가짜 화면: 세 번째 read 부터 7E8 이 온 것으로
        let ui = std::thread::spawn(move || {
            let mut reads = 0;
            let mut seen_active = true;
            while let Ok(req) = srv.rx.recv_timeout(Duration::from_secs(1)) {
                seen_active &= srv.active();
                let b = &req.body;
                let resp = match b["cmd"].as_str() {
                    Some("status") => json!({"ok": true, "pid": std::process::id(), "channels": []}),
                    Some("send") => json!({"ok": true, "sent": {"id": "7DF"}, "mark": 10}),
                    // 두 번째 시나리오 (since 100 뒤): 아무것도 안 온다
                    Some("read") if b["since"].as_u64().is_some_and(|s| s >= 100) => {
                        json!({"ok": true, "frames": [], "mark": b["since"]})
                    }
                    Some("read") => {
                        reads += 1;
                        assert_eq!(b["id"], json!("7E8"));
                        if reads < 3 {
                            json!({"ok": true, "frames": [], "mark": 10 + reads})
                        } else {
                            assert_eq!(b["since"], json!(10 + reads - 1), "이어서 묻는다");
                            json!({"ok": true, "frames": [{"id": "7E8", "seq": 12}], "mark": 13})
                        }
                    }
                    _ => json!({"ok": false, "error": "bad_request"}),
                };
                let _ = req.reply.send(resp);
            }
            seen_active
        });
        let mut conns = connect_all();
        assert_eq!(conns.len(), 1);
        let c = &mut conns[0];
        assert_eq!(c.call(json!({"cmd": "status"})).unwrap()["ok"], json!(true));
        let r = c
            .call(json!({"cmd": "send", "ch": "CAN1", "id": "7DF", "data": "02010D", "reply": {"id": "7E8"}, "timeout": 2}))
            .unwrap();
        assert_eq!(r["ok"], json!(true), "{r}");
        assert_eq!(r["frame"]["id"], json!("7E8"));
        assert_eq!(r["sent"]["id"], json!("7DF"));
        // 맞는 것이 안 오면 timeout
        let t = c.call(json!({"cmd": "wait", "id": "7E8", "since": 100, "timeout": 0.05})).unwrap_err_or_value();
        assert_eq!(t["error"], json!("timeout"), "{t}");
        assert_eq!(t["mark"], json!(100));
        drop(conns);
        assert!(ui.join().unwrap(), "요청 중에는 CTL 표시가 켜져 있어야 한다");
        let _ = std::fs::remove_dir_all(&d);
    }

    trait OrValue {
        fn unwrap_err_or_value(self) -> Value;
    }
    impl OrValue for Result<Value, String> {
        fn unwrap_err_or_value(self) -> Value {
            self.unwrap_or_else(|e| json!({"error": e}))
        }
    }

    #[test]
    fn build_requests() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let r = build("read", &a(&["--last", "5", "--id", "100", "--decode"])).unwrap();
        assert_eq!((r["last"].as_u64(), r["id"].as_str(), r["decode"].as_bool()), (Some(5), Some("100"), Some(true)));
        let s = build("send", &a(&["CAN1", "7DF#02010D", "--reply", "7E8", "--timeout", "2"])).unwrap();
        assert_eq!(
            (s["ch"].as_str(), s["reply"]["id"].as_str(), s["timeout"].as_f64()),
            (Some("CAN1"), Some("7E8"), Some(2.0))
        );
        assert!(build("send", &a(&["CAN1"])).is_err());
        assert!(build("nope", &[]).is_err());
    }
}

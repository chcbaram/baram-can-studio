//! 외부 제어 요청 처리 (`crate::ctl` 이 받아 화면 스레드로 넘긴 것). 화면이 쓰는 기록 · 채널 · 신호 정의를
//! 그대로 써서, 한 일이 사용자 화면에도 그대로 보인다.
//!
//! 프레임은 `{seq, t, ch, dir, id, ext, fd, brs, len, data, name?, signals?}` 로 준다. `id` 는 16진 글자,
//! `t` 는 초, `data` 는 "01 02 …". `seq` 는 기록 순번 — 응답의 `mark` 와 같은 축이라 `read --since` 로 이어 읽는다.

use baram_can_core::log::{Dir, Entry};
use baram_can_core::signal::Db;
use baram_can_core::txlist::{parse_hex, TxLine};
use baram_can_core::{dbc, fmt};
use baram_can_proto::can::{Bitrate, Frame, FrameFormat, IdType};
use serde_json::{json, Map, Value};

use super::{signals, App, ChState};
use crate::backend::{ChId, Fault, Job, Lvl};
use crate::ctl::err;

type Res = Result<Value, (&'static str, String)>;

fn bad(msg: impl Into<String>) -> (&'static str, String) {
    ("bad_request", msg.into())
}

/// "7E8", "0x7E8", 2024 → (id, 확장으로 적었나). 문자열은 16진.
fn parse_id(v: &Value) -> Option<u32> {
    match v {
        Value::String(s) => u32::from_str_radix(s.trim().trim_start_matches("0x").trim_start_matches("0X"), 16).ok(),
        Value::Number(n) => n.as_u64().map(|n| n as u32),
        _ => None,
    }
}

fn dir_name(d: Dir) -> &'static str {
    match d {
        Dir::Rx => "rx",
        Dir::Tx => "tx",
        Dir::Err => "err",
        Dir::Lost => "lost",
    }
}

/// 해석한 신호 값: 이름표가 있으면 "1 RUN" 처럼 글자, 아니면 수.
fn decoded(db: &Db, f: &Frame) -> Option<(String, Map<String, Value>)> {
    let m = db.for_frame(f)?;
    let mut out = Map::new();
    for v in m.decode(f.payload()) {
        let val = if v.label().is_some() { json!(signals::value_only(&v)) } else { json!(v.phys) };
        out.insert(v.signal.name.clone(), val);
    }
    Some((m.name.clone(), out))
}

fn frame_json(f: &Frame, db: &Db, decode: bool) -> Value {
    let mut o = json!({
        "id": fmt::id(f).trim().to_string(),
        "ext": f.id_type == IdType::Ext,
        "fd": f.format.is_fd(),
        "brs": f.format == FrameFormat::FdBrs,
        "len": f.len,
        "data": fmt::data_hex(f),
    });
    if let Some(m) = db.for_frame(f) {
        o["name"] = json!(m.name);
    }
    if decode {
        if let Some((_, sig)) = decoded(db, f) {
            o["signals"] = Value::Object(sig);
        }
    }
    o
}

impl App {
    /// 매 화면: 들어온 외부 요청을 처리한다.
    pub(super) fn ctl_poll(&mut self, ctx: &eframe::egui::Context) {
        let Some(srv) = &self.ctl else { return };
        let reqs: Vec<_> = srv.rx.try_iter().collect();
        let active = srv.active();
        for r in reqs {
            let resp = self.ctl(&r.body);
            let _ = r.reply.send(resp);
        }
        // 상태 줄의 CTL 이 3 초 뒤 꺼지도록
        if active {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
    }

    /// 상태 줄에 CTL 을 보일까.
    pub(super) fn ctl_active(&self) -> bool {
        self.ctl.as_ref().is_some_and(|s| s.active())
    }

    fn ctl(&mut self, req: &Value) -> Value {
        let cmd = req["cmd"].as_str().unwrap_or("").to_string();
        if !self.s.control {
            return err("denied", "external control is off (View > External control)");
        }
        let r = match cmd.as_str() {
            "status" => Ok(self.ctl_status()),
            "send" => self.ctl_send(req),
            "read" => self.ctl_read(req),
            "ids" => Ok(self.ctl_ids(req["decode"].as_bool().unwrap_or(false))),
            "log" => Ok(self.ctl_log(req)),
            "signals" => self.ctl_signals(req),
            "open" | "close" => self.ctl_bus(req, cmd == "open"),
            "fault" => self.ctl_fault(req),
            "periodic" => self.ctl_periodic(req),
            "filter" => self.ctl_filter(req),
            "update" => self.ctl_update(req),
            "devices" => {
                if req["scan"].as_bool().unwrap_or(false) {
                    self.scan();
                }
                let list: Vec<Value> = self
                    .targets
                    .iter()
                    .map(|t| json!({"port": t.name, "kind": t.kind.label(), "desc": t.desc, "added": self.is_added(&t.name)}))
                    .collect();
                Ok(json!({"devices": list}))
            }
            "add" => self.ctl_add(req),
            "remove" => self.ctl_remove(req),
            "pause" | "resume" => self.ctl_pause(cmd == "pause"),
            "clear" => {
                self.clear_trace();
                Ok(json!({}))
            }
            "dbc" => self.ctl_dbc(req),
            "save" => self.ctl_save(req),
            "record" => self.ctl_record(req),
            "replay" => self.ctl_replay(req),
            _ => Err(bad(format!("unknown cmd '{cmd}'"))),
        };
        match r {
            Ok(mut v) => {
                if !v.is_object() {
                    v = json!({});
                }
                v["ok"] = json!(true);
                v["cmd"] = json!(cmd);
                v
            }
            Err((code, msg)) => err(code, msg),
        }
    }

    /// 채널 이름 → 번호 (붙은 채널, 대소문자 무시).
    fn ctl_channel(&self, name: &str) -> Option<ChId> {
        self.channels.iter().find(|c| c.cfg.alias.eq_ignore_ascii_case(name)).map(|c| c.id)
    }

    /// 기록의 채널 이름 → 번호 (리플레이 파일의 채널도).
    fn ctl_rec_channel(&self, name: &str) -> Option<ChId> {
        self.names.iter().find(|(_, n)| n.eq_ignore_ascii_case(name)).map(|(id, _)| *id)
    }

    fn ctl_status(&mut self) -> Value {
        let now = self.rec.now_us();
        let chans: Vec<Value> = self
            .channels
            .iter()
            .map(|c| {
                let (_, st, _) = c.status();
                let load = self.rec.lock().bus.get_mut(&c.id).map(|b| b.meter.now(now));
                json!({
                    "name": c.cfg.alias, "port": c.cfg.port, "kind": c.target.kind.label(), "state": st,
                    "nominal": rate_sp(c.cfg.bitrate(false), c.cfg.nominal_sp), "fd": c.cfg.fd, "brs": c.cfg.brs,
                    "data": if c.cfg.fd && c.cfg.brs { json!(rate_sp(c.cfg.bitrate(true), c.cfg.data_sp)) } else { Value::Null },
                    // 열린 뒤 장치에서 되읽은 비트 타이밍
                    "timing": c.timing.zip(c.caps.timing).map(|(tm, tc)| {
                        let ph = |p: &baram_can_proto::timing::Phase| json!({
                            "bitrate": p.bitrate(tc.clock), "sp": p.sample_point() as f32 / 10.0,
                            "brp": p.brp, "seg1": p.seg1, "seg2": p.seg2, "sjw": p.sjw, "tq": p.tq(),
                        });
                        let tdc = match tm.tdc {
                            baram_can_proto::timing::Tdc::Manual { offset, filter } => json!({"offset": offset, "filter": filter}),
                            _ => Value::Null,
                        };
                        json!({"clock": tc.clock, "nominal": ph(&tm.nominal), "data": ph(&tm.data), "tdc": tdc})
                    }),
                    "mode": super::MODES[c.cfg.mode as usize % 3],
                    "load_pct": load.map(|l| (l.0 * 10.0).round() / 10.0), "fps": load.map(|l| l.1.round()),
                    "firmware": c.version.as_ref().map(|v| v.firm.version_str().to_string()),
                    "boot": c.version.as_ref().map(|v| v.boot.version_str().to_string()),
                    "model": c.info.as_ref().map(|i| i.model_str().to_string()),
                    "proto": c.info.as_ref().map(|i| i.proto),
                    "stat": c.stat.filter(|_| c.can_open).map(|s| json!({
                        "rx": s.rx, "tx": s.tx, "lost": s.lost(), "lost_hw": s.lost_hw,
                        "lost_queue": s.lost_queue, "lost_usb": s.lost_usb, "tx_drop": s.tx_drop,
                        "err_dropped": s.err_dropped,
                    })),
                    "updating": c.fw.as_ref().map(|r| {
                        use super::fw_ui::FwState as S;
                        let st = match &r.state {
                            S::Sending => "Sending".to_string(),
                            S::Installing(_) => "Installing".to_string(),
                            S::Done => "Done".to_string(),
                            S::Failed(e) => format!("Failed: {e}"),
                        };
                        format!("{:?} {st}", r.step)
                    }),
                    "bus": c.bus.filter(|_| c.can_open).map(|b| json!({
                        "state": b.state.label(), "tec": b.tec, "rec": b.rec, "last": b.last.map(|k| k.label()),
                    })),
                })
            })
            .collect();
        let r = self.rec.lock();
        let recording = r.logger.as_ref().map(|l| l.path.display().to_string());
        let (rx, tx, mark, paused, kept) =
            (r.msgs.rx_count(), r.msgs.tx_count(), r.msgs.next_seq(), r.paused, r.msgs.len());
        drop(r);
        let replay = self.replay.as_ref().map(|rp| {
            json!({
                "file": rp.path.display().to_string(), "frames": rp.len(),
                "at": rp.cur_us as f64 / 1e6, "end": rp.end_us() as f64 / 1e6,
                "playing": rp.playing, "speed": rp.speed, "loop": rp.looping,
            })
        });
        // 켜진 주기 송신 줄: 채널 · 주기 · 누가 보내나(board · pc) · 보낸 수
        let periodic: Vec<Value> = self
            .tx_rt
            .iter()
            .zip(&self.s.tx_lines)
            .filter(|(rt, _)| rt.on)
            .map(|(rt, l)| {
                json!({
                    "ch": l.ch, "cycle_ms": l.cycle_ms,
                    "by": rt.board.map(|b| if b { "board" } else { "pc" }),
                    "sent": rt.count.load(std::sync::atomic::Ordering::Relaxed),
                })
            })
            .collect();
        json!({
            "ok": true, "cmd": "status", "pid": std::process::id(), "version": env!("CARGO_PKG_VERSION"),
            "control": self.s.control, "channels": chans,
            "rx": rx, "tx": tx, "kept": kept, "mark": mark, "paused": paused,
            "recording": recording, "replay": replay, "periodic": periodic,
            // 기록 필터가 걸려 있을 때: 규칙과 채널마다 버린 수
            "filter": self.capture_dropped().map(|d| json!({
                "text": self.s.capture_filter,
                "dropped": d.into_iter().map(|(n, c)| (n, json!(c))).collect::<serde_json::Map<String, Value>>(),
            })),
            "dbc": {"messages": self.s.signals.messages.len(), "signals": self.s.signals.signal_count()},
        })
    }

    fn ctl_send(&mut self, req: &Value) -> Res {
        let ch = req["ch"].as_str().ok_or(bad("send needs ch"))?;
        let id = self.ctl_channel(ch).ok_or(("no_channel", format!("no channel '{ch}'")))?;
        let c = self.ch(id).ok_or(("no_channel", ch.to_string()))?;
        if c.state != ChState::Online || !c.can_open {
            return Err(("not_open", format!("{ch} is not open (ctl open {ch})")));
        }
        let f = req_frame(req)?;
        let mark = self.rec.lock().msgs.next_seq();
        // --count N: 연달아 (장치가 송신 FIFO 를 채워 쉬지 않고 내보낸다: 비트레이트 재기 · 부하 시험)
        let n = req["count"].as_u64().unwrap_or(1).clamp(1, 1000);
        for _ in 0..n {
            c.job(Job::CanSend(f, None));
        }
        let mut sent = frame_json(&f, &self.s.signals, false);
        sent["ch"] = json!(c.cfg.alias);
        sent["dir"] = json!("tx");
        Ok(json!({"sent": sent, "mark": mark}))
    }

    fn ctl_read(&mut self, req: &Value) -> Res {
        let want_id = match &req["id"] {
            Value::Null => None,
            v => Some(parse_id(v).ok_or(bad("bad id"))?),
        };
        let want_ch = match req["ch"].as_str() {
            None => None,
            Some(n) => Some(self.ctl_rec_channel(n).ok_or(("no_channel", format!("no channel '{n}'")))?),
        };
        let want_dir = match req["dir"].as_str() {
            None => None,
            Some("rx") => Some(Dir::Rx),
            Some("tx") => Some(Dir::Tx),
            Some("err") => Some(Dir::Err),
            Some("lost") => Some(Dir::Lost),
            Some(d) => return Err(bad(format!("dir is rx or tx, not '{d}'"))),
        };
        let decode = req["decode"].as_bool().unwrap_or(false);
        let first = req["first"].as_bool().unwrap_or(false);
        let limit = req["limit"].as_u64().unwrap_or(1000).min(100_000) as usize;
        let rec = self.rec.clone();
        let r = rec.lock();
        let msgs = &r.msgs;
        let mark = msgs.next_seq();
        let ok = |e: &Entry| {
            want_id.is_none_or(|i| e.frame.id == i)
                && want_ch.is_none_or(|c| e.ch == c)
                && want_dir.is_none_or(|d| e.dir == d)
        };
        let mut picked: Vec<&Entry> = Vec::new();
        let mut truncated = false;
        if req["since_now"].as_bool().unwrap_or(false) {
            // 기다리기 시작: 지금 끝부터
        } else if let Some(since) = req["since"].as_u64() {
            truncated = since < msgs.first_seq();
            for seq in since.max(msgs.first_seq())..mark {
                if let Some(e) = msgs.get_seq(seq).filter(|e| ok(e)) {
                    picked.push(e);
                    if first || picked.len() >= limit {
                        break;
                    }
                }
            }
        } else {
            let last = req["last"].as_u64().unwrap_or(50).min(limit as u64) as usize;
            picked = msgs.iter().rev().filter(|e| ok(e)).take(last).collect();
            picked.reverse();
        }
        let db = &self.s.signals;
        let frames: Vec<Value> = picked
            .iter()
            .map(|e| {
                // 표시 줄: 프레임 칸 대신 내용 (오류 종류 · 구간 · TEC · REC, 놓친 수)
                let mut o = match e.dir {
                    Dir::Err => {
                        let i = baram_can_core::log::ErrInfo::unpack(e.frame.id);
                        json!({"err": {"kind": i.kind_name(), "phase": if i.phase == 1 { "data" } else { "nominal" }, "tec": i.tec, "rec": i.rec}})
                    }
                    Dir::Lost => json!({"lost": e.frame.id}),
                    _ => frame_json(&e.frame, db, decode),
                };
                o["seq"] = json!(e.seq);
                o["t"] = json!(e.t_us as f64 / 1e6);
                o["ch"] = json!(self.names.get(&e.ch).cloned().unwrap_or_else(|| format!("#{}", e.ch)));
                o["dir"] = json!(dir_name(e.dir));
                o
            })
            .collect();
        // 기다리는 쪽이 이어 묻는 자리: 첫 것만 찾았으면 그 다음부터
        let next = if first { picked.first().map_or(mark, |e| e.seq + 1) } else { mark };
        let mut out = json!({"frames": frames, "mark": next, "paused": r.paused});
        if truncated {
            out["truncated"] = json!(true);
        }
        Ok(out)
    }

    /// 로그 칸의 마지막 줄들 (`last` 기본 30). `level` 을 주면 그 등급 이상만 (warn: 주의 · 실패, err: 실패).
    fn ctl_log(&self, req: &Value) -> Value {
        let min = match req["level"].as_str() {
            Some("err") => 2,
            Some("warn") => 1,
            _ => 0,
        };
        let rank = |l: Lvl| match l {
            Lvl::Err => 2,
            Lvl::Warn => 1,
            _ => 0,
        };
        let name = |l: Lvl| match l {
            Lvl::Info => "info",
            Lvl::Step => "step",
            Lvl::Ok => "ok",
            Lvl::Warn => "warn",
            Lvl::Err => "err",
        };
        let last = req["last"].as_u64().unwrap_or(30) as usize;
        let lines: Vec<&(Lvl, String)> = self.log.iter().filter(|(l, _)| rank(*l) >= min).collect();
        let lines: Vec<Value> = lines[lines.len().saturating_sub(last)..]
            .iter()
            .map(|(l, t)| json!({"level": name(*l), "text": t}))
            .collect();
        json!({"lines": lines})
    }

    fn ctl_ids(&mut self, decode: bool) -> Value {
        let r = self.rec.lock();
        let db = &self.s.signals;
        let ids: Vec<Value> = r
            .stats
            .iter()
            .map(|(k, st)| {
                let mut o = frame_json(&st.frame, db, decode);
                o["ch"] = json!(self.names.get(&k.ch).cloned().unwrap_or_else(|| format!("#{}", k.ch)));
                o["dir"] = json!(dir_name(k.dir));
                o["count"] = json!(st.count);
                o["cycle_ms"] = json!(st.cycle_us.map(|c| c as f64 / 1000.0));
                o["last_t"] = json!(st.last_us as f64 / 1e6);
                o
            })
            .collect();
        json!({"ids": ids})
    }

    fn ctl_signals(&mut self, req: &Value) -> Res {
        if self.s.signals.is_empty() {
            return Err(("no_dbc", "no signal definitions (ctl dbc FILE)".into()));
        }
        let want_id = match &req["id"] {
            Value::Null => None,
            v => Some(parse_id(v).ok_or(bad("bad id"))?),
        };
        let want_ch = req["ch"].as_str().map(str::to_string);
        let r = self.rec.lock();
        let db = &self.s.signals;
        let mut out = Vec::new();
        for (k, st) in r.stats.iter() {
            let ch = self.names.get(&k.ch).cloned().unwrap_or_else(|| format!("#{}", k.ch));
            if want_id.is_some_and(|i| i != k.id) || want_ch.as_ref().is_some_and(|c| !c.eq_ignore_ascii_case(&ch)) {
                continue;
            }
            let Some(m) = db.for_frame(&st.frame) else { continue };
            for v in m.decode(st.frame.payload()) {
                out.push(json!({
                    "ch": ch, "dir": dir_name(k.dir), "id": fmt::id(&st.frame).trim(), "message": m.name,
                    "signal": v.signal.name, "value": v.phys, "raw": v.raw, "unit": v.signal.unit,
                    "label": v.label(), "text": signals::value_only(&v), "t": st.last_us as f64 / 1e6,
                }));
            }
        }
        Ok(json!({"signals": out}))
    }

    /// 버스 열기 · 닫기. 열 때 `mode` · `nominal` · `data` · `fd` · `brs` 를 주면 채널 설정을 바꾸고(화면과 같이 저장된다),
    /// 이미 열려 있으면 닫았다 다시 연다.
    fn ctl_bus(&mut self, req: &Value, open: bool) -> Res {
        let ch = req["ch"].as_str().ok_or(bad("needs ch"))?;
        let id = self.ctl_channel(ch).ok_or(("no_channel", format!("no channel '{ch}'")))?;
        // `1M` · `500K@80` · `800K` · `83.333K@87.5`: 표 속도면 표 번호, 아니면 직접 (비트 타이밍 장치만).
        // @ 뒤는 샘플 포인트 %, 없으면 자동. → (표 번호, 직접 bit/s 0 = 표, 샘플 포인트 ‰ 0 = 자동)
        let bt = self.ch(id).is_some_and(|c| c.caps.timing.is_some());
        let rate = |k: &str, max: Bitrate| -> Result<Option<RateSel>, (&'static str, String)> {
            let Some(v) = req[k].as_str() else { return Ok(None) };
            let (r, sp) = v.split_once('@').map_or((v, None), |(r, s)| (r, Some(s)));
            let sp = match sp {
                None | Some("auto") => 0,
                Some(s) => match s.trim_end_matches('%').parse::<f32>() {
                    Ok(p) if (50.0..=95.0).contains(&p) => (p * 10.0).round() as u16,
                    _ => return Err(bad(format!("{k} {v}: sample point 50 .. 95 %"))),
                },
            };
            if sp > 0 && !bt {
                return Err(bad(format!("{k} {v}: this device cannot set the sample point")));
            }
            if let Some(b) = Bitrate::ALL.iter().find(|b| b.label().eq_ignore_ascii_case(r) && **b as u8 <= max as u8) {
                return Ok(Some((*b as u8, 0, sp)));
            }
            match crate::settings::parse_rate(r) {
                Some(bps) if bt => Ok(Some((0, bps, sp))),
                _ => Err(bad(format!(
                    "{k} {v}: one of 100K 125K 250K 500K 1M{}{}",
                    if k == "data" { " 2M 4M 5M" } else { "" },
                    if bt { ", or any rate like 800K, with @SP% (500K@80)" } else { "" }
                ))),
            }
        };
        let mode = match req["mode"].as_str() {
            None => None,
            Some("normal") => Some(0),
            Some("listen" | "monitor") => Some(1),
            Some("loopback") => Some(2),
            Some(m) => return Err(bad(format!("mode {m}: normal | listen | loopback"))),
        };
        let (nominal, data) = (rate("nominal", Bitrate::M1)?, rate("data", Bitrate::M5)?);
        let (fd, brs) = (req["fd"].as_bool(), req["brs"].as_bool());
        let c = self.ch_mut(id).ok_or(("no_channel", ch.to_string()))?;
        if c.state != ChState::Online {
            return Err(("not_connected", format!("{ch} is not connected")));
        }
        let key = |c: &crate::settings::ChCfg| {
            (c.mode, c.nominal, c.nominal_bps, c.nominal_sp, c.data, c.data_bps, c.data_sp, c.fd, c.brs)
        };
        let before = key(&c.cfg);
        if open {
            c.cfg.mode = mode.unwrap_or(c.cfg.mode);
            if let Some((i, bps, sp)) = nominal {
                (c.cfg.nominal, c.cfg.nominal_bps, c.cfg.nominal_sp) = (i, bps, sp);
            }
            if let Some((i, bps, sp)) = data {
                (c.cfg.data, c.cfg.data_bps, c.cfg.data_sp) = (i, bps, sp);
            }
            c.cfg.fd = fd.unwrap_or(c.cfg.fd);
            c.cfg.brs = brs.unwrap_or(c.cfg.brs) && c.cfg.fd;
        }
        let changed = key(&c.cfg) != before;
        if c.can_open != open || (open && changed) {
            if c.can_open && open {
                c.job(Job::CanClose);
            }
            if open {
                let j = c.open_job().map_err(|e| ("timing", e))?;
                c.job(j);
            } else {
                c.job(Job::CanClose);
            }
        }
        let mode = super::MODES[c.cfg.mode as usize % 3];
        self.logln(
            Lvl::Info,
            format!(
                "ctl: {} {ch}{}",
                if open { "open" } else { "close" },
                if open { format!(" {mode}") } else { String::new() }
            ),
        );
        // 열고 닫기는 장치가 답해야 끝난다: status 로 확인
        Ok(json!({"ch": ch, "requested": if open { "open" } else { "close" }, "mode": mode, "changed": changed}))
    }

    /// 주기 송신: 송신 표에 줄을 두고 켠다 (같은 채널 · ID · 데이터 줄이 있으면 그 줄을). `stop` 이면 켜진 줄을 끈다
    /// (`all` 또는 줄 번호). 화면의 송신 표에 그대로 보이고, 사용자가 끌 수도 있다.
    fn ctl_periodic(&mut self, req: &Value) -> Res {
        if let Some(which) = req.get("stop").filter(|v| !v.is_null()) {
            let only = which.as_u64().map(|n| n as usize);
            let mut stopped = Vec::new();
            for (i, rt) in self.tx_rt.iter_mut().enumerate() {
                if rt.on && only.is_none_or(|n| n == i) {
                    rt.on = false;
                    stopped.push(i);
                }
            }
            return Ok(json!({"stopped": stopped}));
        }
        let ch = req["ch"].as_str().ok_or(bad("periodic needs ch"))?;
        let id = self.ctl_channel(ch).ok_or(("no_channel", format!("no channel '{ch}'")))?;
        let c = self.ch(id).ok_or(("no_channel", ch.to_string()))?;
        if c.state != ChState::Online || !c.can_open {
            return Err(("not_open", format!("{ch} is not open (ctl open {ch})")));
        }
        let alias = c.cfg.alias.clone();
        let ms = req["ms"]
            .as_u64()
            .filter(|&m| (1..=3_600_000).contains(&m))
            .ok_or(bad("periodic needs --ms 1..3600000"))?;
        let f = req_frame(req)?;
        let line = TxLine {
            selected: false,
            ch: alias,
            id_hex: fmt::id(&f),
            ext: f.id_type == IdType::Ext,
            fd: f.format != FrameFormat::Classic,
            brs: f.format == FrameFormat::FdBrs,
            dlc: f.dlc,
            data_hex: fmt::data_hex(&f),
            cycle_ms: ms as u32,
        };
        let same = |l: &TxLine| {
            l.ch == line.ch && l.to_frame().ok() == Some(f) && (l.ext, l.fd, l.brs) == (line.ext, line.fd, line.brs)
        };
        let i = match self.s.tx_lines.iter().position(same) {
            Some(i) => {
                self.s.tx_lines[i].cycle_ms = ms as u32;
                i
            }
            None => {
                self.s.tx_lines.push(line);
                self.s.tx_lines.len() - 1
            }
        };
        self.sync_tx_rt();
        self.tx_rt[i].on = true;
        Ok(json!({"line": i, "ch": ch, "ms": ms}))
    }

    /// 기록 필터: `text` 를 주면 규칙을 바꾸고 켠다, `on` 으로 켜고 끈다, 둘 다 없으면 지금 상태만.
    /// 화면의 기록 필터 창과 같은 설정 (저장된다).
    fn ctl_filter(&mut self, req: &Value) -> Res {
        let (old_text, old_on) = (self.s.capture_filter.clone(), self.s.capture_on);
        if let Some(text) = req["text"].as_str() {
            self.s.capture_filter = text.to_string();
            self.s.capture_on = true;
        }
        if let Some(on) = req["on"].as_bool() {
            self.s.capture_on = on;
        }
        // 바꿀 때만 다시 건다 (조회만 하면 버린 수를 그대로 둔다)
        let change = req.get("text").is_some_and(|v| !v.is_null()) || req.get("on").is_some_and(|v| !v.is_null());
        if change {
            if let Err((i, item)) = self.apply_capture_filter() {
                (self.s.capture_filter, self.s.capture_on) = (old_text, old_on);
                return Err(bad(format!("rule {}: '{item}' not understood", i + 1)));
            }
        }
        let dropped: serde_json::Map<String, Value> =
            self.capture_dropped().unwrap_or_default().into_iter().map(|(n, c)| (n, json!(c))).collect();
        Ok(json!({
            "text": self.s.capture_filter, "on": self.s.capture_on,
            "active": self.rec.lock().filter.is_some(), "dropped": dropped,
        }))
    }

    /// 펌웨어 업데이트 (업데이트 창의 파일 올리기와 같다). 끝은 status 의 `updating` 으로 본다.
    fn ctl_update(&mut self, req: &Value) -> Res {
        let ch = req["ch"].as_str().ok_or(bad("update needs ch"))?;
        let path = req["path"].as_str().ok_or(bad("update needs FILE"))?;
        let id = self.ctl_channel(ch).ok_or(("no_channel", format!("no channel '{ch}'")))?;
        let img = std::fs::read(path).map_err(|e| ("io", format!("{path}: {e}")))?;
        let name = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let (from, to) = self.fw_begin(id, name, std::sync::Arc::new(img)).map_err(|e| ("update", e))?;
        self.logln(Lvl::Info, format!("ctl: update {ch} {from} -> {to}"));
        Ok(json!({"ch": ch, "from": from, "to": to}))
    }

    /// 가상 장치에 고장을 건다 (버스 상태 화면 시험). 실제 장치는 작업 스레드가 거절을 로그에 남긴다.
    fn ctl_fault(&mut self, req: &Value) -> Res {
        let ch = req["ch"].as_str().ok_or(bad("needs ch"))?;
        let f = req["fault"].as_str().and_then(Fault::parse).ok_or(bad("fault is noack | noise | off"))?;
        let id = self.ctl_channel(ch).ok_or(("no_channel", format!("no channel '{ch}'")))?;
        let c = self.ch(id).ok_or(("no_channel", ch.to_string()))?;
        if c.state != ChState::Online {
            return Err(("not_connected", format!("{ch} is not connected")));
        }
        c.job(Job::Fault(f));
        Ok(json!({"ch": ch, "fault": format!("{f:?}")}))
    }

    fn ctl_pause(&mut self, pause: bool) -> Res {
        if self.replay.is_some() {
            return Err(("replay", "a replay is open: use replay play / stop".into()));
        }
        if self.paused() != pause {
            self.toggle_pause();
        }
        Ok(json!({"paused": pause}))
    }

    fn ctl_dbc(&mut self, req: &Value) -> Res {
        let path = req["path"].as_str().ok_or(bad("dbc needs path"))?;
        let text = std::fs::read_to_string(path).map_err(|e| ("io", format!("{path}: {e}")))?;
        let (_, bad_lines) = dbc::parse(&text);
        if req["replace"].as_bool().unwrap_or(false) {
            self.s.signals = Db::default();
        }
        self.merge_dbc(&text, path);
        Ok(json!({
            "messages": self.s.signals.messages.len(), "signals": self.s.signals.signal_count(),
            "unreadable_lines": bad_lines,
        }))
    }

    /// 장치 붙이기: 포트 이름(대소문자 무시, 정확히 같거나 하나만 들어 있으면). 연결은 바로 끝나지 않는다.
    fn ctl_add(&mut self, req: &Value) -> Res {
        let want = req["port"].as_str().ok_or(bad("add needs port"))?.to_lowercase();
        let exact: Vec<_> = self.targets.iter().filter(|t| t.name.to_lowercase() == want).cloned().collect();
        let cands = if exact.is_empty() {
            self.targets.iter().filter(|t| t.name.to_lowercase().contains(&want)).cloned().collect()
        } else {
            exact
        };
        let t = match cands.as_slice() {
            [t] => t.clone(),
            [] => return Err(("no_device", format!("no device '{want}' (ctl devices)"))),
            _ => return Err(("ambiguous", format!("several devices match '{want}' (ctl devices)"))),
        };
        if self.is_added(&t.name) {
            return Err(("busy", format!("{} is already added", t.name)));
        }
        let before: Vec<ChId> = self.channels.iter().map(|c| c.id).collect();
        self.add_channel(t);
        let c = self.channels.iter().find(|c| !before.contains(&c.id)).ok_or(("internal", "not added".to_string()))?;
        Ok(json!({"ch": c.cfg.alias, "port": c.cfg.port}))
    }

    fn ctl_remove(&mut self, req: &Value) -> Res {
        let ch = req["ch"].as_str().ok_or(bad("remove needs ch"))?;
        let id = self.ctl_channel(ch).ok_or(("no_channel", format!("no channel '{ch}'")))?;
        self.remove_channel(id);
        Ok(json!({"removed": ch}))
    }

    fn ctl_save(&mut self, req: &Value) -> Res {
        let path = req["path"].as_str().ok_or(bad("save needs path"))?;
        let (p, n) = self.save_trace_to(path.into()).map_err(|e| ("io", e))?;
        Ok(json!({"path": p.display().to_string(), "frames": n}))
    }

    fn ctl_record(&mut self, req: &Value) -> Res {
        let recording = self.rec.lock().logger.is_some();
        if req["stop"].as_bool().unwrap_or(false) {
            if recording {
                self.toggle_recording();
            }
            return Ok(json!({"recording": false}));
        }
        let path = req["path"].as_str().ok_or(bad("record needs path or stop"))?;
        if recording {
            return Err(("busy", "already recording (record stop first)".into()));
        }
        let p = self.start_recording(path.into()).map_err(|e| ("io", e))?;
        Ok(json!({"recording": p.display().to_string()}))
    }

    fn ctl_replay(&mut self, req: &Value) -> Res {
        if let Some(p) = req["open"].as_str() {
            self.open_log_path(std::path::Path::new(p));
            if self.replay.is_none() {
                return Err(("io", format!("could not open {p} (see the log panel)")));
            }
        }
        if req["close"].as_bool().unwrap_or(false) {
            self.close_replay();
            return Ok(json!({"replay": Value::Null}));
        }
        let rec = self.rec.clone();
        let rp = self.replay.as_mut().ok_or(("no_replay", "no replay open (replay open FILE)".to_string()))?;
        if let Some(s) = req["speed"].as_f64() {
            rp.set_speed(s.clamp(0.01, 100.0));
        }
        if let Some(sec) = req["seek"].as_f64() {
            rp.seek(&mut rec.lock(), (sec.max(0.0) * 1e6) as u64);
        }
        if let Some(play) = req["play"].as_bool() {
            rp.play(play);
        }
        let mark = rec.lock().msgs.next_seq();
        Ok(json!({
            "file": rp.path.display().to_string(), "at": rp.cur_us as f64 / 1e6, "end": rp.end_us() as f64 / 1e6,
            "playing": rp.playing, "speed": rp.speed, "frames": rp.len(), "mark": mark,
        }))
    }
}

/// 속도 고르기: (표 번호, 직접 bit/s (0 = 표), 샘플 포인트 ‰ (0 = 자동)).
type RateSel = (u8, u32, u16);

/// `500K` · `800K@80%` (샘플 포인트를 정했을 때만 @).
fn rate_sp(bps: u32, sp: u16) -> String {
    let r = crate::settings::rate_label(bps);
    if sp == 0 {
        r
    } else {
        format!("{r}@{}%", sp as f32 / 10.0)
    }
}

/// 요청의 `id` · `ext` · `fd` · `brs` · `data` → 프레임 (send · periodic).
fn req_frame(req: &Value) -> Result<Frame, (&'static str, String)> {
    let fid = parse_id(&req["id"]).ok_or(bad("bad id"))?;
    let ext = req["ext"].as_bool().unwrap_or(fid > 0x7FF);
    let (max, idt) = if ext { (0x1FFF_FFFF, IdType::Ext) } else { (0x7FF, IdType::Std) };
    if fid > max {
        return Err(bad(format!("id {fid:X} too big")));
    }
    let fd = req["fd"].as_bool().unwrap_or(false);
    let format = match (fd, req["brs"].as_bool().unwrap_or(false)) {
        (false, _) => FrameFormat::Classic,
        (true, false) => FrameFormat::FdNoBrs,
        (true, true) => FrameFormat::FdBrs,
    };
    let data = parse_hex(req["data"].as_str().unwrap_or("")).ok_or(bad("bad data hex"))?;
    Frame::new(fid, idt, format, &data).map_err(|e| bad(format!("frame: {e:?}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        assert_eq!(parse_id(&json!("7E8")), Some(0x7E8));
        assert_eq!(parse_id(&json!("0x18DAF110")), Some(0x18DA_F110));
        assert_eq!(parse_id(&json!(256)), Some(256));
        assert_eq!(parse_id(&json!("zz")), None);
        let f = Frame::new(0x123, IdType::Std, FrameFormat::FdBrs, &[1, 2, 3]).unwrap();
        let j = frame_json(&f, &Db::default(), true);
        assert_eq!(
            (j["id"].as_str(), j["fd"].as_bool(), j["brs"].as_bool(), j["data"].as_str()),
            (Some("123"), Some(true), Some(true), Some("01 02 03"))
        );
    }
}

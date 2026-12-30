//! The read URL never authorizes a binding. Only the machine which created a guest
//! holds its independent secret. No redirects, account cookies, passwords or URL logs.
use crate::settings::{self, Settings};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::Read,
    path::{Path, PathBuf},
    thread::JoinHandle,
    time::{Duration, Instant},
};

pub const SITE: &str = "https://wow.zhiliyouxian.com";
pub fn site() -> String {
    // Local development only. Never use a role's (possibly imported) URL as a control origin.
    std::env::var("REALM_COMPANION_LOCAL_PORT")
        .ok()
        .and_then(|s| s.parse::<u16>().ok())
        .map_or_else(|| SITE.into(), |port| format!("http://127.0.0.1:{port}"))
}
pub fn browse(fragment: &str) -> Result<(), String> {
    webbrowser::open(&format!("{}/{fragment}", site()))
        .map_err(|_| "无法打开浏览器，请手动访问月影大厅。".into())
}
enum Reply {
    Data(Value),
    Rejected(String),
}
fn request(base: &str, op: &str, body: Value) -> Result<Reply, String> {
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(Duration::from_secs(12))
        .build();
    let response = if op == "options" {
        agent.get(&format!("{base}/static/options.json")).call()
    } else {
        agent
            .post(&format!("{base}/api/guest/{op}"))
            .send_json(body)
    };
    let res = match response {
        Ok(res) => res,
        Err(ureq::Error::Status(code @ (400 | 403 | 409), res)) if op == "create" => {
            let detail = serde_json::from_reader::<_, Value>(res.into_reader().take(4096))
                .unwrap_or_default();
            // A proxy response is not evidence that an earlier timed-out POST
            // failed. Keep the same pending credential on ambiguous failures.
            let reason = detail["detail"]
                .as_str()
                .ok_or("未收到大厅确认，请稍后恢复创建。")?;
            if code == 403 && !reason.starts_with("游客建角暂时关闭") {
                return Err("未收到大厅确认，请稍后恢复创建。".into());
            }
            return Ok(Reply::Rejected(reason.chars().take(80).collect()));
        }
        Err(ureq::Error::Status(404, _)) => {
            return Err("月影大厅暂未提供此功能，或角色已失效。".into())
        }
        Err(ureq::Error::Status(429, _)) => return Err("请求频繁，请稍后重试。".into()),
        Err(ureq::Error::Status(code, res)) if code < 500 => {
            let msg = serde_json::from_reader::<_, Value>(res.into_reader().take(4096))
                .unwrap_or_default();
            return Err(msg["detail"]
                .as_str()
                .unwrap_or("请检查角色资料后重试。")
                .chars()
                .take(100)
                .collect());
        }
        _ => return Err("连接月影大厅失败，请检查网络后重试。".into()),
    };
    if res.status() != 200 {
        return Err("月影大厅返回了意外响应。".into());
    }
    serde_json::from_reader(res.into_reader().take(65536))
        .map(Reply::Data)
        .map_err(|_| "无法读取月影大厅响应。".into())
}
#[derive(Serialize, Deserialize, Clone)]
struct Pending {
    secret: String,
    character: Value,
}
fn pending_path(path: &Path) -> PathBuf {
    path.with_extension(format!(
        "{}.pending.json",
        blake3::hash(site().as_bytes()).to_hex()
    ))
}
fn receipt_path(path: &Path, url: &str) -> PathBuf {
    path.with_file_name("guest")
        .join(format!("{}.json", blake3::hash(url.as_bytes()).to_hex()))
}
fn read_pending(file: &Path) -> Option<Pending> {
    let p = serde_json::from_slice::<Pending>(&std::fs::read(file).ok()?).ok()?;
    let c = &p.character;
    (matches!(c["race"].as_u64(), Some(1..=8))
        && matches!(c["sex"].as_u64(), Some(0 | 1))
        && matches!(c["class_id"].as_u64(), Some(1..=5 | 7..=9 | 11))
        && c["name"].is_string()
        && p.secret.len() == 64
        && p.secret.bytes().all(|b| b.is_ascii_hexdigit()))
    .then_some(p)
}
fn is_current(file: &Path, p: &Pending) -> bool {
    read_pending(file).is_some_and(|old| old.secret == p.secret)
}
fn begin(path: &Path, character: Value) -> Result<Pending, String> {
    let file = pending_path(path);
    let _lock = settings::transaction_lock(&file)?;
    if file.exists() {
        let old = read_pending(&file).ok_or("无法恢复建角资料，请保留原始配置。")?;
        if character != old.character {
            return Err("上次创建尚未确认，请返回后恢复原角色。".into());
        }
        return Ok(old);
    }
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| "系统随机源不可用")?;
    let value = Pending {
        secret: bytes.iter().map(|b| format!("{b:02x}")).collect(),
        character,
    };
    settings::write_atomic(&file, &value)?;
    Ok(value)
}
fn save_created(
    path: &Path,
    base: &Settings,
    reply: &Value,
    pending: &Pending,
) -> Result<(Settings, String), String> {
    let token = reply["token"]
        .as_str()
        .filter(|s| {
            s.len() == 43
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        })
        .ok_or("服务器未返回有效角色地址")?;
    let url = format!("{}/c/{token}/status", site());
    let name = reply["name"]
        .as_str()
        .filter(|n| Some(*n) == pending.character["name"].as_str())
        .ok_or("角色返回信息不符")?;
    let file = pending_path(path);
    let _lock = settings::transaction_lock(&file)?;
    let before = if path.exists() {
        Settings::load(path)?
    } else {
        base.clone()
    };
    let current = is_current(&file, pending);
    let receipt = receipt_path(path, &url);
    if current && !receipt.exists() {
        settings::write_locked(&receipt, &json!({"secret":pending.secret}))?;
    }
    let mut updated = before.clone();
    if let Some(c) = updated.connections.iter().find(|c| c.status_url == url) {
        if current {
            std::fs::remove_file(file).map_err(|e| e.to_string())?;
        }
        return Ok((before, c.id.clone()));
    }
    if !current {
        return Err("建角请求已在其他窗口处理，请刷新角色列表。".into());
    }
    let id = updated.add_connection(name.into(), url.clone())?;
    let saved = updated.save_merged(&before, path)?;
    std::fs::remove_file(file).map_err(|e| e.to_string())?;
    Ok((saved, id))
}
#[derive(Default)]
pub struct Binding {
    secret: Option<String>,
    pub state: String,
    pub code: String,
    pub account: String,
    pub request_id: String,
    until: Option<Instant>,
    poll: Option<Instant>,
}
impl Binding {
    pub fn remaining(&self) -> u64 {
        self.until
            .map_or(0, |t| t.saturating_duration_since(Instant::now()).as_secs())
    }
    pub fn label(&self) -> &'static str {
        match self.state.as_str() {
            "bound" => "已绑定",
            "pending" => "待确认",
            "waiting" | "guest" => "未绑定",
            _ => "只读连接",
        }
    }
    fn load(path: &Path, url: &str) -> Self {
        let mut b = Self::default();
        if !url.starts_with(&format!("{}/c/", site())) {
            return b;
        }
        if let Some(data) = std::fs::read(receipt_path(path, url))
            .ok()
            .and_then(|v| serde_json::from_slice::<Value>(&v).ok())
        {
            if data["bound"] == true {
                b.state = "bound".into()
            } else if let Some(s) = data["secret"].as_str() {
                b.secret = Some(s.into());
                b.state = "guest".into();
                b.poll = Some(Instant::now())
            }
        }
        b
    }
    fn update(&mut self, path: &Path, url: &str, r: Value) -> Result<(), String> {
        let state = r["state"].as_str().ok_or("无法读取绑定进度")?;
        match state {
            "bound" => {
                settings::write_locked(&receipt_path(path, url), &json!({"bound":true}))?;
                self.secret = None;
            }
            "guest" | "pending" | "waiting" => {}
            _ => return Err("无法读取绑定进度".into()),
        }
        if state != "waiting" {
            self.code.clear()
        }
        if let Some(code) = r["code"]
            .as_str()
            .filter(|s| s.len() == 14 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        {
            self.code = code.into()
        }
        self.state = state.into();
        self.account = r["account"].as_str().unwrap_or_default().into();
        self.request_id = r["request_id"].as_str().unwrap_or_default().into();
        self.until = Some(
            Instant::now() + Duration::from_secs(r["expires_in"].as_u64().unwrap_or(0).min(600)),
        );
        self.poll =
            matches!(state, "waiting" | "pending").then(|| Instant::now() + Duration::from_secs(3));
        Ok(())
    }
}
struct Job {
    op: &'static str,
    url: String,
    launch: bool,
    thread: JoinHandle<Result<Reply, String>>,
}
#[derive(Default)]
pub struct Hall {
    pub options: Value,
    pub character: Value,
    pub error: String,
    pub error_url: String,
    pub locked: bool,
    pending: Option<Pending>,
    bindings: HashMap<String, Binding>,
    job: Option<Job>,
    pub welcome: bool,
    pub arriving: Option<(String, Instant)>,
}
pub fn initial() -> Value {
    json!({"name":"","race":4,"class_id":11,"sex":1,"skin":0,"face":0,"hair_style":0,"hair_color":0,"facial_hair":0})
}
impl Hall {
    pub fn binding(&mut self, path: &Path, url: &str) -> &Binding {
        self.bindings
            .entry(url.into())
            .or_insert_with(|| Binding::load(path, url))
    }
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }
    pub fn creating(&self) -> bool {
        self.job.as_ref().is_some_and(|j| j.op == "create") || self.arriving.is_some()
    }
    fn send(&mut self, op: &'static str, body: Value, url: &str, launch: bool) {
        if self.busy() {
            return;
        }
        self.error.clear();
        self.job = Some(Job {
            op,
            url: url.into(),
            launch,
            thread: std::thread::spawn(move || request(&site(), op, body)),
        });
    }
    pub fn open(&mut self, path: &Path) {
        self.error.clear();
        self.locked = false;
        if let Some(old) = read_pending(&pending_path(path)) {
            self.character = old.character;
            self.locked = true;
        } else if self.character.is_null() {
            self.character = initial()
        }
        if self.options.is_null() {
            self.send("options", Value::Null, "", false)
        }
    }
    pub fn create(&mut self, path: &Path) {
        if self.busy() {
            return;
        }
        let name = self.character["name"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .to_owned();
        if !(2..=12).contains(&name.chars().count())
            || !name.chars().all(|c| {
                c.is_ascii_alphabetic()
                    || matches!(c,'\u{3400}'..='\u{4dbf}'|'\u{4e00}'..='\u{9fff}')
            })
        {
            self.error = "名字需为 2 至 12 个汉字或英文字母。".into();
            return;
        }
        self.character["name"] = name.into();
        match begin(path, self.character.clone()) {
            Ok(p) => {
                self.locked = true;
                self.send("create", json!(p), "", false);
                self.pending = Some(p);
            }
            Err(e) => self.error = e,
        }
    }
    pub fn removed_guest(&mut self, path: &Path, old: &Settings, new: &Settings) -> bool {
        old.connections.iter().any(|c| {
            !new.connections.iter().any(|n| n.status_url == c.status_url)
                && matches!(
                    self.binding(path, &c.status_url).state.as_str(),
                    "guest" | "waiting" | "pending"
                )
        })
    }
    pub fn control(&mut self, url: &str, op: &'static str, launch: bool) {
        let Some(b) = self.bindings.get(url) else {
            return;
        };
        let Some(secret) = &b.secret else { return };
        self.send(
            op,
            json!({"secret":secret,"request_id":b.request_id}),
            url,
            launch,
        );
    }
    pub fn poll(&mut self, path: &Path, url: &str) {
        if !self.busy()
            && self
                .binding(path, url)
                .poll
                .is_some_and(|t| Instant::now() >= t)
        {
            self.control(url, "status", false)
        }
    }
    pub fn finish(&mut self, path: &Path, settings: &Settings) -> Option<Settings> {
        if !self.job.as_ref()?.thread.is_finished() {
            return None;
        }
        let job = self.job.take()?;
        let result = job
            .thread
            .join()
            .unwrap_or_else(|_| Err("连接中断，请重试".into()))
            .and_then(|reply| {
                let reply = match reply {
                    Reply::Data(v) => v,
                    Reply::Rejected(message) => {
                        let file = pending_path(path);
                        let _lock = settings::transaction_lock(&file)?;
                        if self.pending.take().is_some_and(|p| is_current(&file, &p)) {
                            std::fs::remove_file(file).map_err(|e| e.to_string())?;
                        }
                        self.locked = false;
                        return Err(message);
                    }
                };
                match job.op {
                    "options" => {
                        if !reply.is_object() || !crate::creator::valid_options(&reply) {
                            return Err("服务器外观选项不完整。".into());
                        }
                        self.options = reply;
                    }
                    "create" => {
                        let pending = self.pending.take().ok_or("未找到建角资料")?;
                        let (saved, id) = save_created(path, settings, &reply, &pending)?;
                        self.bindings.remove(&saved.status_url);
                        self.locked = false;
                        self.arriving = Some((id, Instant::now()));
                        return Ok(Some(saved));
                    }
                    _ => {
                        let binding = self.bindings.get_mut(&job.url).ok_or("角色已切换")?;
                        binding.update(path, &job.url, reply)?;
                        if job.launch && !binding.code.is_empty() {
                            browse(&format!("#claim={}", binding.code))?
                        }
                    }
                }
                Ok(None)
            });
        result.unwrap_or_else(|e| {
            if let Some(b) = self.bindings.get_mut(&job.url) {
                b.poll = b
                    .secret
                    .as_ref()
                    .map(|_| Instant::now() + Duration::from_secs(12))
            }
            self.error_url = job.url;
            self.error = e;
            None
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn scratch() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "companion-guest-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        dir.join("settings.json")
    }
    fn draft() -> Value {
        let mut c = initial();
        c["name"] = "艾琳".into();
        c
    }
    #[test]
    fn retry_is_idempotent_and_cannot_clear_another_request() {
        let path = scratch();
        let base = Settings::default();
        let p = begin(&path, draft()).unwrap();
        assert_eq!(p.secret.len(), 64);
        assert!(p.secret == begin(&path, draft()).unwrap().secret);
        let response = json!({"token":"a".repeat(43),"name":"艾琳"});
        let (saved, id) = save_created(&path, &base, &response, &p).unwrap();
        assert_eq!(saved.connections.len(), base.connections.len() + 1);
        let url = &saved.status_url;
        assert!(Binding::load(&path, url).secret.is_some());
        assert!(!std::fs::read_to_string(&path).unwrap().contains(&p.secret));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for f in [&path, &receipt_path(&path, url)] {
                assert_eq!(
                    std::fs::metadata(f).unwrap().permissions().mode() & 0o077,
                    0
                );
            }
        }
        let mut h = Hall::default();
        assert!(h.removed_guest(&path, &saved, &base));
        // A crash between writing settings and clearing the pending request.
        settings::write_locked(&pending_path(&path), &p).unwrap();
        let (again, old) = save_created(&path, &base, &response, &p).unwrap();
        assert!(again == saved && old == id && !pending_path(&path).exists());
        let next = begin(&path, draft()).unwrap();
        assert!(next.secret != p.secret);
        let mut b = Binding::load(&path, url);
        b.update(&path, url, json!({"state":"bound"})).unwrap();
        save_created(&path, &base, &response, &p).unwrap();
        assert!(is_current(&pending_path(&path), &next));
        assert!(Binding::load(&path, url).secret.is_none());
        assert!(!Hall::default().removed_guest(&path, &saved, &base));
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
    #[test]
    fn malformed_pending_cannot_index_creation_tables() {
        let path = scratch();
        let mut p = begin(&path, draft()).unwrap();
        p.character["race"] = 99.into();
        settings::write_locked(&pending_path(&path), &p).unwrap();
        assert!(read_pending(&pending_path(&path)).is_none());
        assert!(begin(&path, draft()).is_err());
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
    #[test]
    fn rejected_input_unlocks_but_network_failure_preserves_recovery() {
        let path = scratch();
        let mut h = Hall::default();
        for rejected in [false, true] {
            h.pending = Some(begin(&path, draft()).unwrap());
            h.locked = true;
            h.job = Some(Job {
                op: "create",
                url: String::new(),
                launch: false,
                thread: std::thread::spawn(move || {
                    if rejected {
                        Ok(Reply::Rejected("校验失败".into()))
                    } else {
                        Err("断网".into())
                    }
                }),
            });
            while h.busy() {
                h.finish(&path, &Settings::default());
                std::thread::yield_now();
            }
            assert_eq!(pending_path(&path).exists(), !rejected);
            assert_eq!(h.locked, !rejected);
        }
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
    fn wait(h: &mut Hall, path: &Path, s: &Settings) -> Option<Settings> {
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(15) {
            if let Some(next) = h.finish(path, s) {
                return Some(next);
            }
            if !h.busy() {
                assert!(h.error.is_empty(), "{}", h.error);
                return None;
            }
            std::thread::sleep(Duration::from_millis(12));
        }
        panic!("local hall did not respond")
    }
    #[test]
    #[ignore = "requires a disposable hall on REALM_COMPANION_LOCAL_PORT"]
    fn local_hall_round_trip() {
        let base = site();
        assert!(base.starts_with("http://127.0.0.1:"));
        let path = scratch();
        let mut s = Settings::default();
        s.connections.clear();
        s.selected_connection_id = None;
        s.status_url.clear();
        let mut h = Hall::default();
        h.open(&path);
        wait(&mut h, &path, &s);
        assert!(crate::creator::valid_options(&h.options));
        h.character = draft();
        h.create(&path);
        let saved = wait(&mut h, &path, &s).unwrap();
        assert_eq!(saved.connections.len(), 1);
        let url = &saved.status_url;
        let status = || {
            ureq::get(url)
                .call()
                .ok()
                .and_then(|r| r.into_json::<Value>().ok())
                .unwrap()
        };
        let first = status();
        assert_eq!(first["character"], "艾琳");
        assert_eq!(first["appearance"]["race"], 4);
        assert!(first["activity"].is_string());
        assert_eq!(h.binding(&path, url).state, "guest");
        h.control(url, "claim", false);
        wait(&mut h, &path, &saved);
        let code = h.binding(&path, url).code.clone();
        assert_eq!(code.len(), 14);
        let mut random = [0_u8; 32];
        getrandom::fill(&mut random).unwrap();
        let account = blake3::hash(&random).to_hex().to_string();
        let signup=ureq::post(&format!("{base}/api/register")).send_json(json!({
            "email":format!("r{}@example.com",&account[..18]),"password":account,"question":"第一处营地","answer":"幽影谷"
        })).unwrap();
        let cookie = signup
            .header("Set-Cookie")
            .unwrap()
            .split(';')
            .next()
            .unwrap();
        let post = |p: &str, body: Value| {
            ureq::post(&format!("{base}/api/bind/{p}"))
                .set("Cookie", cookie)
                .send_json(body)
                .unwrap()
                .into_json::<Value>()
                .unwrap()
        };
        let preview = post("preview", json!({"code":code}));
        assert!(preview.get("token").is_none());
        let check = post("request", json!({"code":code}));
        // Restart while the web browser waits for approval.
        let mut h = Hall::default();
        h.poll(&path, url);
        wait(&mut h, &path, &saved);
        assert!(h.binding(&path, url).request_id == check["request_id"]);
        h.control(url, "confirm", false);
        wait(&mut h, &path, &saved);
        assert_eq!(h.binding(&path, url).state, "bound");
        assert!(Binding::load(&path, url).secret.is_none());
        assert_eq!(
            post("status", json!({"request_id":check["request_id"]}))["state"],
            "bound"
        );
        assert_eq!(first["visual_session"], status()["visual_session"]);
        assert!(Settings::load(&path).unwrap().status_url == *url);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}

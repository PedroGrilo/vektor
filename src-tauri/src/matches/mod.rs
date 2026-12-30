//! Match history from CS2's Game State Integration (GSI): the official way the
//! game reports its own state. Vektor drops a `gamestate_integration_vektor.cfg`
//! in the game's cfg folder; CS2 then POSTs JSON to a local port while you play.
//! Nothing is read from the game's memory.

pub mod tracker;

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::journal;
use crate::win::files::write_atomic;
use tracker::{LiveMatch, MatchRecord, Payload, Tracker};

pub const PORT: u16 = 31982;
const CFG_NAME: &str = "gamestate_integration_vektor.cfg";
const MAX_BODY: usize = 1 << 20;
const MAX_MATCHES: usize = 300;
/// The game sends a heartbeat every 30 s; silence this long means it closed.
const IDLE_S: u64 = 120;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchesStatus {
    /// our cfg is in the game's cfg folder
    pub installed: bool,
    pub listening: bool,
    /// seconds since the game last reported, if it did this run
    pub last_seen_s: Option<u64>,
    pub live: Option<LiveMatch>,
    pub error: Option<String>,
}

#[derive(Default)]
struct State {
    tracker: Tracker,
    listening: bool,
    last_seen: Option<u64>,
    error: Option<String>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static FILE_LOCK: Mutex<()> = Mutex::new(());

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(lock(&STATE).get_or_insert_with(State::default))
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

// ---------- token & cfg ----------

#[derive(Serialize, Deserialize)]
struct Secret {
    token: String,
}

fn new_token() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut out = String::new();
    for i in 0..2u8 {
        // RandomState is seeded from the OS RNG.
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
        h.write_u8(i);
        out += &format!("{:016x}", h.finish());
    }
    out
}

/// Shared secret the game echoes in every payload, so only CS2 (reading our
/// cfg) can feed the history.
fn token() -> String {
    let path = journal::data_dir().join("gsi.json");
    if let Some(s) = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Secret>(&b).ok())
        && s.token.len() == 32
        && s.token.chars().all(|c| c.is_ascii_hexdigit())
    {
        return s.token;
    }
    let token = new_token();
    let _ = write_atomic(&path, &serde_json::to_vec(&Secret { token: token.clone() }).unwrap_or_default());
    token
}

fn render_cfg(token: &str) -> String {
    format!(
        "\"Vektor\"\n{{\n\t\"uri\"\t\"http://127.0.0.1:{PORT}/\"\n\t\"timeout\"\t\"5.0\"\n\t\"buffer\"\t\"0.1\"\n\t\"throttle\"\t\"0.5\"\n\t\"heartbeat\"\t\"30.0\"\n\
         \t\"auth\"\n\t{{\n\t\t\"token\"\t\"{token}\"\n\t}}\n\
         \t\"data\"\n\t{{\n\t\t\"provider\"\t\"1\"\n\t\t\"map\"\t\"1\"\n\t\t\"round\"\t\"1\"\n\t\t\"player_id\"\t\"1\"\n\t\t\"player_state\"\t\"1\"\n\t\t\"player_match_stats\"\t\"1\"\n\t}}\n}}\n"
    )
}

fn cfg_path() -> Result<std::path::PathBuf> {
    Ok(crate::cs2::csgo_dir()?.join("cfg").join(CFG_NAME))
}

fn installed() -> bool {
    let Ok(path) = cfg_path() else { return false };
    std::fs::read_to_string(path).is_ok_and(|s| s == render_cfg(&token()))
}

pub fn install() -> Result<MatchesStatus> {
    let path = cfg_path()?;
    std::fs::write(&path, render_cfg(&token()))?;
    Ok(status())
}

pub fn uninstall() -> Result<MatchesStatus> {
    let path = cfg_path()?;
    if path.exists() {
        std::fs::remove_file(path)?;
    }
    Ok(status())
}

pub fn status() -> MatchesStatus {
    let installed = installed();
    let t = now();
    with_state(|s| MatchesStatus {
        installed,
        listening: s.listening,
        last_seen_s: s.last_seen.map(|l| t.saturating_sub(l)),
        live: s.tracker.live(),
        error: s.error.clone(),
    })
}

/// Map of the match being played, for tagging FPS sessions.
pub fn current_map() -> Option<String> {
    with_state(|s| s.tracker.live().map(|l| l.map))
}

// ---------- history ----------

fn history_path() -> std::path::PathBuf {
    journal::data_dir().join("matches.json")
}

fn parse_history(bytes: &[u8]) -> Vec<MatchRecord> {
    let mut v: Vec<MatchRecord> = serde_json::from_slice(bytes).unwrap_or_default();
    v.retain(|m| !m.id.is_empty() && m.map.len() <= 64 && m.avg_fps.is_none_or(f64::is_finite) && m.p1_fps.is_none_or(f64::is_finite));
    v.truncate(MAX_MATCHES);
    v
}

fn load() -> Vec<MatchRecord> {
    std::fs::read(history_path()).map(|b| parse_history(&b)).unwrap_or_default()
}

fn write(all: &[MatchRecord]) -> Result<()> {
    write_atomic(&history_path(), &serde_json::to_vec_pretty(all)?)
}

pub fn history() -> Result<Vec<MatchRecord>> {
    let _g = lock(&FILE_LOCK);
    Ok(load())
}

pub fn delete(id: &str) -> Result<Vec<MatchRecord>> {
    let _g = lock(&FILE_LOCK);
    let mut all = load();
    let n = all.len();
    all.retain(|m| m.id != id);
    if all.len() != n {
        write(&all)?;
    }
    Ok(all)
}

fn save(mut m: MatchRecord) {
    m.id = format!("m{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    m.date = crate::memory::now_iso8601();
    if let Some(f) = crate::fps::live_summary() {
        m.avg_fps = Some(f.avg_fps);
        m.p1_fps = Some(f.p1_fps);
    }
    let _g = lock(&FILE_LOCK);
    let mut all = load();
    all.insert(0, m);
    all.truncate(MAX_MATCHES);
    if let Err(e) = write(&all) {
        with_state(|s| s.error = Some(format!("não foi possível guardar a partida: {e}")));
    }
}

// ---------- receiver ----------

/// Handle one decoded body. Returns false when the token does not match.
fn accept_payload(body: &[u8], token: &str) -> bool {
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(body) else { return false };
    if v.pointer("/auth/token").and_then(|t| t.as_str()) != Some(token) {
        return false;
    }
    let p: Payload = serde_json::from_value(v).unwrap_or_default();
    let t = now();
    let done = with_state(|s| {
        s.last_seen = Some(t);
        s.tracker.feed(&p, t)
    });
    if let Some(m) = done {
        save(m);
    }
    true
}

fn read_request(stream: &mut TcpStream) -> Option<Vec<u8>> {
    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 8192];
    let header_end = loop {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        if buf.len() > 16 * 1024 {
            return None;
        }
    };
    let head = std::str::from_utf8(&buf[..header_end]).ok()?;
    if !head.starts_with("POST ") {
        return None;
    }
    let len: usize = head
        .lines()
        .find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("content-length")).map(|(_, v)| v.trim()))?
        .parse()
        .ok()?;
    if len > MAX_BODY {
        return None;
    }
    let mut body = buf[header_end..].to_vec();
    while body.len() < len {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(len);
    Some(body)
}

fn serve(listener: TcpListener) {
    let token = token();
    for conn in listener.incoming() {
        let Ok(mut stream) = conn else { continue };
        if !stream.peer_addr().is_ok_and(|a| a.ip().is_loopback()) {
            continue;
        }
        let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
        let ok = read_request(&mut stream).is_some_and(|b| accept_payload(&b, &token));
        let reply: &[u8] = if ok {
            b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        } else {
            b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        };
        let _ = stream.write_all(reply);
    }
}

/// Vektor is closing: a match that is over, with its result still on the screen,
/// would be lost with it.
pub fn on_exit() {
    if let Some(m) = with_state(|s| s.tracker.live().filter(|l| l.phase == "gameover").and_then(|_| s.tracker.close())) {
        save(m);
    }
}

/// Background threads (non-Lite): the local receiver and the idle check that
/// closes a match when the game quits.
pub fn spawn() {
    match TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, PORT))) {
        Ok(l) => {
            with_state(|s| s.listening = true);
            let _ = std::thread::Builder::new().name("vektor-gsi".into()).spawn(move || serve(l));
        }
        Err(e) => {
            with_state(|s| s.error = Some(format!("a porta {PORT} está ocupada ({e})")));
        }
    }
    let _ = std::thread::Builder::new().name("vektor-gsi-idle".into()).spawn(|| loop {
        std::thread::sleep(Duration::from_secs(15));
        let t = now();
        let done = with_state(|s| if s.tracker.idle_for(t).is_some_and(|i| i > IDLE_S) { s.tracker.close() } else { None });
        if let Some(m) = done {
            save(m);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cfg_has_token_and_port() {
        let c = render_cfg("abc");
        assert!(c.contains(&format!("\"uri\"\t\"http://127.0.0.1:{PORT}/\"")));
        assert!(c.contains("\"token\"\t\"abc\""));
        assert!(c.contains("\"player_match_stats\"\t\"1\""));
        assert_eq!(c.matches('{').count(), c.matches('}').count());
    }

    #[test]
    fn token_is_hex() {
        let t = new_token();
        assert_eq!(t.len(), 32);
        assert!(t.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(t, new_token());
    }

    #[test]
    fn wrong_token_is_rejected() {
        assert!(!accept_payload(br#"{"auth":{"token":"nope"}}"#, "right"));
        assert!(!accept_payload(b"not json", "right"));
        assert!(accept_payload(br#"{"auth":{"token":"right"}}"#, "right"));
    }

    #[test]
    fn http_round_trip() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let h = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            read_request(&mut s)
        });
        let mut c = TcpStream::connect(addr).unwrap();
        let body = br#"{"a":1}"#;
        write!(c, "POST / HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n", body.len()).unwrap();
        c.write_all(body).unwrap();
        assert_eq!(h.join().unwrap().as_deref(), Some(&body[..]));
    }

    #[test]
    fn untrusted_history() {
        assert!(parse_history(b"[{]").is_empty());
    }
}

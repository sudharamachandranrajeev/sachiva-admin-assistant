//! Ollama on this computer, through its own HTTP API at 127.0.0.1 only
//! (see [`super::local_address`]). Sachiva never installs, starts or pulls
//! anything: it lists the models already there and says plainly what is
//! missing. The answer form goes in Ollama's `format` field, and the reply
//! is checked again here.

use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::json;

use super::{NOT_IN_FORM, Prompt, json_in};

/// Largest reply read, in bytes.
const MAX_REPLY: usize = 8 * 1024 * 1024;

fn not_running(addr: &str) -> String {
    format!(
        "Ollama is not running at {addr}. Start it (open the Ollama app, or run \"ollama serve\"), then check again. \
         Sachiva does not install or start it."
    )
}

/// A connection to Ollama: TCP to 127.0.0.1 in the app, a socket pair in
/// tests (so the tests never open a network connection).
pub trait Conn: Read + Write {
    fn read_timeout(&self, d: Duration) -> std::io::Result<()>;
}

impl Conn for TcpStream {
    fn read_timeout(&self, d: Duration) -> std::io::Result<()> {
        self.set_read_timeout(Some(d))
    }
}

#[cfg(unix)]
impl Conn for std::os::unix::net::UnixStream {
    fn read_timeout(&self, d: Duration) -> std::io::Result<()> {
        self.set_read_timeout(Some(d))
    }
}

/// Connect to `addr`, which must be 127.0.0.1.
pub fn connect(addr: SocketAddr) -> Result<TcpStream, String> {
    if addr.ip() != std::net::IpAddr::from([127, 0, 0, 1]) {
        return Err("Sachiva only talks to Ollama on this computer (127.0.0.1).".into());
    }
    TcpStream::connect_timeout(&addr, Duration::from_secs(3)).map_err(|_| not_running(&addr.to_string()))
}

/// One HTTP/1.1 request over `s` to the Ollama at `host`. Returns the
/// status code and the body. Stops at `timeout` or when `stop` is set.
fn http(
    mut s: impl Conn,
    host: &str,
    method: &str,
    path: &str,
    body: Option<&str>,
    timeout: Duration,
    stop: &Arc<AtomicBool>,
) -> Result<(u16, String), String> {
    let started = Instant::now();
    s.read_timeout(Duration::from_millis(200)).map_err(|e| e.to_string())?;
    let body = body.unwrap_or("");
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: Sachiva\r\nAccept: application/json\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    s.write_all(head.as_bytes()).and_then(|_| s.write_all(body.as_bytes())).map_err(|_| not_running(host))?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        if stop.load(Ordering::SeqCst) {
            return Err("Stopped. Nothing was used.".into());
        }
        if started.elapsed() >= timeout {
            return Err(
                "The local model took too long, so Sachiva stopped waiting. A smaller model may be quicker, or allow \
                 more time in Settings."
                    .into(),
            );
        }
        match s.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if buf.len() > MAX_REPLY {
                    return Err("Ollama's reply was too large.".into());
                }
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {}
            Err(_) => break,
        }
    }
    parse_response(&buf).ok_or_else(|| format!("Something answered at {host}, but not as Ollama does."))
}

/// Status code and body of a raw HTTP/1.1 response, with chunked bodies
/// joined.
fn parse_response(raw: &[u8]) -> Option<(u16, String)> {
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&raw[..split]).ok()?;
    let mut body = raw[split + 4..].to_vec();
    let mut lines = head.split("\r\n");
    let code: u16 = lines.next()?.split_whitespace().nth(1)?.parse().ok()?;
    let chunked = lines.any(|l| {
        let l = l.to_ascii_lowercase();
        l.starts_with("transfer-encoding:") && l.contains("chunked")
    });
    if chunked {
        let mut out = Vec::new();
        let mut rest = &body[..];
        loop {
            let end = rest.windows(2).position(|w| w == b"\r\n")?;
            let size =
                usize::from_str_radix(std::str::from_utf8(&rest[..end]).ok()?.split(';').next()?.trim(), 16).ok()?;
            rest = &rest[end + 2..];
            if size == 0 {
                break;
            }
            out.extend_from_slice(rest.get(..size)?);
            rest = rest.get(size + 2..).unwrap_or(&[]);
        }
        body = out;
    }
    Some((code, String::from_utf8_lossy(&body).into_owned()))
}

/// The models Ollama has, by name. Errors are plain words.
pub fn models(addr: SocketAddr) -> Result<Vec<String>, String> {
    models_over(connect(addr)?, &addr.to_string())
}

fn models_over(conn: impl Conn, addr: &str) -> Result<Vec<String>, String> {
    let stop = Arc::new(AtomicBool::new(false));
    let (code, body) = http(conn, addr, "GET", "/api/tags", None, Duration::from_secs(5), &stop)?;
    if code != 200 {
        return Err(format!("Something answered at {addr}, but not as Ollama does (error {code})."));
    }
    let v: serde_json::Value =
        serde_json::from_str(&body).map_err(|_| format!("Something answered at {addr}, but not as Ollama does."))?;
    let mut names: Vec<String> = v
        .get("models")
        .and_then(|m| m.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|m| m.get("name").or_else(|| m.get("model")).and_then(|n| n.as_str()))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names.dedup();
    Ok(names)
}

/// Whether `name` is among `models`; a name with no tag means ":latest".
pub fn has_model(models: &[String], name: &str) -> bool {
    let full = |n: &str| if n.contains(':') { n.to_owned() } else { format!("{n}:latest") };
    models.iter().any(|m| full(m) == full(name))
}

/// The `/api/chat` body: the answer form in `format`, no streaming, and a
/// low temperature so the wording stays close to the original.
pub fn chat_body(prompt: &Prompt, model: &str) -> serde_json::Value {
    json!({
        "model": model,
        "messages": [
            { "role": "system", "content": prompt.system },
            { "role": "user", "content": prompt.message }
        ],
        "format": prompt.schema,
        "stream": false,
        "options": { "temperature": 0 }
    })
}

/// Send one request and return the JSON answer, unchecked.
pub fn ask(
    addr: SocketAddr,
    model: &str,
    prompt: &Prompt,
    timeout: Duration,
    stop: &Arc<AtomicBool>,
) -> Result<serde_json::Value, String> {
    if model.trim().is_empty() {
        return Err("Choose an Ollama model in Settings first.".into());
    }
    ask_over(connect(addr)?, &addr.to_string(), model, prompt, timeout, stop)
}

fn ask_over(
    conn: impl Conn,
    addr: &str,
    model: &str,
    prompt: &Prompt,
    timeout: Duration,
    stop: &Arc<AtomicBool>,
) -> Result<serde_json::Value, String> {
    if model.trim().is_empty() {
        return Err("Choose an Ollama model in Settings first.".into());
    }
    let body = chat_body(prompt, model).to_string();
    let (code, text) = http(conn, addr, "POST", "/api/chat", Some(&body), timeout, stop)?;
    let reply: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    let error = reply.get("error").and_then(|e| e.as_str()).unwrap_or_default();
    if code == 404 || (error.contains("not found") && error.contains("model")) {
        return Err(format!(
            "Ollama is running, but the model {model} is not on this computer. To get it, run: ollama pull {model}"
        ));
    }
    if code != 200 {
        let extra = if error.is_empty() { String::new() } else { format!(": {error}") };
        return Err(format!("Ollama answered with error {code}{extra}."));
    }
    let content = reply.pointer("/message/content").and_then(|c| c.as_str()).unwrap_or_default();
    json_in(content).ok_or_else(|| NOT_IN_FORM.to_string())
}

#[cfg(all(test, unix))]
mod tests {
    use std::io::BufRead;
    use std::os::unix::net::UnixStream;

    use super::*;
    use crate::ai::Action;

    const HOST: &str = "127.0.0.1:11434";

    /// A stand-in for Ollama over a socket pair (no network): answers one
    /// request with `reply` after `delay`, and hands back what it was sent.
    fn server(reply: String, delay: Duration) -> (UnixStream, std::thread::JoinHandle<String>) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let h = std::thread::spawn(move || {
            let mut r = std::io::BufReader::new(theirs.try_clone().unwrap());
            let mut head = String::new();
            let mut len = 0;
            loop {
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap();
                }
                head.push_str(&line);
                if line == "\r\n" {
                    break;
                }
            }
            let mut body = vec![0; len];
            r.read_exact(&mut body).unwrap();
            std::thread::sleep(delay);
            let mut s = theirs;
            let _ = s.write_all(reply.as_bytes());
            let _ = s.shutdown(std::net::Shutdown::Write);
            format!("{head}{}", String::from_utf8(body).unwrap())
        });
        (ours, h)
    }

    fn ok(body: &str) -> String {
        format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len())
    }

    fn prompt() -> Prompt {
        Prompt {
            action: Action::AskEntry,
            system: "Be brief.".into(),
            message: "Work-log entry:\nChased 2 POs".into(),
            schema: json!({"type": "object"}),
        }
    }

    fn no_stop() -> Arc<AtomicBool> {
        Arc::new(AtomicBool::new(false))
    }

    #[test]
    fn installed_models_are_listed() {
        let (conn, h) = server(ok(r#"{"models":[{"name":"qwen2.5:7b"},{"name":"llama3.2:3b"}]}"#), Duration::ZERO);
        assert_eq!(models_over(conn, HOST).unwrap(), ["llama3.2:3b", "qwen2.5:7b"]);
        let sent = h.join().unwrap();
        assert!(sent.starts_with("GET /api/tags HTTP/1.1\r\nHost: 127.0.0.1:11434\r\n"), "{sent}");
        assert!(has_model(&["llama3.2:latest".into()], "llama3.2"));
        assert!(!has_model(&["llama3.2:3b".into()], "llama3.2"));
    }

    #[test]
    fn other_hosts_are_refused_before_connecting() {
        for bad in ["192.0.2.1:11434", "[::1]:11434", "203.0.113.1:11434"] {
            let addr: SocketAddr = bad.parse().unwrap();
            assert!(models(addr).unwrap_err().contains("only talks to Ollama on this computer (127.0.0.1)"), "{bad}");
            let err = ask(addr, "m", &prompt(), Duration::from_secs(1), &no_stop()).unwrap_err();
            assert!(err.contains("127.0.0.1"), "{bad}: {err}");
        }
    }

    #[test]
    fn a_chat_reply_gives_its_json_and_sends_the_prompt() {
        let reply =
            json!({"message": {"role": "assistant", "content": "{\"questions\":[{\"text\":\"What changed?\"}]}"}});
        let (conn, h) = server(ok(&reply.to_string()), Duration::ZERO);
        let v = ask_over(conn, HOST, "llama3.2:3b", &prompt(), Duration::from_secs(10), &no_stop()).unwrap();
        assert_eq!(v["questions"][0]["text"], "What changed?");
        let sent = h.join().unwrap();
        assert!(sent.starts_with("POST /api/chat HTTP/1.1"));
        let body: serde_json::Value = serde_json::from_str(&sent[sent.find("\r\n\r\n").unwrap() + 4..]).unwrap();
        assert_eq!(body["messages"][1]["content"], "Work-log entry:\nChased 2 POs");
        assert_eq!((body["stream"].as_bool(), body["model"].as_str()), (Some(false), Some("llama3.2:3b")));
        assert_eq!(body["format"], json!({"type": "object"}));
    }

    #[test]
    fn chunked_replies_are_joined() {
        let body = json!({"message": {"content": "{\"a\":1}"}}).to_string();
        let (a, b) = body.split_at(10);
        let raw = format!(
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{a}\r\n{:x}\r\n{b}\r\n0\r\n\r\n",
            a.len(),
            b.len()
        );
        let (conn, _h) = server(raw, Duration::ZERO);
        assert_eq!(ask_over(conn, HOST, "m", &prompt(), Duration::from_secs(10), &no_stop()).unwrap(), json!({"a": 1}));
    }

    #[test]
    fn non_json_and_missing_models_are_refused() {
        let reply = json!({"message": {"content": "Here are three questions: ..."}});
        let (conn, _h) = server(ok(&reply.to_string()), Duration::ZERO);
        assert_eq!(ask_over(conn, HOST, "m", &prompt(), Duration::from_secs(10), &no_stop()).unwrap_err(), NOT_IN_FORM);
        let missing = "HTTP/1.1 404 Not Found\r\n\r\n{\"error\":\"model 'x' not found\"}";
        let (conn, _h) = server(missing.into(), Duration::ZERO);
        let err = ask_over(conn, HOST, "x", &prompt(), Duration::from_secs(10), &no_stop()).unwrap_err();
        assert!(err.contains("ollama pull x"), "{err}");
        let (conn, _h) = server(ok("{}"), Duration::ZERO);
        assert!(
            ask_over(conn, HOST, " ", &prompt(), Duration::from_secs(10), &no_stop()).unwrap_err().contains("Choose")
        );
        let (conn, _h) = server("hello".into(), Duration::ZERO);
        assert!(models_over(conn, HOST).unwrap_err().contains("not as Ollama does"));
    }

    #[test]
    fn a_slow_model_is_given_up_on_and_stop_works() {
        let (conn, _h) = server(ok("{}"), Duration::from_secs(5));
        let started = Instant::now();
        let err = ask_over(conn, HOST, "m", &prompt(), Duration::from_millis(400), &no_stop()).unwrap_err();
        assert!(err.contains("took too long"), "{err}");
        assert!(started.elapsed() < Duration::from_secs(3));
        let (conn, _h) = server(ok("{}"), Duration::from_secs(5));
        let stop = no_stop();
        stop.store(true, Ordering::SeqCst);
        assert!(
            ask_over(conn, HOST, "m", &prompt(), Duration::from_secs(10), &stop).unwrap_err().starts_with("Stopped")
        );
    }
}

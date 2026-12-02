//! Optional AI help for the work log, on the desktop only. It is off until
//! the user turns it on, and even then nothing runs by itself: each request
//! is built here from text that has already been through the checker's
//! mask, shown to the user in full, and sent only when they press Send.
//!
//! Two providers, neither of which Sachiva signs in to or stores a key for:
//! - the user's own Claude Code, run as `claude -p` (see [`claude`]);
//! - Ollama on this computer, at 127.0.0.1 only (see [`ollama`]).
//!
//! Every reply is checked against a fixed form. A reply that is not JSON in
//! that form is refused as a whole; inside a good reply, anything that does
//! not cite an entry or adds a number the log does not have is dropped.
//! Nothing the AI writes is saved until the user accepts it.

pub mod ask;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub mod claude;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub mod ollama;
pub mod polish;

use std::sync::LazyLock;

use jiff::Timestamp;
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::checker;

/// Settings key.
pub const KEY: &str = "ai_help";
/// Settings key for the log of what was sent.
pub const SENT_KEY: &str = "ai_help.sent";
/// Most requests kept in "What was sent".
pub const MAX_SENT: usize = 200;
/// How long a request may take before it is stopped, in seconds.
pub const DEFAULT_TIMEOUT: u32 = 90;
/// Ollama's own address on this computer.
pub const DEFAULT_OLLAMA_HOST: &str = "127.0.0.1:11434";
/// Said when a reply cannot be used at all.
pub const NOT_IN_FORM: &str = "The AI's reply was not in the expected form, so nothing from it was used. Try again.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Provider {
    /// The user's own Claude Code (`claude -p`).
    #[default]
    ClaudeCode,
    /// Ollama on this computer.
    Ollama,
}

impl Provider {
    pub fn label(self) -> &'static str {
        match self {
            Provider::ClaudeCode => "My Claude Code (claude -p)",
            Provider::Ollama => "Local Ollama",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Off until the user turns it on.
    pub enabled: bool,
    pub provider: Provider,
    /// The Ollama model, such as "llama3.2:3b".
    pub ollama_model: String,
    /// Where Ollama listens. Only 127.0.0.1 is allowed.
    pub ollama_host: String,
    /// Seconds before a request is stopped.
    pub timeout_secs: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            enabled: false,
            provider: Provider::ClaudeCode,
            ollama_model: String::new(),
            ollama_host: DEFAULT_OLLAMA_HOST.into(),
            timeout_secs: DEFAULT_TIMEOUT,
        }
    }
}

/// Longest model name, in characters.
pub const MAX_MODEL: usize = 100;

impl Settings {
    /// Whether AI help shows at all. On a phone or tablet it never does.
    pub fn on(&self, desktop: bool) -> bool {
        desktop && self.enabled
    }

    /// Trim and check: a model name of plain characters, a local Ollama
    /// address, and a timeout from 10 seconds to 10 minutes.
    pub fn tidy(mut self) -> Result<Settings, String> {
        self.ollama_model = self.ollama_model.trim().to_owned();
        if self.ollama_model.chars().count() > MAX_MODEL
            || !self.ollama_model.chars().all(|c| c.is_ascii_alphanumeric() || "._:/-".contains(c))
        {
            return Err("That model name has characters Ollama does not use.".into());
        }
        let host = self.ollama_host.trim();
        self.ollama_host = if host.is_empty() { DEFAULT_OLLAMA_HOST.into() } else { host.to_owned() };
        local_address(&self.ollama_host)?;
        self.timeout_secs = self.timeout_secs.clamp(10, 600);
        Ok(self)
    }

    /// The model as shown in the preview.
    pub fn model_label(&self) -> String {
        match self.provider {
            Provider::ClaudeCode => "Your Claude Code's default model".into(),
            Provider::Ollama if self.ollama_model.is_empty() => "No model chosen".into(),
            Provider::Ollama => self.ollama_model.clone(),
        }
    }
}

/// The Ollama address as 127.0.0.1 and a port. "localhost" means the same;
/// any other host, a user name, a path or a query is refused, so a request
/// can never leave this computer this way.
pub fn local_address(host: &str) -> Result<std::net::SocketAddr, String> {
    let refuse = || Err("Sachiva only talks to Ollama on this computer (127.0.0.1).".to_string());
    let mut h = host.trim();
    if let Some(rest) = h.strip_prefix("http://") {
        h = rest;
    } else if h.contains("://") {
        return refuse();
    }
    let h = h.strip_suffix('/').unwrap_or(h);
    if h.contains(['/', '@', '?', '#', '[', ']', ' ']) {
        return refuse();
    }
    let (name, port) = match h.rsplit_once(':') {
        Some((n, p)) => (n, p.parse::<u16>().map_err(|_| "That port is not a number.".to_string())?),
        None => (h, 11434),
    };
    if !(name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost")) || port == 0 {
        return refuse();
    }
    Ok(std::net::SocketAddr::from(([127, 0, 0, 1], port)))
}

/// What a request is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    /// "Polish this story".
    PolishStory,
    /// "Ask me about this" on a log entry.
    AskEntry,
    /// "Ask me about this" on a story.
    AskStory,
}

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Action::PolishStory => "Polish this story",
            Action::AskEntry => "Ask me about this entry",
            Action::AskStory => "Ask me about this story",
        }
    }
}

/// One request, exactly as it will be sent: the instructions, the message
/// and the form the answer must take. Built only from masked text.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Prompt {
    pub action: Action,
    pub system: String,
    pub message: String,
    pub schema: serde_json::Value,
}

impl Prompt {
    /// The answer form as sent.
    pub fn schema_text(&self) -> String {
        self.schema.to_string()
    }
}

/// A fresh id for a prepared request.
pub fn token() -> String {
    uuid::Uuid::now_v7().to_string()
}

/// Text after the checker's mask: "[phone]" instead of a phone number.
pub fn masked(text: &str, year: i32) -> String {
    checker::mask(text, &checker::check(text, year))
}

/// One request in "What was sent".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sent {
    pub at: Timestamp,
    pub action: Action,
    pub provider: Provider,
    pub model: String,
    /// The message as sent.
    pub message: String,
}

/// Add a request to the log, newest first, keeping at most [`MAX_SENT`].
pub fn record(log: &mut Vec<Sent>, sent: Sent) {
    log.insert(0, sent);
    log.truncate(MAX_SENT);
}

/// The JSON object in a reply: the whole text, or the part between the
/// first "{" and the last "}" (models often wrap it in a code fence).
pub fn json_in(text: &str) -> Option<serde_json::Value> {
    let (start, end) = (text.find('{')?, text.rfind('}')?);
    if end < start {
        return None;
    }
    serde_json::from_str::<serde_json::Value>(&text[start..=end]).ok().filter(serde_json::Value::is_object)
}

static DIGITS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d[\d,]*(?:\.\d+)?").expect("digits"));
static WORDS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b[a-z]+\b").expect("words"));

fn word_value(w: &str) -> Option<f64> {
    const SMALL: [&str; 18] = [
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    const TENS: [&str; 8] = ["twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
    let w = w.to_ascii_lowercase();
    if let Some(i) = SMALL.iter().position(|s| *s == w) {
        return Some(i as f64 + 2.0);
    }
    if let Some(i) = TENS.iter().position(|s| *s == w) {
        return Some((i as f64 + 2.0) * 10.0);
    }
    match w.as_str() {
        "dozen" => Some(12.0),
        "hundred" => Some(100.0),
        "thousand" => Some(1000.0),
        "million" => Some(1e6),
        _ => None,
    }
}

/// The numbers in a piece of text, written as digits or as words ("two",
/// "forty", "a dozen"). "One" is left out: it reads as a word too often.
pub fn numbers(text: &str) -> Vec<f64> {
    let mut out: Vec<f64> =
        DIGITS.find_iter(text).filter_map(|m| m.as_str().trim_end_matches(',').replace(',', "").parse().ok()).collect();
    out.extend(WORDS.find_iter(text).filter_map(|m| word_value(m.as_str())));
    out
}

/// The first number in `text` that is not in `allowed`, if any.
pub fn new_number(text: &str, allowed: &[f64]) -> Option<f64> {
    numbers(text).into_iter().find(|n| !allowed.iter().any(|a| (a - n).abs() < 1e-9))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ai_help_is_off_by_default_and_never_on_a_phone() {
        let s = Settings::default();
        assert!(!s.enabled);
        assert!(!s.on(true));
        let on = Settings { enabled: true, ..Settings::default() };
        assert!(on.on(true));
        assert!(!on.on(false), "Android and iOS never show it");
        let stored: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(stored, Settings::default(), "nothing saved means off");
        assert_eq!(s.timeout_secs, 90);
        assert_eq!(s.ollama_host, "127.0.0.1:11434");
    }

    #[test]
    fn ollama_must_be_on_this_computer() {
        let ok = |h: &str| local_address(h).map(|a| a.to_string());
        assert_eq!(ok("127.0.0.1:11434"), Ok("127.0.0.1:11434".into()));
        assert_eq!(ok("http://127.0.0.1:11434/"), Ok("127.0.0.1:11434".into()));
        assert_eq!(ok("localhost:8080"), Ok("127.0.0.1:8080".into()));
        assert_eq!(ok("127.0.0.1"), Ok("127.0.0.1:11434".into()));
        for bad in [
            "198.51.100.5:11434",
            "203.0.113.1",
            "0.0.0.0:11434",
            "example.com:11434",
            "127.0.0.1.example.com",
            "127.0.0.2:11434",
            "https://127.0.0.1:11434",
            "http://user@example.com:11434",
            "http://127.0.0.1:11434@example.com",
            "http://127.0.0.1:11434/api/../x",
            "[::1]:11434",
            "127.0.0.1:0",
            "127.0.0.1:99999",
        ] {
            assert!(local_address(bad).is_err(), "{bad} must be refused");
        }
        let s = Settings { ollama_host: "example.com".into(), ..Settings::default() };
        assert!(s.tidy().is_err());
        let s = Settings { ollama_model: "llama3.2:3b; rm -rf".into(), ..Settings::default() };
        assert!(s.tidy().is_err());
        let s = Settings { ollama_host: " ".into(), timeout_secs: 1, ..Settings::default() }.tidy().unwrap();
        assert_eq!((s.ollama_host.as_str(), s.timeout_secs), ("127.0.0.1:11434", 10));
    }

    #[test]
    fn numbers_as_digits_and_words() {
        assert_eq!(numbers("Filled 14 of 16 slots, 88% and 1,200 letters"), [14.0, 16.0, 88.0, 1200.0]);
        assert_eq!(numbers("Booked twelve patients and a dozen more"), [12.0, 12.0]);
        assert!(numbers("No one was missed").is_empty());
        assert_eq!(new_number("I booked 6 patients", &[6.0]), None);
        assert_eq!(new_number("I booked 7 patients", &[6.0]), Some(7.0));
        assert_eq!(new_number("I booked twenty patients", &[6.0]), Some(20.0));
    }

    #[test]
    fn the_log_of_what_was_sent_is_newest_first_and_capped() {
        let at: Timestamp = "2026-12-01T09:00:00Z".parse().unwrap();
        let mut log = Vec::new();
        for i in 0..MAX_SENT + 5 {
            record(
                &mut log,
                Sent {
                    at,
                    action: Action::AskEntry,
                    provider: Provider::Ollama,
                    model: "m".into(),
                    message: format!("{i}"),
                },
            );
        }
        assert_eq!(log.len(), MAX_SENT);
        assert_eq!(log[0].message, format!("{}", MAX_SENT + 4));
    }

    #[test]
    fn json_is_found_inside_a_fence_and_refused_otherwise() {
        assert!(json_in("```json\n{\"a\":1}\n```").is_some());
        assert!(json_in("Sure! Here you go").is_none());
        assert!(json_in("{not json}").is_none());
        assert!(json_in("[1,2]").is_none());
    }
}

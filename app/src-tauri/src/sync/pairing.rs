//! Adding a device, as brahma_core's pairing dialogs do.
//!
//! On a signed-in device, "Add a device" opens a pairing record on the
//! server and shows its link as a QR code (and a Copy link button). The
//! link carries the server address, the record's id and 32 random bytes the
//! server never sees ([`brahma_sync::links::PairingLink`]); no account keys.
//! The new device answers with its name and a public key; both show the
//! same six-digit code. Only after Allow does this device seal the
//! account's keys to that public key. Deny, Cancel or the code running out
//! withdraws the record, so the link cannot be used again.
//!
//! On a phone the system camera opens `sachiva://pair?…` in Sachiva
//! ([`pair_link`] checks it); on a computer the link is pasted.

use std::time::{Duration, Instant};

use brahma_sync::links::BrahmaLink;
use brahma_sync::pairing::{self, JoinRequest, JoinTicket, PairingGrant};
use brahma_sync::{Account, PairingLink, SecretStore, SyncError};
use serde::Serialize;

/// The scheme Sachiva's pairing links use and the system opens it for.
pub const SCHEME: &str = "sachiva";

/// How long a code lasts. The server deletes the record after 10 minutes;
/// stop a little sooner so neither device races it.
pub const LIFETIME: Duration = Duration::from_secs(9 * 60 + 50);

/// Longer than any real pairing link: anything bigger is not one.
const LINK_MAX: usize = 2048;

/// A link the system opened Sachiva with, checked: only
/// `sachiva://pair?s=…&p=…&k=…` is taken. Setup and moved links are pasted
/// in Settings › Sync, never acted on from outside the app.
pub fn pair_link(text: &str) -> Result<PairingLink, String> {
    const NOT_OURS: &str = "That link is not a Sachiva pairing link.";
    let text = text.trim();
    if text.len() > LINK_MAX {
        return Err(NOT_OURS.into());
    }
    let (scheme, rest) = text.split_once("://").ok_or(NOT_OURS)?;
    let host = rest.split(['?', '/', '#']).next().unwrap_or("");
    if scheme != SCHEME || host != "pair" {
        return Err(NOT_OURS.into());
    }
    match BrahmaLink::parse(text).map_err(|e| e.to_string())? {
        BrahmaLink::Pair(link) => Ok(link),
        _ => Err(NOT_OURS.into()),
    }
}

/// The pairing link as an SVG QR code: dark on white, with the quiet zone
/// scanners need.
pub fn qr_svg(text: &str) -> Result<String, String> {
    use qrcode::render::svg;
    let code = qrcode::QrCode::with_error_correction_level(text.as_bytes(), qrcode::EcLevel::M)
        .map_err(|_| "That link is too long for a QR code.".to_string())?;
    let svg = code
        .render::<svg::Color>()
        .min_dimensions(232, 232)
        .quiet_zone(true)
        .dark_color(svg::Color("#000000"))
        .light_color(svg::Color("#ffffff"))
        .build();
    // Shown inside the page: drop the XML declaration.
    Ok(match svg.find("<svg") {
        Some(i) => svg[i..].to_string(),
        None => svg,
    })
}

/// "“Pixel 8” (Android)", as the approving device names the one asking.
pub fn describe(r: &JoinRequest) -> String {
    let name = r.name.trim();
    let name = if name.is_empty() { "A device".to_string() } else { format!("“{name}”") };
    let platform = match r.platform.as_str() {
        "android" => "Android",
        "linux" => "Linux",
        "windows" => "Windows",
        "macos" => "macOS",
        "ios" => "iOS",
        _ => "",
    };
    if platform.is_empty() { name } else { format!("{name} ({platform})") }
}

/// The server could not be reached this time: keep trying until the code
/// runs out.
fn passing(e: &SyncError) -> bool {
    e.to_string().contains("Sync server unreachable")
}

pub const EXPIRED: &str = "This code expired. Make a new one.";
pub const DENIED: &str = "Denied. Nothing was sent to that device.";
const REFUSED: &str =
    "A device answered with something that does not match this code, so it was refused. Make a new code and try again.";
pub const JOIN_EXPIRED: &str = "The code expired before the other device allowed this one. Make a new code there.";

/// Where an offer stands, for the Add a device box.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "step", rename_all = "camelCase")]
pub enum Step {
    /// Showing the QR code and link; nobody has asked yet.
    Showing,
    /// A device asked: "Let this device in?" with the code both show.
    Asked { name: String, code: String },
    /// Allowed: waiting for the new device to take its keys.
    Finishing { name: String },
    /// The new device is in.
    Done { name: String },
    /// Over: expired, denied, cancelled or refused. The code is withdrawn.
    Ended { message: String },
}

/// One "Add a device" in progress on the signed-in device.
pub struct Offer {
    pub link: PairingLink,
    pub deadline: Instant,
    pub step: Step,
    request: Option<JoinRequest>,
}

impl Offer {
    /// Opens a pairing record on the server, good for `lifetime`.
    pub fn start<S: SecretStore>(
        account: &mut Account<S>,
        lifetime: Duration,
        now: Instant,
    ) -> Result<Offer, SyncError> {
        let link = account.offer_pairing(SCHEME)?;
        Ok(Offer { link, deadline: now + lifetime, step: Step::Showing, request: None })
    }

    pub fn left(&self, now: Instant) -> Duration {
        self.deadline.saturating_duration_since(now)
    }

    fn end<S: SecretStore>(&mut self, account: &mut Account<S>, message: &str) {
        let _ = account.cancel_pairing(&self.link);
        self.request = None;
        self.step = Step::Ended { message: message.into() };
    }

    /// Look at the server again: has a device asked, or taken its keys?
    pub fn check<S: SecretStore>(&mut self, account: &mut Account<S>, now: Instant) -> &Step {
        let open = matches!(self.step, Step::Showing | Step::Asked { .. });
        if open && now >= self.deadline {
            self.end(account, EXPIRED);
            return &self.step;
        }
        match &self.step {
            Step::Showing => match account.pairing_request(&self.link) {
                Ok(Some(r)) => {
                    let code = pairing::code(&self.link, &r.public_key);
                    self.step = Step::Asked { name: describe(&r), code };
                    self.request = Some(r);
                }
                Ok(None) => {}
                Err(e) if passing(&e) => {}
                Err(SyncError::Message(m)) if m.contains("did not come from this pairing code") => {
                    self.end(account, REFUSED)
                }
                Err(e) => self.end(account, &e.to_string()),
            },
            Step::Finishing { name } => {
                if let Ok(true) = account.pairing_finished(&self.link) {
                    self.step = Step::Done { name: name.clone() };
                }
            }
            _ => {}
        }
        &self.step
    }

    /// Allow: seal the account's keys to the device that asked.
    pub fn allow<S: SecretStore>(&mut self, account: &mut Account<S>, now: Instant) -> Result<&Step, SyncError> {
        let Step::Asked { name, .. } = &self.step else {
            return Err(SyncError::Message("No device is asking to join.".into()));
        };
        let name = name.clone();
        if now >= self.deadline {
            self.end(account, EXPIRED);
            return Ok(&self.step);
        }
        let request = self.request.clone().expect("asked has a request");
        match account.approve_pairing(&self.link, &request) {
            Ok(()) => self.step = Step::Finishing { name },
            Err(e) => self.end(account, &e.to_string()),
        }
        Ok(&self.step)
    }

    /// Deny: withdraw the code; the device asking is told it was declined.
    pub fn deny<S: SecretStore>(&mut self, account: &mut Account<S>) -> &Step {
        self.end(account, DENIED);
        &self.step
    }

    /// Closing the box: withdraw the code unless the device already has its
    /// keys.
    pub fn cancel<S: SecretStore>(&mut self, account: &mut Account<S>) {
        if !matches!(self.step, Step::Finishing { .. } | Step::Done { .. }) {
            let _ = account.cancel_pairing(&self.link);
        }
    }
}

/// The new device's side: the ticket and when it runs out.
pub struct Joining {
    pub ticket: JoinTicket,
    pub deadline: Instant,
}

impl Joining {
    /// Ask to join through `link`; show the ticket's code.
    pub fn start<S: SecretStore>(
        account: &mut Account<S>,
        link: &PairingLink,
        name: &str,
        lifetime: Duration,
        now: Instant,
    ) -> Result<Joining, SyncError> {
        if account.signed_in()? {
            return Err(SyncError::Message(
                "This device already syncs. To add another device, use Add a device here, or scan this code with that device instead.".into(),
            ));
        }
        Ok(Joining { ticket: account.request_join(link, name)?, deadline: now + lifetime })
    }

    /// The keys, once the other device allowed this one; None while waiting.
    /// Err when it was denied or ran out.
    pub fn check<S: SecretStore>(&self, account: &Account<S>, now: Instant) -> Result<Option<PairingGrant>, SyncError> {
        if now >= self.deadline {
            return Err(SyncError::Message(JOIN_EXPIRED.into()));
        }
        match account.join_grant(&self.ticket) {
            Err(e) if passing(&e) => Ok(None),
            r => r,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "sachiva://pair?s=https%3A%2F%2Fsync.example.com&p=abcdefghij12345&k=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

    #[test]
    fn only_sachiva_pair_links_are_taken() {
        let link = pair_link(GOOD).unwrap();
        assert_eq!(link.id, "abcdefghij12345");
        assert_eq!(link.server.host_str(), Some("sync.example.com"));
        assert_eq!(link.scheme, "sachiva");
        assert!(pair_link(&format!("  {GOOD}\n")).is_ok(), "spaces around are fine");
        for bad in [
            // Another app's or a web scheme.
            GOOD.replacen("sachiva", "artha", 1),
            GOOD.replacen("sachiva", "https", 1),
            GOOD.replacen("sachiva", "SACHIVA", 1),
            // Other hosts: setup and moved links are pasted, never opened.
            "sachiva://setup?s=https%3A%2F%2Fsync.example.com&i=ABCD".into(),
            "sachiva://moved?s=https%3A%2F%2Fsync.example.com".into(),
            GOOD.replacen("://pair", "://pair.example.com", 1),
            GOOD.replacen("://pair", "://evil", 1),
            // Malformed or incomplete.
            "sachiva:pair?p=x".into(),
            "sachiva://pair".into(),
            GOOD.replacen("p=abcdefghij12345", "p=short", 1),
            GOOD.replacen("&k=", "&x=", 1),
            GOOD.replacen("https%3A%2F%2F", "ftp%3A%2F%2F", 1),
            // Plain http only to the user's own network.
            GOOD.replacen("https%3A", "http%3A", 1),
            format!("{GOOD}&pad={}", "a".repeat(LINK_MAX)),
            String::new(),
        ] {
            assert!(pair_link(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_qr_code_is_an_svg() {
        let svg = qr_svg(GOOD).unwrap();
        assert!(svg.starts_with("<svg"), "{}", &svg[..40]);
        assert!(svg.contains("#000000") && svg.contains("#ffffff"));
        assert!(svg.len() > 500);
        assert!(qr_svg(&"x".repeat(8000)).is_err());
    }

    #[test]
    fn the_asking_device_is_named() {
        let r = |name: &str, platform: &str| JoinRequest {
            name: name.into(),
            platform: platform.into(),
            public_key: [1; 32],
        };
        assert_eq!(describe(&r("Pixel 8", "android")), "“Pixel 8” (Android)");
        assert_eq!(describe(&r("  ", "windows")), "A device (Windows)");
        assert_eq!(describe(&r("Desk", "plan9")), "“Desk”");
    }
}

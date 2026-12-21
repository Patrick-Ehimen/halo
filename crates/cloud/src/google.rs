//! Google Calendar, read-only: signing in with OAuth (loopback redirect and
//! PKCE), and turning calendar events into time blocks.
//!
//! Each event becomes a block with an id worked out from its calendar and
//! event ids, so importing again never duplicates and two Macs importing the
//! same event produce the same block.

use chrono::{DateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::encode::{base64url, parse_query, percent_encode, sha256};

/// Read-only calendar access, nothing else.
pub const SCOPE: &str = "https://www.googleapis.com/auth/calendar.readonly";
pub const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
pub const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
pub const REVOKE_URL: &str = "https://oauth2.googleapis.com/revoke";
pub const API: &str = "https://www.googleapis.com/calendar/v3";
/// Days of events imported, from the start of today.
pub const DAYS: i64 = 7;
/// Refresh this many seconds before the access token runs out.
const REFRESH_MARGIN_SECS: i64 = 60;

/// The PKCE S256 challenge for a verifier.
pub fn challenge(verifier: &str) -> String {
    base64url(&sha256(verifier.as_bytes()))
}

/// Where to send the browser to sign in.
pub fn auth_url(client_id: &str, redirect_uri: &str, verifier: &str, state: &str) -> String {
    let params = [
        ("client_id", client_id),
        ("redirect_uri", redirect_uri),
        ("response_type", "code"),
        ("scope", SCOPE),
        ("access_type", "offline"),
        // Ask every time, so Google always returns a refresh token.
        ("prompt", "consent"),
        ("code_challenge", &challenge(verifier)),
        ("code_challenge_method", "S256"),
        ("state", state),
    ];
    let query = params
        .iter()
        .map(|(k, v)| format!("{k}={}", percent_encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    format!("{AUTH_URL}?{query}")
}

/// Why the browser didn't come back with a code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallbackError {
    /// The user said no on Google's page.
    Denied,
    /// The reply wasn't for this sign-in.
    WrongState,
    /// No code in the reply (or not a sign-in reply at all, like a favicon).
    NoCode,
}

impl CallbackError {
    pub fn message(self) -> &'static str {
        match self {
            CallbackError::Denied => "Google Calendar wasn't connected: access was declined",
            CallbackError::WrongState | CallbackError::NoCode => {
                "Google sent back something unexpected. Try connecting again."
            }
        }
    }
}

/// Reads the code from the redirect's request line
/// (`GET /?state=…&code=… HTTP/1.1`).
pub fn code_from_redirect(request_line: &str, state: &str) -> Result<String, CallbackError> {
    let target = request_line.split_whitespace().nth(1).unwrap_or_default();
    let query = target.split_once('?').map(|(_, q)| q).unwrap_or_default();
    let pairs = parse_query(query);
    let get = |key: &str| {
        pairs
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    };
    if get("error").is_some() {
        return Err(CallbackError::Denied);
    }
    let code = get("code")
        .filter(|c| !c.is_empty())
        .ok_or(CallbackError::NoCode)?;
    if get("state") != Some(state) {
        return Err(CallbackError::WrongState);
    }
    Ok(code.to_owned())
}

/// A Google connection. Stored whole in the Keychain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Token {
    pub access_token: String,
    pub refresh_token: String,
    /// Unix seconds the access token stops working.
    pub expires_at: i64,
    /// The account, from the primary calendar's id. Filled in on first import.
    #[serde(default)]
    pub email: Option<String>,
}

impl Token {
    pub fn needs_refresh(&self, now_secs: i64) -> bool {
        now_secs >= self.expires_at - REFRESH_MARGIN_SECS
    }
}

#[derive(Debug, Deserialize)]
struct TokenReply {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: i64,
}

/// Reads a token reply. A refresh reply has no refresh token, so the one
/// already held carries over.
pub fn token_from_reply(body: &str, now_secs: i64, previous: Option<&Token>) -> Option<Token> {
    let r: TokenReply = serde_json::from_str(body).ok()?;
    let refresh_token = r
        .refresh_token
        .or_else(|| previous.map(|p| p.refresh_token.clone()))?;
    (!r.access_token.is_empty() && !refresh_token.is_empty()).then(|| Token {
        access_token: r.access_token,
        refresh_token,
        expires_at: now_secs + r.expires_in,
        email: previous.and_then(|p| p.email.clone()),
    })
}

/// Whether a failed token request means the connection is gone for good
/// (revoked, or the refresh token expired) rather than a passing problem.
pub fn token_revoked(status: u16, body: &str) -> bool {
    status == 400 && body.contains("invalid_grant")
}

/// The calendars to import (the ones ticked in Google Calendar), and the
/// account's email (the primary calendar's id).
pub fn calendars_from_reply(body: &str) -> Option<(Vec<String>, Option<String>)> {
    let v: Value = serde_json::from_str(body).ok()?;
    let items = v.get("items")?.as_array()?;
    let mut ids = Vec::new();
    let mut email = None;
    for item in items {
        let Some(id) = item.get("id").and_then(Value::as_str) else {
            continue;
        };
        let primary = item.get("primary").and_then(Value::as_bool) == Some(true);
        if primary {
            email = Some(id.to_owned());
        }
        if primary || item.get("selected").and_then(Value::as_bool) == Some(true) {
            ids.push(id.to_owned());
        }
    }
    Some((ids, email))
}

/// One event, ready to become a time block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// The block's id: the same for this event on every Mac.
    pub block_id: String,
    pub title: String,
    /// Unix ms.
    pub starts_at: i64,
    pub ends_at: i64,
}

fn time_of(v: Option<&Value>) -> Option<i64> {
    // All-day events have `date` instead of `dateTime`; they aren't blocks.
    let text = v?.get("dateTime")?.as_str()?;
    DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|t| t.timestamp_millis())
}

fn declined(event: &Value) -> bool {
    event
        .get("attendees")
        .and_then(Value::as_array)
        .is_some_and(|people| {
            people.iter().any(|p| {
                p.get("self").and_then(Value::as_bool) == Some(true)
                    && p.get("responseStatus").and_then(Value::as_str) == Some("declined")
            })
        })
}

/// The events in one page of an events list, and the next page's token.
pub fn events_from_reply(body: &str, calendar_id: &str) -> Option<(Vec<Event>, Option<String>)> {
    let v: Value = serde_json::from_str(body).ok()?;
    let items = v.get("items").and_then(Value::as_array);
    let events = items
        .into_iter()
        .flatten()
        .filter(|e| e.get("status").and_then(Value::as_str) != Some("cancelled"))
        .filter(|e| !declined(e))
        .filter_map(|e| {
            let id = e.get("id")?.as_str()?;
            let starts_at = time_of(e.get("start"))?;
            let ends_at = time_of(e.get("end"))?;
            if ends_at <= starts_at {
                return None;
            }
            let title = e
                .get("summary")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Busy");
            Some(Event {
                block_id: block_id(calendar_id, id),
                title: title.chars().take(200).collect(),
                starts_at,
                ends_at,
            })
        })
        .collect();
    let next = v
        .get("nextPageToken")
        .and_then(Value::as_str)
        .map(str::to_owned);
    Some((events, next))
}

/// A UUID-shaped id from the calendar and event ids (FNV-1a, 128-bit), so
/// every Mac gives the same event the same block.
pub fn block_id(calendar_id: &str, event_id: &str) -> String {
    const OFFSET: u128 = 0x6c62272e07bb014262b821756295c58d;
    const PRIME: u128 = 0x0000000001000000000000000000013B;
    let mut h = OFFSET;
    for b in "google-calendar\0"
        .bytes()
        .chain(calendar_id.bytes())
        .chain([0])
        .chain(event_id.bytes())
    {
        h ^= u128::from(b);
        h = h.wrapping_mul(PRIME);
    }
    let mut bytes = h.to_be_bytes();
    // Mark it as a version 8 (custom) UUID with the RFC 4122 variant.
    bytes[6] = (bytes[6] & 0x0f) | 0x80;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

/// RFC 3339 for the API's `timeMin`/`timeMax`.
pub fn rfc3339(ms: i64) -> String {
    Utc.timestamp_millis_opt(ms)
        .single()
        .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sign_in_url_asks_for_read_only_calendar_access_with_pkce() {
        let url = auth_url("id.apps", "http://127.0.0.1:5123", "verifier", "st8");
        assert!(url.starts_with(AUTH_URL));
        assert!(url.contains("client_id=id.apps"));
        assert!(url.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A5123"));
        assert!(url.contains("scope=https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fcalendar.readonly"));
        assert!(url.contains(&format!("code_challenge={}", challenge("verifier"))));
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains("access_type=offline"));
        assert!(url.contains("state=st8"));
    }

    #[test]
    fn the_redirect_gives_the_code_only_for_this_sign_in() {
        let line = "GET /?state=st8&code=4%2F0Abc&scope=x HTTP/1.1";
        assert_eq!(code_from_redirect(line, "st8"), Ok("4/0Abc".into()));
        assert_eq!(
            code_from_redirect(line, "other"),
            Err(CallbackError::WrongState)
        );
        assert_eq!(
            code_from_redirect("GET /?error=access_denied&state=st8 HTTP/1.1", "st8"),
            Err(CallbackError::Denied)
        );
        assert_eq!(
            code_from_redirect("GET /favicon.ico HTTP/1.1", "st8"),
            Err(CallbackError::NoCode)
        );
    }

    #[test]
    fn tokens_carry_the_refresh_token_over() {
        let first = token_from_reply(
            r#"{"access_token":"a1","refresh_token":"r1","expires_in":3599,"scope":"x"}"#,
            1_000,
            None,
        )
        .unwrap();
        assert_eq!(first.expires_at, 4_599);
        assert!(!first.needs_refresh(4_538));
        assert!(first.needs_refresh(4_539));

        let with_email = Token {
            email: Some("me@gmail.com".into()),
            ..first.clone()
        };
        let next = token_from_reply(
            r#"{"access_token":"a2","expires_in":3599}"#,
            5_000,
            Some(&with_email),
        )
        .unwrap();
        assert_eq!(next.refresh_token, "r1");
        assert_eq!(next.access_token, "a2");
        assert_eq!(next.email.as_deref(), Some("me@gmail.com"));

        assert_eq!(
            token_from_reply(r#"{"access_token":"a","expires_in":1}"#, 0, None),
            None
        );
        assert!(token_revoked(400, r#"{"error":"invalid_grant"}"#));
        assert!(!token_revoked(500, "invalid_grant"));
    }

    #[test]
    fn calendars_are_the_ticked_ones_plus_primary() {
        let body = r#"{"items":[
            {"id":"me@gmail.com","primary":true,"selected":true},
            {"id":"team@group.calendar.google.com","selected":true},
            {"id":"holidays@group.v.calendar.google.com"},
            {"id":"hidden@group.calendar.google.com","selected":false}
        ]}"#;
        let (ids, email) = calendars_from_reply(body).unwrap();
        assert_eq!(ids, ["me@gmail.com", "team@group.calendar.google.com"]);
        assert_eq!(email.as_deref(), Some("me@gmail.com"));
    }

    #[test]
    fn events_skip_all_day_cancelled_declined_and_empty() {
        let body = r#"{
          "nextPageToken": "p2",
          "items": [
            {"id":"e1","summary":"  Standup ","start":{"dateTime":"2026-11-23T09:00:00+01:00"},"end":{"dateTime":"2026-11-23T09:15:00+01:00"}},
            {"id":"e2","summary":"Holiday","start":{"date":"2026-11-23"},"end":{"date":"2026-11-24"}},
            {"id":"e3","status":"cancelled","start":{"dateTime":"2026-11-23T10:00:00Z"},"end":{"dateTime":"2026-11-23T11:00:00Z"}},
            {"id":"e4","summary":"Declined","start":{"dateTime":"2026-11-23T12:00:00Z"},"end":{"dateTime":"2026-11-23T13:00:00Z"},
             "attendees":[{"email":"me@gmail.com","self":true,"responseStatus":"declined"}]},
            {"id":"e5","start":{"dateTime":"2026-11-23T14:00:00Z"},"end":{"dateTime":"2026-11-23T14:30:00Z"}},
            {"id":"e6","summary":"Zero","start":{"dateTime":"2026-11-23T15:00:00Z"},"end":{"dateTime":"2026-11-23T15:00:00Z"}}
          ]
        }"#;
        let (events, next) = events_from_reply(body, "me@gmail.com").unwrap();
        assert_eq!(next.as_deref(), Some("p2"));
        let titles: Vec<&str> = events.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles, ["Standup", "Busy"]);
        // 09:00 in UTC+1 is 08:00 UTC.
        assert_eq!(events[0].starts_at, 1_795_420_800_000);
        assert_eq!(events[0].ends_at - events[0].starts_at, 15 * 60_000);
        assert_eq!(events[0].block_id, block_id("me@gmail.com", "e1"));
    }

    #[test]
    fn block_ids_are_stable_uuids_and_distinct() {
        let a = block_id("me@gmail.com", "e1");
        assert_eq!(a, block_id("me@gmail.com", "e1"));
        assert_ne!(a, block_id("me@gmail.com", "e2"));
        assert_ne!(a, block_id("other@gmail.com", "e1"));
        // The separator keeps ("ab","c") and ("a","bc") apart.
        assert_ne!(block_id("ab", "c"), block_id("a", "bc"));
        assert_eq!(a.len(), 36);
        let parts: Vec<&str> = a.split('-').collect();
        assert_eq!(
            parts.iter().map(|p| p.len()).collect::<Vec<_>>(),
            [8, 4, 4, 4, 12]
        );
        assert!(parts[2].starts_with('8'));
        assert!(matches!(&parts[3][..1], "8" | "9" | "a" | "b"));
    }

    #[test]
    fn times_go_out_as_utc_rfc3339() {
        assert_eq!(rfc3339(1_795_420_800_000), "2026-11-23T08:00:00Z");
    }
}

//! Sign-in with a one-time email code (Supabase Auth, `type: "email"`):
//! checking what the user typed, reading Supabase's replies, and knowing when
//! a session needs refreshing.

use serde::{Deserialize, Serialize};

/// Refresh this many seconds before the access token runs out.
const REFRESH_MARGIN_SECS: i64 = 60;

/// A trimmed, lowercased email if it looks like one. Supabase checks it for
/// real; this only catches typos before a round trip.
pub fn valid_email(input: &str) -> Option<String> {
    let email = input.trim().to_lowercase();
    let (local, domain) = email.split_once('@')?;
    let ok = !local.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !email.contains(char::is_whitespace)
        && email.matches('@').count() == 1
        && email.len() <= 254;
    ok.then_some(email)
}

/// The code from the email, digits only. Spaces and dashes people type or
/// paste are dropped. Supabase sends 6 digits by default (up to 10).
pub fn valid_code(input: &str) -> Option<String> {
    let code: String = input
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect();
    (code.chars().all(|c| c.is_ascii_digit()) && (6..=10).contains(&code.len())).then_some(code)
}

/// A signed-in session. Stored whole in the Keychain, never in SQLite or JS.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub access_token: String,
    pub refresh_token: String,
    /// Unix seconds the access token stops working.
    pub expires_at: i64,
    pub user_id: String,
    pub email: String,
}

impl Session {
    /// Whether to refresh before using it.
    pub fn needs_refresh(&self, now_secs: i64) -> bool {
        now_secs >= self.expires_at - REFRESH_MARGIN_SECS
    }
}

/// Supabase Auth's reply to a verify or refresh.
#[derive(Debug, Deserialize)]
struct Grant {
    access_token: String,
    refresh_token: String,
    expires_in: Option<i64>,
    expires_at: Option<i64>,
    user: GrantUser,
}

#[derive(Debug, Deserialize)]
struct GrantUser {
    id: String,
    email: Option<String>,
}

/// Reads a session out of a successful verify or refresh reply.
pub fn session_from_reply(body: &str, now_secs: i64) -> Option<Session> {
    let g: Grant = serde_json::from_str(body).ok()?;
    let expires_at = g
        .expires_at
        .or_else(|| g.expires_in.map(|s| now_secs + s))?;
    if g.access_token.is_empty() || g.refresh_token.is_empty() || g.user.id.is_empty() {
        return None;
    }
    Some(Session {
        access_token: g.access_token,
        refresh_token: g.refresh_token,
        expires_at,
        user_id: g.user.id,
        email: g.user.email.unwrap_or_default(),
    })
}

/// An auth failure, in words for the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthError {
    /// The code is wrong or has expired.
    BadCode,
    /// Too many emails sent; wait.
    RateLimited,
    BadEmail,
    /// The refresh token no longer works: sign in again.
    SignedOut,
    /// Anything else, including no network.
    Unavailable,
}

impl AuthError {
    pub fn message(self) -> &'static str {
        match self {
            AuthError::BadCode => "That code didn't work. Check it, or send a new one.",
            AuthError::RateLimited => "Too many codes sent. Wait a minute, then try again.",
            AuthError::BadEmail => "Check the email address",
            AuthError::SignedOut => "You've been signed out. Sign in again to keep syncing.",
            AuthError::Unavailable => "Couldn't reach sync. Check your connection and try again.",
        }
    }
}

#[derive(Debug, Default, Deserialize)]
struct ErrorBody {
    error_code: Option<String>,
    code: Option<serde_json::Value>,
    error: Option<String>,
}

/// Classifies a failed Supabase Auth reply by status and body.
pub fn auth_error(status: u16, body: &str) -> AuthError {
    let e: ErrorBody = serde_json::from_str(body).unwrap_or_default();
    let code = e
        .error_code
        .or_else(|| e.code.and_then(|c| c.as_str().map(str::to_owned)))
        .or(e.error)
        .unwrap_or_default();
    match code.as_str() {
        "otp_expired" | "otp_disabled" | "invalid_otp" => AuthError::BadCode,
        "over_email_send_rate_limit" | "over_request_rate_limit" => AuthError::RateLimited,
        "email_address_invalid" | "validation_failed" => AuthError::BadEmail,
        "refresh_token_not_found"
        | "refresh_token_already_used"
        | "session_not_found"
        | "invalid_grant" => AuthError::SignedOut,
        _ if status == 429 => AuthError::RateLimited,
        _ if status == 403 || status == 401 => AuthError::BadCode,
        _ => AuthError::Unavailable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emails_are_tidied_and_typos_caught() {
        assert_eq!(
            valid_email("  Ose@Example.com "),
            Some("ose@example.com".into())
        );
        assert_eq!(valid_email("a@b.co"), Some("a@b.co".into()));
        for bad in [
            "",
            "ose",
            "ose@",
            "@example.com",
            "ose@example",
            "o se@x.com",
            "a@@b.com",
            "a@.com",
            "a@b.",
        ] {
            assert_eq!(valid_email(bad), None, "{bad}");
        }
    }

    #[test]
    fn codes_keep_only_digits_of_the_right_length() {
        assert_eq!(valid_code("123456"), Some("123456".into()));
        assert_eq!(valid_code(" 123 456 "), Some("123456".into()));
        assert_eq!(valid_code("123-456"), Some("123456".into()));
        assert_eq!(valid_code("12345"), None);
        assert_eq!(valid_code("12345a"), None);
        assert_eq!(valid_code("12345678901"), None);
    }

    const REPLY: &str = r#"{
        "access_token": "a.b.c", "token_type": "bearer", "expires_in": 3600,
        "expires_at": 1795000000, "refresh_token": "r1",
        "user": { "id": "4b1c-uuid", "email": "ose@example.com", "aud": "authenticated" }
    }"#;

    #[test]
    fn a_verify_reply_becomes_a_session() {
        let s = session_from_reply(REPLY, 1_794_996_400).unwrap();
        assert_eq!(s.access_token, "a.b.c");
        assert_eq!(s.refresh_token, "r1");
        assert_eq!(s.expires_at, 1_795_000_000);
        assert_eq!(s.user_id, "4b1c-uuid");
        assert_eq!(s.email, "ose@example.com");
    }

    #[test]
    fn expiry_falls_back_to_expires_in() {
        let body = REPLY.replace(r#""expires_at": 1795000000,"#, "");
        let s = session_from_reply(&body, 1_000).unwrap();
        assert_eq!(s.expires_at, 4_600);
    }

    #[test]
    fn a_broken_reply_is_no_session() {
        assert_eq!(session_from_reply("{}", 0), None);
        assert_eq!(session_from_reply("not json", 0), None);
        let empty = REPLY.replace(r#""refresh_token": "r1""#, r#""refresh_token": """#);
        assert_eq!(session_from_reply(&empty, 0), None);
    }

    #[test]
    fn it_refreshes_a_minute_early() {
        let s = session_from_reply(REPLY, 0).unwrap();
        assert!(!s.needs_refresh(1_794_999_939));
        assert!(s.needs_refresh(1_794_999_940));
        assert!(s.needs_refresh(1_795_000_500));
    }

    #[test]
    fn errors_read_as_plain_words() {
        let e = |status, body: &str| auth_error(status, body);
        assert_eq!(
            e(
                403,
                r#"{"code":403,"error_code":"otp_expired","msg":"Token has expired or is invalid"}"#
            ),
            AuthError::BadCode
        );
        assert_eq!(
            e(429, r#"{"error_code":"over_email_send_rate_limit"}"#),
            AuthError::RateLimited
        );
        assert_eq!(e(429, ""), AuthError::RateLimited);
        assert_eq!(
            e(400, r#"{"error_code":"email_address_invalid"}"#),
            AuthError::BadEmail
        );
        assert_eq!(
            e(400, r#"{"error_code":"refresh_token_not_found"}"#),
            AuthError::SignedOut
        );
        assert_eq!(e(400, r#"{"error":"invalid_grant"}"#), AuthError::SignedOut);
        assert_eq!(e(500, "upstream down"), AuthError::Unavailable);
        assert!(!AuthError::BadCode.message().contains('!'));
    }
}

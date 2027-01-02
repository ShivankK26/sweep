//! The only module that uses the network. Everything else in Undust works offline.
//!
//! Only the check for app updates needs it, and only if the user turned that on, and
//! `undust update`, which the user starts. It can
//! do one thing: read a public `https` address. Nothing about the user, the Mac or
//! Undust's own version is in the request, and answers are only ever parsed, never run or
//! saved as they came.

use std::{io::Read, net::IpAddr, time::Duration};

use crate::read_only::may_change;

/// Reads public addresses. A trait so that tests need no network.
pub trait Fetch: Sync {
    /// The answer to a plain `GET`, of at most `max` bytes.
    fn get(&self, url: &str, max: u64) -> Result<Vec<u8>, FetchError>;
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FetchError {
    #[error("its address is not a public https address")]
    BadAddress,
    #[error("the server answered with an error ({0})")]
    Status(u16),
    #[error("the answer is too large")]
    TooLarge,
    #[error("the server sent Undust in circles")]
    TooManyRedirects,
    #[error("no answer: {0}")]
    Failed(String),
}

/// Homebrew's list has to arrive in it, also over a slow connection.
const TIMEOUT: Duration = Duration::from_secs(60);
const MAX_REDIRECTS: usize = 5;
/// The same for everybody. A server only learns that some copy of Undust asked.
const USER_AGENT: &str = "Undust";

/// The real network. Create it only after the user agreed to go online.
#[derive(Debug)]
pub struct Online(ureq::Agent);

impl Online {
    pub fn with_consent() -> Self {
        Self::with_consent_for(TIMEOUT)
    }

    /// The same, with more time for each answer, such as a release of Undust.
    #[allow(clippy::disallowed_methods)]
    pub fn with_consent_for(timeout: Duration) -> Self {
        let config = ureq::Agent::config_builder()
            .https_only(true)
            // Followed here, so that each address is checked.
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .timeout_global(Some(timeout))
            .user_agent(USER_AGENT)
            .build();
        Self(ureq::Agent::new_with_config(config))
    }
}

impl Fetch for Online {
    fn get(&self, url: &str, max: u64) -> Result<Vec<u8>, FetchError> {
        let failed = |e: ureq::Error| FetchError::Failed(e.to_string());
        // A scheduled check never goes online.
        may_change().map_err(|e| FetchError::Failed(e.to_string()))?;
        let mut url = url.to_string();
        for _ in 0..=MAX_REDIRECTS {
            if !is_public_https(&url) {
                return Err(FetchError::BadAddress);
            }
            let mut answer = self.0.get(&url).call().map_err(failed)?;
            let status = answer.status();
            if status.is_redirection() {
                let to = answer.headers().get("location").and_then(|to| to.to_str().ok());
                url = redirected(&url, to.ok_or(FetchError::Status(status.as_u16()))?);
                continue;
            }
            if !status.is_success() {
                return Err(FetchError::Status(status.as_u16()));
            }
            // After unpacking, so a small answer cannot become huge.
            let mut bytes = Vec::new();
            let mut body = answer.body_mut().as_reader().take(max + 1);
            body.read_to_end(&mut bytes).map_err(|e| FetchError::Failed(e.to_string()))?;
            return if bytes.len() as u64 > max { Err(FetchError::TooLarge) } else { Ok(bytes) };
        }
        Err(FetchError::TooManyRedirects)
    }
}

/// Where a `Location` header leads. The result is checked like every address.
fn redirected(from: &str, to: &str) -> String {
    if to.contains("://") {
        return to.into();
    }
    let host_end = from.find("://").map_or(0, |i| i + 3);
    let path = from[host_end..].find(['/', '?', '#']).map_or(from.len(), |i| host_end + i);
    let origin = &from[..path];
    if let Some(rest) = to.strip_prefix("//") {
        format!("https://{rest}")
    } else if to.starts_with('/') {
        format!("{origin}{to}")
    } else {
        let folder = from[path..].split(['?', '#']).next().unwrap_or_default();
        let folder = &folder[..folder.rfind('/').map_or(0, |i| i + 1)];
        format!("{origin}{}{to}", if folder.is_empty() { "/" } else { folder })
    }
}

/// Whether this is an encrypted address on the public internet, as far as its text
/// tells. Apps choose the addresses of their feeds, and none of them should make Undust
/// talk to a device at home.
pub fn is_public_https(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once("://") else { return false };
    if !scheme.eq_ignore_ascii_case("https")
        || url.len() > 2048
        || url.chars().any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // With a name or password, the part before the "@" could pose as the server.
    if authority.contains('@') {
        return false;
    }
    let (host, port) = authority.split_once(':').unwrap_or((authority, "443"));
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let labels: Vec<&str> = host.split('.').collect();
    let is_name = labels.len() >= 2
        && labels.iter().all(|label| {
            !label.is_empty() && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        });
    // A number at the end is an IP address, in whatever form.
    let last = labels[labels.len() - 1];
    let is_number =
        last.starts_with(|c: char| c.is_ascii_digit()) || host.parse::<IpAddr>().is_ok();
    let is_local =
        matches!(last, "local" | "localhost" | "internal" | "lan" | "home" | "test" | "invalid")
            || host.ends_with(".home.arpa");
    is_name && !is_number && !is_local && port.parse::<u16>().is_ok_and(|port| port > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_https_addresses_are_used() {
        for good in [
            "https://example.com/appcast.xml",
            "HTTPS://updates.example.co.uk:8443/a?b=c#d",
            "https://xn--bcher-kva.example/",
            "https://example.com",
        ] {
            assert!(is_public_https(good), "{good}");
        }
        for bad in [
            "",
            "http://example.com/appcast.xml",
            "file:///etc/passwd",
            "https://",
            "https://localhost/",
            "https://router/",
            "https://printer.local/",
            "https://nas.home.arpa/",
            "https://127.0.0.1/",
            "https://192.168.1.1:8080/",
            "https://0x7f.1/",
            "https://[::1]/",
            "https://example.com@10.0.0.1/",
            "https://user:pw@example.com/",
            "https://example.com:0/",
            "https://exam ple.com/",
            "https://example.com/\nx",
            "https://example..com/",
        ] {
            assert!(!is_public_https(bad), "{bad}");
        }
        assert!(!is_public_https(&format!("https://example.com/{}", "a".repeat(3000))));
    }

    #[test]
    fn redirects_are_resolved_and_then_checked_like_any_address() {
        let from = "https://example.com/a/b.xml?x=/y";
        for (to, expected) in [
            ("https://other.example/z", "https://other.example/z"),
            ("//cdn.example/z", "https://cdn.example/z"),
            ("/z", "https://example.com/z"),
            ("z.xml", "https://example.com/a/z.xml"),
            ("http://example.com/z", "http://example.com/z"),
        ] {
            assert_eq!(redirected(from, to), expected);
        }
        assert_eq!(redirected("https://example.com", "z"), "https://example.com/z");
        assert!(!is_public_https(&redirected(from, "http://example.com/z")));
        assert!(!is_public_https(&redirected(from, "//127.0.0.1/z")));
    }
}

//! What the permissions of an extension mean, in plain words.

/// The permissions that people should know about, the most powerful first. The names are
/// the same in all browsers.
const MEANINGS: &[(&str, &str)] = &[
    ("debugger", "Control the browser like a developer tool"),
    ("nativeMessaging", "Exchange data with programs on this Mac"),
    ("proxy", "Send your traffic through another server"),
    ("management", "Turn other extensions on and off"),
    ("privacy", "Change the privacy settings of the browser"),
    ("cookies", "Read the cookies of the sites it works on, which keep you signed in"),
    ("history", "Read and change your history"),
    ("browsingData", "Delete your history, cookies and downloads"),
    ("webRequest", "See the requests of the sites it works on"),
    ("tabs", "See the addresses of your open tabs"),
    ("webNavigation", "See which pages you open"),
    ("bookmarks", "Read and change your bookmarks"),
    ("downloads", "Start downloads and see past ones"),
    ("clipboardRead", "Read what you copied"),
    ("desktopCapture", "Ask to record your screen"),
    ("tabCapture", "Record what a tab shows"),
    ("pageCapture", "Save pages you open"),
    ("geolocation", "See where you are"),
    ("identity.email", "See your email address"),
    ("topSites", "See the sites you visit most"),
    ("sessions", "See closed tabs and your other devices"),
    ("contentSettings", "Change what sites may do"),
];

const EVERY_SITE: [&str; 7] =
    ["<all_urls>", "*://*/*", "http://*/*", "https://*/*", "*://*/", "http://*/", "https://*/"];

pub fn is_every_site(pattern: &str) -> bool {
    EVERY_SITE.contains(&pattern)
}

pub fn is_site(pattern: &str) -> bool {
    pattern.contains("://")
}

/// Only what is worth knowing. An extension without any of it gives an empty list.
pub fn describe(permissions: &[String], all_sites: bool, sites: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    if all_sites {
        out.push("Read and change every page you open".into());
    } else if !sites.is_empty() {
        let count = sites.len();
        let sites =
            if count == 1 { "1 group of sites".into() } else { format!("{count} groups of sites") };
        out.push(format!("Read and change pages on {sites}"));
    }
    let known = MEANINGS.iter().filter(|(name, _)| permissions.iter().any(|p| p == name));
    out.extend(known.map(|(_, meaning)| (*meaning).to_string()));
    out
}

//! Reads the update feeds of apps that use Sparkle: RSS with a few additions.

use roxmltree::{Document, Node};

use super::version::{is_newer, is_version};
use crate::network::is_public_https;

const SPARKLE: &str = "http://www.andymatuschak.org/xml-namespaces/sparkle";

/// The newest version in a feed that is for everybody and runs on this Mac.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// What the app compares: its `CFBundleVersion`.
    pub build: String,
    /// What people see: its `CFBundleShortVersionString`.
    pub version: Option<String>,
    /// A page about it. Never the download itself.
    pub page: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FeedError {
    #[error("its update feed cannot be understood")]
    Malformed,
    #[error("its update feed lists nothing for this version of macOS")]
    Nothing,
}

/// `macos` is the version of this Mac, if known.
pub fn newest(feed: &[u8], macos: Option<&str>) -> Result<Release, FeedError> {
    let text = std::str::from_utf8(feed).map_err(|_| FeedError::Malformed)?;
    // Refuses document types, so there are no entities that could expand.
    let xml = Document::parse(text.trim_start_matches('\u{feff}').trim_start())
        .map_err(|_| FeedError::Malformed)?;
    let channel =
        xml.descendants().find(|node| node.has_tag_name("channel")).ok_or(FeedError::Malformed)?;
    let website = page(channel);
    let mut newest: Option<Release> = None;
    for item in channel.children().filter(|node| node.has_tag_name("item")) {
        let Some(mut release) = release(item, macos) else { continue };
        if newest.as_ref().is_none_or(|best| is_newer(&release.build, &best.build)) {
            release.page = release.page.or_else(|| website.clone());
            newest = Some(release);
        }
    }
    newest.ok_or(FeedError::Nothing)
}

fn release(item: Node, macos: Option<&str>) -> Option<Release> {
    let enclosure = item.children().find(|node| node.has_tag_name("enclosure"));
    // Newer feeds use elements, older ones attributes of the download.
    let get = |name: &str| {
        let element = sparkle(item, name).and_then(|node| node.text());
        let attribute = || enclosure.and_then(|node| node.attribute((SPARKLE, name)));
        let text = element.or_else(attribute)?.trim();
        (!text.is_empty()).then(|| text.to_string())
    };
    // Test versions, for those who asked for them.
    if get("channel").is_some() {
        return None;
    }
    if get("os").is_some_and(|os| os != "macos") {
        return None;
    }
    if let Some(mac) = macos {
        let too_old = get("minimumSystemVersion").is_some_and(|min| is_newer(&min, mac));
        let too_new = get("maximumSystemVersion").is_some_and(|max| is_newer(mac, &max));
        if too_old || too_new {
            return None;
        }
    }
    if cfg!(target_arch = "x86_64")
        && get("hardwareRequirements").is_some_and(|needs| needs.contains("arm64"))
    {
        return None;
    }
    let version = get("shortVersionString").filter(|text| is_version(text));
    let build = get("version").filter(|text| is_version(text)).or_else(|| version.clone())?;
    Some(Release { build, version, page: page(item) })
}

fn sparkle<'a, 'input>(item: Node<'a, 'input>, name: &str) -> Option<Node<'a, 'input>> {
    item.children().find(|node| node.has_tag_name((SPARKLE, name)))
}

/// The `<link>` of an item or feed, if it leads to a page. Some feeds name themselves
/// or a download there.
fn page(node: Node) -> Option<String> {
    let link = node.children().find(|child| child.has_tag_name("link"))?.text()?.trim();
    is_page(link).then(|| link.to_string())
}

pub fn is_page(url: &str) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or_default().to_lowercase();
    let files = [".xml", ".rss", ".zip", ".dmg", ".pkg", ".tar.gz", ".tar.xz", ".tar.bz2", ".app"];
    is_public_https(url) && !files.iter().any(|end| path.ends_with(end))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(items: &str) -> String {
        format!(
            "<?xml version=\"1.0\"?><rss version=\"2.0\" xmlns:sparkle=\"{SPARKLE}\"><channel>\
             <title>x</title><link>https://example.com/</link>{items}</channel></rss>"
        )
    }

    fn newest_of(items: &str, macos: &str) -> Result<Release, FeedError> {
        newest(feed(items).as_bytes(), Some(macos))
    }

    #[test]
    fn the_newest_wins_wherever_it_is_in_the_feed() {
        let items = "<item><enclosure url='https://e.example/1.zip' sparkle:version='99'/></item>\
             <item><link>https://example.com/news</link><sparkle:version> 120 </sparkle:version>\
             <sparkle:shortVersionString>1.2</sparkle:shortVersionString></item>\
             <item><enclosure sparkle:version='101' sparkle:shortVersionString='1.1'/></item>";
        let release = newest_of(items, "15.0").unwrap();
        assert_eq!(release.build, "120");
        assert_eq!(release.version.as_deref(), Some("1.2"));
        assert_eq!(release.page.as_deref(), Some("https://example.com/news"));
    }

    #[test]
    fn versions_that_are_not_for_this_user_are_left_out() {
        let items = "<item><sparkle:version>9</sparkle:version>\
             <sparkle:channel>beta</sparkle:channel></item>\
             <item><sparkle:version>8</sparkle:version>\
             <sparkle:minimumSystemVersion>15.1</sparkle:minimumSystemVersion></item>\
             <item><sparkle:version>7</sparkle:version>\
             <sparkle:maximumSystemVersion>14.9</sparkle:maximumSystemVersion></item>\
             <item><enclosure sparkle:version='6' sparkle:os='windows'/></item>\
             <item><sparkle:version>latest</sparkle:version></item>\
             <item><sparkle:version>5</sparkle:version></item>";
        assert_eq!(newest_of(items, "15.0").unwrap().build, "5");
        assert_eq!(newest_of(items, "15.1").unwrap().build, "8");
        assert_eq!(newest_of(items, "14.9").unwrap().build, "7");
        assert_eq!(newest_of("", "15.0"), Err(FeedError::Nothing));
    }

    #[test]
    fn hostile_and_broken_feeds_are_errors() {
        let bomb = "<!DOCTYPE r [<!ENTITY a 'aaaa'><!ENTITY b '&a;&a;&a;'>]>\
             <rss><channel><item><title>&b;</title></item></channel></rss>";
        for bad in [bomb, "", "<html><body>404</body></html>", "<rss><channel>", "{}"] {
            assert_eq!(newest(bad.as_bytes(), None), Err(FeedError::Malformed), "{bad}");
        }
        assert_eq!(newest(&[0xff, 0xfe], None), Err(FeedError::Malformed));
        let deep = format!("{}{}", "<a>".repeat(100_000), "</a>".repeat(100_000));
        let _ = newest(deep.as_bytes(), None);
    }

    #[test]
    fn links_to_downloads_and_odd_places_are_no_pages() {
        assert!(is_page("https://example.com/download?x=a.zip"));
        for bad in [
            "https://example.com/App.DMG",
            "https://example.com/feed.xml?x=1",
            "http://example.com/",
            "javascript:alert(1)",
            "https://192.168.0.1/",
        ] {
            assert!(!is_page(bad), "{bad}");
        }
    }
}

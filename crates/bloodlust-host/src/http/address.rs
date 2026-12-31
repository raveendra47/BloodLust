//! Addresses, with names in any script.

use std::fmt::Write as _;

use bloodlust_link::protocol::TroubleKind;
use rune_url::Url;

use crate::trouble::{Result, trouble};

/// An `http`, `https` or `ftp` address with a host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Address {
    url: Url,
    port: u16,
}

impl Address {
    pub(crate) fn parse(text: &str) -> Result<Self> {
        Self::check(Url::parse(&with_ascii_host(text.trim())))
    }

    /// Where a link on a page leads. There are whole addresses and parts of them.
    pub(crate) fn lead(&self, link: &str) -> Result<Self> {
        Self::check(self.url.join(&with_ascii_host(link.trim())))
    }

    /// The same for a redirect.
    pub(crate) fn join(&self, location: &str) -> Result<Self> {
        let next = self.lead(location)?;
        if next.is_ftp() {
            return Err(trouble(TroubleKind::Address, "it leads out of the web"));
        }
        Ok(next)
    }

    fn check(parsed: std::result::Result<Url, rune_url::ParseError>) -> Result<Self> {
        let url = parsed.map_err(|error| trouble(TroubleKind::Address, error))?;
        let known = matches!(url.scheme(), "http" | "https" | "ftp");
        let usual = (url.scheme() == "ftp").then_some(21);
        let port = url.port_or_known_default().or(usual);
        match (known, url.host_str(), port) {
            (true, Some(host), Some(port)) if !host.is_empty() => Ok(Self { url, port }),
            _ => Err(trouble(
                TroubleKind::Address,
                format!("{} is no address of a file", url.scheme()),
            )),
        }
    }

    pub(crate) fn as_str(&self) -> &str {
        self.url.as_str()
    }

    pub(crate) fn https(&self) -> bool {
        self.url.scheme() == "https"
    }

    pub(crate) fn is_ftp(&self) -> bool {
        self.url.scheme() == "ftp"
    }

    /// Another door of the same server.
    pub(crate) fn at_port(&self, port: u16) -> Self {
        Self {
            url: self.url.clone(),
            port,
        }
    }

    /// The path as FTP wants it: from the folder that one begins in, and nothing in it escaped.
    /// Old servers have names that are no UTF-8, so these are bytes. A question mark is a letter there.
    pub(crate) fn path(&self) -> Vec<u8> {
        let path = self.target();
        let path = path.strip_prefix('/').unwrap_or(&path);
        rune_url::percent_decode_str(path).collect()
    }

    /// Without the brackets of IPv6.
    pub(crate) fn host(&self) -> &str {
        let host = self.url.host_str().unwrap_or_default();
        host.strip_prefix('[')
            .and_then(|host| host.strip_suffix(']'))
            .unwrap_or(host)
    }

    pub(crate) fn port(&self) -> u16 {
        self.port
    }

    /// Two addresses with the same one can share a connection.
    pub(crate) fn origin(&self) -> (bool, &str, u16) {
        (self.https(), self.host(), self.port)
    }

    /// Whether this one may hear what was given for `given`: only the same host, and never in the open
    /// what was meant for HTTPS.
    pub(crate) fn is_home_of(&self, given: &Self) -> bool {
        self.host() == given.host() && (self.https() || !given.https())
    }

    /// `host` or `host:port`, for the `Host` header.
    pub(crate) fn authority(&self) -> String {
        let host = self.url.host_str().unwrap_or_default();
        match self.url.port() {
            Some(port) => format!("{host}:{port}"),
            None => host.to_owned(),
        }
    }

    /// The path with the query.
    pub(crate) fn target(&self) -> String {
        match self.url.query() {
            Some(query) => format!("{}?{query}", self.url.path()),
            None => self.url.path().to_owned(),
        }
    }

    /// `user:password` when they stand in the address itself, as they are written there.
    pub(crate) fn login(&self) -> Option<(String, String)> {
        let decode = |text: &str| {
            rune_url::percent_decode_str(text)
                .decode_utf8_lossy()
                .into_owned()
        };
        (!self.url.username().is_empty()).then(|| {
            let password = self.url.password().unwrap_or_default();
            (decode(self.url.username()), decode(password))
        })
    }
}

/// Spells a host such as `bücher.example` the way the name system knows it.
fn with_ascii_host(text: &str) -> String {
    // A host comes first or after a scheme. Later on two slashes are a part of the path.
    let begins = |before: &str| {
        let scheme = before.strip_suffix(':');
        before.is_empty() || scheme.is_some_and(|scheme| !scheme.contains(['/', '?', '#']))
    };
    let parts = text.split_once("//");
    let Some((scheme, rest)) = parts.filter(|(before, _)| begins(before)) else {
        return text.to_owned();
    };
    let end = rest.find(['/', '?', '#', '\\']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(end);
    if authority.is_ascii() {
        return text.to_owned();
    }
    let (login, host) = match authority.rsplit_once('@') {
        Some((login, host)) => (Some(login), host),
        None => (None, authority),
    };
    let host = host
        // The full stops of Chinese and Japanese keyboards.
        .replace(['\u{3002}', '\u{ff0e}', '\u{ff61}'], ".")
        .to_lowercase()
        .split('.')
        .map(ascii_label)
        .collect::<Vec<_>>()
        .join(".");
    let login = login.map_or_default(|login| format!("{login}@"));
    format!("{scheme}//{login}{host}{path}")
}

/// Punycode, RFC 3492, with the mark that says so. A port at the end stays as it is.
fn ascii_label(label: &str) -> String {
    let (label, port) = match label.split_once(':') {
        Some((label, port)) => (label, format!(":{port}")),
        None => (label, String::new()),
    };
    if label.is_ascii() {
        return format!("{label}{port}");
    }
    let letters: Vec<u32> = label.chars().map(u32::from).collect();
    let mut out: String = label.chars().filter(char::is_ascii).collect();
    let basic = out.len();
    if basic > 0 {
        out.push('-');
    }
    let (mut next, mut delta, mut bias) = (128, 0_u32, 72);
    let mut done = basic;
    while done < letters.len() {
        let Some(&least) = letters.iter().filter(|letter| **letter >= next).min() else {
            break;
        };
        let written = u32::try_from(done + 1).unwrap_or(u32::MAX);
        delta = delta.saturating_add((least - next).saturating_mul(written));
        next = least;
        for &letter in &letters {
            if letter < next {
                delta = delta.saturating_add(1);
            }
            if letter == next {
                write_delta(&mut out, delta, bias);
                bias = adapt(
                    delta,
                    u32::try_from(done + 1).unwrap_or(u32::MAX),
                    done == basic,
                );
                delta = 0;
                done += 1;
            }
        }
        delta = delta.saturating_add(1);
        next += 1;
    }
    let mut spelled = String::from("xn--");
    // Writing to a string cannot fail.
    let _ = write!(spelled, "{out}{port}");
    spelled
}

fn write_delta(out: &mut String, mut left: u32, bias: u32) {
    let mut place = 36_u32;
    loop {
        let threshold = place.saturating_sub(bias).clamp(1, 26);
        if left < threshold {
            break out.push(digit(left));
        }
        out.push(digit(threshold + (left - threshold) % (36 - threshold)));
        left = (left - threshold) / (36 - threshold);
        place += 36;
    }
}

fn digit(value: u32) -> char {
    char::from_digit((value + 10) % 36, 36).unwrap_or('a')
}

fn adapt(delta: u32, count: u32, first: bool) -> u32 {
    let mut delta = if first { delta / 700 } else { delta / 2 };
    delta += delta / count;
    let mut place = 0;
    while delta > 455 {
        delta /= 35;
        place += 36;
    }
    place + 36 * delta / (delta + 38)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(text: &str) -> String {
        Address::parse(text).unwrap().host().to_owned()
    }

    #[test]
    fn names_in_any_script_are_spelled_for_the_name_system() {
        assert_eq!(host("https://bücher.example/a"), "xn--bcher-kva.example");
        assert_eq!(host("https://BÜCHER.example:81/a"), "xn--bcher-kva.example");
        assert_eq!(host("http://例え。テスト/"), "xn--r8jz45g.xn--zckzah");
        assert_eq!(host("http://почта.рф"), "xn--80a1acny.xn--p1ai");
        assert_eq!(host("http://a:b@münchen-ost.de"), "xn--mnchen-ost-9db.de");
        assert_eq!(host("http://EXAMPLE.org/ü"), "example.org");
    }

    #[test]
    fn an_address_gives_its_parts() {
        let address = Address::parse(" https://a%40b:c@example.org:8443/x y?q=1#part ").unwrap();
        assert_eq!(address.authority(), "example.org:8443");
        assert_eq!(address.target(), "/x%20y?q=1");
        assert_eq!(address.login(), Some(("a@b".into(), "c".into())));
        assert_eq!(address.origin(), (true, "example.org", 8443));
        let six = Address::parse("http://[::1]:80/").unwrap();
        assert_eq!((six.host(), six.authority().as_str()), ("::1", "[::1]"));
    }

    #[test]
    fn only_files_on_the_web_have_an_address_here() {
        for odd in [
            "",
            "example.org/a",
            "sftp://example.org/a",
            "file:///etc/passwd",
            "http://",
        ] {
            assert_eq!(
                Address::parse(odd).unwrap_err().kind,
                TroubleKind::Address,
                "{odd}"
            );
        }
        let from = Address::parse("https://example.org/a/b?c").unwrap();
        assert_eq!(from.join("../d").unwrap().as_str(), "https://example.org/d");
        assert_eq!(from.join("//example.net/e").unwrap().host(), "example.net");
        assert!(from.join("ftp://example.org/f").is_err());
        let ftp = Address::parse("ftp://example.org/pub/a%20%FC;1").unwrap();
        assert_eq!((ftp.port(), &*ftp.path()), (21, &b"pub/a \xfc;1"[..]));
        assert_eq!(ftp.at_port(5000).port(), 5000);
        let odd = Address::parse("ftp://example.org/what%3F/now?.zip").unwrap();
        assert_eq!(&*odd.path(), b"what?/now?.zip");
        // Two slashes further on begin no host.
        for (path, right) in [
            ("/old//bücher/1", "/old//b%C3%BCcher/1"),
            (
                "/get?from=http://bücher.example/",
                "/get?from=http://b%C3%BCcher.example/",
            ),
        ] {
            assert_eq!(from.join(path).unwrap().target(), right);
        }
        from.join("javascript:alert(1)").unwrap_err();
    }
}

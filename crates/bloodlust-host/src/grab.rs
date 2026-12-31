//! Finds the files that a page leads to, and those of the pages behind it at the same site.

use std::collections::HashSet;
use std::mem;

use bloodlust_link::protocol::{FoundFile, Request, TroubleKind};
use tokio::time::{Instant, timeout_at};

use crate::http::{Address, Http, Part, is_harmless};
use crate::trouble::{Result, trouble};

/// Nobody's server is walked through as a whole.
const MOST_PAGES: usize = 60;
const MOST_FILES: usize = 2000;
const MOST_LINKS: usize = 20_000;
/// Of one page, and of all addresses together.
const MOST_BYTES: usize = 4 * 1024 * 1024;
/// Each link of a page is read together with the address that it goes on from, so a long one is worth
/// fewer links.
const MOST_WORK: usize = 32 * 1024 * 1024;
/// The pages behind the first may together take so many times as long as a server may say nothing.
const WHOLE: u32 = 4;

/// A link with one of these may do what it says as soon as it is opened, and the person is known to the
/// site. Without the marks between the words.
const DEEDS: [&str; 9] = [
    "logout",
    "logoff",
    "signout",
    "signoff",
    "delete",
    "remove",
    "unsubscribe",
    "cancel",
    "revoke",
];

/// In these a tag is only text.
const WORDS: [&str; 4] = ["script", "style", "textarea", "title"];
/// The end of `&#1114111;`, with a few zeros that nobody needs.
const LONGEST: usize = 16;
/// The names of the marks that HTML itself needs.
const MARKS: [(&str, char); 5] = [
    ("amp", '&'),
    ("lt", '<'),
    ("gt", '>'),
    ("quot", '"'),
    ("apos", '\''),
];

/// The addresses of all files that `is_file` knows. `deep` also looks at the pages that this one
/// leads to, for as long as the answer `is_wanted`.
pub(crate) async fn find(
    http: &Http,
    request: &Request,
    deep: bool,
    is_file: impl Fn(&str) -> bool,
    is_wanted: impl Fn() -> bool,
) -> Result<Vec<FoundFile>> {
    let (home, text) = read(http, request, |_| true).await?;
    let mut search = Search {
        is_file,
        seen: HashSet::from([plain(&Address::parse(&request.url)?), plain(&home)]),
        kept: 0,
        files: Vec::new(),
        pages: Vec::new(),
    };
    search.read(&home, &text, deep.then_some(&home));
    let end = Instant::now() + http.patience() * WHOLE;
    for page in mem::take(&mut search.pages) {
        if !is_wanted() {
            break;
        }
        let own = request_for(&page, request)?;
        let within = |next: &Address| next.origin() == home.origin() && !does_something(next);
        let Ok(page) = timeout_at(end, read(http, &own, within)).await else {
            break;
        };
        // One that is gone keeps nobody from the others.
        if let Ok((from, text)) = page {
            search.read(&from, &text, None);
        }
    }
    Ok(search.files)
}

struct Search<F> {
    is_file: F,
    /// Every address once, and the length of all of them.
    seen: HashSet<String>,
    kept: usize,
    files: Vec<FoundFile>,
    /// Those that are still to be read.
    pages: Vec<Address>,
}

impl<F: Fn(&str) -> bool> Search<F> {
    /// Keeps the files that a page leads to, and the other pages at the site of `home`.
    fn read(&mut self, from: &Address, text: &str, home: Option<&Address>) {
        let (base, values) = links(from, text);
        let most = MOST_WORK / base.as_str().len().max(1);
        for value in values.into_iter().take(most) {
            // A long base makes a long address of every short link.
            if self.kept > MOST_BYTES || self.files.len() == MOST_FILES {
                return;
            }
            let Ok(link) = base.lead(&value) else {
                continue;
            };
            let url = plain(&link);
            if self.seen.contains(&url) {
                continue;
            }
            self.kept += url.len();
            self.seen.insert(url.clone());
            if (self.is_file)(&url) {
                let page = plain(from);
                self.kept += page.len();
                self.files.push(FoundFile { url, page });
            } else if home.is_some_and(|home| home.origin() == link.origin() && !link.is_ftp())
                && self.pages.len() < MOST_PAGES
                && !does_something(&link)
            {
                self.pages.push(link);
            }
        }
    }
}

/// Whether opening this address may be more than reading.
fn does_something(address: &Address) -> bool {
    let letters = rune_url::percent_decode_str(address.as_str()).decode_utf8_lossy();
    let words = letters.to_ascii_lowercase().replace(['-', '_'], "");
    DEEDS.iter().any(|deed| words.contains(deed))
}

/// Asks for a page behind the first one. That one may have led to another host, which gets nothing
/// that was given for the first.
fn request_for(page: &Address, first: &Request) -> Result<Request> {
    let mut own = Request {
        url: page.as_str().to_owned(),
        ..first.clone()
    };
    if !page.is_home_of(&Address::parse(&first.url)?) {
        own.user.clear();
        own.password.clear();
        own.headers.retain(|header| is_harmless(&header.name));
    }
    Ok(own)
}

/// The text of a page and where it was found.
async fn read(
    http: &Http,
    request: &Request,
    allowed: impl Fn(&Address) -> bool,
) -> Result<(Address, String)> {
    let mut reply = http.ask_within(request, Part::All, allowed).await?;
    let is_page = reply.answer.media.to_ascii_lowercase().contains("html");
    if reply.answer.status != 200 || !is_page {
        return Err(trouble(TroubleKind::Unable, "this is no page"));
    }
    reply.can_be_read()?;
    let bytes = reply.body.read_all(MOST_BYTES, http.patience()).await?;
    let from = Address::parse(&reply.answer.url)?;
    Ok((from, String::from_utf8_lossy(&bytes).into_owned()))
}

/// Without what is only for the browser.
fn plain(address: &Address) -> String {
    let whole = address.as_str();
    whole.split('#').next().unwrap_or(whole).to_owned()
}

/// What the tags of `text` lead to with `href` and `src`, as it is written there, and the address
/// that it goes on from.
fn links(from: &Address, text: &str) -> (Address, Vec<String>) {
    let (mut base, mut all) = (None, Vec::new());
    let mut rest = text;
    while let Some((_, next)) = rest.split_once('<') {
        if next.starts_with("!--") {
            // It may end right where it begins.
            let words = next.get(1..).unwrap_or_default();
            rest = words.split_once("-->").map_or("", |(_, rest)| rest);
            continue;
        }
        rest = next;
        if !next.starts_with(|c: char| c.is_ascii_alphabetic()) {
            continue;
        }
        let (tag, mut own) = next.split_at(next.find(ends_name).unwrap_or(next.len()));
        while let Some((name, value, after)) = attribute(own) {
            own = after;
            let is = |other: &str| name.eq_ignore_ascii_case(other);
            if tag.eq_ignore_ascii_case("base") {
                if base.is_none() && is("href") {
                    base = from.join(&decoded(value)).ok();
                }
            } else if (is("href") || is("src")) && all.len() < MOST_LINKS {
                all.push(decoded(value));
            }
        }
        rest = own;
        if WORDS.iter().any(|own| tag.eq_ignore_ascii_case(own)) {
            rest = behind(rest, tag);
        }
    }
    (base.unwrap_or_else(|| from.clone()), all)
}

/// What comes after the text of such a tag.
fn behind<'a>(text: &'a str, tag: &str) -> &'a str {
    let end = format!("</{tag}");
    let bytes = text.as_bytes();
    let is_end = |at: usize, own: &[u8]| {
        let next = bytes.get(at + end.len()).copied();
        // `</scripts>` is not the end of a script.
        own.eq_ignore_ascii_case(end.as_bytes()) && next.is_none_or(|c| ends_name(c.into()))
    };
    let mut places = bytes.windows(end.len()).enumerate();
    let at = places.find(|(at, own)| is_end(*at, own));
    at.and_then(|(at, own)| text.get(at + own.len()..))
        .unwrap_or_default()
}

fn ends_name(c: char) -> bool {
    c.is_ascii_whitespace() || matches!(c, '/' | '>')
}

/// The next attribute of a tag with its value, and what follows. Nothing at the end of the tag.
fn attribute(text: &str) -> Option<(&str, &str, &str)> {
    let text = text.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
    let first = text.chars().next().filter(|first| *first != '>')?;
    let ends = |c: char| ends_name(c) || c == '=';
    let rest = text.get(first.len_utf8()..)?;
    let end = first.len_utf8() + rest.find(ends).unwrap_or(rest.len());
    let (name, rest) = text.split_at(end);
    let Some(value) = rest.trim_ascii_start().strip_prefix('=') else {
        return Some((name, "", rest));
    };
    let value = value.trim_ascii_start();
    if let Some(mark @ ('"' | '\'')) = value.chars().next() {
        let (value, rest) = value.get(1..)?.split_once(mark)?;
        return Some((name, value, rest));
    }
    let ends = |c: char| c.is_ascii_whitespace() || c == '>';
    let (value, rest) = value.split_at(value.find(ends).unwrap_or(value.len()));
    Some((name, value, rest))
}

/// An attribute as it is meant: `&amp;` and `&#38;` are both `&`. Of the names only those that stand
/// for the marks of HTML itself, as no other one has a place in an address.
fn decoded(value: &str) -> String {
    let mut all = String::with_capacity(value.len());
    let mut rest = value;
    while let Some((before, after)) = rest.split_once('&') {
        all.push_str(before);
        // Only a few letters may be one, so nobody looks for its end behind them.
        let end = after.bytes().take(LONGEST).position(|own| own == b';');
        let found = end.and_then(|end| after.split_at_checked(end));
        let letter = found.and_then(|(name, after)| Some((letter_of(name)?, after.get(1..)?)));
        let (letter, after) = letter.unwrap_or(('&', after));
        all.push(letter);
        rest = after;
    }
    all + rest
}

fn letter_of(name: &str) -> Option<char> {
    let Some(code) = name.strip_prefix('#') else {
        let known = MARKS.iter().find(|(own, _)| *own == name);
        return known.map(|(_, letter)| *letter);
    };
    let code = match code.strip_prefix(['x', 'X']) {
        Some(digits) => u32::from_str_radix(digits, 16),
        None => code.parse(),
    };
    char::from_u32(code.ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(page: &str) -> Vec<String> {
        let from = Address::parse("https://a.org/b/page.html").unwrap();
        let (base, all) = links(&from, page);
        let links = all.iter().filter_map(|link| base.lead(link).ok());
        links.map(|link| plain(&link)).collect()
    }

    #[test]
    fn the_links_of_a_page_are_found_however_they_are_written() {
        let page = r#"1 < 2 <A HREF="c.zip">c</A><a class=x href='/d.zip?a=1&amp;b=2'><img src=e.png>
            <a data-href="no.zip" href = "https://b.org/f.iso#top"/> <a href="javascript:go()">
            <a title="a > b" download href=g.zip?x=1&#38;y=2&#x26;z=3&copy=4>"#;
        let wanted = [
            "https://a.org/b/c.zip",
            "https://a.org/d.zip?a=1&b=2",
            "https://a.org/b/e.png",
            "https://b.org/f.iso",
            "https://a.org/b/g.zip?x=1&y=2&z=3&copy=4",
        ];
        assert_eq!(found(page), wanted);
    }

    #[test]
    fn what_only_looks_like_a_link_is_none() {
        let page = r#"<!-- <a href="old.zip"> --><!--><a href="1.zip">
            <script>x = '</scripts><a href="no.zip">'</SCRIPT ><title><a href="no.zip"></title>
            <a href="2.zip"> href="no.zip" <a href="cut.zip"#;
        assert_eq!(
            found(page),
            ["https://a.org/b/1.zip", "https://a.org/b/2.zip"]
        );
    }

    #[test]
    fn links_are_read_from_the_base_that_the_page_names() {
        let page = r#"<base target=x><base href="/files/"><base href="/no/"><a href="a.zip">"#;
        assert_eq!(found(page), ["https://a.org/files/a.zip"]);
    }

    #[test]
    fn a_page_cannot_take_all_time_or_memory() {
        let many = "&".repeat(MOST_BYTES);
        assert_eq!(decoded(&many), many);
        let from = Address::parse("https://a.org/").unwrap();
        let base = "b".repeat(4096);
        let links: Vec<_> = (0..MOST_LINKS).map(|at| format!("<a href={at}>")).collect();
        let links = links.concat();
        let mut search = Search {
            is_file: |_: &str| false,
            seen: HashSet::new(),
            kept: 0,
            files: Vec::new(),
            pages: Vec::new(),
        };
        search.read(&from, &format!("<base href=/{base}/>{links}"), Some(&from));
        assert!(search.kept < MOST_BYTES + 2 * base.len());
        assert_eq!(search.pages.len(), MOST_PAGES);

        // Each file has the address of its page, and that may be a long one, too.
        let from = from.join(&base).unwrap();
        let mut search = Search {
            is_file: |_: &str| true,
            seen: HashSet::new(),
            kept: 0,
            files: Vec::new(),
            pages: Vec::new(),
        };
        search.read(&from, &links, None);
        assert!(search.files.len() < MOST_BYTES / base.len() + 2);
    }

    #[test]
    fn nobody_is_logged_out_by_the_search() {
        let from = Address::parse("https://a.org/").unwrap();
        let page = r#"<a href="/log-out"><a href="/user?do=Sign_Out"><a href="/files/7/d%65lete">
            <a href="/delete/old.zip"><a href="/blog/outing">"#;
        let mut search = Search {
            is_file: |link: &str| link.contains(".zip"),
            seen: HashSet::new(),
            kept: 0,
            files: Vec::new(),
            pages: Vec::new(),
        };
        search.read(&from, page, Some(&from));
        let pages: Vec<_> = search.pages.iter().map(Address::as_str).collect();
        assert_eq!(pages, ["https://a.org/blog/outing"]);
        assert_eq!(search.files.len(), 1);
    }

    /// The same link over and over takes no memory, but as much time as all others.
    #[test]
    fn a_long_base_is_not_read_for_every_link() {
        let from = Address::parse("https://a.org/").unwrap();
        let base = "b".repeat(MOST_WORK / 100);
        let page = |links| {
            format!(
                "<base href=/{base}/>{}<a href=/a.zip>",
                "<a href=>".repeat(links)
            )
        };
        for (links, files) in [(50, 1), (200, 0)] {
            let mut search = Search {
                is_file: |link: &str| link.ends_with("/a.zip"),
                seen: HashSet::new(),
                kept: 0,
                files: Vec::new(),
                pages: Vec::new(),
            };
            search.read(&from, &page(links), None);
            assert_eq!(search.files.len(), files, "{links}");
        }
    }

    #[test]
    fn a_page_leads_to_files_on_other_kinds_of_servers() {
        let page = r#"<a href="ftp://a.org/a.zip"><a href="file:///a.zip"><a href="data:,a.zip">"#;
        assert_eq!(found(page), ["ftp://a.org/a.zip"]);
    }
}

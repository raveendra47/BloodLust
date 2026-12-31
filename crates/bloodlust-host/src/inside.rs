//! What is inside of a zip, without loading it: its list of files stands at the end.

use bloodlust_link::protocol::{Request, TroubleKind};

use crate::http::{Http, Part};
use crate::trouble::{Result, trouble};

/// A file in an archive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inside {
    pub name: String,
    pub size: u64,
}

/// The end of a zip, with the longest comment that it can have, and the mark for large ones.
const TAIL: u64 = 22 + 65_535 + 20;
const MOST_BYTES: u64 = 16 * 1024 * 1024;

const END: &[u8] = b"PK\x05\x06";
const END_OF_LARGE: &[u8] = b"PK\x06\x06";
const WAY_TO_LARGE: &[u8] = b"PK\x06\x07";
const ENTRY: &[u8] = b"PK\x01\x02";
const SIGNATURE: &[u8] = b"PK\x05\x05";
const HEAD: usize = 46;
/// The bit that says so of a name.
const UTF8: u64 = 0x0800;
/// The kinds of two fields: the size of a file of more than 4 GB, and its name in UTF-8.
const LARGE_SIZE: u64 = 1;
const OTHER_NAME: u64 = 0x7075;
/// The upper half of code page 437, which names are in without that bit.
const OLD: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{a0}";

/// The files in the zip at this address.
pub(crate) async fn list(http: &Http, request: &Request, size: u64) -> Result<Vec<Inside>> {
    let from = size.saturating_sub(TAIL);
    let tail = part(http, request, from, size).await?;
    let (at, length) = match place(&tail).ok_or_else(odd)? {
        Place::Here(at, length) => (at, length),
        Place::Large(at) => {
            let end = at.checked_add(56).filter(|end| *end <= size);
            let own = part(http, request, at, end.ok_or_else(odd)?).await?;
            let sound = own.starts_with(END_OF_LARGE);
            let found = sound.then(|| Some((number(&own, 48, 8)?, number(&own, 40, 8)?)));
            found.flatten().ok_or_else(odd)?
        }
    };
    let end = at.checked_add(length).filter(|end| *end <= size);
    let end = end.ok_or_else(odd)?;
    if length > MOST_BYTES {
        return Err(trouble(TroubleKind::Large, "a list of too many files"));
    }
    let bytes = if at >= from {
        let cut = |at: u64| usize::try_from(at - from).ok();
        let range = cut(at).zip(cut(end)).map(|(at, end)| at..end);
        range.and_then(|range| tail.get(range)).map(<[u8]>::to_vec)
    } else {
        Some(part(http, request, at, end).await?)
    };
    entries(&bytes.ok_or_else(odd)?).ok_or_else(odd)
}

fn odd() -> bloodlust_link::protocol::Trouble {
    trouble(TroubleKind::Unable, "this is no zip")
}

async fn part(http: &Http, request: &Request, from: u64, until: u64) -> Result<Vec<u8>> {
    if from == until {
        return Ok(Vec::new());
    }
    let mut reply = http.ask(request, Part::From(from, Some(until))).await?;
    let fits = reply
        .span
        .is_some_and(|span| (span.from, span.until) == (from, until));
    if reply.answer.status != 206 || !fits {
        return Err(trouble(TroubleKind::Unable, "the server gives no parts"));
    }
    reply.can_be_read()?;
    let length = usize::try_from(until - from).unwrap_or(usize::MAX);
    let bytes = reply.body.read_all(length, http.patience()).await?;
    if bytes.len() < length {
        return Err(trouble(TroubleKind::Cut, "less than it said"));
    }
    Ok(bytes)
}

enum Place {
    /// Where the list begins, and its length.
    Here(u64, u64),
    /// Where that is said, in a zip of more than 4 GB.
    Large(u64),
}

/// Reads the end of a zip. Its comment may have the same mark in it, but only the right one is
/// followed by a comment that ends with the file.
fn place(tail: &[u8]) -> Option<Place> {
    let is_end = |at: &usize| {
        let own = tail.get(*at..).unwrap_or_default();
        let comment = number(own, 20, 2).and_then(|length| usize::try_from(length).ok());
        own.starts_with(END) && comment.is_some_and(|length| own.len() == 22 + length)
    };
    let end = (0..tail.len()).rev().find(is_end)?;
    let own = tail.get(end..)?;
    let (length, at) = (number(own, 12, 4)?, number(own, 16, 4)?);
    let way = end.checked_sub(20).and_then(|from| tail.get(from..end));
    match way.filter(|way| way.starts_with(WAY_TO_LARGE)) {
        Some(way) => Some(Place::Large(number(way, 8, 8)?)),
        None => Some(Place::Here(at, length)),
    }
}

/// The files that a list names, without the folders. Nothing when it is damaged: half of a list
/// would look like all of it.
fn entries(mut list: &[u8]) -> Option<Vec<Inside>> {
    let mut all = Vec::new();
    // Behind them may be a signature, which nobody writes any more.
    while !list.is_empty() && !is_signature(list) {
        let (own, rest) = list.starts_with(ENTRY).then(|| entry(list)).flatten()?;
        if !own.name.ends_with('/') {
            all.push(own);
        }
        list = rest;
    }
    Some(all)
}

/// It ends the list, so what is left has to be all of it.
fn is_signature(list: &[u8]) -> bool {
    let length = number(list, 4, 2).and_then(|length| usize::try_from(length).ok());
    list.starts_with(SIGNATURE) && length.is_some_and(|length| list.len() == 6 + length)
}

fn entry(list: &[u8]) -> Option<(Inside, &[u8])> {
    let length = |at| usize::try_from(number(list, at, 2)?).ok();
    let name_end = HEAD + length(28)?;
    let more_end = name_end + length(30)?;
    let end = more_end + length(32)?;
    let plain = list.get(HEAD..name_end)?;
    let more = list.get(name_end..more_end)?;
    // With that bit the plain name is the right one, whatever the other says.
    let is_new = number(list, 8, 2)? & UTF8 != 0;
    let name = match other_name(more, plain) {
        Some(other) if !is_new => name_of(other, true),
        _ => name_of(plain, is_new),
    };
    let mut size = number(list, 24, 4)?;
    if size == u64::from(u32::MAX) {
        size = number(field(more, LARGE_SIZE)?, 0, 8)?;
    }
    Some((Inside { name, size }, list.get(end..)?))
}

/// Many programs write UTF-8 and do not say so. A name in the old way is hardly ever UTF-8 by chance.
/// Programs unpack only what stands before a zero.
fn name_of(bytes: &[u8], is_new: bool) -> String {
    let bytes = bytes.split(|byte| *byte == 0).next().unwrap_or_default();
    let name = match str::from_utf8(bytes) {
        Err(_) if !is_new => old_name(bytes),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    };
    name.replace(is_hidden, "\u{fffd}")
}

fn old_name(bytes: &[u8]) -> String {
    let old: Vec<char> = OLD.chars().collect();
    let letter = |byte: &u8| {
        let upper = byte.checked_sub(128).map(usize::from);
        let letter = upper.and_then(|at| old.get(at).copied());
        letter.unwrap_or(char::from(*byte))
    };
    bytes.iter().map(letter).collect()
}

/// What nobody sees, and marks that turn the reading direction around to hide an ending. The core
/// takes the same ones out of the names of files.
fn is_hidden(letter: char) -> bool {
    letter.is_control()
        || matches!(letter, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        || matches!(letter, '\u{200e}' | '\u{200f}' | '\u{61c}')
        || matches!(letter, '\u{2028}' | '\u{2029}' | '\u{feff}')
}

/// The name in UTF-8 that programs unpack a file with when it has one. It counts as long as it was
/// written for this `plain` one.
fn other_name<'a>(fields: &'a [u8], plain: &[u8]) -> Option<&'a [u8]> {
    let own = field(fields, OTHER_NAME)?;
    let fits = number(own, 0, 1)? == 1 && number(own, 1, 4)? == u64::from(crc32(plain));
    own.get(5..).filter(|_| fits)
}

fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0, |all, byte| {
        (0..8).fold(all ^ u32::from(*byte), |all, _| {
            (all >> 1) ^ if all & 1 == 1 { 0xedb8_8320 } else { 0 }
        })
    })
}

/// What stands in the field of this kind.
fn field(mut fields: &[u8], kind: u64) -> Option<&[u8]> {
    loop {
        let length = usize::try_from(number(fields, 2, 2)?).ok()?;
        let own = fields.get(4..4 + length)?;
        if number(fields, 0, 2)? == kind {
            return Some(own);
        }
        fields = fields.get(4 + length..)?;
    }
}

/// A number of `count` bytes, the lowest first.
fn number(bytes: &[u8], at: usize, count: usize) -> Option<u64> {
    let own = bytes.get(at..at + count)?;
    Some(
        own.iter()
            .rev()
            .fold(0, |all, byte| (all << 8) | u64::from(*byte)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str, size: u32, more: &[u8]) -> Vec<u8> {
        let mut own = vec![0; HEAD];
        own.splice(..4, ENTRY.iter().copied());
        own.splice(24..28, size.to_le_bytes());
        own.splice(28..30, u16::try_from(name.len()).unwrap().to_le_bytes());
        own.splice(30..32, u16::try_from(more.len()).unwrap().to_le_bytes());
        own.extend(name.bytes());
        own.extend(more);
        own
    }

    #[test]
    fn the_list_of_a_zip_is_read() {
        let mut large = vec![9, 0, 1, 0, 7, 1, 0, 8, 0];
        large.extend((5_u64 << 32).to_le_bytes());
        let list = [
            named("a/", 0, &[]),
            named("a/b.txt", 12, &[1, 2, 3]),
            named("film.mkv", u32::MAX, &large),
        ]
        .concat();
        let of = |name: &str, size| Inside {
            name: name.to_owned(),
            size,
        };
        let wanted = [of("a/b.txt", 12), of("film.mkv", 5 << 32)];
        assert_eq!(entries(&list).as_deref(), Some(&wanted[..]));
        // Half of it is not told as if it were all.
        assert_eq!(entries(list.get(..list.len() - 1).unwrap()), None);
        assert_eq!(entries(b""), Some(Vec::new()));
        // A large file whose size is missing, or cut off.
        let next = [1, 0, 0, 0, 9, 0, 8, 0, 1, 1, 1, 1, 1, 1, 1, 1];
        assert_eq!(entries(&named("film.mkv", u32::MAX, &[])), None);
        assert_eq!(entries(&named("film.mkv", u32::MAX, &next)), None);
        let signed = [&*list, b"PK\x05\x05\x02\0ab"].concat();
        assert_eq!(entries(&signed).as_deref(), Some(&wanted[..]));
        assert_eq!(entries(&[&*signed, b"c"].concat()), None);
    }

    #[test]
    fn names_are_read_as_they_were_written() {
        assert_eq!(OLD.chars().count(), 128);
        assert_eq!(name_of("café".as_bytes(), true), "café");
        assert_eq!(name_of("café".as_bytes(), false), "café");
        assert_eq!(name_of(b"caf\x82", false), "café");
        assert_eq!(name_of(b"caf\x82", true), "caf\u{fffd}");
    }

    #[test]
    fn a_file_is_called_what_it_is_unpacked_as() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        let of = |bits: u8, version: u8, crc: u32| {
            let own = [&[version][..], &crc.to_le_bytes(), b"report.exe"].concat();
            let length = u16::try_from(own.len()).unwrap().to_le_bytes();
            let more = [&[9, 0, 0, 0, 0x75, 0x70][..], &length, &own].concat();
            let mut list = named("report.txt", 1, &more);
            list[9] = bits;
            entries(&list).unwrap()[0].name.clone()
        };
        let with = |version, crc| of(0, version, crc);
        let right = crc32(b"report.txt");
        assert_eq!(with(1, right), "report.exe");
        // It belongs to another name, or nobody knows how to read it.
        assert_eq!(with(1, right + 1), "report.txt");
        assert_eq!(with(2, right), "report.txt");
        // The plain one says that it is UTF-8 already.
        assert_eq!(of(8, 1, right), "report.txt");
        assert_eq!(name_of(b"report.exe\0.txt", true), "report.exe");
    }

    #[test]
    fn a_name_cannot_hide_what_it_is() {
        // Some of these turn the reading direction around, and `gpj.exe` would look like `exe.jpg`.
        for hidden in [
            "\u{202e}", "\u{2066}", "\u{200f}", "\n", "\u{1b}", "\u{85}", "\u{2028}",
        ] {
            let name = format!("a{hidden}gpj.exe");
            assert_eq!(name_of(name.as_bytes(), true), "a\u{fffd}gpj.exe");
        }
        assert_eq!(name_of(b"\x82\x07", false), "é\u{fffd}");
        assert_eq!(name_of("ガ/עברית.txt".as_bytes(), true), "ガ/עברית.txt");
    }

    #[test]
    fn the_end_of_a_zip_says_where_its_list_is() {
        let mut end = b"xxPK\x05\x06\0\0\0\0\x01\0\x01\0".to_vec();
        end.extend(50_u32.to_le_bytes());
        end.extend(70_u32.to_le_bytes());
        // The mark stands in the comment once more.
        end.extend([6, 0]);
        end.extend(b"hiPK\x05\x06");
        assert!(matches!(place(&end), Some(Place::Here(70, 50))));
        let mut large = b"PK\x06\x07\0\0\0\0".to_vec();
        large.extend((6_u64 << 32).to_le_bytes());
        large.extend([1, 0, 0, 0]);
        large.extend(end.get(2..).unwrap());
        assert!(matches!(place(&large), Some(Place::Large(at)) if at == 6 << 32));
        assert!(place(b"no zip at all").is_none());
    }
}

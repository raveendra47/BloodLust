//! FTP, told as if it were HTTP: a question for a part of a file has an answer with a status, a size
//! and a body. So downloads go on from where they were here, too, and in several parts.

use std::io::{self, ErrorKind};
use std::iter;
use std::net::SocketAddr;
use std::time::{Duration, UNIX_EPOCH};

use bloodlust_link::protocol::{Answer, Request, TroubleKind};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::time::timeout;

use super::address::Address;
use super::body::Body;
use super::dial::{self, Dialled};
use super::head::{Packing, Span};
use super::pool::Pooled;
use super::wire::Wire;
use super::{Asking, Net, Part, Reply};
use crate::trouble::{Result, network, trouble};

/// Servers greet people with whole pages of text.
const MOST_WORDS: usize = 64 * 1024;
const DAY: i64 = 86_400;

/// The line on which commands go out and their answers come back.
struct Talk {
    wire: Wire,
    /// Who is at the other end, unless only a proxy knows that.
    peer: Option<SocketAddr>,
    /// What was read ahead.
    ahead: Vec<u8>,
    patience: Duration,
}

/// Asks for the file or a part of it.
pub(super) fn ask<'a>(
    net: &'a Net,
    request: &'a Request,
    part: Part,
    to: &'a Address,
) -> Asking<'a> {
    Box::pin(talk(net, request, part, to))
}

async fn talk(net: &Net, request: &Request, part: Part, to: &Address) -> Result<Reply> {
    let path = to.path();
    // A line break would begin a command of its own.
    if path.iter().any(|byte| b"\r\n\0".contains(byte)) {
        return Err(trouble(TroubleKind::Address, "a path with a line break"));
    }
    let (wire, peer) = dial::tunnel_raw(to, &net.proxies, &net.trust).await?;
    let mut talk = Talk {
        wire,
        peer,
        ahead: Vec::new(),
        patience: net.patience(),
    };
    let mut answer = Answer {
        url: to.as_str().to_owned(),
        ..Answer::default()
    };
    let refused = |mut answer: Answer, code: u16| {
        answer.status = status_of(code);
        Ok(Reply {
            answer,
            span: None,
            packing: Packing::None,
            body: Body::nothing(),
        })
    };
    let hello = talk.hear().await?.0;
    if hello != 220 {
        return refused(answer, hello);
    }
    let code = talk.log_in(request, to).await?;
    if code != 230 {
        return refused(answer, code);
    }
    // Another type changes the ends of lines, and with them the file.
    if talk.say("TYPE I").await?.0 != 200 {
        let why = "the server sends files only as text";
        return Err(trouble(TroubleKind::Unable, why));
    }
    let (code, size) = talk.say_of("SIZE", &path).await?;
    answer.size = (code == 213).then(|| size.trim().parse().ok()).flatten();
    let (code, date) = talk.say_of("MDTM", &path).await?;
    if code == 213 {
        answer.modified = date_of(date.trim()).unwrap_or_default();
    }
    let data = talk.open_data(net, to).await?;
    let (from, until) = match part {
        Part::All => (0, None),
        Part::From(from, until) => (from, until),
    };
    // It is also how one hears whether the server knows parts. Without a size nobody could tell where
    // the last one ends, so then there are none.
    let knows = part != Part::All
        && answer.size.is_some()
        && talk.say(&format!("REST {from}")).await?.0 == 350;
    let code = talk.say_of("RETR", &path).await?.0;
    if !matches!(code, 125 | 150) {
        return refused(answer, code);
    }
    let end = match (until, answer.size) {
        (Some(until), Some(size)) => Some(until.min(size)),
        (until, size) => until.or(size),
    };
    let span = end.filter(|_| knows).map(|until| Span { from, until });
    answer.ranges = span.is_some();
    answer.status = if span.is_some() { 206 } else { 200 };
    let length = match span {
        Some(span) => Some(span.until.saturating_sub(from)),
        None => answer.size,
    };
    let dialled = Dialled {
        wire: data,
        proxy: None,
    };
    Ok(Reply {
        answer,
        span,
        packing: Packing::None,
        body: Body::of_file(
            Pooled::new(dialled, to, &net.pool),
            Box::pin(talk.bye()),
            length,
        ),
    })
}

impl Talk {
    async fn log_in(&mut self, request: &Request, to: &Address) -> Result<u16> {
        let (user, password) = if request.user.is_empty() {
            let nobody = || ("anonymous".to_owned(), "anonymous@".to_owned());
            to.login().unwrap_or_else(nobody)
        } else {
            (request.user.clone(), request.password.clone())
        };
        if [&user, &password]
            .iter()
            .any(|own| own.contains(['\r', '\n', '\0']))
        {
            return Ok(530);
        }
        let code = self.say(&format!("USER {user}")).await?.0;
        if code != 331 {
            return Ok(code);
        }
        Ok(self.say(&format!("PASS {password}")).await?.0)
    }

    /// Opens the second connection, which the bytes come over.
    async fn open_data(&mut self, net: &Net, to: &Address) -> Result<Wire> {
        let (code, words) = self.say("EPSV").await?;
        let port = if code == 229 {
            port_of_long(&words)
        } else {
            let (code, words) = self.say("PASV").await?;
            (code == 227).then(|| port_of_short(&words)).flatten()
        };
        let port = port.ok_or_else(|| {
            trouble(
                TroubleKind::Unable,
                "the server offers no way to send files",
            )
        })?;
        // Some servers name an address of their own network, and others would send us elsewhere. The
        // name may lead to several computers, and only this one has opened the port.
        if let Some(mut peer) = self.peer {
            peer.set_port(port);
            return dial::straight(peer).await;
        }
        let to = to.at_port(port);
        Ok(dial::tunnel_raw(&to, &net.proxies, &net.trust).await?.0)
    }

    async fn say(&mut self, command: &str) -> Result<(u16, String)> {
        self.send(format!("{command}\r\n").as_bytes()).await
    }

    async fn say_of(&mut self, command: &str, path: &[u8]) -> Result<(u16, String)> {
        let path = doubled(path);
        self.send(&[command.as_bytes(), b" ", &path, b"\r\n"].concat())
            .await
    }

    /// Hears whether all of the file was sent.
    async fn bye(mut self) -> io::Result<()> {
        let cut = |why: String| io::Error::new(ErrorKind::ConnectionAborted, why);
        match self.hear().await {
            Ok((226 | 250, _)) => Ok(()),
            Ok((code, words)) => Err(cut(format!("{code} {words}"))),
            Err(trouble) => Err(cut(trouble.detail)),
        }
    }

    async fn send(&mut self, line: &[u8]) -> Result<(u16, String)> {
        let send = async {
            self.wire.write_all(line).await?;
            self.wire.flush().await
        };
        let sent = timeout(self.patience, send).await;
        sent.map_err(|_| silence())?
            .map_err(|error| network(&error))?;
        self.hear().await
    }

    /// The number of an answer, and the words of its last line. `150-` begins one of several lines,
    /// which ends with the one that has `150 `.
    async fn hear(&mut self) -> Result<(u16, String)> {
        let mut open: Option<u16> = None;
        let mut read = 0;
        loop {
            let line = self.line().await?;
            // Before the ends are cut off, or empty ones would go on for ever.
            read += line.len();
            if read > MOST_WORDS {
                return Err(trouble(TroubleKind::Large, "an answer with too many words"));
            }
            let line = line.trim_end();
            let code: Option<u16> = line.get(..3).and_then(|code| code.parse().ok());
            let more = line.get(3..4) == Some("-");
            match (code, open) {
                (Some(code), None) if more => open = Some(code),
                (Some(code), wanted) if !more && wanted.is_none_or(|own| own == code) => {
                    return Ok((code, line.get(4..).unwrap_or_default().to_owned()));
                }
                (None, None) => return Err(trouble(TroubleKind::Cut, "this is no FTP server")),
                _ => {}
            }
        }
    }

    async fn line(&mut self) -> Result<String> {
        loop {
            if let Some(end) = self.ahead.iter().position(|byte| *byte == b'\n') {
                let line: Vec<u8> = self.ahead.drain(..=end).collect();
                return Ok(String::from_utf8_lossy(&line).into_owned());
            }
            if self.ahead.len() > MOST_WORDS {
                return Err(trouble(TroubleKind::Large, "a line without an end"));
            }
            let read = timeout(self.patience, self.wire.read_buf(&mut self.ahead)).await;
            let read = read
                .map_err(|_| silence())?
                .map_err(|error| network(&error))?;
            if read == 0 {
                return Err(trouble(TroubleKind::Cut, "the server hung up"));
            }
        }
    }
}

fn silence() -> bloodlust_link::protocol::Trouble {
    trouble(TroubleKind::Silence, "no answer in time")
}

/// What HTTP would have said.
fn status_of(code: u16) -> u16 {
    match code {
        // Too many connections, or busy for now.
        120 | 421 | 425 | 426 | 434 | 450 | 451 | 452 => 503,
        331 | 332 | 430 | 530 | 532 => 401,
        550 | 551 | 553 => 404,
        _ => 502,
    }
}

/// `Entering Extended Passive Mode (|||50123|)`
fn port_of_long(words: &str) -> Option<u16> {
    let inside = words.split_once('(')?.1.split_once(')')?.0;
    let mark = inside.chars().next()?;
    inside.split(mark).nth(3)?.parse().ok()
}

/// `Entering Passive Mode (10,0,0,1,195,203)`, where the last two are the port.
fn port_of_short(words: &str) -> Option<u16> {
    let from = words.find(|c: char| c.is_ascii_digit())?;
    let numbers: Vec<u8> = words
        .get(from..)?
        .split(|c: char| !c.is_ascii_digit())
        .take(6)
        .map_while(|own| own.parse().ok())
        .collect();
    match &*numbers {
        [_, _, _, _, high, low] => Some(u16::from_be_bytes([*high, *low])),
        _ => None,
    }
}

/// `20261230181100` as HTTP writes it.
fn date_of(text: &str) -> Option<String> {
    let part = |from: usize, until: usize| text.get(from..until)?.parse::<i64>().ok();
    let (year, month, day) = (part(0, 4)?, part(4, 6)?, part(6, 8)?);
    let (hour, minute, second) = (part(8, 10)?, part(10, 12)?, part(12, 14)?);
    let sound = (1..=12).contains(&month) && (1..=31).contains(&day);
    if !sound || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    // Years that begin in March have the odd day at their end.
    let year = if month > 2 { year } else { year - 1 };
    let month = if month > 2 { month - 3 } else { month + 9 };
    let days = 365 * year + year / 4 - year / 100 + year / 400 + (153 * month + 2) / 5 + day - 1;
    let since = (days - 719_468) * DAY + hour * 3600 + minute * 60 + second;
    let since = Duration::from_secs(u64::try_from(since).ok()?);
    Some(httpdate::fmt_http_date(UNIX_EPOCH + since))
}

/// The line is one of Telnet, where this byte begins a command and two of them are the byte itself.
fn doubled(path: &[u8]) -> Vec<u8> {
    let twice = |byte: &u8| iter::repeat_n(*byte, if *byte == 0xff { 2 } else { 1 });
    path.iter().flat_map(twice).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_no_command_of_telnet() {
        assert_eq!(doubled(b"a/\xff\xf4b"), b"a/\xff\xff\xf4b");
    }

    #[test]
    fn ports_and_dates_are_read_as_servers_write_them() {
        assert_eq!(
            port_of_long("Entering Extended Passive Mode (|||50123|)"),
            Some(50123)
        );
        assert_eq!(
            port_of_short("Entering Passive Mode (10,0,0,1,195,203)."),
            Some(50123)
        );
        assert_eq!(port_of_short("=127,0,0,1,0,21"), Some(21));
        for odd in ["", "()", "(1,2,3)", "(|||)", "(1,2,3,4,5,999)"] {
            assert_eq!(port_of_short(odd), None, "{odd}");
            assert_eq!(port_of_long(odd), None, "{odd}");
        }
        assert_eq!(
            date_of("20240229120000").as_deref(),
            Some("Thu, 29 Feb 2024 12:00:00 GMT")
        );
        assert_eq!(
            date_of("19700101000001.123").as_deref(),
            Some("Thu, 01 Jan 1970 00:00:01 GMT")
        );
        for odd in [
            "",
            "2024",
            "20241329120000",
            "19690101000000",
            // Behind the last year that HTTP can write.
            "99991231235960",
            "tomorrow at 8",
        ] {
            assert_eq!(date_of(odd), None, "{odd}");
        }
    }
}

//! The bytes of an answer, freed from the way they were sent.

use std::io::{self, ErrorKind, Read};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, ready};
use std::time::Duration;

use bloodlust_link::protocol::TroubleKind;
use rune_deflate::Decoder;
use tokio::io::{AsyncRead, ReadBuf};
use tokio::time::{Instant, timeout_at};

use super::head::{Head, Packing};
use super::pool::Pooled;
use crate::lock;
use crate::trouble::{Result, network, trouble};

/// The longest line before a chunk, and the longest trailer.
const MAX_LINE: usize = 8 * 1024;
/// What is read ahead where bytes and marks take turns.
const AHEAD: usize = 16 * 1024;
/// All of a text may take so many times as long as a server may say nothing.
const WHOLE: u32 = 4;
/// A rest that is worth reading, to use the connection again.
const SMALL: usize = 64 * 1024;

/// How a server says where the body ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Framing {
    /// After so many more bytes.
    Length(u64),
    Chunked(Chunk),
    /// Where the connection ends.
    Close,
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Chunk {
    /// The line with the size of the next one.
    Size,
    Data(u64),
    /// The empty line after the bytes.
    After,
    Trailer,
}

pub(crate) struct Body {
    /// Goes back to the pool when the body has ended well and the server `keeps` it.
    wire: Option<Pooled>,
    /// Has the connection where the server hears what we want, when that is another one. The server
    /// stops when it is gone.
    ending: Option<Ending>,
    keeps: bool,
    framing: Framing,
    /// Bytes that were read ahead, from `at` on.
    ahead: Vec<u8>,
    at: usize,
    unpack: Option<Unpack>,
}

/// Hears whether the server has sent all of it.
pub(crate) type Ending = Pin<Box<dyn Future<Output = io::Result<()>> + Send>>;

struct Unpack {
    decoder: Decoder<Feed>,
    feed: Feed,
}

impl Body {
    /// `ahead` came together with the head.
    pub(crate) fn new(wire: Pooled, head: &Head, ahead: Vec<u8>) -> Self {
        let packed = match head.packing {
            Packing::Known(format) => Some(format),
            _ => None,
        };
        let mut body = Self {
            wire: Some(wire),
            ending: None,
            keeps: head.keeps,
            framing: head.framing,
            ahead,
            at: 0,
            unpack: packed.map(|format| {
                let feed = Feed::default();
                Unpack {
                    decoder: Decoder::new(feed.clone(), format),
                    feed,
                }
            }),
        };
        if head.framing == Framing::Length(0) {
            body.end(true);
        }
        body
    }

    /// The bytes of a file that come over a connection of their own, `length` of them where that is
    /// known. Where it is not, only the `ending` tells whether all of them came.
    pub(crate) fn of_file(wire: Pooled, ending: Ending, length: Option<u64>) -> Self {
        Self {
            wire: Some(wire),
            ending: Some(ending),
            framing: match length {
                Some(0) => Framing::Done,
                Some(length) => Framing::Length(length),
                None => Framing::Close,
            },
            ..Self::nothing()
        }
    }

    pub(crate) fn nothing() -> Self {
        Self {
            wire: None,
            ending: None,
            keeps: false,
            framing: Framing::Done,
            ahead: Vec::new(),
            at: 0,
            unpack: None,
        }
    }

    /// How many bytes the server said that it sends, before the first was read.
    pub(crate) fn length(&self) -> Option<u64> {
        match self.framing {
            Framing::Length(length) if self.unpack.is_none() => Some(length),
            _ => None,
        }
    }

    /// Some bytes, or 0 when all have come. A body that ends before its end is a trouble. When the
    /// future is dropped, nothing is lost.
    pub(crate) async fn read(&mut self, into: &mut [u8]) -> Result<usize> {
        std::future::poll_fn(|cx| self.poll_read(cx, into))
            .await
            .map_err(|error| network(&error))
    }

    /// All of it as one, or a trouble when it is longer than `limit` or drips.
    pub(crate) async fn read_all(&mut self, limit: usize, patience: Duration) -> Result<Vec<u8>> {
        let mut all = Vec::new();
        let mut chunk = [0; 8 * 1024];
        let end = Instant::now() + patience * WHOLE;
        loop {
            let until = end.min(Instant::now() + patience);
            let read = timeout_at(until, self.read(&mut chunk)).await;
            let read = read.map_err(|_| trouble(TroubleKind::Silence, "it came too slowly"))??;
            if read == 0 {
                return Ok(all);
            }
            all.extend_from_slice(chunk.get(..read).unwrap_or_default());
            if all.len() > limit {
                return Err(trouble(
                    TroubleKind::Large,
                    format!("more than {limit} bytes"),
                ));
            }
        }
    }

    /// Reads a short rest that nobody wants, so that the connection can be used again.
    pub(crate) async fn drain(mut self) {
        if !matches!(self.framing, Framing::Length(rest) if rest > SMALL as u64) {
            self.unpack = None;
            let _ = self.read_all(SMALL, Duration::from_millis(500)).await;
        }
    }

    fn poll_read(&mut self, cx: &mut Context<'_>, into: &mut [u8]) -> Poll<io::Result<usize>> {
        let Some(mut unpack) = self.unpack.take() else {
            return self.poll_plain(cx, into);
        };
        let result = loop {
            match unpack.decoder.read(into) {
                Ok(read) => break Poll::Ready(Ok(read)),
                Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                Err(error) => break Poll::Ready(Err(error)),
            }
            let mut packed = [0; 8 * 1024];
            match self.poll_plain(cx, &mut packed) {
                Poll::Ready(Ok(read)) => {
                    unpack.feed.give(packed.get(..read).unwrap_or_default());
                }
                Poll::Ready(Err(error)) => break Poll::Ready(Err(error)),
                Poll::Pending => break Poll::Pending,
            }
        };
        self.unpack = Some(unpack);
        result
    }

    fn poll_plain(&mut self, cx: &mut Context<'_>, into: &mut [u8]) -> Poll<io::Result<usize>> {
        loop {
            match self.framing {
                Framing::Done => return Poll::Ready(Ok(0)),
                Framing::Close => {
                    let read = match ready!(self.poll_some(cx, into, u64::MAX)) {
                        // Many servers end TLS without a word. The size is not known here, so
                        // there is nothing to compare with.
                        Err(error) if error.kind() == ErrorKind::UnexpectedEof => 0,
                        read => read?,
                    };
                    if read == 0 {
                        if let Some(ending) = &mut self.ending {
                            ready!(ending.as_mut().poll(cx))?;
                        }
                        self.end(false);
                    }
                    return Poll::Ready(Ok(read));
                }
                Framing::Length(rest) => {
                    let read = ready!(self.poll_some(cx, into, rest))?;
                    if read == 0 {
                        return Poll::Ready(Err(early()));
                    }
                    self.framing = Framing::Length(rest - read as u64);
                    if rest == read as u64 {
                        self.end(true);
                    }
                    return Poll::Ready(Ok(read));
                }
                Framing::Chunked(Chunk::Data(rest)) => {
                    let read = ready!(self.poll_some(cx, into, rest))?;
                    if read == 0 {
                        return Poll::Ready(Err(early()));
                    }
                    let rest = rest - read as u64;
                    let next = if rest == 0 {
                        Chunk::After
                    } else {
                        Chunk::Data(rest)
                    };
                    self.framing = Framing::Chunked(next);
                    return Poll::Ready(Ok(read));
                }
                Framing::Chunked(state) => {
                    let line = ready!(self.poll_line(cx))?;
                    let next = match state {
                        Chunk::Size => {
                            let size = line.split(|byte| *byte == b';').next().unwrap_or_default();
                            let size = str::from_utf8(size).unwrap_or_default().trim();
                            match u64::from_str_radix(size, 16) {
                                Ok(0) => Chunk::Trailer,
                                Ok(size) => Chunk::Data(size),
                                Err(_) => return Poll::Ready(Err(damaged())),
                            }
                        }
                        Chunk::Trailer if line.is_empty() => {
                            self.end(true);
                            continue;
                        }
                        Chunk::After if line.is_empty() => Chunk::Size,
                        Chunk::Trailer => Chunk::Trailer,
                        _ => return Poll::Ready(Err(damaged())),
                    };
                    self.framing = Framing::Chunked(next);
                }
            }
        }
    }

    /// Up to `most` bytes, first those that are here already.
    fn poll_some(
        &mut self,
        cx: &mut Context<'_>,
        into: &mut [u8],
        most: u64,
    ) -> Poll<io::Result<usize>> {
        let most = usize::try_from(most).unwrap_or(usize::MAX).min(into.len());
        let into = into.get_mut(..most).unwrap_or_default();
        let here = self.ahead.get(self.at..).unwrap_or_default();
        if !here.is_empty() {
            let count = here.len().min(most);
            if let (Some(into), Some(here)) = (into.get_mut(..count), here.get(..count)) {
                into.copy_from_slice(here);
            }
            self.at += count;
            if self.at == self.ahead.len() && !matches!(self.framing, Framing::Chunked(_)) {
                self.ahead = Vec::new();
                self.at = 0;
            }
            return Poll::Ready(Ok(count));
        }
        self.poll_wire(cx, into)
    }

    fn poll_wire(&mut self, cx: &mut Context<'_>, into: &mut [u8]) -> Poll<io::Result<usize>> {
        let Some(wire) = &mut self.wire else {
            return Poll::Ready(Err(early()));
        };
        let mut buffer = ReadBuf::new(into);
        ready!(Pin::new(wire.wire()).poll_read(cx, &mut buffer))?;
        Poll::Ready(Ok(buffer.filled().len()))
    }

    /// The next line without its end.
    fn poll_line(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<Vec<u8>>> {
        loop {
            let here = self.ahead.get(self.at..).unwrap_or_default();
            if let Some(end) = here.iter().position(|byte| *byte == b'\n') {
                let line = here.get(..end).unwrap_or_default();
                let line = line.strip_suffix(b"\r").unwrap_or(line).to_vec();
                self.at += end + 1;
                return Poll::Ready(Ok(line));
            }
            if here.len() > MAX_LINE {
                return Poll::Ready(Err(damaged()));
            }
            self.ahead.drain(..self.at);
            self.at = 0;
            let mut ahead = std::mem::take(&mut self.ahead);
            let old = ahead.len();
            ahead.resize(old + AHEAD, 0);
            let read = self.poll_wire(cx, ahead.get_mut(old..).unwrap_or_default());
            let count = match &read {
                Poll::Ready(Ok(count)) => *count,
                _ => 0,
            };
            ahead.truncate(old + count);
            self.ahead = ahead;
            if ready!(read)? == 0 {
                return Poll::Ready(Err(early()));
            }
        }
    }

    /// The body is complete. With `more`, the connection can carry another one.
    fn end(&mut self, more: bool) {
        self.framing = Framing::Done;
        // Bytes that belong to nothing mean that the two sides count differently.
        let clean = self.at == self.ahead.len();
        if let Some(wire) = self.wire.take()
            && more
            && clean
            && self.keeps
        {
            wire.give_back();
        }
        self.ahead = Vec::new();
        self.at = 0;
    }
}

fn early() -> io::Error {
    io::Error::new(
        ErrorKind::ConnectionAborted,
        "the server stopped before the end",
    )
}

fn damaged() -> io::Error {
    io::Error::new(ErrorKind::InvalidData, "the answer is damaged")
}

/// Hands packed bytes to the decoder, which pulls. An empty gift is the end.
#[derive(Clone, Default)]
struct Feed(Arc<Mutex<Fed>>);

#[derive(Default)]
struct Fed {
    bytes: Vec<u8>,
    at: usize,
    ended: bool,
}

impl Feed {
    fn give(&self, bytes: &[u8]) {
        let mut fed = lock(&self.0);
        fed.ended = bytes.is_empty();
        fed.bytes.clear();
        fed.bytes.extend_from_slice(bytes);
        fed.at = 0;
    }
}

impl Read for Feed {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let mut fed = lock(&self.0);
        let read = fed.bytes.get(fed.at..).unwrap_or_default().read(into)?;
        fed.at += read;
        if read == 0 && !fed.ended {
            return Err(ErrorKind::WouldBlock.into());
        }
        Ok(read)
    }
}

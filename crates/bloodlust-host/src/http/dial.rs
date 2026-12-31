//! Makes a connection: finds the server, goes through a proxy where one is wanted, and speaks TLS.

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use bloodlust_link::protocol::TroubleKind;
use rustls::pki_types::ServerName;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpStream, lookup_host};
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout};
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

use super::address::Address;
use super::base64;
use super::proxy::{Login, Proxies, Route};
use super::trust::Trust;
use super::wire::Wire;
use crate::trouble::{Result, network, trouble};

/// For everything until the server can be asked something.
const PATIENCE: Duration = Duration::from_secs(20);
/// How long one of several addresses has to itself. A network may offer IPv6 and lose all that
/// goes there.
const HEAD_START: Duration = Duration::from_millis(250);

/// A new connection, and what it takes to use it.
pub(crate) struct Dialled {
    pub(crate) wire: Wire,
    /// It ends at a proxy that wants whole addresses, with this in `Proxy-Authorization`.
    pub(crate) proxy: Option<String>,
}

pub(crate) async fn dial(to: &Address, proxies: &Proxies, trust: &Trust) -> Result<Dialled> {
    timeout(PATIENCE, reach(to, proxies, trust))
        .await
        .unwrap_or_else(|_| Err(trouble(TroubleKind::Silence, "no connection in time")))
}

/// A connection that carries whatever is written into it, for those who do not speak HTTP. With it
/// comes the address of the computer at its other end, unless a proxy is in between.
pub(crate) async fn tunnel_raw(
    to: &Address,
    proxies: &Proxies,
    trust: &Trust,
) -> Result<(Wire, Option<SocketAddr>)> {
    timeout(PATIENCE, reach_raw(to, proxies, trust))
        .await
        .unwrap_or_else(|_| Err(trouble(TroubleKind::Silence, "no connection in time")))
}

/// A connection to this very computer.
pub(crate) async fn straight(to: SocketAddr) -> Result<Wire> {
    let stream = timeout(PATIENCE, TcpStream::connect(to))
        .await
        .map_err(|_| trouble(TroubleKind::Silence, "no connection in time"))?;
    stream.map(Wire::Plain).map_err(|error| network(&error))
}

async fn reach_raw(
    to: &Address,
    proxies: &Proxies,
    trust: &Trust,
) -> Result<(Wire, Option<SocketAddr>)> {
    let wire = match proxies.route(to).await? {
        Route::Direct => {
            let stream = connect(to.host(), to.port()).await?;
            let peer = stream.peer_addr().map_err(|error| network(&error))?;
            return Ok((Wire::Plain(stream), Some(peer)));
        }
        Route::Socks { host, port, login } => {
            let mut stream = at_proxy(connect(&host, port).await)?;
            at_proxy(socks(&mut stream, to, login.as_ref()).await)?;
            Wire::Plain(stream)
        }
        Route::Http(proxy, login) => {
            let login = login.map_or_default(|login| basic(&login));
            let mut stream = at_proxy(connect(proxy.host(), proxy.port()).await)?;
            if !proxy.https() {
                at_proxy(tunnel(&mut stream, to, &login).await)?;
                return Ok((Wire::Plain(stream), None));
            }
            let mut stream = at_proxy(secure(stream, &proxy, trust).await)?;
            at_proxy(tunnel(&mut stream, to, &login).await)?;
            Wire::Tls(Box::new(stream))
        }
    };
    Ok((wire, None))
}

async fn reach(to: &Address, proxies: &Proxies, trust: &Trust) -> Result<Dialled> {
    let direct = |wire| Dialled { wire, proxy: None };
    let stream = match proxies.route(to).await? {
        Route::Direct => connect(to.host(), to.port()).await?,
        Route::Socks { host, port, login } => {
            let mut stream = at_proxy(connect(&host, port).await)?;
            at_proxy(socks(&mut stream, to, login.as_ref()).await)?;
            stream
        }
        Route::Http(proxy, login) => {
            let login = login.map_or_default(|login| basic(&login));
            let mut stream = at_proxy(connect(proxy.host(), proxy.port()).await)?;
            if !proxy.https() {
                if !to.https() {
                    let wire = Wire::Plain(stream);
                    return Ok(Dialled {
                        wire,
                        proxy: Some(login),
                    });
                }
                at_proxy(tunnel(&mut stream, to, &login).await)?;
                return Ok(direct(Wire::Tls(Box::new(
                    secure(stream, to, trust).await?,
                ))));
            }
            let mut stream = at_proxy(secure(stream, &proxy, trust).await)?;
            if !to.https() {
                let wire = Wire::Tls(Box::new(stream));
                return Ok(Dialled {
                    wire,
                    proxy: Some(login),
                });
            }
            at_proxy(tunnel(&mut stream, to, &login).await)?;
            return Ok(direct(Wire::Nested(Box::new(
                secure(stream, to, trust).await?,
            ))));
        }
    };
    Ok(direct(if to.https() {
        Wire::Tls(Box::new(secure(stream, to, trust).await?))
    } else {
        Wire::Plain(stream)
    }))
}

/// A trouble on the way to the proxy is one with the proxy, and says nothing about the server.
fn at_proxy<T>(result: Result<T>) -> Result<T> {
    result.map_err(|error| match error.kind {
        // This system is at fault, and no proxy.
        TroubleKind::NoTrust => error,
        _ => trouble(TroubleKind::Proxy, error.detail),
    })
}

/// `Basic ..`, for a header.
pub(crate) fn basic((user, password): &Login) -> String {
    format!("Basic {}", base64(format!("{user}:{password}").as_bytes()))
}

/// Tries every address of the host, each a little after the one before, and takes the first that
/// answers.
async fn connect(host: &str, port: u16) -> Result<TcpStream> {
    let found = lookup_host((host, port))
        .await
        .map_err(|error| trouble(TroubleKind::Name, error))?;
    let mut left = in_turn(found.collect()).into_iter();
    let mut tries = JoinSet::new();
    let mut last = trouble(TroubleKind::Name, "the name has no address");
    loop {
        match left.next() {
            Some(address) => drop(tries.spawn(TcpStream::connect(address))),
            None if tries.is_empty() => return Err(last),
            None => {}
        }
        let head_start = async {
            if left.len() == 0 {
                std::future::pending::<()>().await;
            } else {
                sleep(HEAD_START).await;
            }
        };
        tokio::select! {
            Some(tried) = tries.join_next() => match tried.map_err(io::Error::other).flatten() {
                Ok(stream) => {
                    // A request is one small packet that nothing follows.
                    let _ = stream.set_nodelay(true);
                    return Ok(stream);
                }
                Err(error) => last = network(&error),
            },
            () = head_start => {}
        }
    }
}

/// The two kinds of addresses by turns, beginning with the one the system puts first.
fn in_turn(addresses: Vec<SocketAddr>) -> Vec<SocketAddr> {
    let first_is_v6 = addresses.first().is_some_and(SocketAddr::is_ipv6);
    let (one, other): (Vec<_>, Vec<_>) = addresses
        .into_iter()
        .partition(|address| address.is_ipv6() == first_is_v6);
    let (mut one, mut other) = (one.into_iter(), other.into_iter());
    let mut mixed = Vec::new();
    loop {
        let pair = [one.next(), other.next()];
        if pair == [None, None] {
            return mixed;
        }
        mixed.extend(pair.into_iter().flatten());
    }
}

async fn secure<S: AsyncRead + AsyncWrite + Unpin>(
    stream: S,
    to: &Address,
    trust: &Trust,
) -> Result<TlsStream<S>> {
    let name = ServerName::try_from(to.host().to_owned())
        .map_err(|error| trouble(TroubleKind::Address, error))?;
    let shaken = TlsConnector::from(Arc::clone(trust.config().await?))
        .connect(name, stream)
        .await;
    shaken.map_err(|error| network(&error))
}

/// Asks an HTTP proxy to pass everything on to the server.
async fn tunnel(
    stream: &mut (impl AsyncRead + AsyncWrite + Unpin),
    to: &Address,
    login: &str,
) -> Result<()> {
    let host = if to.host().contains(':') {
        format!("[{}]:{}", to.host(), to.port())
    } else {
        format!("{}:{}", to.host(), to.port())
    };
    let mut ask = format!("CONNECT {host} HTTP/1.1\r\nHost: {host}\r\n");
    if !login.is_empty() {
        ask.push_str("Proxy-Authorization: ");
        ask.push_str(login);
        ask.push_str("\r\n");
    }
    ask.push_str("\r\n");
    let failed = |error: io::Error| network(&error);
    stream.write_all(ask.as_bytes()).await.map_err(failed)?;
    stream.flush().await.map_err(failed)?;
    // Some servers speak first, and what they say may come together with the answer of the proxy. So
    // not one byte is read behind the empty line.
    let mut head = [0; 8192];
    let mut length = 0;
    loop {
        let room = head.get_mut(length..=length).unwrap_or_default();
        let read = stream.read(room).await.map_err(failed)?;
        length += read;
        let text = head.get(..length).unwrap_or_default();
        if text.windows(4).any(|end| end == b"\r\n\r\n") {
            let line = text.split(|byte| *byte == b'\r').next().unwrap_or_default();
            let line = String::from_utf8_lossy(line);
            let fine = line
                .split(' ')
                .nth(1)
                .is_some_and(|status| status.starts_with('2'));
            return if fine {
                Ok(())
            } else {
                Err(trouble(TroubleKind::Proxy, line))
            };
        }
        if read == 0 {
            return Err(trouble(TroubleKind::Proxy, "it hung up"));
        }
    }
}

/// SOCKS 5, RFC 1928 and 1929. The proxy gets the name of the server, not its address.
async fn socks(stream: &mut TcpStream, to: &Address, login: Option<&Login>) -> Result<()> {
    const NONE: u8 = 0;
    const PASSWORD: u8 = 2;
    let talk = async {
        let hello: &[u8] = match login {
            Some(_) => &[5, 2, NONE, PASSWORD],
            None => &[5, 1, NONE],
        };
        stream.write_all(hello).await?;
        let mut chosen = [0; 2];
        stream.read_exact(&mut chosen).await?;
        match (chosen, login) {
            ([5, NONE], _) => {}
            ([5, PASSWORD], Some((user, password))) => {
                let mut ask = vec![1];
                for text in [user, password] {
                    ask.push(length(text)?);
                    ask.extend_from_slice(text.as_bytes());
                }
                stream.write_all(&ask).await?;
                let mut answer = [0; 2];
                stream.read_exact(&mut answer).await?;
                if answer[1] != 0 {
                    return Err(io::Error::other("it does not take this login"));
                }
            }
            ([5, _], _) => return Err(io::Error::other("it wants a login")),
            _ => return Err(io::Error::other("it does not speak SOCKS 5")),
        }
        let mut ask = vec![5, 1, 0, 3, length(to.host())?];
        ask.extend_from_slice(to.host().as_bytes());
        ask.extend_from_slice(&to.port().to_be_bytes());
        stream.write_all(&ask).await?;
        let mut answer = [0; 4];
        stream.read_exact(&mut answer).await?;
        if answer[1] != 0 {
            return Err(io::Error::other(refusal(answer[1])));
        }
        // The address it used follows, in one of three kinds, and its port.
        let rest = match answer[3] {
            1 => 4,
            4 => 16,
            _ => usize::from(stream.read_u8().await?),
        };
        stream.read_exact(vec![0; rest + 2].as_mut_slice()).await?;
        Ok(())
    };
    talk.await
        .map_err(|error| trouble(TroubleKind::Proxy, error))
}

fn length(text: &str) -> io::Result<u8> {
    u8::try_from(text.len()).map_err(|_| io::Error::other("a name is too long for it"))
}

fn refusal(code: u8) -> &'static str {
    match code {
        2 => "it does not allow this server",
        3 | 4 => "it does not reach this server",
        5 => "the server refused it",
        _ => "it could not connect",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_kinds_of_addresses_take_turns() {
        let parse = |list: &[&str]| -> Vec<SocketAddr> {
            list.iter().map(|text| text.parse().unwrap()).collect()
        };
        let found = parse(&["[::1]:1", "[::2]:1", "[::3]:1", "1.1.1.1:1"]);
        let turns = parse(&["[::1]:1", "1.1.1.1:1", "[::2]:1", "[::3]:1"]);
        assert_eq!(in_turn(found), turns);
        assert_eq!(in_turn(Vec::new()), []);
    }
}

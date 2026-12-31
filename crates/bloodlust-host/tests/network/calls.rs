//! What the core asks for besides downloads: looks, texts, ways through proxies and certificates.

use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use bloodlust_link::protocol::{
    Answer, Cipher, End, Header, HostCall, HostReply, Network, Proxy, ProxyMode, Request, Trouble,
    TroubleKind, VeinOrder, VeinReport,
};
use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
use rustls::ServerConfig;
use rustls::pki_types::PrivateKeyDer;

use crate::content;
use crate::rig::{Rig, Wish, network};
use crate::server::{Asked, Out, Server, Then};

fn request(url: String) -> Request {
    Request {
        url,
        ..Request::default()
    }
}

fn look(rig: &Rig, url: String) -> Result<Answer, Trouble> {
    match rig.call(HostCall::Look {
        request: request(url),
    }) {
        HostReply::Answer(answer) => Ok(answer),
        HostReply::Failed(trouble) => Err(trouble),
        other => panic!("{other:?}"),
    }
}

fn text(rig: &Rig, request: Request, limit: u64) -> Result<(Answer, String), Trouble> {
    match rig.call(HostCall::Text { request, limit }) {
        HostReply::Text { answer, body } => Ok((answer, body)),
        HostReply::Failed(trouble) => Err(trouble),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_look_learns_everything_from_two_bytes() {
    let headers = "ETag: \"one\"\nLast-Modified: Wed, 21 Oct 2015 07:28:00 GMT\n\
        Content-Type: application/zip\nContent-Disposition: attachment; filename=\"a b.zip\"";
    let server = Server::start(move |asked, out| {
        if asked.path == "/start" {
            out.head("302 Found", "Location: end?a=b\nContent-Length: 0")?;
            return Ok(Then::Keep);
        }
        out.file_with(asked, 1, 5000, headers)
    });
    let rig = Rig::new();
    let answer = look(&rig, server.url("/start")).unwrap();
    let right = Answer {
        status: 206,
        url: server.url("/end?a=b"),
        size: Some(5000),
        ranges: true,
        etag: "\"one\"".into(),
        modified: "Wed, 21 Oct 2015 07:28:00 GMT".into(),
        media: "application/zip".into(),
        disposition: "attachment; filename=\"a b.zip\"".into(),
        retry_after: 0,
    };
    assert_eq!(answer, right);
    assert_eq!(server.asked()[1].header("range"), Some("bytes=0-1"));
    look(&rig, server.url("/end")).unwrap();
    assert_eq!(server.connections(), 1);
    let answer = look(&rig, Server::good(1, 1).url("/")).unwrap();
    assert_eq!((answer.size, answer.ranges), (Some(1), true));
}

#[test]
fn a_look_copes_with_servers_that_know_no_parts() {
    let server = Server::start(|asked, out| {
        let part = asked.range().is_some();
        match (asked.path.as_str(), part) {
            // Some fail over the question, and are fine without it.
            ("/stumbles", true) => out.head("400 Bad", "Content-Length: 0")?,
            // An empty file has no first byte.
            ("/empty", true) => {
                out.head("416 No", "Content-Range: bytes */0\nContent-Length: 0")?;
            }
            ("/empty", false) => out.head("200 OK", "Content-Length: 0")?,
            ("/packed", _) => {
                out.head("200 OK", "Content-Length: 70\nContent-Encoding: gzip")?;
                return Ok(Then::Close);
            }
            ("/gone", _) => out.head("404 No", "Content-Length: 0")?,
            ("/busy", _) => out.head("429 Slow", "Retry-After: 9\nContent-Length: 0")?,
            _ => {
                out.head("200 OK", "Content-Length: 70\nAccept-Ranges: bytes")?;
                out.bytes(1, 0..70)?;
            }
        }
        Ok(Then::Keep)
    });
    let rig = Rig::new();
    for (path, size) in [
        ("/plain", Some(70)),
        ("/stumbles", Some(70)),
        ("/empty", Some(0)),
        ("/packed", None),
    ] {
        let answer = look(&rig, server.url(path)).unwrap();
        assert_eq!(
            (answer.status, answer.size, answer.ranges),
            (200, size, false),
            "{path}"
        );
    }
    for (path, status, after) in [("/gone", 404, 0), ("/busy", 429, 9)] {
        let trouble = look(&rig, server.url(path)).unwrap_err();
        let answer = trouble.answer.unwrap();
        assert_eq!(
            (trouble.kind, answer.status, answer.retry_after),
            (TroubleKind::Status, status, after)
        );
    }
}

#[test]
fn a_text_is_unpacked_and_has_a_limit() {
    // `gzip` of "long live the night\n" 100 times.
    let packed: &[u8] = include_bytes!("night.gz");
    let server = Server::start(move |asked, out| {
        let coding = if asked.path == "/plain" {
            ""
        } else {
            "Content-Encoding: gzip"
        };
        out.head(
            "200 OK",
            &format!("Content-Length: {}\n{coding}", packed.len()),
        )?;
        out.raw(packed)?;
        Ok(Then::Keep)
    });
    let rig = Rig::new();
    let (_, body) = text(&rig, request(server.url("/a")), 2000).unwrap();
    assert_eq!(body, "long live the night\n".repeat(100));
    let trouble = text(&rig, request(server.url("/a")), 1999).unwrap_err();
    assert_eq!(trouble.kind, TroubleKind::Large);
    let limit = packed.len() as u64;
    let HostReply::Bytes { hex, .. } = rig.call(HostCall::Bytes {
        request: request(server.url("/plain")),
        limit,
    }) else {
        panic!("no bytes");
    };
    assert!(hex.starts_with("1f8b08") && hex.len() == packed.len() * 2);
}

#[test]
fn a_text_in_an_unknown_packing_is_no_text() {
    let server = Server::start(|_, out| {
        out.head("200 OK", "Content-Length: 4\nContent-Encoding: br")?;
        out.raw([11, 1, 128, 97])?;
        Ok(Then::Keep)
    });
    let rig = Rig::new();
    let trouble = text(&rig, request(server.url("/a")), 100).unwrap_err();
    assert_eq!(trouble.kind, TroubleKind::Unable);
    assert_eq!(trouble.detail, "the server packs it as br");
}

/// Many a script takes the 0 in `bytes=0-0` for nothing and sends all of it, but knows every other
/// part.
#[test]
fn a_server_that_stumbles_over_a_zero_knows_parts() {
    let server = Server::start(|asked, out| {
        let mut asked = asked.clone();
        for (_, value) in &mut asked.headers {
            if value == "bytes=0-0" {
                *value = "bytes=0-".into();
            }
        }
        out.file(&asked, 1, 5000)
    });
    let answer = look(&Rig::new(), server.url("/")).unwrap();
    assert_eq!((answer.size, answer.ranges), (Some(5000), true));
}

/// Some call all of it a part, whatever they are asked for.
#[test]
fn a_part_that_is_all_of_it_is_the_file() {
    let server = Server::start(|asked, out| {
        let last = if asked.path == "/half" { 2499 } else { 4999 };
        let length = if asked.path == "/more" {
            6000
        } else {
            last + 1
        };
        out.head(
            "206 Partial Content",
            &format!("Content-Length: {length}\nContent-Range: bytes 0-{last}/5000"),
        )?;
        out.bytes(1, 0..length)?;
        Ok(Then::Keep)
    });
    let mut rig = Rig::new();
    let answer = look(&rig, server.url("/")).unwrap();
    assert_eq!((answer.size, answer.ranges), (Some(5000), false));
    look(&rig, server.url("/half")).unwrap_err();
    look(&rig, server.url("/more")).unwrap_err();
    let (_, body) = text(&rig, request(server.url("/")), 5000).unwrap();
    assert_ne!(body, "");
    let draw = |rig: &Rig, lane, path| {
        rig.open(lane, None);
        let wish = Wish {
            whole: true,
            ..Wish::new(server.url(path))
        };
        rig.draw(lane, lane, wish);
    };
    draw(&rig, 1, "/");
    assert_eq!(rig.end(1), (5000, End::Full));
    rig.close(1);
    rig.holds(1, 1, 0, 5000);
    for (lane, path) in [(2, "/half"), (3, "/more")] {
        draw(&rig, lane, path);
        assert_eq!(rig.trouble(lane).1.kind, TroubleKind::Status);
    }
}

/// Each byte comes in time, and all of them together would take most of a minute.
#[test]
fn a_server_that_drips_does_not_hold_a_text_for_ever() {
    let server = Server::start(|_, out| {
        out.head("200 OK", "Content-Length: 100")?;
        for _ in 0..100 {
            out.raw("a")?;
            thread::sleep(Duration::from_millis(500));
        }
        Ok(Then::Keep)
    });
    let rig = Rig::with(Network {
        patience: 1,
        ..network()
    });
    let trouble = text(&rig, request(server.url("/a")), 100).unwrap_err();
    assert_eq!(trouble.kind, TroubleKind::Silence);
}

#[test]
fn secrets_stay_with_the_host_they_are_for() {
    let end = Arc::new(Server::good(1, 10));
    let target = Arc::clone(&end);
    // The same computer under another name is another host.
    let start = Server::start(move |asked, out| {
        let to = match asked.path.as_str() {
            "/away" => target.url("/b").replace("localhost", "127.0.0.1"),
            "/home" => "/b".into(),
            "/loop" => "/loop".into(),
            // The server gives a login of its own along.
            "/guest" => target
                .url("/b")
                .replace("localhost", "guest:word@127.0.0.1"),
            _ => return out.file(asked, 1, 10),
        };
        out.head("307 There", &format!("Location: {to}\nContent-Length: 0"))?;
        Ok(Then::Keep)
    });
    let rig = Rig::new();
    let ask = |path: &str| Request {
        user: "carmilla".into(),
        password: "styria".into(),
        headers: ["Cookie", "X-Other", "Accept-Language"]
            .map(|name| Header {
                name: name.into(),
                value: "a".into(),
            })
            .to_vec(),
        ..request(start.url(path))
    };
    let secrets = |asked: &Asked| {
        ["cookie", "authorization", "x-other", "accept-language"]
            .map(|name| asked.header(name).is_some())
    };
    text(&rig, ask("/away"), 100).unwrap();
    assert_eq!(secrets(&end.asked()[0]), [false, false, false, true]);
    text(&rig, ask("/home"), 100).unwrap();
    let asked = start.asked();
    assert_eq!(asked.last().unwrap().path, "/b");
    assert!(asked.iter().all(|asked| secrets(asked) == [true; 4]));
    text(&rig, ask("/guest"), 100).unwrap();
    let asked = end.asked();
    assert_eq!(
        asked.last().unwrap().header("authorization"),
        Some("Basic Z3Vlc3Q6d29yZA==")
    );
    let trouble = text(&rig, ask("/loop"), 100).unwrap_err();
    assert_eq!(trouble.kind, TroubleKind::Redirect);
}

#[test]
fn every_way_to_fail_has_its_name() {
    let rig = Rig::new();
    let nobody = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = nobody.local_addr().unwrap().port();
    drop(nobody);
    let mute = Server::start(|_, _| Ok(Then::Close));
    let mad = Server::start(|_, out| {
        out.raw("SSH-2.0-Server\r\n\r\n")?;
        Ok(Then::Close)
    });
    for (url, kind) in [
        ("sftp://a.org/b".into(), TroubleKind::Address),
        ("nonsense".into(), TroubleKind::Address),
        ("http://no-such-host.invalid/".into(), TroubleKind::Name),
        (format!("http://127.0.0.1:{port}/"), TroubleKind::Refused),
        (mute.url("/"), TroubleKind::Cut),
        (mad.url("/"), TroubleKind::Cut),
    ] {
        let trouble = look(&rig, url.clone()).unwrap_err();
        assert_eq!(trouble.kind, kind, "{url}: {trouble:?}");
    }
}

/// A certificate for `localhost` and the one of the authority that made it.
pub(crate) fn certificates() -> (ServerConfig, String) {
    let mut authority = CertificateParams::new(vec![]).unwrap();
    authority.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let key = KeyPair::generate().unwrap();
    let certificate = authority.self_signed(&key).unwrap();
    let issuer = Issuer::new(authority, key);
    let key = KeyPair::generate().unwrap();
    let leaf = CertificateParams::new(vec!["localhost".into()]).unwrap();
    let leaf = leaf.signed_by(&key, &issuer).unwrap();
    let key = PrivateKeyDer::Pkcs8(key.serialize_der().into());
    #[expect(deprecated, reason = "the one that the host uses as well")]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![leaf.der().clone()], key)
        .unwrap();
    (config, certificate.pem())
}

const AUTHORITY: &str = "BLOODLUST_TEST_URL";

/// Run by [`certificates_are_checked`] in a process of its own, which trusts another authority.
#[test]
fn trusts_the_authority_it_is_told() {
    let Ok(url) = std::env::var(AUTHORITY) else {
        return;
    };
    let mut rig = Rig::new();
    let size = 3_000_000;
    rig.open(1, Some(size));
    let wish = Wish {
        size: Some(size),
        ..Wish::new(url)
    };
    rig.draw(1, 1, wish);
    assert_eq!(rig.end(1), (size, End::Full));
    rig.close(1);
    rig.holds(1, 1, 0, size);
}

#[test]
fn certificates_are_checked() {
    let (config, authority) = certificates();
    let server = Server::with(Some(Arc::new(config)), |asked, out| {
        out.file(asked, 1, 3_000_000)
    });
    let trouble = look(&Rig::new(), server.url("/")).unwrap_err();
    assert_eq!(trouble.kind, TroubleKind::Certificate, "{trouble:?}");
    let careless = Rig::with(Network {
        trust_all: true,
        ..network()
    });
    look(&careless, server.url("/")).unwrap();

    if cfg!(target_os = "linux") {
        let file = careless.folder.join("authority.pem");
        std::fs::write(&file, authority).unwrap();
        let mut other = trusting(&file, "calls::trusts_the_authority_it_is_told");
        let status = other.env(AUTHORITY, server.url("/")).status();
        assert!(status.unwrap().success());
    }
}

/// One of these tests in a process of its own, for which the authorities in this file are all that
/// the system has. Only on Linux can they be chosen from outside.
fn trusting(file: &Path, test: &str) -> Command {
    let mut other = Command::new(std::env::current_exe().unwrap());
    other
        .args(["--exact", test])
        .env("SSL_CERT_FILE", file)
        .env_remove("SSL_CERT_DIR");
    other
}

const BARE: [&str; 3] = [
    "BLOODLUST_TEST_OPEN",
    "BLOODLUST_TEST_SAFE",
    "BLOODLUST_TEST_PEM",
];

/// Run by [`a_system_without_certificates`] in a process of its own, which has none.
#[test]
fn has_no_certificates_at_first() {
    let [Ok(open), Ok(safe), Ok(pem)] = BARE.map(std::env::var) else {
        return;
    };
    let rig = Rig::new();
    look(&rig, open.clone()).unwrap();
    let trouble = look(&rig, safe.clone()).unwrap_err();
    assert_eq!(trouble.kind, TroubleKind::NoTrust, "{trouble:?}");
    // It is no fault of a proxy that has to prove who it is.
    let proxied = Rig::with(Network {
        proxy: Proxy {
            mode: ProxyMode::Manual,
            address: safe.clone(),
            ..Proxy::default()
        },
        ..network()
    });
    let trouble = look(&proxied, open.replace("localhost", "castle.invalid")).unwrap_err();
    assert_eq!(trouble.kind, TroubleKind::NoTrust, "{trouble:?}");
    // Somebody installs them while the program runs.
    std::fs::write(std::env::var("SSL_CERT_FILE").unwrap(), pem).unwrap();
    look(&rig, safe).unwrap();
}

#[test]
fn a_system_without_certificates() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let (config, authority) = certificates();
    let safe = Server::with(Some(Arc::new(config)), |asked, out| out.file(asked, 1, 10));
    let open = Server::good(1, 10);
    let rig = Rig::new();
    let mut other = trusting(
        &rig.folder.join("later.pem"),
        "calls::has_no_certificates_at_first",
    );
    let told = [open.url("/"), safe.url("/"), authority];
    let status = other.envs(BARE.into_iter().zip(told)).status();
    assert!(status.unwrap().success());
}

#[test]
fn a_login_never_goes_from_a_safe_line_to_an_open_one() {
    let open = Arc::new(Server::good(1, 10));
    let target = Arc::clone(&open);
    let (config, _) = certificates();
    let safe = Server::with(Some(Arc::new(config)), move |_, out| {
        out.head(
            "302 Found",
            &format!("Location: {}\nContent-Length: 0", target.url("/")),
        )?;
        Ok(Then::Keep)
    });
    let rig = Rig::with(Network {
        trust_all: true,
        ..network()
    });
    let mut asked = request(safe.url("/"));
    text(&rig, asked.clone(), 100).unwrap();
    asked.user = "carmilla".into();
    let trouble = text(&rig, asked, 100).unwrap_err();
    assert_eq!(trouble.kind, TroubleKind::Redirect);
    assert_eq!(open.asked().len(), 1);
}

/// Carries bytes both ways until both sides are done.
fn tunnel(one: &TcpStream, other: &TcpStream) {
    let (mut read, mut write) = (one.try_clone().unwrap(), other.try_clone().unwrap());
    let there = thread::spawn(move || {
        let _ = io::copy(&mut read, &mut write);
        let _ = write.shutdown(std::net::Shutdown::Write);
    });
    let (mut read, mut write) = (other, one);
    let _ = io::copy(&mut read, &mut write);
    let _ = one.shutdown(std::net::Shutdown::Write);
    there.join().unwrap();
}

/// A proxy that wants a login and knows both ways of the web.
fn web_proxy(asked: &Asked, out: &mut Out<'_>) -> io::Result<Then> {
    if asked.header("proxy-authorization") != Some("Basic Y2FybWlsbGE6c3R5cmlh") {
        out.head("407 Who", "Content-Length: 0")?;
        return Ok(Then::Keep);
    }
    if !asked.line.starts_with("CONNECT ") {
        // It answers itself, so that the test sees that it was asked.
        return out.file(asked, 77, 100);
    }
    let port = asked
        .path
        .rsplit_once(':')
        .unwrap()
        .1
        .parse::<u16>()
        .unwrap();
    out.head("200 Go", "")?;
    tunnel(out.pipe.socket(), &TcpStream::connect(("127.0.0.1", port))?);
    Ok(Then::Close)
}

/// One that speaks SOCKS5, wants a login and is told names. Returns its port and what it was told.
fn socks_proxy() -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let told = Arc::new(Mutex::new(Vec::new()));
    let heard = Arc::clone(&told);
    thread::spawn(move || {
        for stream in listener.incoming() {
            let (stream, heard) = (stream.unwrap(), Arc::clone(&heard));
            thread::spawn(move || socks(&stream, &heard));
        }
    });
    (port, told)
}

fn socks(mut stream: &TcpStream, heard: &Mutex<Vec<String>>) {
    let read = |count: u8| {
        let mut bytes = vec![0; count.into()];
        (&mut &*stream).read_exact(&mut bytes).unwrap();
        bytes
    };
    let word = |length: u8| String::from_utf8(read(length)).unwrap();
    let methods = read(2)[1];
    assert!(read(methods).contains(&2));
    stream.write_all(&[5, 2]).unwrap();
    let login = [word(read(2)[1]), word(read(1)[0])];
    let right = login == ["carmilla", "styria"];
    stream.write_all(&[1, u8::from(!right)]).unwrap();
    if !right {
        return;
    }
    let ask = read(5);
    assert_eq!(ask[..4], [5, 1, 0, 3]);
    heard.lock().unwrap().push(word(ask[4]));
    let port = u16::from_be_bytes([read(1)[0], read(1)[0]]);
    stream.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).unwrap();
    tunnel(stream, &TcpStream::connect(("127.0.0.1", port)).unwrap());
}

fn through(address: String, password: &str, except: &str) -> Rig {
    Rig::with(Network {
        trust_all: true,
        proxy: Proxy {
            mode: ProxyMode::Manual,
            address,
            user: "carmilla".into(),
            password: password.into(),
            except: vec![except.into()],
            ..Proxy::default()
        },
        ..network()
    })
}

#[test]
fn a_proxy_of_the_web_carries_both_kinds() {
    let proxy = Server::start(web_proxy);
    let plain = Server::good(1, 10);
    let (config, _) = certificates();
    let safe = Server::with(Some(Arc::new(config)), |asked, out| out.file(asked, 1, 10));
    let address = format!("http://127.0.0.1:{}", proxy.port());
    let rig = through(address.clone(), "styria", "127.0.0.1");
    // A name that only the proxy knows.
    let answer = look(&rig, "http://castle.invalid/a?b".into()).unwrap();
    assert_eq!(answer.size, Some(100));
    assert_eq!(proxy.asked()[0].path, "http://castle.invalid/a?b");
    assert_eq!(proxy.asked()[0].header("host"), Some("castle.invalid"));
    assert_eq!(look(&rig, safe.url("/")).unwrap().size, Some(10));
    assert_eq!(
        proxy.asked()[1].line,
        format!("CONNECT localhost:{} HTTP/1.1", safe.port())
    );
    assert_eq!(safe.asked()[0].header("proxy-authorization"), None);
    // An exception goes by itself.
    let count = proxy.asked().len();
    look(&rig, plain.url("/").replace("localhost", "127.0.0.1")).unwrap();
    assert_eq!(proxy.asked().len(), count);

    let rig = through(address, "wrong", "x");
    let trouble = look(&rig, safe.url("/")).unwrap_err();
    assert_eq!(trouble.kind, TroubleKind::Proxy, "{trouble:?}");
}

/// The proxy may write down every address that it is asked for.
#[test]
fn a_proxy_reads_no_login_in_an_address() {
    let proxy = Server::start(|asked, out| {
        if asked.path.ends_with("/start") {
            let to = "Location: http://carmilla:styria@castle.invalid/a?b\nContent-Length: 0";
            out.head("302 Found", to)?;
            return Ok(Then::Keep);
        }
        out.file(asked, 1, 10)
    });
    let rig = through(format!("127.0.0.1:{}", proxy.port()), "", "x");
    look(&rig, "http://castle.invalid/start".into()).unwrap();
    let asked = &proxy.asked()[1];
    assert_eq!(asked.path, "http://castle.invalid/a?b");
    assert_eq!(
        asked.header("authorization"),
        Some("Basic Y2FybWlsbGE6c3R5cmlh")
    );
}

#[test]
fn a_proxy_that_speaks_socks_is_told_names() {
    let (port, told) = socks_proxy();
    let server = Server::good(1, 10);
    let address = format!("socks5://127.0.0.1:{port}");
    let rig = through(address.clone(), "styria", "x");
    let url = server.url("/").replace("localhost", "castle.invalid");
    assert_eq!(look(&rig, url).unwrap().size, Some(10));
    assert_eq!(*told.lock().unwrap(), ["castle.invalid"]);
    let trouble = look(&through(address, "wrong", "x"), server.url("/")).unwrap_err();
    assert_eq!(trouble.kind, TroubleKind::Proxy, "{trouble:?}");
}

#[test]
fn a_piece_with_a_cipher_is_written_in_the_clear() {
    use aes::cipher::{BlockEncrypt, KeyInit};
    let aes = aes::Aes128::new(&[7; 16].into());
    let mut clear = content(5, 0, 1_000_001);
    let padding = 16 - clear.len() % 16;
    clear.resize(clear.len() + padding, u8::try_from(padding).unwrap());
    let mut last = [9; 16];
    let closed: Vec<u8> = clear
        .chunks(16)
        .flat_map(|block| {
            for (last, byte) in last.iter_mut().zip(block) {
                *last ^= byte;
            }
            aes.encrypt_block((&mut last).into());
            last
        })
        .collect();
    let closed = Arc::new(closed);
    let served = Arc::clone(&closed);
    let server = Server::start(move |asked, out| {
        let cut = if asked.path == "/cut" {
            40_000
        } else {
            served.len()
        };
        out.head("200 OK", &format!("Content-Length: {cut}"))?;
        out.raw(&served[..cut])?;
        Ok(Then::Keep)
    });
    let mut rig = Rig::new();
    let draw = |rig: &Rig, flow, path: &str| {
        rig.open(flow, None);
        rig.order(VeinOrder::Draw {
            flow,
            lane: flow,
            request: request(server.url(path)),
            from: 0,
            until: None,
            to: 0,
            size: None,
            whole: true,
            cipher: Some(Cipher {
                key: "07".repeat(16),
                iv: "09".repeat(16),
            }),
        });
    };
    draw(&rig, 1, "/a");
    assert_eq!(rig.end(1), (1_000_001, End::Full));
    rig.close(1);
    rig.holds(1, 5, 0, 1_000_001);
    draw(&rig, 2, "/cut");
    let (at, trouble) = rig.trouble(2);
    assert_eq!(trouble.kind, TroubleKind::Cut);
    rig.close(2);
    rig.holds(2, 5, 0, at);
    let begun = |report: &&VeinReport| matches!(report, VeinReport::Began { .. });
    assert_eq!(rig.seen.iter().filter(begun).count(), 2);
}

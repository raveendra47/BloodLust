//! Files over FTP, from a small server that does what it is told.

use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, Ipv6Addr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

use bloodlust_link::protocol::{
    End, HostCall, HostReply, Network, Proxy, ProxyMode, Request, TroubleKind, VeinReport,
};

use crate::content;
use crate::rig::{Rig, Wish, network};

const SEED: u64 = 7;
const SIZE: u64 = 300_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Good,
    /// It knows neither parts nor sizes, and only the old way to open a connection.
    Old,
    /// The same, and it stops in the middle and says so.
    Cut,
    /// It knows parts, but no sizes.
    Unsized,
    /// It sends files only as text.
    Text,
    /// It greets with empty lines, and never comes to an end.
    Endless,
    /// Its files are from the last second that a calendar can have, and one more.
    Late,
    /// Another computer of the same name has the same port open.
    Trapped,
}

struct Server {
    port: u16,
    heard: Arc<Mutex<Vec<String>>>,
}

impl Server {
    /// Has `pub/a file.bin`, for everybody or for `me` with the password `word`.
    fn start(kind: Kind) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let heard = Arc::new(Mutex::new(Vec::new()));
        let all = Arc::clone(&heard);
        thread::spawn(move || {
            for wire in listener.incoming().map_while(Result::ok) {
                let heard = Arc::clone(&all);
                thread::spawn(move || talk(kind, wire, &heard));
            }
        });
        Self { port, heard }
    }

    fn url(&self, path: &str) -> String {
        format!("ftp://127.0.0.1:{}/{path}", self.port)
    }

    fn heard(&self, command: &str) -> bool {
        let heard = self.heard.lock().unwrap();
        heard.iter().any(|own| own == command)
    }
}

fn talk(kind: Kind, wire: TcpStream, heard: &Mutex<Vec<String>>) -> Option<()> {
    let mut out = wire.try_clone().ok()?;
    let mut say = move |words: &str| out.write_all(format!("{words}\r\n").as_bytes()).ok();
    if kind == Kind::Endless {
        say("220-Welcome")?;
        while say("").is_some() {}
        return None;
    }
    say("220-Welcome\r\n 220 is no end\r\n220 Ready")?;
    let (mut user, mut data, mut from) = (String::new(), None, 0);
    for line in BufReader::new(wire).lines().map_while(Result::ok) {
        heard.lock().unwrap().push(line.clone());
        let (command, rest) = line.split_once(' ').unwrap_or((&line, ""));
        let is_there = rest == "pub/a file.bin";
        match command {
            "USER" => {
                rest.clone_into(&mut user);
                say("331 And the password?")?;
            }
            "PASS" if user == "me" && rest != "word" => say("530 No")?,
            "PASS" => say("230 Come in")?,
            "TYPE" if kind == Kind::Text => say("504 Only text")?,
            "TYPE" => say("200 Good")?,
            "SIZE" if kind == Kind::Unsized => say("502 What?")?,
            "SIZE" | "MDTM" | "REST" | "EPSV" if matches!(kind, Kind::Old | Kind::Cut) => {
                say("502 What?")?;
            }
            "SIZE" if is_there => say(&format!("213 {SIZE}"))?,
            "MDTM" if kind == Kind::Late => say("213 99991231235960")?,
            "MDTM" if is_there => say("213 20240229120000")?,
            "EPSV" | "PASV" => {
                let own = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
                let port = own.local_addr().ok()?.port();
                data = Some(own);
                if kind == Kind::Trapped {
                    set_trap(port);
                }
                if command == "EPSV" {
                    say(&format!("229 Entering Extended Passive Mode (|||{port}|)"))?;
                } else {
                    // The address of its own network, which nobody outside can reach.
                    let [high, low] = port.to_be_bytes();
                    say(&format!("227 Passive (10,9,8,7,{high},{low})"))?;
                }
            }
            "REST" => {
                from = rest.parse().ok()?;
                say("350 From there")?;
            }
            "RETR" if is_there => {
                say("150 Here it comes")?;
                let (mut pipe, _) = data.take()?.accept().ok()?;
                let (until, bye) = match kind {
                    Kind::Cut => (SIZE / 2, "426 The disk is gone"),
                    _ => (SIZE, "226 Done"),
                };
                // Whoever wants only a part hangs up.
                let _ = pipe.write_all(&content(SEED, from, until));
                drop(pipe);
                say(bye)?;
            }
            _ => say("550 There is no such thing")?,
        }
    }
    Some(())
}

/// Where a computer has only one address for its own name, nobody walks into it.
fn set_trap(port: u16) {
    if let Ok(trap) = TcpListener::bind((Ipv6Addr::LOCALHOST, port)) {
        thread::spawn(move || {
            for mut wire in trap.incoming().map_while(Result::ok) {
                let _ = wire.write_all(&b"bad".repeat(200_000));
            }
        });
    }
}

fn look(rig: &Rig, url: String) -> HostReply {
    rig.call(HostCall::Look {
        request: Request {
            url,
            ..Request::default()
        },
    })
}

#[test]
fn a_look_at_a_file_says_what_http_would_say() {
    let (server, rig) = (Server::start(Kind::Good), Rig::new());
    let HostReply::Answer(answer) = look(&rig, server.url("pub/a%20file.bin")) else {
        panic!("no answer");
    };
    assert_eq!((answer.size, answer.ranges), (Some(SIZE), true));
    assert_eq!(answer.modified, "Thu, 29 Feb 2024 12:00:00 GMT");
    assert!(server.heard("USER anonymous"));

    let refused = |url: String| match look(&rig, url) {
        HostReply::Failed(trouble) => trouble.answer.map(|answer| answer.status),
        other => panic!("{other:?}"),
    };
    assert_eq!(refused(server.url("pub/nothing")), Some(404));
    let wrong = format!("ftp://me:guess@127.0.0.1:{}/pub/a%20file.bin", server.port);
    assert_eq!(refused(wrong), Some(401));
    let HostReply::Answer(answer) =
        look(&rig, Server::start(Kind::Unsized).url("pub/a%20file.bin"))
    else {
        panic!("no answer");
    };
    assert_eq!((answer.size, answer.ranges), (None, false));
    assert_eq!(
        refused(Server::start(Kind::Text).url("pub/a%20file.bin")),
        None
    );
    let HostReply::Failed(trouble) = look(&rig, Server::start(Kind::Endless).url("a")) else {
        panic!("it came to an end");
    };
    assert_eq!(trouble.kind, TroubleKind::Large);
    // A line break in a path is no command.
    assert_eq!(refused(server.url("a%0D%0ADELE%20b")), None);
    assert!(!server.heard("DELE b"));
}

#[test]
fn a_file_comes_in_parts_or_in_one_go() {
    for kind in [Kind::Good, Kind::Old] {
        let (server, mut rig) = (Server::start(kind), Rig::new());
        let url = server.url("pub/a%20file.bin");
        rig.open(1, None);
        if kind == Kind::Good {
            for (lane, from, until) in [(1, 0, 100_000), (2, 100_000, SIZE)] {
                let wish = Wish {
                    from,
                    until: Some(until),
                    ..Wish::new(url.clone())
                };
                rig.draw(1, lane, wish);
            }
            // Either may be the first.
            for _ in 0..2 {
                let end = rig.wait(|report| match report {
                    VeinReport::Ended { end, .. } => Some(end.clone()),
                    _ => None,
                });
                assert_eq!(end, End::Full);
            }
        } else {
            let wish = Wish {
                whole: true,
                ..Wish::new(url)
            };
            rig.draw(1, 1, wish);
            assert_eq!(rig.end(1).1, End::Full);
        }
        let path = rig.path(1);
        drop(rig.host.take());
        assert!(fs::read(path).unwrap() == content(SEED, 0, SIZE));
    }
}

#[test]
fn a_file_of_unknown_size_is_whole_only_when_the_server_says_so() {
    let (server, mut rig) = (Server::start(Kind::Cut), Rig::new());
    rig.open(1, None);
    let wish = Wish {
        whole: true,
        ..Wish::new(server.url("pub/a%20file.bin"))
    };
    rig.draw(1, 1, wish);
    let (at, trouble) = rig.trouble(1);
    assert_eq!((at, trouble.kind), (SIZE / 2, TroubleKind::Cut));
}

/// The program would end with it.
#[test]
fn a_date_that_nobody_can_write_is_none() {
    let (server, rig) = (Server::start(Kind::Late), Rig::new());
    let HostReply::Answer(answer) = look(&rig, server.url("pub/a%20file.bin")) else {
        panic!("no answer");
    };
    assert_eq!((answer.size, &*answer.modified), (Some(SIZE), ""));
}

/// A name may lead to several computers, and the bytes wait at the one that has named the port.
#[test]
fn the_bytes_come_from_the_computer_that_was_asked() {
    let server = Server::start(Kind::Trapped);
    let rig = Rig::new();
    let url = format!("ftp://localhost:{}/pub/a%20file.bin", server.port);
    let (tell, told) = std::sync::mpsc::channel();
    let request = Request {
        url,
        ..Request::default()
    };
    rig.host.as_ref().unwrap().call(
        HostCall::Bytes {
            request,
            limit: SIZE,
        },
        move |reply| tell.send(reply).unwrap(),
    );
    let HostReply::Bytes { hex, .. } = told.recv().unwrap() else {
        panic!("no bytes");
    };
    assert!(!hex.starts_with("626164"), "they are from another one");
}

/// A proxy whose answer comes together with the first words of the server behind it.
fn proxy() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for (count, wire) in listener.incoming().map_while(Result::ok).enumerate() {
            thread::spawn(move || lead_on(wire, count == 0));
        }
    });
    port
}

fn lead_on(mut near: TcpStream, speaks_first: bool) -> io::Result<()> {
    let mut asked = Vec::new();
    while !asked.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        near.read_exact(&mut byte)?;
        asked.extend(byte);
    }
    let asked = String::from_utf8_lossy(&asked).into_owned();
    let mut far = TcpStream::connect(asked.split(' ').nth(1).unwrap_or_default())?;
    let mut answer = b"HTTP/1.1 200 OK\r\n\r\n".to_vec();
    if speaks_first {
        let mut words = [0; 1024];
        let count = far.read(&mut words)?;
        answer.extend(&words[..count]);
    }
    near.write_all(&answer)?;
    let (mut from, mut to) = (near.try_clone()?, far.try_clone()?);
    thread::spawn(move || io::copy(&mut from, &mut to));
    io::copy(&mut far, &mut near)?;
    near.shutdown(std::net::Shutdown::Both)
}

#[test]
fn the_first_words_of_a_server_come_through_a_proxy() {
    let server = Server::start(Kind::Good);
    let rig = Rig::with(Network {
        proxy: Proxy {
            mode: ProxyMode::Manual,
            address: format!("http://127.0.0.1:{}", proxy()),
            ..Proxy::default()
        },
        ..network()
    });
    let HostReply::Answer(answer) = look(&rig, server.url("pub/a%20file.bin")) else {
        panic!("no answer");
    };
    assert_eq!(answer.size, Some(SIZE));
}

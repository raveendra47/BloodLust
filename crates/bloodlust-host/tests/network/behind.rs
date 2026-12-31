//! What is behind a link: the files in a zip, and those that pages lead to.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use std::{io, mem};

use bloodlust_host::Inside;
use bloodlust_link::protocol::{Header, Network, Request};

use crate::calls::certificates;
use crate::rig::{Rig, network};
use crate::server::{Out, Server, Then};

const SOON: Duration = Duration::from_secs(20);

fn request(url: String) -> Request {
    Request {
        url,
        ..Request::default()
    }
}

/// So many bytes of files, and the list of one of them at the end.
fn zip(before: usize) -> Vec<u8> {
    let name = b"the castle/of otranto.txt";
    let mut list = b"PK\x01\x02".to_vec();
    list.resize(46, 0);
    list[24..28].copy_from_slice(&1234_u32.to_le_bytes());
    list[28] = u8::try_from(name.len()).unwrap();
    list.extend(name);
    let mut all = vec![7; before];
    all.extend(&list);
    all.extend(b"PK\x05\x06\0\0\0\0\x01\0\x01\0");
    all.extend(u32::try_from(list.len()).unwrap().to_le_bytes());
    all.extend(u32::try_from(before).unwrap().to_le_bytes());
    all.extend([0, 0]);
    all
}

fn inside(url: String) -> Option<Vec<Inside>> {
    let rig = Rig::new();
    let (tell, told) = channel();
    let host = rig.host.as_ref().unwrap();
    host.look_inside(request(url), move |found| tell.send(found).unwrap());
    told.recv_timeout(SOON).unwrap()
}

#[test]
fn a_zip_is_looked_into_without_loading_it() {
    let all = zip(3_000_000);
    let server = Server::start(move |asked, out| {
        let length = all.len() as u64;
        if asked.path == "/whole.zip" {
            out.head("200 OK", &format!("Content-Length: {length}"))?;
            out.raw(&all)?;
            return Ok(Then::Close);
        }
        let (from, until) = asked.range().unwrap_or((0, None));
        let until = until.unwrap_or(length).min(length);
        let head = format!(
            "Content-Length: {}\nContent-Range: bytes {from}-{}/{length}",
            until - from,
            until - 1
        );
        out.head("206 Partial Content", &head)?;
        let range = usize::try_from(from).unwrap()..usize::try_from(until).unwrap();
        out.raw(&all[range])?;
        Ok(Then::Keep)
    });
    let wanted = Inside {
        name: "the castle/of otranto.txt".to_owned(),
        size: 1234,
    };
    assert_eq!(inside(server.url("/a.zip")), Some(vec![wanted]));
    let asked = server.asked();
    let least = asked.iter().filter_map(|own| own.range()?.1).count();
    assert_eq!(least, asked.len(), "never more than a part");
    // One that only gives all of it is left alone.
    assert_eq!(inside(server.url("/whole.zip")), None);
}

fn page(out: &mut Out<'_>, page: &str) -> io::Result<Then> {
    let head = format!("Content-Type: text/html\nContent-Length: {}", page.len());
    out.head("200 OK", &head)?;
    out.raw(page)?;
    Ok(Then::Keep)
}

/// The files with the pages that they are on.
fn files(request: Request, deep: bool) -> Option<Vec<(String, String)>> {
    let rig = Rig::with(Network {
        trust_all: true,
        ..network()
    });
    let (tell, told) = channel();
    let host = rig.host.as_ref().unwrap();
    let is_file = |link: &str| link.contains(".zip");
    host.find_files(
        request,
        deep,
        is_file,
        || true,
        move |found| {
            tell.send(found).unwrap();
        },
    );
    let found = told.recv_timeout(SOON).unwrap()?;
    Some(found.into_iter().map(|own| (own.url, own.page)).collect())
}

#[test]
fn the_files_of_a_page_are_found_and_those_of_the_pages_behind_it() {
    let server = Server::start(|asked, out| match &*asked.path {
        "/" => page(out, "<a href=one.zip> <a href=/more> <a href=gone>"),
        "/more" => page(out, "<a href=two.zip> <a href=one.zip> <a href=/far>"),
        "/far" => page(out, "<a href=three.zip>"),
        _ => {
            out.head("404 Not Found", "Content-Length: 0")?;
            Ok(Then::Keep)
        }
    });
    let find = |path, deep| files(request(server.url(path)), deep);
    let urls = |all: &[(&str, &str)]| {
        let own = |(file, page): &(&str, &str)| (server.url(file), server.url(page));
        Some(all.iter().map(own).collect())
    };
    assert_eq!(find("/", false), urls(&[("/one.zip", "/")]));
    let both = [("/one.zip", "/"), ("/two.zip", "/more")];
    assert_eq!(find("/", true), urls(&both));
    assert_eq!(find("/far", false), urls(&[("/three.zip", "/far")]));
    assert_eq!(find("/gone", false), None);
}

/// The person is known to the site, and has not asked for that.
#[test]
fn no_page_leads_the_search_to_a_logout() {
    let server = Server::start(|asked, out| match &*asked.path {
        "/" => page(out, "<a href=/next>"),
        "/next" => {
            out.head("302 Found", "Location: /log%6fut\nContent-Length: 0")?;
            Ok(Then::Keep)
        }
        _ => page(out, "<a href=one.zip>"),
    });
    let found = files(request(server.url("/")), true);
    assert_eq!(found, Some(Vec::new()));
    assert_eq!(server.asked().len(), 2);
}

/// A page that leads to twenty others.
fn hub() -> String {
    let links: Vec<_> = (0..20).map(|at| format!("<a href=/{at}>")).collect();
    links.join(" ")
}

#[test]
fn nobody_goes_on_when_the_dialog_is_closed() {
    let is_open = Arc::new(AtomicBool::new(true));
    let own = Arc::clone(&is_open);
    let server = Server::start(move |asked, out| {
        // The third question comes while somebody closes it.
        if asked.count == 2 {
            own.store(false, Ordering::SeqCst);
        }
        page(out, &hub())
    });
    let rig = Rig::new();
    let (tell, told) = channel();
    rig.host.as_ref().unwrap().find_files(
        request(server.url("/")),
        true,
        |_| false,
        move || is_open.load(Ordering::SeqCst),
        move |found| tell.send(found).unwrap(),
    );
    assert_eq!(told.recv_timeout(SOON).unwrap(), Some(Vec::new()));
    assert_eq!(server.asked().len(), 3);
}

#[test]
fn slow_pages_do_not_add_up() {
    let server = Server::start(|asked, out| match &*asked.path {
        "/" => page(out, &format!("<a href=one.zip> {}", hub())),
        _ => out.stall(),
    });
    let rig = Rig::with(Network {
        patience: 1,
        ..network()
    });
    let (tell, told) = channel();
    let is_file = |link: &str| link.contains(".zip");
    let ask = request(server.url("/"));
    let host = rig.host.as_ref().unwrap();
    host.find_files(
        ask,
        true,
        is_file,
        || true,
        move |found| {
            tell.send(found).unwrap();
        },
    );
    // What was found until then is told all the same.
    let found = told.recv_timeout(Duration::from_secs(12)).unwrap();
    assert_eq!(found.unwrap().len(), 1);
}

#[test]
fn pages_are_only_read_at_the_site_that_the_first_one_leads_to() {
    for safe in [false, true] {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let notes = Arc::clone(&heard);
        let config = safe.then(|| Arc::new(certificates().0));
        let other = Server::with(config, move |asked, out| {
            let told = ["Cookie", "Authorization"].map(|name| asked.header(name).is_some());
            notes.lock().unwrap().push((asked.path.clone(), told));
            match &*asked.path {
                "/" => page(out, "<a href=/more>"),
                _ => page(out, "<a href=two.zip>"),
            }
        });
        // The same server under another name is another host.
        let away = other.url("").replace("localhost", "127.0.0.1");
        let (near, far) = (other.url("/"), format!("{away}/"));
        let server = Server::start(move |asked, out| {
            let to = match &*asked.path {
                "/near" => &near,
                "/far" | "/away" => &far,
                _ => return page(out, "<a href=/away> <a href=one.zip>"),
            };
            let head = format!("Location: {to}\nContent-Length: 0");
            out.head("302 Found", &head)?;
            Ok(Then::Keep)
        });
        let find = |path| {
            let mut request = request(server.url(path));
            request.user = "me".to_owned();
            request.password = "word".to_owned();
            request.headers.push(Header {
                name: "Cookie".to_owned(),
                value: "a=1".to_owned(),
            });
            let found = files(request, true).unwrap();
            (found, mem::take(&mut *heard.lock().unwrap()))
        };
        let both = |told| vec![("/".to_owned(), told), ("/more".to_owned(), told)];
        // Another port of its own host still gets what was given for it, also when it is HTTPS.
        let two = (other.url("/two.zip"), other.url("/more"));
        assert_eq!(find("/near"), (vec![two], both([true; 2])));
        let two = (format!("{away}/two.zip"), format!("{away}/more"));
        assert_eq!(find("/far"), (vec![two], both([false; 2])));
        // A page behind it leads elsewhere, and nobody goes there.
        let one = (server.url("/one.zip"), server.url("/"));
        assert_eq!(find("/"), (vec![one], Vec::new()));
    }
}

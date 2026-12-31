//! The command line: what a person or another program asks for when BloodLust is started.

use std::ffi::OsString;

use bloodlust_link::protocol::{Link, Offer, Start, Via};

pub(crate) const HELP: &str = "\
BloodLust, a download manager.

  bloodlust [links] [options]   open the window, and add what is there

  --folder <folder>   where the files go
  --name <name>       what the file is called, for one link
  --queue <queue>     the queue that they join, by name
  --later             add them, and do not start them
  --quiet             add them without a question

  --list              write what is in the list
  --list --json       the same for programs
  --pause-all         pause everything that runs
  --resume-all        go on with everything
  --background        start in the tray
  --self-test         try out whether everything works here
  --version           which version this is
  --help              this text

A link may have a pattern: https://example.org/part[01-20].zip
With --name a link is taken as it stands.";

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Command {
    /// Open the window, or leave it in the tray.
    Start {
        background: bool,
    },
    Add(Add),
    List {
        json: bool,
    },
    PauseAll,
    ResumeAll,
    SelfTest {
        window: bool,
    },
    Version,
    Help,
}

/// Links, and the queue as a person calls it. Only the running program knows its number.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Add {
    pub(crate) offer: Offer,
    pub(crate) queue: Option<String>,
}

/// Those that have no value. Every other option needs one.
const BARE: [&str; 10] = [
    "--later",
    "--quiet",
    "--background",
    "--json",
    "--list",
    "--pause-all",
    "--resume-all",
    "--self-test",
    "--version",
    "--help",
];

/// Reads the arguments. The error is for the person who wrote them.
pub(crate) fn read(args: impl IntoIterator<Item = impl Into<OsString>>) -> Result<Command, String> {
    let args = args.into_iter().map(|arg| arg.into().into_string());
    let args: Result<Vec<String>, OsString> = args.collect();
    let args = args.map_err(|arg| format!("{} is not valid text.", arg.to_string_lossy()))?;
    Line::of(args)?.command()
}

/// All that stands on the line, before anybody asks whether it makes sense together.
#[derive(Default)]
struct Line {
    links: Vec<String>,
    /// Links that a page on the web has called.
    called: Vec<String>,
    folder: Option<String>,
    name: Option<String>,
    queue: Option<String>,
    later: bool,
    quiet: bool,
    background: bool,
    json: bool,
    /// What is wanted in place of a window, and the word for it.
    asked: Vec<(String, Command)>,
    /// The options that say something about links.
    of_links: Vec<String>,
}

impl Line {
    fn of(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut args = args.into_iter().peekable();
        let mut line = Self::default();
        while let Some(arg) = args.next() {
            let (flag, joined) = match arg.split_once('=') {
                Some((flag, value)) if flag.starts_with("--") => (flag, Some(value.to_owned())),
                _ => (&*arg, None),
            };
            if joined.is_some() && BARE.contains(&flag) {
                return Err(format!("{flag} has no value."));
            }
            let mut value = || {
                // The next option is not the value of this one.
                let next = || args.next_if(|next| !next.starts_with("--"));
                let value = joined.clone().or_else(next);
                value.ok_or_else(|| format!("{flag} needs a value."))
            };
            let mut ask = |command| line.asked.push((flag.to_owned(), command));
            match flag {
                "--folder" => line.folder = Some(value()?),
                "--name" => line.name = Some(value()?),
                "--queue" => line.queue = Some(value()?),
                "--later" => line.later = true,
                "--quiet" => line.quiet = true,
                "--background" => line.background = true,
                "--json" => line.json = true,
                "--list" => ask(Command::List { json: false }),
                "--pause-all" => ask(Command::PauseAll),
                "--resume-all" => ask(Command::ResumeAll),
                "--self-test" => {
                    let window = match args.next_if(|next| !next.starts_with('-')).as_deref() {
                        None => false,
                        Some("window") => true,
                        Some(other) => return Err(format!("There is no test called {other}.")),
                    };
                    ask(Command::SelfTest { window });
                }
                "--version" | "-V" => ask(Command::Version),
                "--help" | "-h" => ask(Command::Help),
                _ if flag.starts_with('-') => return Err(format!("There is no option {flag}.")),
                _ if is_call(&arg) => line.called.push(arg.clone()),
                _ => line.links.push(arg.clone()),
            }
            if ["--folder", "--name", "--queue", "--later", "--quiet"].contains(&flag) {
                line.of_links.push(flag.to_owned());
            }
        }
        Ok(line)
    }

    fn command(mut self) -> Result<Command, String> {
        // Whoever does not know what to write asks for help behind it.
        let tells =
            |(_, command): &(String, Command)| matches!(command, Command::Help | Command::Version);
        if let Some(at) = self.asked.iter().position(tells) {
            return Ok(self.asked.swap_remove(at).1);
        }
        let background = self.background.then(|| "--background".to_owned());
        if let Some((flag, asked)) = self.asked.first().cloned() {
            let others = self.asked.into_iter().skip(1).map(|(flag, _)| flag);
            let others = others.chain(self.of_links).chain(background);
            if let Some(other) = others.chain(self.links).chain(self.called).next() {
                return Err(format!("{flag} and {other} do not go together."));
            }
            return match asked {
                Command::List { .. } => Ok(Command::List { json: self.json }),
                _ if self.json => Err("--json is for --list only.".to_owned()),
                asked => Ok(asked),
            };
        }
        // Any page on the web can call. Nothing it wants is done without a question, whatever else
        // is on the line.
        if !self.called.is_empty() {
            let links = self.called.iter().flat_map(|call| links_of_call(call));
            return Ok(Command::Add(Add {
                offer: offer_of_page(links.collect()),
                queue: None,
            }));
        }
        if self.json {
            return Err("--json is for --list only.".to_owned());
        }
        if self.links.is_empty() {
            return match self.of_links.first() {
                Some(flag) => Err(format!("{flag} is about links, and there are none.")),
                None => Ok(Command::Start {
                    background: self.background,
                }),
            };
        }
        if self.background {
            return Err("--background is for a start without links.".to_owned());
        }
        self.add()
    }

    fn add(self) -> Result<Command, String> {
        let mut offer = Offer {
            via: Via::Command,
            quiet: self.quiet,
            start: if self.later { Start::Later } else { Start::Now },
            folder: self.folder.map(absolute),
            ..Offer::default()
        };
        match (self.name, &*self.links) {
            (Some(name), [url]) => offer.links.push(Link {
                url: url.clone(),
                name,
                ..Link::default()
            }),
            (Some(_), _) => return Err("--name is for one link only.".to_owned()),
            (None, _) => offer.text = self.links.join("\n"),
        }
        let queue = self.queue;
        Ok(Command::Add(Add { offer, queue }))
    }
}

/// Whether a person means the queue `own` with what they wrote.
pub(crate) fn is_name(own: &str, written: &str) -> bool {
    own.trim().to_lowercase() == written.trim().to_lowercase()
}

pub(crate) fn no_queue(written: &str) -> String {
    format!("There is no queue called {}.", written.trim())
}

/// The program that does it may have been started in another folder.
fn absolute(folder: String) -> String {
    std::path::absolute(&folder)
        .ok()
        .and_then(|path| path.into_os_string().into_string().ok())
        .unwrap_or(folder)
}

const SCHEME: &str = "bloodlust:";

pub(crate) fn is_call(address: &str) -> bool {
    starts(address, SCHEME)
}

/// What a page wants to add. It always leads to a question.
pub(crate) fn offer_of_page(links: Vec<Link>) -> Offer {
    Offer {
        via: Via::Browser,
        links,
        ..Offer::default()
    }
}

/// The links in `bloodlust:add?url=..&url=..`. Anything else that is called this way has none.
pub(crate) fn links_of_call(call: &str) -> Vec<Link> {
    let rest = call.get(SCHEME.len()..).unwrap_or_default();
    let Some((place, query)) = rest.split_once('?') else {
        return Vec::new();
    };
    if place.trim_matches('/') != "add" {
        return Vec::new();
    }
    query
        .split('&')
        .filter_map(|part| part.strip_prefix("url="))
        .filter_map(decoded)
        .filter(|url| is_link(url))
        .map(|url| Link {
            url,
            ..Link::default()
        })
        .collect()
}

pub(crate) fn is_web(address: &str) -> bool {
    starts(address, "https://") || starts(address, "http://")
}

/// Whether it can be downloaded from.
pub(crate) fn is_link(address: &str) -> bool {
    is_web(address) || starts(address, "ftp://")
}

fn starts(address: &str, with: &str) -> bool {
    address
        .get(..with.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(with))
}

/// Percent signs with two hex digits become the byte they stand for.
fn decoded(text: &str) -> Option<String> {
    let mut bytes = text.bytes();
    let mut out = Vec::with_capacity(text.len());
    while let Some(byte) = bytes.next() {
        if byte != b'%' {
            out.push(byte);
            continue;
        }
        let mut digit = || char::from(bytes.next()?).to_digit(16);
        let (high, low) = (digit()?, digit()?);
        out.push(u8::try_from(high * 16 + low).ok()?);
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn of(line: &str) -> Result<Command, String> {
        read(line.split_whitespace().map(str::to_owned))
    }

    /// The name of a folder from an old computer, for one.
    #[cfg(unix)]
    #[test]
    fn what_is_no_text_is_told_to_whoever_wrote_it() {
        use std::os::unix::ffi::OsStringExt as _;
        let folder = OsString::from_vec(b"/disc/caf\xe9".to_vec());
        let line = ["--folder".into(), folder, "https://a.example.org/1".into()];
        assert_eq!(
            read(line),
            Err("/disc/caf\u{fffd} is not valid text.".to_owned())
        );
    }

    fn added(line: &str) -> Add {
        match of(line) {
            Ok(Command::Add(add)) => add,
            other => panic!("{line}: {other:?}"),
        }
    }

    #[test]
    fn every_option_in_the_help_is_known() {
        let words = HELP.split_whitespace();
        for word in words.filter(|word| word.starts_with("--")) {
            let read = of(&format!("{word} window"));
            let unknown = format!("There is no option {word}.");
            assert_ne!(read, Err(unknown));
        }
        let test = |window| Ok(Command::SelfTest { window });
        assert_eq!(of("--self-test"), test(false));
        assert_eq!(of("--self-test window"), test(true));
    }

    #[test]
    fn links_come_with_what_is_said_about_them() {
        let two = "https://a.example.org/x https://b.example.org/y";
        let add = added(&format!("{two} --later --quiet --queue Night"));
        assert_eq!(add.offer.text, two.replace(' ', "\n"));
        assert_eq!((add.offer.quiet, add.offer.start), (true, Start::Later));
        assert_eq!(add.queue.as_deref(), Some("Night"));

        let add = added("--name=My=File.zip https://a.example.org/x");
        assert_eq!(add.offer.links[0].name, "My=File.zip");
        assert_eq!(add.offer.text, "");

        let add = added("https://a.example.org/x --folder here");
        let folder = add.offer.folder.unwrap();
        assert!(Path::new(&folder).is_absolute() && folder.ends_with("here"));
    }

    #[test]
    fn a_queue_is_found_as_people_write_it() {
        for written in ["Nächte", "nächte", "NÄCHTE", " Nächte "] {
            assert!(is_name("Nächte", written), "{written}");
        }
        assert!(!is_name("Night", "Nihgt") && !is_name("Night", ""));
    }

    #[test]
    fn what_makes_no_sense_is_said() {
        for (line, told) in [
            ("--colour", "There is no option --colour."),
            ("--colour=red", "There is no option --colour."),
            ("--folder", "--folder needs a value."),
            (
                "--folder --later https://a.example/1",
                "--folder needs a value.",
            ),
            ("--self-test x", "There is no test called x."),
            (
                "--name x https://a.example/1 https://a.example/2",
                "--name is for one link only.",
            ),
            ("--list=x", "--list has no value."),
            ("--json", "--json is for --list only."),
            ("--json https://a.example/1", "--json is for --list only."),
            ("--pause-all --json", "--json is for --list only."),
            (
                "--queue Night",
                "--queue is about links, and there are none.",
            ),
            (
                "--background --quiet",
                "--quiet is about links, and there are none.",
            ),
            (
                "--background https://a.example/1",
                "--background is for a start without links.",
            ),
            (
                "--list --pause-all",
                "--list and --pause-all do not go together.",
            ),
            (
                "--list --queue Night",
                "--list and --queue do not go together.",
            ),
            (
                "--resume-all https://a.example/1",
                "--resume-all and https://a.example/1 do not go together.",
            ),
        ] {
            assert_eq!(of(line), Err(told.to_owned()), "{line}");
        }
    }

    #[test]
    fn help_is_given_wherever_it_is_asked_for() {
        for line in [
            "--help",
            "-h",
            "--queue Night --help",
            "--list -h",
            "--self-test --help",
        ] {
            assert_eq!(of(line), Ok(Command::Help), "{line}");
        }
    }

    #[test]
    fn without_links_it_only_starts() {
        for (line, background) in [("", false), ("--background", true)] {
            assert_eq!(of(line), Ok(Command::Start { background }));
        }
        assert_eq!(of("--json --list"), Ok(Command::List { json: true }));
    }

    /// A page must not be able to put anything into the list by itself.
    #[test]
    fn a_call_from_a_page_is_never_quiet() {
        let call =
            "bloodlust:add?url=https%3A%2F%2Fa.example.org%2Fx%20y&url=http%3A%2F%2Fb.example.org";
        for line in [
            format!("--quiet --later --folder /etc https://c.example.org {call}"),
            format!("{call} --quiet --queue Night"),
        ] {
            let Add { offer, queue } = added(&line);
            assert!(!offer.quiet && offer.folder.is_none() && offer.text.is_empty());
            assert!(queue.is_none());
            let urls: Vec<&str> = offer.links.iter().map(|link| &*link.url).collect();
            assert_eq!(urls, ["https://a.example.org/x y", "http://b.example.org"]);
        }
    }

    #[test]
    fn only_web_addresses_come_out_of_a_call() {
        for call in [
            "bloodlust:",
            "bloodlust:add",
            "bloodlust:remove?url=https%3A%2F%2Fa.example.org",
            "bloodlust:add?url=file%3A%2F%2F%2Fetc%2Fpasswd",
            "bloodlust:add?url=%zz",
            "bloodlust:add?url=%ff%fe",
            "bloodlust:add?link=https%3A%2F%2Fa.example.org",
        ] {
            assert!(is_call(call) && links_of_call(call).is_empty(), "{call}");
        }
        let odd = "BloodLust://add/?url=HTTPS%3A%2F%2Fa.example.org";
        assert_eq!(links_of_call(odd).len(), 1);
        assert!(!is_call("https://example.org") && !is_call("ж"));
    }
}

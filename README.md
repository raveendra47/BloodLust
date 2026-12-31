<p align="center"><img src="assets/icon/256.png" alt="" width="120"></p>

<h1 align="center">BloodLust</h1>

<p align="center">
  A download manager with a taste for speed.<br>
  Native on Linux, Windows and macOS.
</p>

<p align="center">
  <img src="assets/hero.png" alt="BloodLust with several downloads under way, and the parts of one of them in a rose window beside the list." width="920">
</p>

BloodLust splits a download into many connections, goes on where it stopped, and never mixes two
versions of a file. There is no browser inside, no account and no tracking.

## What it does

- **Fast.** Up to 32 connections for one file. One that is done takes half of what the slowest still
  has to do, so none of them waits at the end.
- **Goes on.** After a pause, a lost network or a crash it continues from what is safely on the disk.
  An expired link can be swapped for a fresh one without starting over.
- **Queues** with a schedule for each night of the week, a limit of their own, and something to do when
  they are done: quit, sleep or shut down, after a countdown you can stop.
- **Limits** for everything, for a queue, for a server and for one download, and for the data of a day.
- **Many links at once**, from a page of text, the clipboard, or a pattern like `part[01-20].rar`.
- **A look first.** See what is in a zip before you download it, and find all files on a web page.
- **Streams** (HLS) become one file, in the quality you choose.
- **Order.** Categories put files into folders, by type and by site. Checksums prove what you got.
- **From the browser.** An extension for Chromium and Firefox hands downloads over.
- **From the terminal.** `bloodlust <link>`, `--list`, `--pause-all` and [more](docs/command-line.md).
- **Five looks**, from black oxblood to parchment, three kinds of list, a mini window that stays on
  top, and layouts for every size of window. *Plain words* swaps the vampire's names for ordinary ones.

## Install

Get the file for your system from the
[latest release](https://github.com/yappologistic/BloodLust/releases/latest).

| System | File | Needs |
|---|---|---|
| Windows | `x64-setup.exe`, or `x64-portable.zip` | Windows 10 or 11, 64 bit |
| macOS | `aarch64.dmg` | macOS 14.4 or newer, Apple silicon |
| Debian, Ubuntu | `amd64.deb` or `arm64.deb` | Debian 12, Ubuntu 22.04 or newer |
| Fedora, openSUSE | `x86_64.rpm` or `aarch64.rpm` | Fedora 36, openSUSE Leap 15.6 or newer |
| Other Linux | `amd64.AppImage` | glibc 2.35 or newer |
| Linux, portable | `linux-x86_64.tar.gz` or `linux-aarch64.tar.gz` | glibc 2.35 or newer |
| Browser | `browser-extension.zip` | see [Browser](docs/browser.md) |

[Getting started](docs/getting-started.md) has the first steps, and explains the warning that Windows
and macOS show for an app without a paid certificate.

## Privacy

BloodLust talks to the servers of your downloads, and to GitHub once a day to see whether there is a
newer version, which can be turned off. Everything else stays in one folder on your computer.
Passwords go into the keyring of your system.

## How it is built

BloodLust is two programs. The core has all rules and all state, and is written in
[Blood](https://github.com/anomalyco/blood). It has no access to the network, and the compiler holds it
to that. The window, the connections and the rest of the system's side are written in Rust, on
[Rune](https://github.com/anomalyco/rune). [ARCHITECTURE.md](ARCHITECTURE.md) shows how the two work
together, and [Development](docs/development.md) how to build them:

```sh
cargo xtask run      # build both programs and start the app
cargo xtask check    # format, lints, rules and tests
```

## Licence

[GPL-3.0](LICENSE). The work of others in it is listed in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

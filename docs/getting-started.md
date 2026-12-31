# Getting started

## Install

Every file is on the page of the [latest release](https://github.com/yappologistic/BloodLust/releases/latest),
with a list of checksums, `SHA256SUMS.txt`.

**Windows.** Run `x64-setup.exe`. It installs for you alone and needs no administrator. Windows may say
that it does not know the publisher, because BloodLust has no paid certificate: choose *More info* and
then *Run anyway*. The portable ZIP needs no installation, and keeps the list and settings in its own
folder.

**macOS.** Open the DMG and drag BloodLust to Applications. The first start is refused, for the same
reason: open *System Settings*, *Privacy & Security*, go down to the message about BloodLust and choose
*Open Anyway*. If you gave BloodLust passwords, macOS asks once after an update whether the new version may
read them.

**Debian and Ubuntu.** `sudo apt install ./BloodLust_*.deb`

**Fedora.** `sudo dnf install ./BloodLust-*.rpm`. **openSUSE.** `sudo zypper install --allow-unsigned-rpm ./BloodLust-*.rpm`

**Any other Linux.** Make the AppImage executable and start it, or unpack the archive and start
`bloodlust` in it.

BloodLust looks once a day whether there is a newer version, and shows you where to get it. It never
installs anything by itself.

## The first download

Press *Add links*, or `Ctrl N` (`⌘ N` on a Mac), and paste a link, or a whole page of text with links in
it. You can also drop links on the window, paste them with nothing open, or open a file with links in it.
BloodLust asks the server for name and size while you look at the dialog.

A row shows how much has arrived. Choose it to open the details: the rose window has a stone for every
part of the file, lit when the part is there.

To keep links for later or for another computer, choose the downloads and *Save links to a file* in their
menu.

`F1` shows all shortcuts.

## The small window

`Ctrl Shift M` (`⌘ ⇧ M` on a Mac) or *Small window* in the tray menu opens a small window that stays over
all others, and closes it again. It shows how fast everything is and how much of it is there, pauses and
resumes everything, and takes links that you drop on it. Drag it to where it is out of your way: it opens
there the next time. Its cross closes it too.

## Names

| In BloodLust | It is |
|---|---|
| The Hunt | your downloads |
| Crypt | what is finished |
| Covens | queues, each with its own schedule and limits |
| Sanctum | the settings |

*Plain words* in the settings shows the ordinary names instead.

## When something goes wrong

- **A download fails.** The details say why. When a link has run out, get a fresh one from the page and put
  it in with *Edit*: BloodLust goes on where it was, as long as it is the same file.
- **The server allows one connection only.** Then BloodLust uses one. Some of these servers cannot go on in
  the middle of a file either, and after a pause such a download starts over.
- **BloodLust or the computer crashed.** Start it again. At most the last few seconds are fetched twice.

Still stuck? [Open an issue](https://github.com/yappologistic/BloodLust/issues/new/choose).

## Where things are

| System | List and settings |
|---|---|
| Linux | `~/.local/share/BloodLust` |
| Windows | `%APPDATA%\BloodLust` |
| macOS | `~/Library/Application Support/BloodLust` |

## Removing BloodLust

What you have downloaded always stays where it is.

- **Windows.** Remove it in the list of apps in the settings of Windows. It asks whether to delete the
  settings, the list and the saved passwords too.
- **macOS.** Quit it and move it to the Trash.
- **Linux.** If BloodLust starts with the system, turn that off first. Then `sudo apt remove bloodlust`,
  `sudo dnf remove bloodlust` or `sudo zypper remove bloodlust`, or delete the AppImage or the unpacked
  folder.

On macOS and Linux, with the portable one, and with a [folder of your own](command-line.md#folders), the
list and settings stay in their folder, and passwords in the keyring under names that start with
*BloodLust*, until you delete them there. A portable one has a name of its own for each folder it runs from,
so it asks for the passwords again when you move it.

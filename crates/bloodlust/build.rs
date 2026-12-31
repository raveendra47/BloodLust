//! Puts the icon into the program for Windows, which shows it in the taskbar, for shortcuts and in
//! the list of installed apps. The linker takes resources as they are, so no tool is needed.

use std::error::Error;
use std::path::PathBuf;
use std::{env, fs};

const ICON: &str = "../../assets/icon/bloodlust.ico";

/// Numbers that Windows has for kinds of resources.
const KIND_ICON: u16 = 3;
const KIND_ICONS: u16 = 14;
/// The head of an `.ico`, and of the list that Windows keeps instead.
const HEAD: usize = 6;
/// What the head is followed by for each picture. In a program the place in the file, four bytes at
/// the end, is the number of a resource, two bytes.
const ENTRY: usize = 16;
const PLACE: usize = 12;

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed={ICON}");
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS")? != "windows" {
        return Ok(());
    }
    let icon = fs::read(ICON)?;
    let resources = resources(&icon).ok_or("the icon is damaged")?;
    let out = PathBuf::from(env::var("OUT_DIR")?).join("icon.res");
    fs::write(&out, resources)?;
    println!("cargo:rustc-link-arg-bins={}", out.display());
    Ok(())
}

/// Each picture of an `.ico` as a resource, and the list of them.
fn resources(icon: &[u8]) -> Option<Vec<u8>> {
    let (head, rest) = icon.split_at_checked(HEAD)?;
    let count = u16::from_le_bytes(head.get(4..)?.try_into().ok()?);
    let mut list = head.to_vec();
    // An empty one comes first, and says that this is the format with 32 bits.
    let mut all = resource(0, 0, &[]);
    let (entries, _) = rest.as_chunks::<ENTRY>();
    for (entry, number) in entries.iter().zip(1..=count) {
        let (about, place) = entry.split_at_checked(PLACE)?;
        let length = u32::from_le_bytes(about.get(8..)?.try_into().ok()?) as usize;
        let start = u32::from_le_bytes(place.try_into().ok()?) as usize;
        let picture = icon.get(start..start.checked_add(length)?)?;
        all.extend(resource(KIND_ICON, number, picture));
        list.extend(about);
        list.extend(number.to_le_bytes());
    }
    all.extend(resource(KIND_ICONS, 1, &list));
    Some(all)
}

fn resource(kind: u16, number: u16, data: &[u8]) -> Vec<u8> {
    const SIZE: u32 = 32;
    let mut one = Vec::new();
    one.extend(u32::try_from(data.len()).unwrap_or_default().to_le_bytes());
    one.extend(SIZE.to_le_bytes());
    for name in [kind, number] {
        // This says that a number follows, and no text.
        one.extend(u16::MAX.to_le_bytes());
        one.extend(name.to_le_bytes());
    }
    // Versions, language and flags, which nobody asks for.
    one.resize(SIZE as usize, 0);
    one.extend(data);
    one.resize(one.len().next_multiple_of(4), 0);
    one
}

//! Where a file came from, told to the system.

use std::path::Path;

/// Hands a finished file to Windows as browsers do. It marks the file as one from the network, so
/// that Windows and Office are careful with it, and lets the virus scanner of the computer look at
/// it. A scanner that finds something may take the file away. This waits for it, so it is not for
/// the thread that draws.
///
/// Other systems have nothing that is asked like this.
pub fn came_from(file: &Path, url: &str) {
    #[cfg(windows)]
    windows::save(file, url);
    #[cfg(not(windows))]
    let _ = (file, url);
}

#[cfg(windows)]
mod windows {
    use std::ffi::{OsStr, c_void};
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    };
    use windows_sys::core::{GUID, HRESULT};

    /// `AttachmentServices` and `IAttachmentExecute` from `shobjidl_core.h`.
    const SERVICES: GUID = GUID::from_u128(0x4125dd96_e03a_4103_8f70_e0597d803b9c);
    const EXECUTE: GUID = GUID::from_u128(0x73db1241_1e85_4581_8e4f_a81e1d0f8c57);
    /// Under this one Windows would keep what a person has answered for this program.
    const OURS: GUID = GUID::from_u128(0x8f1d3c52_7b0a_4e6b_9a3f_5c2e8d1b7a64);

    type Take<T> = unsafe extern "system" fn(*mut Execute, T) -> HRESULT;
    type Do<T> = unsafe extern "system" fn(*mut Execute) -> T;

    #[repr(C)]
    struct Execute {
        calls: *const Calls,
    }

    /// The calls in the order that Windows has them. Those that nobody makes here only take their
    /// place.
    #[repr(C)]
    struct Calls {
        _query_and_add: [usize; 2],
        release: Do<u32>,
        _title: usize,
        set_client: Take<*const GUID>,
        set_path: Take<*const u16>,
        _name: usize,
        set_source: Take<*const u16>,
        _referrer_policy_prompt: [usize; 3],
        save: Do<HRESULT>,
    }

    #[expect(unsafe_code, reason = "std has no COM")]
    pub(super) fn save(file: &Path, url: &str) {
        let (file, url) = (wide(file.as_os_str()), wide(OsStr::new(url)));
        // SAFETY: COM is started on this thread before it is used and ended after that. The object
        // is only used when Windows gave one, has the calls that its interface promises, and is
        // released once. The texts end with a zero and outlive the calls.
        unsafe {
            if CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) < 0 {
                return;
            }
            let mut found: *mut c_void = null_mut();
            let made = CoCreateInstance(
                &SERVICES,
                null_mut(),
                CLSCTX_INPROC_SERVER,
                &EXECUTE,
                &raw mut found,
            );
            let execute = found.cast::<Execute>();
            if made >= 0 && !execute.is_null() {
                let calls = &*(*execute).calls;
                let ready = (calls.set_client)(execute, &OURS) >= 0
                    && (calls.set_path)(execute, file.as_ptr()) >= 0
                    && (calls.set_source)(execute, url.as_ptr()) >= 0;
                if ready {
                    // An error says that a scanner or a rule was against the file, and then
                    // Windows has done something about it.
                    (calls.save)(execute);
                }
                (calls.release)(execute);
            }
            CoUninitialize();
        }
    }

    /// As Windows reads it, with a zero at the end.
    fn wide(text: &OsStr) -> Vec<u16> {
        text.encode_wide().chain(std::iter::once(0)).collect()
    }
}

#[cfg(all(test, windows))]
mod tests {
    use std::fs;

    use super::came_from;

    #[test]
    fn a_file_says_that_it_came_from_the_network() {
        let name = format!("bloodlust-origin-{}.zip", std::process::id());
        let file = std::env::temp_dir().join(name);
        fs::write(&file, "nothing bad").unwrap();
        came_from(&file, "https://example.org/crypt.zip");
        let mark = fs::read_to_string(format!("{}:Zone.Identifier", file.display()));
        fs::remove_file(&file).unwrap();
        let mark = mark.unwrap();
        assert!(mark.contains("ZoneId=3"), "{mark}");
    }
}

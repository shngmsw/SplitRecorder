#![expect(
    unsafe_code,
    reason = "Windows lists its processes only through these calls"
)]

use recorder_words as words;
use std::ffi::c_void;
use std::path::PathBuf;

use recorder_core::apps::{Process, owner};
use recorder_core::recorder::CaptureError;
use wasapi::{DeviceEnumerator, Direction, SessionState, WasapiError};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

use super::devices;
use crate::App;

/// Closes the handle when it goes away.
struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle was open and nothing else closes it.
        unsafe { CloseHandle(self.0) }.ok();
    }
}

fn open(id: u32) -> Option<Handle> {
    // SAFETY: takes no pointers.
    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id) }
        .ok()
        .map(Handle)
}

pub fn processes() -> Vec<Process> {
    let mut found = Vec::new();
    // SAFETY: `entry` has the size it says and outlives the calls that fill it.
    unsafe {
        let Ok(all) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).map(Handle) else {
            return found;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..PROCESSENTRY32W::default()
        };
        let mut next = Process32FirstW(all.0, &mut entry);
        while next.is_ok() {
            let name = entry.szExeFile.split(|unit| *unit == 0).next();
            found.push(Process {
                id: entry.th32ProcessID,
                parent: entry.th32ParentProcessID,
                exe: String::from_utf16_lossy(name.unwrap_or_default()),
                started: 0,
            });
            next = Process32NextW(all.0, &mut entry);
        }
    }
    for process in &mut found {
        process.started = started(process.id).unwrap_or(0);
    }
    found
}

/// Only programs of the same user can be asked, and only they play sound that we may record.
fn started(id: u32) -> Option<u64> {
    let process = open(id)?;
    let [mut start, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: the four times outlive the call.
    unsafe { GetProcessTimes(process.0, &mut start, &mut end, &mut kernel, &mut user) }.ok()?;
    Some(u64::from(start.dwHighDateTime) << 32 | u64::from(start.dwLowDateTime))
}

fn path(id: u32) -> Option<PathBuf> {
    let process = open(id)?;
    let mut text = [0_u16; 1_024];
    let mut length = text.len() as u32;
    // SAFETY: `length` says how much room `text` has.
    unsafe {
        QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_WIN32,
            PWSTR(text.as_mut_ptr()),
            &mut length,
        )
    }
    .ok()?;
    let text = text.get(..length as usize)?;
    Some(PathBuf::from(String::from_utf16_lossy(text)))
}

/// What the properties of an exe say it is, like `Google Chrome`.
fn description(exe: &std::path::Path) -> Option<String> {
    let exe = HSTRING::from(exe);
    // SAFETY: `info` has the size Windows asked for. `value` points into `info`, and Windows
    // says how long it is.
    unsafe {
        let mut info = vec![0_u8; GetFileVersionInfoSizeW(&exe, None) as usize];
        let start = info.as_mut_ptr().cast::<c_void>();
        GetFileVersionInfoW(&exe, None, u32::try_from(info.len()).ok()?, start).ok()?;
        let find = |name: &str| {
            let (mut value, mut size) = (std::ptr::null_mut(), 0);
            let name = HSTRING::from(name);
            VerQueryValueW(start, PCWSTR(name.as_ptr()), &mut value, &mut size)
                .as_bool()
                .then_some((value, size as usize))
                .filter(|(value, _)| !value.is_null())
        };
        let (languages, bytes) = find(r"\VarFileInfo\Translation")?;
        if bytes < 4 {
            return None;
        }
        let [language, letters] = languages.cast::<[u16; 2]>().read_unaligned();
        let name = format!(r"\StringFileInfo\{language:04x}{letters:04x}\FileDescription");
        let (text, length) = find(&name)?;
        let text = std::slice::from_raw_parts(text.cast::<u16>(), length);
        let text = String::from_utf16_lossy(text);
        let text = text.trim_end_matches('\0').trim();
        (!text.is_empty()).then(|| text.to_owned())
    }
}

/// The apps that have opened a speaker, whether they play right now or not.
pub fn apps() -> Result<Vec<App>, CaptureError> {
    let devices = devices()?;
    let players = players(&devices)
        .map_err(|error| CaptureError(words::because(words::CANNOT_LIST_APPS, error).into()))?;
    let processes = processes();
    let mut apps: Vec<App> = Vec::new();
    for player in players {
        let Some(owner) = owner(&processes, player).filter(|p| p.id != std::process::id()) else {
            continue;
        };
        if owner.id == 0 || apps.iter().any(|app| app.is(&owner.exe)) {
            continue;
        }
        let stem = owner.exe.trim_end_matches(".exe").trim_end_matches(".EXE");
        let name = path(owner.id).and_then(|exe| description(&exe));
        apps.push(App {
            exe: owner.exe.to_lowercase(),
            name: name.unwrap_or_else(|| stem.to_owned()),
        });
    }
    apps.sort_by_key(|app| app.name.to_lowercase());
    Ok(apps)
}

fn players(devices: &DeviceEnumerator) -> Result<Vec<u32>, WasapiError> {
    let mut found = Vec::new();
    let all = devices.get_device_collection(Direction::Render)?;
    for n in 0..all.get_nbr_devices()? {
        // A device that vanishes in between has nothing to add.
        let Ok(sessions) = all
            .get_device_at_index(n)
            .and_then(|device| device.get_iaudiosessionmanager())
            .and_then(|manager| manager.get_audiosessionenumerator())
        else {
            continue;
        };
        for n in 0..sessions.get_count().unwrap_or(0) {
            if let Ok(session) = sessions.get_session(n)
                && !matches!(session.get_state(), Ok(SessionState::Expired))
                && let Ok(id) = session.get_process_id()
            {
                found.push(id);
            }
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_tells_what_runs_and_what_it_is_called() {
        let all = processes();
        let me = all.iter().find(|one| one.id == std::process::id()).unwrap();
        assert!(me.started > 0);
        let exe = std::env::current_exe().unwrap();
        assert_eq!(path(me.id).unwrap().file_name(), exe.file_name());
        assert_eq!(exe.file_name().unwrap().to_str(), Some(me.exe.as_str()));

        let explorer = PathBuf::from(std::env::var_os("WINDIR").unwrap()).join("explorer.exe");
        assert!(description(&explorer).is_some_and(|name| !name.contains('\0')));
        assert_eq!(description(&explorer.with_file_name("missing.exe")), None);
    }
}

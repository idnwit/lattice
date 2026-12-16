//! Conforming `lattice:app@1.2.0` runner fixture exercising the read-only
//! `fs-host` interface.

wit_bindgen::generate!({
    world: "runner",
    path: "../../../../../app-sdk/wasm-runtime/wit/1.2.0",
});

use lattice::app::fs_host;
use lattice::app::types::{DirListing, Entry, EntryKind, FsError};

struct Component;

static mut STATE_MODE: u8 = 0;
static mut DELTA_MODE: u8 = 0;

fn behavior(command: &[u8]) {
    if command.starts_with(b"loop") {
        let mut counter = 0_u64;
        loop {
            counter = counter.wrapping_add(1);
            core::hint::black_box(counter);
        }
    }
    if command.starts_with(b"trap") {
        panic!("guest-triggered trap");
    }
}

fn path(command: &[u8]) -> String {
    String::from_utf8_lossy(command).into_owned()
}

fn error_name(error: FsError) -> String {
    error.name().to_string()
}

fn kind_name(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::File => "file",
        EntryKind::Dir => "dir",
        EntryKind::Symlink => "symlink",
    }
}

fn encode_entry(entry: &Entry) -> String {
    format!(
        "{}|{}|{}|{}|{}",
        entry.name,
        kind_name(entry.kind),
        entry.size,
        entry.mtime,
        entry.etag.as_deref().unwrap_or("")
    )
}

fn encode_listing(listing: &DirListing) -> String {
    let names: Vec<String> = listing
        .entries
        .iter()
        .map(|entry| format!("{}:{}", entry.name, kind_name(entry.kind)))
        .collect();
    format!("{}|{}", names.join(","), listing.truncated)
}

impl Guest for Component {
    fn init(params: Vec<u8>) -> Result<(), String> {
        behavior(&params);
        if params.starts_with(b"fail") {
            return Err("init failed".to_string());
        }
        Ok(())
    }

    fn load(state: Vec<u8>) -> Result<(), String> {
        behavior(&state);
        if state == b"read" {
            fs_host::read_text("x").map(|_| ()).map_err(error_name)?;
        }
        if state == b"dir" {
            fs_host::read_dir("x").map(|_| ()).map_err(error_name)?;
        }
        if state == b"stat" {
            fs_host::stat("x").map(|_| ()).map_err(error_name)?;
        }
        if state == b"state_fs" {
            unsafe { STATE_MODE = 1 };
        }
        if state == b"delta_fs" {
            unsafe { DELTA_MODE = 1 };
        }
        if state.starts_with(b"fail") {
            return Err("load failed".to_string());
        }
        Ok(())
    }

    fn intent(method: String, payload: Vec<u8>) -> Result<(), String> {
        behavior(&payload);
        let path = path(&payload);
        match method.as_str() {
            "read_text" => {
                fs_host::read_text(&path).map(|_| ()).map_err(error_name)?;
            }
            "read_dir" => {
                fs_host::read_dir(&path).map(|_| ()).map_err(error_name)?;
            }
            "stat" => {
                fs_host::stat(&path).map(|_| ()).map_err(error_name)?;
            }
            "state_fs" => unsafe { STATE_MODE = 1 },
            "delta_fs" => unsafe { DELTA_MODE = 1 },
            "fail" => return Err("intent failed".to_string()),
            _ => {}
        }
        Ok(())
    }

    fn state() -> Vec<u8> {
        if unsafe { STATE_MODE } == 1 {
            return match fs_host::read_text("x") {
                Ok(_) => b"ok".to_vec(),
                Err(error) if error_name(error) == "denied" => b"denied".to_vec(),
                Err(_) => b"err".to_vec(),
            };
        }
        vec![0]
    }

    fn state_delta() -> Vec<u8> {
        if unsafe { DELTA_MODE } == 1 {
            return match fs_host::read_dir("x") {
                Ok(_) => b"ok".to_vec(),
                Err(error) if error_name(error) == "denied" => b"denied".to_vec(),
                Err(_) => b"err".to_vec(),
            };
        }
        Vec::new()
    }

    fn process_event(event: ProcEvent) -> Result<(), String> {
        if let ProcEvent::Output(output) = event {
            behavior(&output.bytes);
            if output.bytes == b"read" {
                fs_host::read_text("x").map(|_| ()).map_err(error_name)?;
            }
            if output.bytes.starts_with(b"fail") {
                return Err("process event failed".to_string());
            }
        }
        Ok(())
    }

    fn query(method: String, payload: Vec<u8>) -> Result<Vec<u8>, String> {
        behavior(&payload);
        let path = path(&payload);
        match method.as_str() {
            "read_text" => match fs_host::read_text(&path) {
                Ok(text) => Ok(text.into_bytes()),
                Err(error) => Ok(format!("err:{}", error_name(error)).into_bytes()),
            },
            "read_dir" => match fs_host::read_dir(&path) {
                Ok(listing) => Ok(format!("ok:{}", encode_listing(&listing)).into_bytes()),
                Err(error) => Ok(format!("err:{}", error_name(error)).into_bytes()),
            },
            "stat" => match fs_host::stat(&path) {
                Ok(entry) => Ok(format!("ok:{}", encode_entry(&entry)).into_bytes()),
                Err(error) => Ok(format!("err:{}", error_name(error)).into_bytes()),
            },
            "fail" => Err("query failed".to_string()),
            "big" => Ok(vec![0_u8; 1_048_449]),
            _ => Ok(payload),
        }
    }
}

export!(Component);

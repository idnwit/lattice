#![forbid(unsafe_code)]

use std::sync::atomic::{AtomicU32, Ordering};

use futures::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use lattice_app_guest::fs::{self, OpenMode, RemoveMode};
use lattice_app_guest::net;
use lattice_app_guest::sync_state::Node;
use lattice_app_guest::task::{self, JoinHandle};
use lattice_app_guest::{AsyncRunner, SpawnError};

static COUNTER: AtomicU32 = AtomicU32::new(0);

#[derive(Default)]
struct Component {
    last: Vec<u8>,
    held: Option<fs::File>,
}

impl Component {
    async fn handle_query(&mut self, method: &str, payload: &[u8]) -> Result<Vec<u8>, String> {
        let text = String::from_utf8_lossy(payload).into_owned();
        match method {
            "loop" => {
                let mut n = 0_u64;
                loop {
                    n = n.wrapping_add(1);
                    core::hint::black_box(n);
                }
            }
            "wait_slow" => {
                let _ = fs::read_text("slow").await;
                Ok(b"done".to_vec())
            }
            "open_rw" => {
                let mut file = fs::open(&text, OpenMode::ReadWrite)
                    .await
                    .map_err(|error| fs::error_message(error).to_owned())?;
                file.write_all(b"hello").await.map_err(|e| e.to_string())?;
                file.seek(std::io::SeekFrom::Start(1))
                    .await
                    .map_err(|e| e.to_string())?;
                let mut buf = [0_u8; 4];
                file.read_exact(&mut buf).await.map_err(|e| e.to_string())?;
                Ok(buf.to_vec())
            }
            "read_text" => match fs::read_text(&text).await {
                Ok(value) => Ok(value.into_bytes()),
                Err(error) => Ok(format!("err:{}", fs::error_message(error)).into_bytes()),
            },
            "write_file" => {
                let parts: Vec<&str> = text.splitn(3, '\0').collect();
                let path = parts.first().copied().unwrap_or_default();
                let bytes = parts.get(1).copied().unwrap_or_default().as_bytes();
                let if_match = parts.get(2).copied().filter(|value| !value.is_empty());
                match fs::write_file(path, bytes, if_match).await {
                    Ok(etag) => Ok(format!("ok:{etag}").into_bytes()),
                    Err(error) => Ok(format!("err:{}", fs::error_message(error)).into_bytes()),
                }
            }
            "mkdir" => {
                let parents = text.ends_with("/parents");
                let path = text.strip_suffix("/parents").unwrap_or(&text);
                match fs::mkdir(path, parents).await {
                    Ok(()) => Ok(b"ok".to_vec()),
                    Err(error) => Ok(format!("err:{}", fs::error_message(error)).into_bytes()),
                }
            }
            "rename" => {
                let parts: Vec<&str> = text.split('\0').collect();
                let from = parts.first().copied().unwrap_or_default();
                let to = parts.get(1).copied().unwrap_or_default();
                let overwrite = parts.get(2).is_some_and(|value| *value == "1");
                match fs::rename(from, to, overwrite).await {
                    Ok(()) => Ok(b"ok".to_vec()),
                    Err(error) => Ok(format!("err:{}", fs::error_message(error)).into_bytes()),
                }
            }
            "remove" => {
                let parts: Vec<&str> = text.split('\0').collect();
                let path = parts.first().copied().unwrap_or_default();
                let permanent = parts.get(1).is_some_and(|value| *value == "1");
                let mode = if permanent {
                    RemoveMode::Permanent
                } else {
                    RemoveMode::Trash
                };
                let if_match = parts.get(2).copied().filter(|value| !value.is_empty());
                match fs::remove(path, mode, if_match).await {
                    Ok(()) => Ok(b"ok".to_vec()),
                    Err(error) => Ok(format!("err:{}", fs::error_message(error)).into_bytes()),
                }
            }
            "stat" => match fs::stat(&text).await {
                Ok(entry) => Ok(format!(
                    "ok:{}|{}|{}|{}|{}",
                    entry.name,
                    match entry.kind {
                        lattice_app_guest::fs::EntryKind::File => "file",
                        lattice_app_guest::fs::EntryKind::Dir => "dir",
                        lattice_app_guest::fs::EntryKind::Symlink => "symlink",
                    },
                    entry.size,
                    entry.mtime,
                    entry.etag.as_deref().unwrap_or("")
                )
                .into_bytes()),
                Err(error) => Ok(format!("err:{}", fs::error_message(error)).into_bytes()),
            },
            "read_dir" => match fs::read_dir(&text).await {
                Ok(listing) => Ok(format!("ok:{}|{}", listing.entries.len(), listing.truncated)
                    .into_bytes()),
                Err(error) => Ok(format!("err:{}", fs::error_message(error)).into_bytes()),
            },
            "seek" => {
                use lattice_app_guest::__private::runner_v1_3::lattice::app::fs_async_host as raw;
                let parts: Vec<&str> = text.split('\0').collect();
                let path = parts.first().copied().unwrap_or_default();
                let offset: i64 = parts
                    .get(1)
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(0);
                let whence = match parts.get(2).copied().unwrap_or("start") {
                    "current" => fs::SeekWhence::Current,
                    "end" => fs::SeekWhence::End,
                    _ => fs::SeekWhence::Start,
                };
                let file = match raw::open(path.to_owned(), OpenMode::Read).await {
                    Ok(file) => file,
                    Err(error) => {
                        return Ok(format!("err:{}", fs::error_message(error)).into_bytes());
                    }
                };
                match raw::File::seek(&file, offset, whence).await {
                    Ok(position) => Ok(format!("ok:{position}").into_bytes()),
                    Err(error) => {
                        Ok(format!("err:{}", fs::error_message(error)).into_bytes())
                    }
                }
            }
            "zero_read" => {
                use lattice_app_guest::__private::runner_v1_3::lattice::app::fs_async_host as raw;
                let parts: Vec<&str> = text.split('\0').collect();
                let path = parts.first().copied().unwrap_or_default();
                let mode = if parts.get(1).copied() == Some("write") {
                    OpenMode::Write
                } else {
                    OpenMode::Read
                };
                let file = match raw::open(path.to_owned(), mode).await {
                    Ok(file) => file,
                    Err(error) => {
                        return Ok(format!("err:{}", fs::error_message(error)).into_bytes());
                    }
                };
                match raw::File::read(&file, 0).await {
                    Ok(_) => Ok(b"ok".to_vec()),
                    Err(error) => {
                        Ok(format!("err:{}", fs::error_message(error)).into_bytes())
                    }
                }
            }
            "open_write_hold" => match fs::open(&text, OpenMode::Write).await {
                Ok(file) => {
                    self.held = Some(file);
                    Ok(b"ok".to_vec())
                }
                Err(error) => Ok(format!("err:{}", fs::error_message(error)).into_bytes()),
            },
            "open_read_hold" => match fs::open(&text, OpenMode::Read).await {
                Ok(file) => {
                    self.held = Some(file);
                    Ok(b"ok".to_vec())
                }
                Err(error) => Ok(format!("err:{}", fs::error_message(error)).into_bytes()),
            },
            "read_held" => {
                let Some(file) = self.held.as_mut() else {
                    return Ok(b"err:missing".to_vec());
                };
                let mut buffer = [0_u8; 32];
                match file.read(&mut buffer).await {
                    Ok(count) => Ok(format!("ok:{}", String::from_utf8_lossy(&buffer[..count]))
                        .into_bytes()),
                    Err(error) => Ok(format!("err:{error}").into_bytes()),
                }
            }
            "seek_held" => {
                let Some(file) = self.held.as_mut() else {
                    return Ok(b"err:missing".to_vec());
                };
                match file.seek(std::io::SeekFrom::Start(0)).await {
                    Ok(position) => Ok(format!("ok:{position}").into_bytes()),
                    Err(error) => Ok(format!("err:{error}").into_bytes()),
                }
            }
            "spawn_cancel" => {
                let mut handle = lattice_app_guest::spawn(async {
                    for _ in 0..1000_u32 {
                        task::yield_now().await;
                    }
                    COUNTER.fetch_add(1, Ordering::SeqCst);
                    1_u8
                })
                .map_err(|error| error.to_string())?;
                handle.cancel();
                let output = match handle.await {
                    None => "cancelled",
                    Some(_) => "completed",
                };
                Ok(output.as_bytes().to_vec())
            }
            "cancel_handle" => {
                let mut file = match fs::open(&text, OpenMode::Read).await {
                    Ok(file) => file,
                    Err(error) => {
                        return Ok(format!("err:{}", fs::error_message(error)).into_bytes());
                    }
                };
                let mut buf = [0_u8; 1];
                {
                    let mut read = Box::pin(file.read(&mut buf));
                    let mut tick = Box::pin(task::yield_now());
                    match futures::future::select(read.as_mut(), tick.as_mut()).await {
                        futures::future::Either::Left((result, _)) => {
                            return Ok(format!("read-first:{result:?}").into_bytes());
                        }
                        futures::future::Either::Right(((), pending)) => {
                            drop(pending);
                        }
                    }
                }
                let mut second = [0_u8; 2];
                match file.read(&mut second).await {
                    Ok(_) => Ok(b"ok".to_vec()),
                    Err(error) => Ok(format!("err:{error}").into_bytes()),
                }
            }
            "concurrent_handle" => {
                use lattice_app_guest::__private::runner_v1_3::lattice::app::fs_async_host as raw;
                let file = match raw::open(text.clone(), OpenMode::Read).await {
                    Ok(file) => file,
                    Err(error) => {
                        return Ok(format!("err:{}", fs::error_message(error)).into_bytes());
                    }
                };
                let (left, right) = futures::join!(file.read(1), file.read(1));
                let left = match left {
                    Ok(bytes) => format!("ok:{}", bytes.len()),
                    Err(error) => format!("err:{}", fs::error_message(error)),
                };
                let right = match right {
                    Ok(bytes) => format!("ok:{}", bytes.len()),
                    Err(error) => format!("err:{}", fs::error_message(error)),
                };
                Ok(format!("{left}|{right}").into_bytes())
            }
            "spawn_join" => {
                let paths: Vec<String> = text.split('\0').map(str::to_owned).collect();
                let mut handles: Vec<JoinHandle<Result<String, String>>> = Vec::new();
                for path in paths {
                    let handle = lattice_app_guest::spawn(async move {
                        fs::read_text(&path)
                            .await
                            .map_err(|error| fs::error_message(error).to_owned())
                    })
                    .map_err(|error| error.to_string())?;
                    handles.push(handle);
                }
                let mut out = String::new();
                for handle in handles {
                    match handle.await {
                        Some(Ok(value)) => out.push_str(&value),
                        Some(Err(error)) => out.push_str(&format!("err:{error}")),
                        None => out.push_str("cancelled"),
                    }
                    out.push('|');
                }
                Ok(out.into_bytes())
            }
            "spawn_limit" => {
                let mut handles = Vec::new();
                let mut limit = false;
                for _ in 0..17 {
                    match lattice_app_guest::spawn(async {
                        task::yield_now().await;
                        1_u8
                    }) {
                        Ok(handle) => handles.push(handle),
                        Err(SpawnError::LimitReached) => {
                            limit = true;
                            break;
                        }
                        Err(error) => return Err(error.to_string()),
                    }
                }
                for handle in handles {
                    let _ = handle.await;
                }
                Ok(if limit { b"limit".to_vec() } else { b"no-limit".to_vec() })
            }
            "spawn_detach" => {
                let _ = lattice_app_guest::spawn(async {
                    for _ in 0..1000_u32 {
                        task::yield_now().await;
                        COUNTER.fetch_add(1, Ordering::SeqCst);
                    }
                })
                .map_err(|error| error.to_string())?;
                Ok(b"spawned".to_vec())
            }
            "poll_counter" => {
                for _ in 0..32_u32 {
                    task::yield_now().await;
                }
                Ok(COUNTER.load(Ordering::SeqCst).to_string().into_bytes())
            }
            "counter" => Ok(COUNTER.load(Ordering::SeqCst).to_string().into_bytes()),
            "net_echo" => {
                let parts: Vec<&str> = text.splitn(3, '\0').collect();
                let host = parts.first().copied().unwrap_or_default();
                let port: u16 = parts
                    .get(1)
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(0);
                let message = parts.get(2).copied().unwrap_or_default().as_bytes();
                match net::connect(host, port).await {
                    Ok(mut stream) => {
                        stream.write_all(message).await.map_err(|e| e.to_string())?;
                        stream.close().await.map_err(|e| e.to_string())?;
                        let mut response = Vec::new();
                        stream
                            .read_to_end(&mut response)
                            .await
                            .map_err(|e| e.to_string())?;
                        Ok(response)
                    }
                    Err(error) => Ok(format!("err:{}", net::error_message(error)).into_bytes()),
                }
            }
            _ => Ok(payload.to_vec()),
        }
    }
}

impl AsyncRunner for Component {
    type Error = String;

    async fn init(&mut self, params: &[u8]) -> Result<(), Self::Error> {
        if params.starts_with(b"fail") {
            return Err("init failed".to_owned());
        }
        Ok(())
    }

    async fn load(&mut self, _state: &[u8]) -> Result<(), Self::Error> {
        Ok(())
    }

    async fn intent(&mut self, method: &str, payload: &[u8]) -> Result<(), Self::Error> {
        if method == "loop" {
            let mut n = 0_u64;
            loop {
                n = n.wrapping_add(1);
                core::hint::black_box(n);
            }
        }
        let response = self.handle_query(method, payload).await?;
        self.last = response;
        Ok(())
    }

    async fn state(&self) -> Node {
        Node::string("async-runner")
    }

    async fn query(&mut self, method: &str, payload: &[u8]) -> Result<Vec<u8>, Self::Error> {
        if method == "last" {
            return Ok(self.last.clone());
        }
        self.handle_query(method, payload).await
    }
}

lattice_app_guest::export_runner_v1_3!(Component);

use super::*;

pub(super) async fn stream_file_upload(
    peer_id: DeviceId,
    local_path: PathBuf,
    ctrl_tx: tokio_mpsc::Sender<P2pControlMessage>,
    evt_tx: std_mpsc::Sender<BackendEvent>,
    egui_ctx: egui::Context,
) {
    let file_name = local_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "file.bin".into());

    let Ok(bytes) = tokio::fs::read(&local_path).await else {
        let _ = evt_tx.send(BackendEvent::FileTransferFailed {
            peer_id,
            message: format!("تعذر قراءة الملف: {}", local_path.display()),
        });
        egui_ctx.request_repaint();
        return;
    };

    let transfer_id = NEXT_TRANSFER_ID.fetch_add(1, Ordering::Relaxed);
    let total_size = bytes.len() as u64;
    let mut offset: u64 = 0;

    for chunk in bytes.chunks(FILE_CHUNK_SIZE) {
        let msg = P2pControlMessage::FileChunk {
            transfer_id,
            file_name: file_name.clone(),
            offset,
            total_size,
            data: chunk.to_vec(),
        };
        if ctrl_tx.send(msg).await.is_err() {
            let _ = evt_tx.send(BackendEvent::FileTransferFailed {
                peer_id,
                message: "انقطع الاتصال أثناء رفع الملف".into(),
            });
            egui_ctx.request_repaint();
            return;
        }
        offset += chunk.len() as u64;
        let _ = evt_tx.send(BackendEvent::FileProgress {
            peer_id: peer_id.clone(),
            file_name: file_name.clone(),
            transferred: offset,
            total: total_size,
            is_upload: true,
        });
        egui_ctx.request_repaint();
    }

    let _ = ctrl_tx
        .send(P2pControlMessage::FileTransferComplete {
            transfer_id,
            file_name: file_name.clone(),
        })
        .await;
    let _ = evt_tx.send(BackendEvent::FileTransferDone {
        peer_id,
        file_name,
        saved_path: None,
    });
    egui_ctx.request_repaint();
}

pub(super) async fn stream_host_file_download(path_str: &str, dc_out: Arc<RTCDataChannel>) {
    let path = PathBuf::from(path_str);
    let transfer_id = NEXT_TRANSFER_ID.fetch_add(1, Ordering::Relaxed);

    if !is_safe_host_path(&path) {
        let err = P2pControlMessage::FileTransferError {
            transfer_id,
            message: "تم رفض الوصول إلى هذا المسار لحماية ملفات النظام".into(),
        };
        send_dc_control(&dc_out, &err).await;
        return;
    }

    let Ok(bytes) = tokio::fs::read(&path).await else {
        let err = P2pControlMessage::FileTransferError {
            transfer_id,
            message: format!("تعذر قراءة الملف: {path_str}"),
        };
        send_dc_control(&dc_out, &err).await;
        return;
    };

    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "download.bin".into());
    let total_size = bytes.len() as u64;
    let mut offset: u64 = 0;

    for chunk in bytes.chunks(FILE_CHUNK_SIZE) {
        let msg = P2pControlMessage::FileChunk {
            transfer_id,
            file_name: file_name.clone(),
            offset,
            total_size,
            data: chunk.to_vec(),
        };
        send_dc_control(&dc_out, &msg).await;
        offset += chunk.len() as u64;
    }

    let done = P2pControlMessage::FileTransferComplete {
        transfer_id,
        file_name,
    };
    send_dc_control(&dc_out, &done).await;
}

pub(super) fn list_host_directory(raw_path: &str) -> P2pControlMessage {
    let path = if raw_path.trim().is_empty() {
        default_browse_dir()
    } else {
        PathBuf::from(raw_path)
    };

    if !is_safe_host_path(&path) {
        return P2pControlMessage::ListDirResponse {
            path: path.to_string_lossy().to_string(),
            entries: Vec::new(),
            error: Some("المسار محظور لحماية ملفات النظام".into()),
        };
    }

    match read_dir_entries(&path) {
        Ok(entries) => P2pControlMessage::ListDirResponse {
            path: path.to_string_lossy().to_string(),
            entries,
            error: None,
        },
        Err(err) => P2pControlMessage::ListDirResponse {
            path: path.to_string_lossy().to_string(),
            entries: Vec::new(),
            error: Some(err.to_string()),
        },
    }
}

pub fn read_dir_entries(path: &Path) -> std::io::Result<Vec<FileEntry>> {
    let mut entries = Vec::new();
    for item in fs::read_dir(path)? {
        let Ok(entry) = item else { continue };
        let Ok(meta) = entry.metadata() else { continue };
        entries.push(FileEntry {
            name: entry.file_name().to_string_lossy().to_string(),
            is_dir: meta.is_dir(),
            size: if meta.is_dir() { 0 } else { meta.len() },
        });
    }
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(entries)
}

pub fn default_browse_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

pub fn received_files_dir() -> PathBuf {
    default_browse_dir().join("DeskLink_Received")
}

pub(super) fn sanitize_file_name(name: &str) -> String {
    Path::new(name)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "received_file.bin".to_string())
}

pub(super) fn get_or_create_upload_file<'a>(
    map: &'a mut HashMap<u64, fs::File>,
    transfer_id: u64,
    file_name: &str,
    save_dir: &Path,
) -> Option<&'a mut fs::File> {
    if !map.contains_key(&transfer_id) {
        fs::create_dir_all(save_dir).ok()?;
        let dest = save_dir.join(sanitize_file_name(file_name));
        let file = fs::File::create(dest).ok()?;
        map.insert(transfer_id, file);
    }
    map.get_mut(&transfer_id)
}


pub(super) fn is_safe_host_path(path: &Path) -> bool {
    if path
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return false;
    }
    let lower = path.to_string_lossy().to_lowercase();
    let blocked_prefixes = [
        "c:\\windows",
        "c:\\program files",
        "c:\\program files (x86)",
        "c:\\programdata",
        "c:\\$recycle.bin",
    ];
    !blocked_prefixes.iter().any(|p| lower.starts_with(p))
}


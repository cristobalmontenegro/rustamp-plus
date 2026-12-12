use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

pub enum DialogRequest {
    PickFiles(Sender<Option<Vec<PathBuf>>>),
    PickFolder(Sender<Option<PathBuf>>),
    /// Imagen JPG/PNG (carátula para el editor de etiquetas).
    PickImage(Sender<Option<PathBuf>>),
    /// Read clipboard text off the UI thread (OLE clipboard can hang the UI).
    GetClipboard(Sender<Option<String>>),
}

pub struct DialogService {
    tx: Sender<DialogRequest>,
}

impl DialogService {
    pub fn spawn() -> Self {
        let (tx, rx) = mpsc::channel::<DialogRequest>();
        thread::Builder::new()
            .name("rustamp-file-dialog".into())
            .spawn(move || dialog_thread(rx))
            .expect("spawn dialog thread");
        Self { tx }
    }

    pub fn request_files_channel(&self) -> Receiver<Option<Vec<PathBuf>>> {
        let (reply, resp) = mpsc::channel();
        let _ = self.tx.send(DialogRequest::PickFiles(reply));
        resp
    }

    pub fn request_folder_channel(&self) -> Receiver<Option<PathBuf>> {
        let (reply, resp) = mpsc::channel();
        let _ = self.tx.send(DialogRequest::PickFolder(reply));
        resp
    }

    pub fn request_image_channel(&self) -> Receiver<Option<PathBuf>> {
        let (reply, resp) = mpsc::channel();
        let _ = self.tx.send(DialogRequest::PickImage(reply));
        resp
    }

    pub fn request_clipboard_channel(&self) -> Receiver<Option<String>> {
        let (reply, resp) = mpsc::channel();
        let _ = self.tx.send(DialogRequest::GetClipboard(reply));
        resp
    }
}

fn dialog_thread(rx: Receiver<DialogRequest>) {
    while let Ok(req) = rx.recv() {
        match req {
            DialogRequest::PickFiles(reply) => {
                let paths = rfd::FileDialog::new()
                    .add_filter(
                        "Audio",
                        &["mp3", "flac", "ogg", "wav", "m4a", "aac", "opus", "wma", "ape", "wv", "aiff", "aif", "cue"],
                    )
                    .pick_files();
                let _ = reply.send(paths);
            }
            DialogRequest::PickImage(reply) => {
                let file = rfd::FileDialog::new()
                    .add_filter("Imagen", &["jpg", "jpeg", "png"])
                    .pick_file();
                let _ = reply.send(file);
            }
            DialogRequest::PickFolder(reply) => {
                let folder = rfd::FileDialog::new().pick_folder();
                let _ = reply.send(folder);
            }
            DialogRequest::GetClipboard(reply) => {
                let text = arboard::Clipboard::new()
                    .ok()
                    .and_then(|mut cb| cb.get_text().ok())
                    .map(|t| t.trim().to_string())
                    .filter(|t| !t.is_empty());
                let _ = reply.send(text);
            }
        }
    }
}

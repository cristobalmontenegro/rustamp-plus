pub mod complete;
pub mod config;
pub mod dedupe;
pub mod download;
pub mod menu;
pub mod organize;
pub mod rename;

use anyhow::Result;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// Progreso compartido entre un comando en curso y la interfaz: etapa,
/// hechos/total y petición de cancelar. Clonar comparte el mismo estado.
#[derive(Debug, Clone, Default)]
pub struct Progress(Arc<ProgressInner>);

#[derive(Debug, Default)]
struct ProgressInner {
    done: AtomicUsize,
    total: AtomicUsize,
    cancel: AtomicBool,
    stage: Mutex<String>,
}

impl Progress {
    /// Empieza una etapa nueva con `total` pasos.
    pub fn stage(&self, label: &str, total: usize) {
        if let Ok(mut stage) = self.0.stage.lock() {
            *stage = label.to_string();
        }
        self.0.total.store(total, Ordering::Relaxed);
        self.0.done.store(0, Ordering::Relaxed);
    }

    pub fn inc(&self) {
        self.0.done.fetch_add(1, Ordering::Relaxed);
    }

    pub fn set(&self, done: usize) {
        self.0.done.store(done, Ordering::Relaxed);
    }

    pub fn cancel(&self) {
        self.0.cancel.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.cancel.load(Ordering::Relaxed)
    }

    /// Error "cancelado" si se pidió cancelar (para usar con `?`).
    pub fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            anyhow::bail!("cancelado por el usuario");
        }
        Ok(())
    }

    /// (hechos, total, etapa)
    pub fn snapshot(&self) -> (usize, usize, String) {
        let stage = self.0.stage.lock().map(|s| s.clone()).unwrap_or_default();
        (
            self.0.done.load(Ordering::Relaxed),
            self.0.total.load(Ordering::Relaxed),
            stage,
        )
    }
}

/// Contexto compartido por todos los comandos.
#[derive(Debug, Clone)]
pub struct Ctx {
    pub root: PathBuf,
    pub dry_run: bool,
    pub yes: bool,
    pub recursive: bool,
    /// Progreso y cancelación (la interfaz lo observa; la CLI lo ignora).
    pub progress: Progress,
}

impl Ctx {
    pub fn confirm(&self, prompt: &str) -> Result<bool> {
        crate::util::confirm(self.yes, prompt)
    }

    pub fn relative(&self, path: &std::path::Path) -> String {
        path.strip_prefix(&self.root)
            .unwrap_or(path)
            .display()
            .to_string()
    }

    /// MP3 que debe procesar el comando. Con `recursive` baja por todo el árbol,
    /// pero nunca entra en las carpetas internas de duplicados/dañados.
    pub fn mp3s(&self) -> Vec<PathBuf> {
        crate::util::collect_mp3s(&self.root, self.recursive)
            .into_iter()
            .filter(|path| !is_internal_path(&self.root, path))
            .collect()
    }
}

fn is_internal_path(root: &Path, path: &Path) -> bool {
    let Ok(relative) = path.strip_prefix(root) else {
        return false;
    };

    relative.components().next().is_some_and(|component| {
        let name = component.as_os_str().to_string_lossy();
        name == "duplicados" || name == "danados"
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn progress_reports_and_cancels() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..3 {
            fs::write(dir.path().join(format!("pista {i}.mp3")), b"x").unwrap();
        }
        let ctx = Ctx {
            root: dir.path().to_path_buf(),
            dry_run: true,
            yes: true,
            recursive: false,
            progress: Progress::default(),
        };
        let watcher = ctx.progress.clone();
        // Sin cancelar: recorre todo y lo cuenta.
        let _ = rename::run(&ctx);
        let (done, total, stage) = watcher.snapshot();
        assert_eq!((done, total), (3, 3));
        assert_eq!(stage, "Renombrar");
        // Cancelado: se detiene con error "cancelado".
        watcher.cancel();
        let err = rename::run(&ctx).unwrap_err();
        assert!(err.to_string().contains("cancelado"));
        assert_eq!(watcher.snapshot().0, 0);
    }

    #[test]
    fn recursive_scan_includes_subfolders_and_skips_internal_dirs() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("album")).unwrap();
        fs::create_dir_all(dir.path().join("duplicados")).unwrap();
        fs::write(dir.path().join("raiz.mp3"), b"x").unwrap();
        fs::write(dir.path().join("album").join("pista.mp3"), b"x").unwrap();
        fs::write(
            dir.path().join("duplicados").join("copia.mp3"),
            b"x",
        )
        .unwrap();

        let root = dir.path().to_path_buf();
        let base = Ctx {
            root: root.clone(),
            dry_run: true,
            yes: true,
            recursive: false,
            progress: Progress::default(),
        };
        assert_eq!(base.mp3s(), vec![root.join("raiz.mp3")]);

        let recursive = Ctx {
            recursive: true,
            ..base
        };
        assert_eq!(
            recursive.mp3s(),
            vec![root.join("album").join("pista.mp3"), root.join("raiz.mp3")]
        );
    }
}

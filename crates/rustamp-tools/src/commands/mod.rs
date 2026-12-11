pub mod complete;
pub mod config;
pub mod dedupe;
pub mod download;
pub mod menu;
pub mod organize;
pub mod rename;

use anyhow::Result;
use std::path::{Path, PathBuf};

/// Contexto compartido por todos los comandos.
#[derive(Debug, Clone)]
pub struct Ctx {
    pub root: PathBuf,
    pub dry_run: bool,
    pub yes: bool,
    pub recursive: bool,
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

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaLocation {
    Local(PathBuf),
    Remote(String),
}

impl MediaLocation {
    pub fn local(path: impl Into<PathBuf>) -> Self {
        MediaLocation::Local(path.into())
    }

    pub fn as_path(&self) -> Option<&std::path::Path> {
        match self {
            MediaLocation::Local(p) => Some(p),
            MediaLocation::Remote(_) => None,
        }
    }

    pub fn into_path(self) -> Option<PathBuf> {
        match self {
            MediaLocation::Local(p) => Some(p),
            MediaLocation::Remote(_) => None,
        }
    }

    pub fn as_url(&self) -> Option<&str> {
        match self {
            MediaLocation::Local(_) => None,
            MediaLocation::Remote(url) => Some(url),
        }
    }
}

impl From<PathBuf> for MediaLocation {
    fn from(path: PathBuf) -> Self {
        MediaLocation::Local(path)
    }
}

impl From<&std::path::Path> for MediaLocation {
    fn from(path: &std::path::Path) -> Self {
        MediaLocation::Local(path.to_path_buf())
    }
}

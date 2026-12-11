//! Loads RustAMP plugins from shared libraries.

use std::path::Path;

use libloading::{Library, Symbol};
use rustamp_plugin_api::{RustampDspPlugin, RustampGetPluginFn};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PluginError {
    #[error("load: {0}")]
    Load(#[from] libloading::Error),
    #[error("invalid plugin API version")]
    InvalidApi,
    #[error("missing entry symbol")]
    MissingEntry,
}

pub struct LoadedDspPlugin {
    _library: Library,
    pub plugin: *const RustampDspPlugin,
}

unsafe impl Send for LoadedDspPlugin {}
unsafe impl Sync for LoadedDspPlugin {}

impl LoadedDspPlugin {
    pub fn load(path: &Path) -> Result<Self, PluginError> {
        let library = unsafe { Library::new(path)? };
        let get_plugin: Symbol<RustampGetPluginFn> =
            unsafe { library.get(b"rustamp_get_plugin")? };
        let plugin = unsafe { get_plugin() };
        if plugin.is_null() {
            return Err(PluginError::MissingEntry);
        }
        let info = unsafe { &(*plugin).info };
        if info.api_version != rustamp_plugin_api::RUSTAMP_PLUGIN_API_VERSION {
            return Err(PluginError::InvalidApi);
        }
        Ok(Self {
            _library: library,
            plugin,
        })
    }

    pub fn name(&self) -> &str {
        unsafe {
            std::ffi::CStr::from_ptr((*self.plugin).info.name)
                .to_str()
                .unwrap_or("unknown")
        }
    }

    pub fn process(&self, samples: &mut [f32], channels: u32, sample_rate: u32) {
        let frame_count = (samples.len() / channels.max(1) as usize) as u32;
        if let Some(process) = unsafe { (*self.plugin).process } {
            unsafe {
                process(samples.as_mut_ptr(), frame_count, channels, sample_rate);
            }
        }
    }
}

pub struct PluginHost {
    pub dsp_plugins: Vec<LoadedDspPlugin>,
}

impl PluginHost {
    pub fn new() -> Self {
        Self {
            dsp_plugins: Vec::new(),
        }
    }

    pub fn load_dsp(&mut self, path: &Path) -> Result<(), PluginError> {
        self.dsp_plugins.push(LoadedDspPlugin::load(path)?);
        Ok(())
    }

    pub fn process_all(&self, samples: &mut [f32], channels: u32, sample_rate: u32) {
        for plugin in &self.dsp_plugins {
            plugin.process(samples, channels, sample_rate);
        }
    }
}

impl Default for PluginHost {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::PluginHost;

    #[test]
    fn plugin_host_starts_empty() {
        let host = PluginHost::new();
        assert!(host.dsp_plugins.is_empty());
    }

    #[test]
    fn load_missing_plugin_fails() {
        let mut host = PluginHost::new();
        let err = host.load_dsp(PathBuf::from("nonexistent_plugin.dll").as_path());
        assert!(err.is_err());
    }
}

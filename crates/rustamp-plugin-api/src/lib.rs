//! RustAMP plugin ABI (version 1).

#![allow(non_camel_case_types)]

pub const RUSTAMP_PLUGIN_API_VERSION: u32 = 1;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RustampPluginKind {
    Input = 1,
    Output = 2,
    Dsp = 3,
    Visualization = 4,
    General = 5,
}

#[repr(C)]
pub struct RustampPluginInfo {
    pub api_version: u32,
    pub kind: RustampPluginKind,
    pub name: *const std::os::raw::c_char,
    pub version: *const std::os::raw::c_char,
}

/// DSP plugin processes interleaved f32 samples in-place.
pub type RustampDspProcessFn = unsafe extern "C" fn(
    samples: *mut f32,
    frame_count: u32,
    channels: u32,
    sample_rate: u32,
);

#[repr(C)]
pub struct RustampDspPlugin {
    pub info: RustampPluginInfo,
    pub process: Option<RustampDspProcessFn>,
}

// Plugin descriptors use immutable C string pointers to static literals.
unsafe impl Sync for RustampPluginInfo {}
unsafe impl Sync for RustampDspPlugin {}

pub type RustampGetPluginFn = unsafe extern "C" fn() -> *const RustampDspPlugin;

pub const RUSTAMP_PLUGIN_ENTRY: &[u8] = b"rustamp_get_plugin\0";

#[macro_export]
macro_rules! export_dsp_plugin {
    ($name:expr, $version:expr, $process:expr) => {
        #[no_mangle]
        pub unsafe extern "C" fn rustamp_get_plugin() -> *const $crate::RustampDspPlugin {
            static PLUGIN: $crate::RustampDspPlugin = $crate::RustampDspPlugin {
                info: $crate::RustampPluginInfo {
                    api_version: $crate::RUSTAMP_PLUGIN_API_VERSION,
                    kind: $crate::RustampPluginKind::Dsp,
                    name: concat!($name, "\0").as_ptr() as *const _,
                    version: concat!($version, "\0").as_ptr() as *const _,
                },
                process: Some($process),
            };
            &PLUGIN
        }
    };
}

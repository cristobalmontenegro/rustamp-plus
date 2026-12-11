use rustamp_plugin_api::export_dsp_plugin;

unsafe extern "C" fn soft_clip(
    samples: *mut f32,
    frame_count: u32,
    channels: u32,
    _sample_rate: u32,
) {
    if samples.is_null() {
        return;
    }
    let len = frame_count as usize * channels.max(1) as usize;
    let slice = std::slice::from_raw_parts_mut(samples, len);
    for s in slice {
        *s = (*s).tanh();
    }
}

export_dsp_plugin!("Example Soft Clip", "0.1.0", soft_clip);

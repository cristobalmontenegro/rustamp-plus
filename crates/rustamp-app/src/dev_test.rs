//! Full zero-to-hero dev API test suite — run against a live RustAMP instance.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use rustamp_core::dev::{DevCommand, DevResponse};
use serde_json::Value;

use crate::dev_client;

/// Optional local music for live API tests. Set before running `--dev-test`:
///   RUSTAMP_TEST_MUSIC_FOLDER  — directory of audio files
///   RUSTAMP_TEST_TRACK         — filename inside that folder (optional)
fn test_music_folder() -> Option<PathBuf> {
    std::env::var_os("RUSTAMP_TEST_MUSIC_FOLDER").map(PathBuf::from)
}

fn test_track_name() -> Option<String> {
    std::env::var("RUSTAMP_TEST_TRACK").ok().filter(|s| !s.is_empty())
}

fn first_audio_file(dir: &Path) -> Option<PathBuf> {
    const EXTS: &[&str] = &["mp3", "flac", "wav", "ogg", "m4a", "aac", "opus"];
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|ext| EXTS.iter().any(|x| ext.eq_ignore_ascii_case(x)))
        })
        .collect();
    entries.sort();
    entries.into_iter().next()
}

struct TestRunner {
    passed: u32,
    failed: u32,
}

impl TestRunner {
    fn new() -> Self {
        Self { passed: 0, failed: 0 }
    }

    fn run<F>(&mut self, name: &str, f: F)
    where
        F: FnOnce() -> Result<()>,
    {
        print!("  [{name}] ... ");
        match f() {
            Ok(()) => {
                println!("OK");
                self.passed += 1;
            }
            Err(err) => {
                println!("FAIL: {err:#}");
                self.failed += 1;
            }
        }
    }

    fn summary(&self) -> Result<()> {
        println!("\n========================================");
        println!("  PASSED: {}", self.passed);
        println!("  FAILED: {}", self.failed);
        println!("========================================");
        if self.failed > 0 {
            bail!("{}/ tests failed", self.failed);
        }
        Ok(())
    }
}

fn wait_for_field(field: &str, expected: Value, timeout: Duration) -> Result<()> {
    let start = std::time::Instant::now();
    let mut last = status().unwrap_or(Value::Null);
    while start.elapsed() < timeout {
        last = status().unwrap_or(last.clone());
        if last.get(field) == Some(&expected) {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(200));
    }
    bail!("{field}: expected {expected}, got {last} (timeout {:?})", timeout)
}

fn send_cmd(c: DevCommand) -> Result<DevResponse> {
    dev_client::send_command(c)
}

fn cmd(c: DevCommand) -> Result<DevResponse> {
    cmd_retry(c, 3)
}

fn cmd_retry(c: DevCommand, attempts: u32) -> Result<DevResponse> {
    let mut last_err = None;
    for _ in 0..attempts {
        match send_cmd(c.clone()) {
            Ok(r) if r.ok => return Ok(r),
            Ok(r) => last_err = Some(anyhow::anyhow!("{}", r.message)),
            Err(e) => last_err = Some(e),
        }
        thread::sleep(Duration::from_millis(300));
    }
    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("cmd failed")))
}

fn status() -> Result<Value> {
    let resp = cmd(DevCommand::Status)?;
    if !resp.ok {
        bail!("status failed: {}", resp.message);
    }
    resp.data.context("status missing data")
}

fn assert_eq_field(status: &Value, field: &str, expected: Value) -> Result<()> {
    let actual = status.get(field).with_context(|| format!("missing field {field}"))?;
    if actual != &expected {
        bail!("{field}: expected {expected}, got {actual}");
    }
    Ok(())
}

fn assert_eq_f32(status: &Value, field: &str, expected: f32, tol: f32) -> Result<()> {
    let actual = status
        .get(field)
        .and_then(|v| v.as_f64())
        .with_context(|| format!("missing or non-numeric field {field}"))? as f32;
    if (actual - expected).abs() > tol {
        bail!("{field}: expected {expected} (±{tol}), got {actual}");
    }
    Ok(())
}

fn assert_band_db(status: &Value, index: usize, expected: f32, tol: f32) -> Result<()> {
    let bands = status
        .get("eq_bands_db")
        .and_then(|v| v.as_array())
        .context("missing eq_bands_db")?;
    let actual = bands
        .get(index)
        .and_then(|v| v.as_f64())
        .with_context(|| format!("missing band {index}"))? as f32;
    if (actual - expected).abs() > tol {
        bail!("eq_bands_db[{index}]: expected {expected}, got {actual}");
    }
    Ok(())
}

fn ping_ok() -> Result<()> {
    let resp = cmd(DevCommand::Ping)?;
    if !resp.ok || resp.message != "pong" {
        bail!("{}", resp.message);
    }
    Ok(())
}

fn wait_for_api(max_secs: u64) -> Result<()> {
    let deadline = Duration::from_secs(max_secs);
    let start = std::time::Instant::now();
    while start.elapsed() < deadline {
        thread::sleep(Duration::from_millis(200));
        if ping_ok().is_ok() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(500));
    }
    bail!("dev API not reachable after {max_secs}s")
}

fn spawn_app() -> Result<Child> {
    let child = Command::new("cargo")
        .args(["run", "-p", "rustamp-app", "--quiet", "--", "--dev-api"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("spawn rustamp-app")?;
    Ok(child)
}

pub fn run_full_test(spawn: bool) -> Result<()> {
    println!("RustAMP zero-to-hero dev API test\n");

    let mut child: Option<Child> = None;
    if spawn {
        println!("Spawning RustAMP...");
        child = Some(spawn_app()?);
        thread::sleep(Duration::from_secs(3));
    }

    let result = (|| -> Result<()> {
        wait_for_api(45)?;
        println!("Dev API ready.\n");

        let mut t = TestRunner::new();

        t.run("ping", || ping_ok());

        t.run("status (initial)", || {
            let s = status()?;
            assert_eq_field(&s, "tracks", Value::from(0))?;
            assert_eq_field(&s, "playback", Value::from("Stopped"))?;
            Ok(())
        });

        let folder = test_music_folder();
        let track_path = folder.as_ref().and_then(|dir| {
            test_track_name().map(|name| dir.join(name)).or_else(|| first_audio_file(dir))
        });
        let has_folder = folder.as_ref().is_some_and(|p| p.is_dir());
        let has_track = track_path.as_ref().is_some_and(|p| p.is_file());

        if has_folder {
            let folder = folder.clone().expect("checked");
            t.run("load-folder", || {
                let resp = cmd(DevCommand::LoadFolder {
                    path: folder.clone(),
                })?;
                if !resp.ok {
                    bail!("{}", resp.message);
                }
                let tracks = resp.data.and_then(|d| d.get("tracks").and_then(|v| v.as_u64()));
                if tracks.unwrap_or(0) < 2 {
                    bail!("expected multiple tracks from folder");
                }
                Ok(())
            });
        } else {
            println!(
                "  [load-folder] SKIP (set RUSTAMP_TEST_MUSIC_FOLDER to a directory of audio files)"
            );
        }

        if has_track {
            let track_path = track_path.clone().expect("checked");
            t.run("load-file", || {
                let resp = cmd(DevCommand::LoadFile {
                    path: track_path.clone(),
                })?;
                if !resp.ok {
                    bail!("{}", resp.message);
                }
                Ok(())
            });
        } else {
            println!(
                "  [load-file] SKIP (set RUSTAMP_TEST_TRACK or put audio in RUSTAMP_TEST_MUSIC_FOLDER)"
            );
        }

        if !has_folder && !has_track {
            bail!(
                "no test music configured — set RUSTAMP_TEST_MUSIC_FOLDER (and optionally RUSTAMP_TEST_TRACK)"
            );
        }

        t.run("status (loaded)", || {
            let s = status()?;
            let tracks = s.get("tracks").and_then(|v| v.as_u64()).unwrap_or(0);
            if tracks == 0 {
                bail!("no tracks loaded");
            }
            Ok(())
        });

        t.run("play", || {
            cmd(DevCommand::Play)?;
            thread::sleep(Duration::from_millis(800));
            let s = status()?;
            let pb = s.get("playback").and_then(|v| v.as_str()).unwrap_or("");
            if pb != "Playing" {
                bail!("expected Playing, got {pb}");
            }
            Ok(())
        });

        t.run("position advances", || {
            let s0 = status()?;
            let pos0 = s0.get("position_ms").and_then(|v| v.as_u64()).unwrap_or(0);
            thread::sleep(Duration::from_secs(2));
            let s1 = status()?;
            let pos1 = s1.get("position_ms").and_then(|v| v.as_u64()).unwrap_or(0);
            if pos1 <= pos0 {
                bail!("position did not advance: {pos0} -> {pos1}");
            }
            Ok(())
        });

        t.run("pause", || {
            cmd(DevCommand::Pause)?;
            thread::sleep(Duration::from_millis(300));
            let s = status()?;
            assert_eq_field(&s, "playback", Value::from("Paused"))?;
            Ok(())
        });

        t.run("play (resume)", || {
            cmd(DevCommand::Play)?;
            thread::sleep(Duration::from_millis(500));
            let s = status()?;
            assert_eq_field(&s, "playback", Value::from("Playing"))?;
            Ok(())
        });

        t.run("set-volume 128", || {
            cmd(DevCommand::SetVolume { volume: 128 })?;
            let s = status()?;
            assert_eq_field(&s, "volume", Value::from(128))?;
            Ok(())
        });

        t.run("set-volume 255", || {
            cmd(DevCommand::SetVolume { volume: 255 })?;
            let s = status()?;
            assert_eq_field(&s, "volume", Value::from(255))?;
            Ok(())
        });

        t.run("set-volume 64", || {
            cmd(DevCommand::SetVolume { volume: 64 })?;
            let s = status()?;
            assert_eq_field(&s, "volume", Value::from(64))?;
            Ok(())
        });

        t.run("set-balance 0", || {
            cmd(DevCommand::SetBalance { balance: 0 })?;
            let s = status()?;
            assert_eq_field(&s, "balance", Value::from(0))?;
            Ok(())
        });

        t.run("set-balance 255", || {
            cmd(DevCommand::SetBalance { balance: 255 })?;
            let s = status()?;
            assert_eq_field(&s, "balance", Value::from(255))?;
            Ok(())
        });

        t.run("set-balance 128 (center)", || {
            cmd(DevCommand::SetBalance { balance: 128 })?;
            let s = status()?;
            assert_eq_field(&s, "balance", Value::from(128))?;
            Ok(())
        });

        t.run("seek to 5000ms", || {
            cmd(DevCommand::Pause)?;
            thread::sleep(Duration::from_millis(300));
            cmd(DevCommand::Seek { ms: 5000 })?;
            thread::sleep(Duration::from_millis(400));
            let s = status()?;
            let pos = s.get("position_ms").and_then(|v| v.as_u64()).unwrap_or(0);
            if pos < 4500 || pos > 6000 {
                bail!("seek to 5000ms failed, position={pos}");
            }
            cmd(DevCommand::Play)?;
            Ok(())
        });

        t.run("seek-relative +3000ms", || {
            cmd(DevCommand::Pause)?;
            thread::sleep(Duration::from_millis(300));
            let before = status()?.get("position_ms").and_then(|v| v.as_u64()).unwrap_or(0);
            cmd(DevCommand::SeekRelative { delta_ms: 3000 })?;
            thread::sleep(Duration::from_millis(400));
            let after = status()?.get("position_ms").and_then(|v| v.as_u64()).unwrap_or(0);
            if after < before + 2000 {
                bail!("seek relative failed: {before} -> {after}");
            }
            cmd(DevCommand::Play)?;
            Ok(())
        });

        t.run("toggle-shuffle", || {
            let before = status()?.get("shuffle").and_then(|v| v.as_bool()).unwrap_or(false);
            cmd(DevCommand::ToggleShuffle)?;
            let after = status()?.get("shuffle").and_then(|v| v.as_bool()).unwrap_or(before);
            if after == before {
                bail!("shuffle did not toggle: {before}");
            }
            cmd(DevCommand::ToggleShuffle)?;
            Ok(())
        });

        t.run("cycle-repeat (3x)", || {
            cmd(DevCommand::CycleRepeat)?;
            let s1 = status()?;
            assert_eq_field(&s1, "repeat", Value::from("All"))?;
            cmd(DevCommand::CycleRepeat)?;
            let s2 = status()?;
            assert_eq_field(&s2, "repeat", Value::from("One"))?;
            cmd(DevCommand::CycleRepeat)?;
            let s3 = status()?;
            assert_eq_field(&s3, "repeat", Value::from("Off"))?;
            Ok(())
        });

        t.run("eq band 0 -> +6dB", || {
            cmd(DevCommand::SetEqBand { index: 0, db: 6.0 })?;
            let s = status()?;
            assert_band_db(&s, 0, 6.0, 0.01)?;
            Ok(())
        });

        t.run("eq band 5 -> -6dB", || {
            cmd(DevCommand::SetEqBand { index: 5, db: -6.0 })?;
            let s = status()?;
            assert_band_db(&s, 5, -6.0, 0.01)?;
            Ok(())
        });

        t.run("eq band 9 -> +3dB", || {
            cmd(DevCommand::SetEqBand { index: 9, db: 3.0 })?;
            let s = status()?;
            assert_band_db(&s, 9, 3.0, 0.01)?;
            Ok(())
        });

        t.run("eq preamp -> +4dB", || {
            cmd(DevCommand::SetEqPreamp { db: 4.0 })?;
            let s = status()?;
            assert_eq_f32(&s, "eq_preamp_db", 4.0, 0.01)?;
            Ok(())
        });

        t.run("eq disable/enable", || {
            cmd(DevCommand::SetEqEnabled { enabled: false })?;
            let s0 = status()?;
            assert_eq_field(&s0, "eq_enabled", Value::from(false))?;
            cmd(DevCommand::SetEqEnabled { enabled: true })?;
            let s1 = status()?;
            assert_eq_field(&s1, "eq_enabled", Value::from(true))?;
            Ok(())
        });

        t.run("eq reset flat", || {
            for i in 0..10u8 {
                cmd(DevCommand::SetEqBand {
                    index: i as usize,
                    db: 0.0,
                })?;
            }
            cmd(DevCommand::SetEqPreamp { db: 0.0 })?;
            let s = status()?;
            assert_eq_f32(&s, "eq_preamp_db", 0.0, 0.01)?;
            for i in 0..10 {
                assert_band_db(&s, i, 0.0, 0.01)?;
            }
            Ok(())
        });

        t.run("playlist-scroll", || {
            let tracks = status()?.get("tracks").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            if tracks > 11 {
                cmd(DevCommand::SetPlaylistScroll { offset: 5 })?;
                let s = status()?;
                assert_eq_field(&s, "playlist_scroll", Value::from(5))?;
                cmd(DevCommand::SetPlaylistScroll { offset: 0 })?;
            }
            Ok(())
        });

        t.run("play-index 1", || {
            let tracks = status()?.get("tracks").and_then(|v| v.as_u64()).unwrap_or(0);
            if tracks < 2 {
                return Ok(());
            }
            cmd(DevCommand::PlayIndex { index: 1 })?;
            thread::sleep(Duration::from_millis(500));
            let s = status()?;
            assert_eq_field(&s, "current_index", Value::from(1))?;
            Ok(())
        });

        t.run("next track", || {
            let idx_before = status()?.get("current_index").and_then(|v| v.as_u64());
            cmd(DevCommand::Next)?;
            thread::sleep(Duration::from_secs(2));
            let idx_after = status()?.get("current_index").and_then(|v| v.as_u64());
            if idx_before == idx_after {
                bail!("next did not change index: {:?}", idx_before);
            }
            Ok(())
        });

        t.run("previous track", || {
            cmd(DevCommand::PlayIndex { index: 2 })?;
            thread::sleep(Duration::from_secs(1));
            cmd(DevCommand::Pause)?;
            cmd(DevCommand::Seek { ms: 0 })?;
            thread::sleep(Duration::from_millis(500));
            cmd(DevCommand::Previous)?;
            let start = std::time::Instant::now();
            while start.elapsed() < Duration::from_secs(8) {
                let idx = status()?.get("current_index").and_then(|v| v.as_u64());
                if idx == Some(1) {
                    return Ok(());
                }
                thread::sleep(Duration::from_millis(200));
            }
            let idx = status()?.get("current_index").and_then(|v| v.as_u64());
            bail!("previous: expected index 1, got {idx:?}");
        });

        t.run("stop", || {
            cmd(DevCommand::Stop)?;
            wait_for_field("playback", Value::from("Stopped"), Duration::from_secs(5))?;
            Ok(())
        });

        t.run("status (final snapshot)", || {
            let s = status()?;
            println!("\n    Final status: {}", serde_json::to_string_pretty(&s)?);
            Ok(())
        });

        t.summary()
    })();

    if let Some(ref mut c) = child {
        let _ = c.kill();
        let _ = c.wait();
    }
    result
}

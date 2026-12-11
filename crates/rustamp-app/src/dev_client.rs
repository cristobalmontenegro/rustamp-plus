use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{bail, Context};
use rustamp_core::dev::{DevCommand, DevResponse, DEV_API_PORT};

/// Send a dev command to a running RustAMP instance.
pub fn send_command(cmd: DevCommand) -> anyhow::Result<DevResponse> {
    let addr = format!("127.0.0.1:{DEV_API_PORT}");
    let mut stream = TcpStream::connect_timeout(
        &addr.parse().context("parse dev API address")?,
        Duration::from_secs(2),
    )
    .with_context(|| format!("connect to dev API at {addr} (is RustAMP running?)"))?;
    // Folder listing + first-track download can take a while.
    stream.set_read_timeout(Some(Duration::from_secs(120)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;

    let json = serde_json::to_string(&cmd)?;
    writeln!(stream, "{json}")?;

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let response: DevResponse = serde_json::from_str(line.trim())
        .with_context(|| format!("parse dev API response: {line}"))?;
    Ok(response)
}

/// CLI entry: `rustamp --dev-cmd ping` or `rustamp --dev-cmd load-folder "path"`.
pub fn run_cli(args: &[String]) -> anyhow::Result<()> {
    let cmd = parse_cli_command(args)?;
    let response = send_command(cmd)?;
    println!("{}", serde_json::to_string_pretty(&response)?);
    if !response.ok {
        std::process::exit(1);
    }
    Ok(())
}

fn parse_cli_command(args: &[String]) -> anyhow::Result<DevCommand> {
    if args.is_empty() {
        bail!("usage: rustamp --dev-cmd <command> [args...]\ncommands: ping, status, play, pause, stop, next, previous, load-file <path>, load-folder <path>, load-url <url>, play-index <n>");
    }
    if args[0].starts_with('{') {
        return serde_json::from_str(&args.join(" ")).context("parse JSON dev command");
    }
    match args[0].as_str() {
        "ping" => Ok(DevCommand::Ping),
        "status" => Ok(DevCommand::Status),
        "play" => Ok(DevCommand::Play),
        "pause" => Ok(DevCommand::Pause),
        "stop" => Ok(DevCommand::Stop),
        "next" => Ok(DevCommand::Next),
        "previous" | "prev" => Ok(DevCommand::Previous),
        "load-file" | "load_file" => {
            let path = args.get(1).context("load-file requires a path")?;
            Ok(DevCommand::LoadFile {
                path: PathBuf::from(path),
            })
        }
        "load-folder" | "load_folder" => {
            let path = args.get(1).context("load-folder requires a path")?;
            Ok(DevCommand::LoadFolder {
                path: PathBuf::from(path),
            })
        }
        "load-url" | "load_url" => {
            let url = args.get(1).context("load-url requires a Google Drive url")?;
            Ok(DevCommand::LoadUrl {
                url: url.clone(),
            })
        }
        "play-index" | "play_index" => {
            let index: usize = args
                .get(1)
                .context("play-index requires a number")?
                .parse()
                .context("play-index must be a non-negative integer")?;
            Ok(DevCommand::PlayIndex { index })
        }
        "set-volume" | "set_volume" => {
            let volume: u8 = args.get(1).context("set-volume requires 0-255")?.parse()?;
            Ok(DevCommand::SetVolume { volume })
        }
        "set-balance" | "set_balance" => {
            let balance: u8 = args.get(1).context("set-balance requires 0-255")?.parse()?;
            Ok(DevCommand::SetBalance { balance })
        }
        "seek" => {
            let ms: u64 = args.get(1).context("seek requires ms")?.parse()?;
            Ok(DevCommand::Seek { ms })
        }
        "seek-relative" | "seek_relative" => {
            let delta_ms: i64 = args.get(1).context("seek-relative requires delta ms")?.parse()?;
            Ok(DevCommand::SeekRelative { delta_ms })
        }
        "set-eq-band" | "set_eq_band" => {
            let index: usize = args.get(1).context("index")?.parse()?;
            let db: f32 = args.get(2).context("db")?.parse()?;
            Ok(DevCommand::SetEqBand { index, db })
        }
        "set-eq-preamp" | "set_eq_preamp" => {
            let db: f32 = args.get(1).context("db")?.parse()?;
            Ok(DevCommand::SetEqPreamp { db })
        }
        "set-eq-enabled" | "set_eq_enabled" => {
            let enabled = match args.get(1).map(|s| s.as_str()) {
                Some("1" | "true" | "on") => true,
                Some("0" | "false" | "off") => false,
                other => bail!("set-eq-enabled requires true/false, got {other:?}"),
            };
            Ok(DevCommand::SetEqEnabled { enabled })
        }
        "toggle-shuffle" | "toggle_shuffle" => Ok(DevCommand::ToggleShuffle),
        "cycle-repeat" | "cycle_repeat" => Ok(DevCommand::CycleRepeat),
        "set-playlist-scroll" | "set_playlist_scroll" => {
            let offset: usize = args.get(1).context("offset")?.parse()?;
            Ok(DevCommand::SetPlaylistScroll { offset })
        }
        other => bail!("unknown dev command: {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_ping() {
        let cmd = parse_cli_command(&["ping".into()]).unwrap();
        assert!(matches!(cmd, DevCommand::Ping));
    }

    #[test]
    fn parse_load_folder() {
        let cmd = parse_cli_command(&["load-folder".into(), r"C:\music".into()]).unwrap();
        assert!(matches!(cmd, DevCommand::LoadFolder { .. }));
    }
}

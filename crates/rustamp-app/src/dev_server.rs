use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

use rustamp_core::dev::{DevCommand, DevRequest, DevResponse, DEV_API_PORT};

/// Spawn the localhost dev command API (JSON lines over TCP).
pub fn spawn(tx: Sender<DevRequest>) -> thread::JoinHandle<()> {
    thread::Builder::new()
        .name("rustamp-dev-api".into())
        .spawn(move || server_loop(tx))
        .expect("spawn dev API thread")
}

fn server_loop(tx: Sender<DevRequest>) {
    let addr = format!("127.0.0.1:{DEV_API_PORT}");
    let listener = match TcpListener::bind(&addr) {
        Ok(l) => l,
        Err(err) => {
            tracing::error!(
                target: "rustamp_app",
                error = %err,
                addr = %addr,
                "dev API bind failed"
            );
            return;
        }
    };
    tracing::info!(target: "rustamp_app", addr = %addr, "dev API listening");
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => handle_client(stream, &tx),
            Err(err) => tracing::warn!(target: "rustamp_app", error = %err, "dev API accept failed"),
        }
    }
}

fn handle_client(mut stream: TcpStream, tx: &Sender<DevRequest>) {
    let reader = BufReader::new(stream.try_clone().expect("clone stream"));
    for line in reader.lines() {
        let Ok(line) = line else { break };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let cmd: DevCommand = match serde_json::from_str(line) {
            Ok(cmd) => cmd,
            Err(err) => {
                send_response(&mut stream, &DevResponse::err(format!("parse error: {err}")));
                continue;
            }
        };
        tracing::debug!(target: "rustamp_app", ?cmd, "dev API request");
        let (response_tx, response_rx) = std::sync::mpsc::channel();
        let request = DevRequest { cmd, response_tx };
        if tx.send(request).is_err() {
            send_response(&mut stream, &DevResponse::err("application exited"));
            break;
        }
        let response =         match response_rx.recv_timeout(Duration::from_secs(60)) {
            Ok(resp) => resp,
            Err(_) => DevResponse::err("UI thread timeout (60s)"),
        };
        send_response(&mut stream, &response);
    }
}

fn send_response(stream: &mut TcpStream, response: &DevResponse) {
    match serde_json::to_string(response) {
        Ok(json) => {
            if let Err(err) = writeln!(stream, "{json}") {
                tracing::warn!(target: "rustamp_app", error = %err, "dev API write failed");
            }
        }
        Err(err) => tracing::error!(target: "rustamp_app", error = %err, "dev API serialize failed"),
    }
}

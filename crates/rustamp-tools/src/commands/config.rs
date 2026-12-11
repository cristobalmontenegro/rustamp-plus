//! Configuración interactiva de credenciales de Spotify.

use anyhow::{Result, bail};

use crate::commands::Ctx;
use crate::config;

pub fn run(_ctx: &Ctx) -> Result<()> {
    println!("\n--- Configuración de credenciales de Spotify ---");
    println!(
        "Si ves el error {} es porque spotdl está usando credenciales compartidas.",
        console::style("Rate Limit (86400)").red()
    );
    println!("\nPasos para obtener las tuyas:");
    println!("  1. https://developer.spotify.com/dashboard");
    println!("  2. Create App (nombre cualquiera, por ejemplo MySpotDL)");
    println!("  3. Redirect URI: http://localhost:8888/callback");
    println!("  4. Settings → copia Client ID y Client Secret\n");

    let mut credentials = config::load_credentials();

    if !credentials.client_id.is_empty() {
        let visible: String = credentials.client_id.chars().take(5).collect();
        println!(
            "{}",
            console::style(format!(
                "Ya hay credenciales guardadas (Client ID: {visible}*****)"
            ))
            .green()
        );
        let change = dialoguer::Confirm::new()
            .with_prompt("¿Deseas cambiarlas?")
            .default(false)
            .interact()?;
        if !change {
            return Ok(());
        }
    }

    let client_id = dialoguer::Input::<String>::new()
        .with_prompt("Client ID")
        .interact_text()?;
    let client_secret = dialoguer::Password::new()
        .with_prompt("Client Secret")
        .interact()?;

    let client_id = client_id.trim().to_string();
    if client_id.is_empty() || client_secret.is_empty() {
        bail!("ambas claves son necesarias");
    }

    credentials.client_id = client_id;
    credentials.client_secret = client_secret;
    if credentials.redirect_uri.trim().is_empty() {
        credentials.redirect_uri = "http://localhost:8888/callback".to_string();
    }

    let path = config::save_credentials(&credentials)?;
    println!(
        "{} Credenciales guardadas en {}",
        console::style("✔").green(),
        path.display()
    );

    if let Some(spotdl_config) = config::update_spotdl_config(&credentials)? {
        println!(
            "{} También se actualizó {}",
            console::style("✔").green(),
            spotdl_config.display()
        );
    }

    if config::clear_spotify_cache()? {
        println!(
            "{} Caché antigua de Spotify eliminada.",
            console::style("✔").green()
        );
    }

    println!(
        "\n{}",
        console::style(
            "Opcional: puedes definir ACOUSTID_API_KEY y MUSICBRAINZ_USER_AGENT como variables de entorno."
        )
        .dim()
    );
    Ok(())
}

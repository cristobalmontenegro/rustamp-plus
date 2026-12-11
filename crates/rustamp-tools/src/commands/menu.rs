//! Menú interactivo, equivalente a `menu.sh`.

use anyhow::Result;

use crate::cli::OrganizeBy;
use crate::commands::{self, Ctx};

pub fn run(ctx: &Ctx) -> Result<()> {
    let term = console::Term::stdout();

    loop {
        term.clear_screen()?;
        println!(
            "{}",
            console::style("=============================================").cyan()
        );
        println!(
            "  🎶 {} 🎶",
            console::style("GESTOR DE BIBLIOTECA MUSICAL").yellow().bold()
        );
        println!(
            "{}",
            console::style("=============================================").cyan()
        );
        println!("Ubicación de trabajo: {}\n", ctx.root.display());

        let items = [
            "Renombrar archivos (Artista - Título.mp3)",
            "Completar metadatos (BPM, año, género, carátula)",
            "Buscar duplicados perceptuales",
            "Organizar biblioteca",
            "Descargar música desde Spotify",
            "Configurar credenciales de Spotify",
            "Comprobar dependencias",
            "Salir",
        ];

        let choice = match dialoguer::Select::new()
            .with_prompt("Seleccione una opción")
            .items(&items)
            .default(0)
            .interact_opt()?
        {
            Some(choice) => choice,
            None => break,
        };

        let result = match choice {
            0 => commands::rename::run(ctx),
            1 => commands::complete::run(ctx),
            2 => commands::dedupe::run(ctx, false),
            3 => organize_menu(ctx),
            4 => commands::download::run(ctx, None, None),
            5 => commands::config::run(ctx),
            6 => {
                crate::deps::print_report();
                Ok(())
            }
            _ => break,
        };

        if let Err(error) = result {
            eprintln!("\n{} {error:#}", console::style("❌").red());
        }

        wait_for_enter();
    }

    println!("\n{}", console::style("¡Hasta luego!").green());
    Ok(())
}

fn organize_menu(ctx: &Ctx) -> Result<()> {
    let items = [
        "Por década",
        "Por género",
        "Por BPM",
        "Por artista",
        "Por álbum",
        "Consolidar todos los MP3 en la raíz",
        "Volver",
    ];
    let choice = dialoguer::Select::new()
        .with_prompt("Organizar")
        .items(&items)
        .default(0)
        .interact()?;

    match choice {
        0 => commands::organize::run(ctx, OrganizeBy::Decade),
        1 => commands::organize::run(ctx, OrganizeBy::Genre),
        2 => commands::organize::run(ctx, OrganizeBy::Bpm),
        3 => commands::organize::run(ctx, OrganizeBy::Artist),
        4 => commands::organize::run(ctx, OrganizeBy::Album),
        5 => commands::organize::consolidate(ctx),
        _ => Ok(()),
    }
}

fn wait_for_enter() {
    println!(
        "\n{}",
        console::style("Presiona Enter para volver al menú...").dim()
    );
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
}

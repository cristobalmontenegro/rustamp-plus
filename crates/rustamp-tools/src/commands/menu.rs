//! Menú interactivo, equivalente a `menu.sh`.

use anyhow::Result;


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
            0 => crate::run_planned(ctx, crate::plan::ToolKind::Rename, opts(ctx), ask_apply(ctx)?),
            1 => crate::run_planned(ctx, crate::plan::ToolKind::Complete, opts(ctx), ask_apply(ctx)?),
            2 => crate::run_planned(ctx, crate::plan::ToolKind::Dedupe, opts(ctx), ask_apply(ctx)?),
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
        0 => organize(ctx, crate::plan::OrganizeMode::Decade),
        1 => organize(ctx, crate::plan::OrganizeMode::Genre),
        2 => { println!("Organizar por BPM ya no está disponible."); Ok(()) }
        3 => organize(ctx, crate::plan::OrganizeMode::Artist),
        4 => organize(ctx, crate::plan::OrganizeMode::ArtistAlbum),
        5 => crate::run_planned(ctx, crate::plan::ToolKind::Consolidate, opts(ctx), ask_apply(ctx)?),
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

fn opts(ctx: &Ctx) -> crate::plan::ToolOptions {
    crate::plan::ToolOptions { recursive: ctx.recursive, ..Default::default() }
}

/// En el menú siempre se muestra primero la lista de cambios y luego se
/// pregunta si aplicarlos (con -y solo se simula).
fn ask_apply(ctx: &Ctx) -> Result<bool> {
    Ok(!ctx.yes)
}

fn organize(ctx: &Ctx, mode: crate::plan::OrganizeMode) -> Result<()> {
    let mut o = opts(ctx);
    o.organize = mode;
    crate::run_planned(ctx, crate::plan::ToolKind::Organize, o, ask_apply(ctx)?)
}

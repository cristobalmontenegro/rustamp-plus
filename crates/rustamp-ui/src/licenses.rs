//! "Acerca de / licencias": la licencia de RustAMP+ y el texto completo de
//! las licencias de todo lo que lleva dentro (THIRD-PARTY-LICENSES.txt, que
//! genera scripts/third_party.py y el CI comprueba que esté al día).

use std::path::PathBuf;

const NOTICE: &str = include_str!("../../../NOTICE");
const MIT: &str = include_str!("../../../LICENSE-MIT");
const APACHE: &str = include_str!("../../../LICENSE-APACHE");
const GPL3: &str = include_str!("../../../LICENSES/GPL-3.0.txt");
const OFL: &str = include_str!("../../../LICENSES/OFL-1.1.txt");
const THIRD_PARTY: &str = include_str!("../../../THIRD-PARTY-LICENSES.txt");

/// Todo el texto, listo para mostrar o guardar.
pub fn full_text() -> String {
    let rule = "=".repeat(76);
    format!(
        "RustAMP+ {ver}\nCódigo fuente: https://github.com/cristobalmontenegro/rustamp-plus\n\n\
         {rule}\nAVISOS (NOTICE)\n{rule}\n\n{NOTICE}\n\n\
         {rule}\nLicencia de RustAMP+: MIT OR Apache-2.0 (a elección)\n{rule}\n\n{MIT}\n\n{APACHE}\n\n\
         {rule}\nFuente Silkscreen: SIL Open Font License 1.1\n{rule}\n\n{OFL}\n\n\
         {THIRD_PARTY}\n\n\
         {rule}\nGNU General Public License v3 (la LGPL-3.0 de LAME se apoya en ella)\n{rule}\n\n{GPL3}\n",
        ver = env!("CARGO_PKG_VERSION"),
    )
}

/// Escribe el texto en la carpeta de configuración y lo abre con el visor
/// del sistema. Devuelve la ruta.
pub fn show() -> std::io::Result<PathBuf> {
    let path = rustamp_core::config::AppConfig::config_dir().join("licenses.txt");
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = full_text();
    if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
        std::fs::write(&path, text)?;
    }
    crate::reveal::open_file(&path)?;
    Ok(path)
}

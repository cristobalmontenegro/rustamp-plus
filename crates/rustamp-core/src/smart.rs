//! Playlists inteligentes con reglas propias: se guardan, se editan y se
//! rehacen solas cuando cambia la biblioteca, el análisis o las escuchas.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Field {
    Bpm,
    Key,
    Genre,
    Year,
    Artist,
    Loudness,
    Duration,
    PlayCount,
    LastPlayed,
    DateAdded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Op {
    Is,
    IsNot,
    Contains,
    AtLeast,
    AtMost,
    Between,
    /// Tonalidad que mezcla (rueda Camelot).
    MixesWith,
    InLastDays,
    NotInLastDays,
    Never,
}

impl Field {
    pub const ALL: [Field; 10] = [
        Field::Bpm,
        Field::Key,
        Field::Genre,
        Field::Year,
        Field::Artist,
        Field::Loudness,
        Field::Duration,
        Field::PlayCount,
        Field::LastPlayed,
        Field::DateAdded,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Field::Bpm => "BPM",
            Field::Key => "Tonalidad",
            Field::Genre => "Género",
            Field::Year => "Año",
            Field::Artist => "Artista",
            Field::Loudness => "Volumen (LUFS)",
            Field::Duration => "Duración (min)",
            Field::PlayCount => "Reproducciones",
            Field::LastPlayed => "Última escucha",
            Field::DateAdded => "Añadida",
        }
    }

    /// Operadores que tienen sentido para el campo (el primero es el de por defecto).
    pub fn ops(self) -> &'static [Op] {
        match self {
            Field::Bpm | Field::Loudness | Field::Duration => &[Op::Between, Op::AtLeast, Op::AtMost],
            Field::Year => &[Op::Between, Op::Is, Op::AtLeast, Op::AtMost],
            Field::Key => &[Op::MixesWith, Op::Is, Op::IsNot],
            Field::Genre | Field::Artist => &[Op::Contains, Op::Is, Op::IsNot],
            Field::PlayCount => &[Op::AtLeast, Op::AtMost, Op::Is],
            Field::LastPlayed => &[Op::InLastDays, Op::NotInLastDays, Op::Never],
            Field::DateAdded => &[Op::InLastDays, Op::NotInLastDays],
        }
    }

    /// Ejemplo para la casilla vacía (se ve como "ej. …", no como un valor).
    pub fn hint(self) -> &'static str {
        match self {
            Field::Bpm => "ej. 120",
            Field::Key => "ej. 8A",
            Field::Genre => "escribe, p. ej. rock",
            Field::Year => "ej. 1990",
            Field::Artist => "escribe un nombre",
            Field::Loudness => "ej. -14",
            Field::Duration => "ej. 4",
            Field::PlayCount => "ej. 3",
            Field::LastPlayed | Field::DateAdded => "ej. 30",
        }
    }

    /// Campo de números: (mínimo, máximo, paso) para la barra.
    pub fn range(self) -> Option<(f64, f64, f64)> {
        match self {
            Field::Bpm => Some((60.0, 200.0, 1.0)),
            Field::Year => Some((1950.0, 2030.0, 1.0)),
            Field::Loudness => Some((-30.0, -3.0, 0.5)),
            Field::Duration => Some((0.0, 15.0, 0.5)),
            Field::PlayCount => Some((0.0, 50.0, 1.0)),
            Field::LastPlayed | Field::DateAdded => Some((1.0, 365.0, 1.0)),
            Field::Key | Field::Genre | Field::Artist => None,
        }
    }

    /// Valores con los que empieza una regla nueva, para que la vista previa
    /// muestre algo enseguida. Texto libre (género, artista) empieza vacío.
    pub fn defaults(self, op: Op) -> (&'static str, &'static str) {
        match (self, op) {
            (Field::Bpm, Op::Between) => ("100", "130"),
            (Field::Bpm, _) => ("120", ""),
            (Field::Year, Op::Between) => ("1990", "1999"),
            (Field::Year, _) => ("2000", ""),
            (Field::Loudness, Op::Between) => ("-16", "-8"),
            (Field::Loudness, _) => ("-14", ""),
            (Field::Duration, Op::Between) => ("3", "5"),
            (Field::Duration, _) => ("4", ""),
            (Field::PlayCount, _) => ("1", ""),
            (Field::LastPlayed | Field::DateAdded, _) => ("30", ""),
            (Field::Key, _) => ("8A", ""),
            (Field::Genre | Field::Artist, _) => ("", ""),
        }
    }

    /// ¿Necesita el análisis de audio?
    pub fn needs_analysis(self) -> bool {
        matches!(self, Field::Bpm | Field::Key | Field::Loudness)
    }
}

impl Op {
    pub fn label(self) -> &'static str {
        match self {
            Op::Is => "es",
            Op::IsNot => "no es",
            Op::Contains => "contiene",
            Op::AtLeast => "al menos",
            Op::AtMost => "como mucho",
            Op::Between => "entre",
            Op::MixesWith => "mezcla con",
            Op::InLastDays => "en los últimos (días)",
            Op::NotInLastDays => "no en los últimos (días)",
            Op::Never => "nunca",
        }
    }

    pub fn values(self) -> usize {
        match self {
            Op::Between => 2,
            Op::Never => 0,
            _ => 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    pub field: Field,
    pub op: Op,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub value2: String,
}

impl Rule {
    pub fn new(field: Field) -> Self {
        let op = field.ops()[0];
        let (a, b) = field.defaults(op);
        Self { field, op, value: a.to_string(), value2: b.to_string() }
    }

    /// Cambia el campo; el operador y los valores vuelven a los de por defecto.
    pub fn set_field(&mut self, field: Field) {
        if field != self.field {
            *self = Rule::new(field);
        }
    }

    /// Cambia el operador; completa el segundo valor si "entre" lo necesita.
    pub fn set_op(&mut self, op: Op) {
        if !self.field.ops().contains(&op) || op == self.op {
            return;
        }
        self.op = op;
        let (a, b) = self.field.defaults(op);
        if self.value.trim().is_empty() {
            self.value = a.to_string();
        }
        if op.values() >= 2 && self.value2.trim().is_empty() {
            // Un rango razonable a partir del primer valor.
            self.value2 = match (self.field.range(), self.value.trim().replace(',', ".").parse::<f64>()) {
                (Some((_, max, step)), Ok(v)) => {
                    let span = ((max - v) / 4.0).max(step);
                    fmt_num((v + span).min(max), step)
                }
                _ => b.to_string(),
            };
        }
    }

    /// Siguiente campo (el operador vuelve al de por defecto).
    pub fn cycle_field(&mut self, back: bool) {
        let all = Field::ALL;
        let i = all.iter().position(|f| *f == self.field).unwrap_or(0);
        let n = all.len();
        self.field = all[if back { (i + n - 1) % n } else { (i + 1) % n }];
        self.op = self.field.ops()[0];
    }

    pub fn cycle_op(&mut self, back: bool) {
        let ops = self.field.ops();
        let i = ops.iter().position(|o| *o == self.op).unwrap_or(0);
        let n = ops.len();
        self.op = ops[if back { (i + n - 1) % n } else { (i + 1) % n }];
    }

    /// ¿Le faltan valores? (una regla incompleta no filtra nada).
    pub fn incomplete(&self) -> bool {
        match self.op.values() {
            0 => false,
            1 => self.value.trim().is_empty(),
            _ => self.value.trim().is_empty() || self.value2.trim().is_empty(),
        }
    }

    /// `None` = a la pista le falta el dato (p. ej. sin analizar).
    pub fn matches(&self, f: &Facts, now: u64) -> Option<bool> {
        if self.incomplete() {
            return Some(true);
        }
        let num = |s: &str| s.trim().replace(',', ".").parse::<f64>().ok();
        let a = num(&self.value);
        let b = num(&self.value2);
        let range = |x: f64| -> bool {
            match self.op {
                Op::Is => a.is_some_and(|a| (x - a).abs() < 0.5),
                Op::IsNot => a.is_some_and(|a| (x - a).abs() >= 0.5),
                Op::AtLeast => a.is_some_and(|a| x >= a),
                Op::AtMost => a.is_some_and(|a| x <= a),
                Op::Between => match (a, b) {
                    (Some(a), Some(b)) => x >= a.min(b) && x <= a.max(b),
                    _ => false,
                },
                _ => false,
            }
        };
        let text = |x: &str| -> bool {
            let x = x.to_lowercase();
            let v = self.value.trim().to_lowercase();
            match self.op {
                Op::Contains => x.contains(&v),
                Op::Is => x == v,
                Op::IsNot => x != v,
                _ => false,
            }
        };
        let days = |when: Option<u64>| -> bool {
            let within = |t: u64| a.is_some_and(|d| now.saturating_sub(t) as f64 <= d * 86_400.0);
            match self.op {
                Op::InLastDays => when.is_some_and(within),
                Op::NotInLastDays => !when.is_some_and(within),
                Op::Never => when.is_none(),
                _ => false,
            }
        };
        Some(match self.field {
            Field::Bpm => range(f.bpm?),
            Field::Loudness => range(f.lufs?),
            Field::Duration => range(f.duration_s? / 60.0),
            Field::Year => range(f.year? as f64),
            Field::PlayCount => range(f.play_count as f64),
            Field::Key => {
                let k = f.key.as_deref()?;
                let v = self.value.trim().to_uppercase();
                match self.op {
                    Op::Is => k.eq_ignore_ascii_case(&v),
                    Op::IsNot => !k.eq_ignore_ascii_case(&v),
                    _ => camelot_compatible(&v, k),
                }
            }
            Field::Genre => {
                // Si no tiene género, "no es" se cumple; el resto no.
                match f.genre.as_deref() {
                    Some(g) => text(g),
                    None => self.op == Op::IsNot,
                }
            }
            Field::Artist => match f.artist.as_deref() {
                Some(g) => text(g),
                None => self.op == Op::IsNot,
            },
            Field::LastPlayed => days(f.last_played),
            Field::DateAdded => days(f.added),
        })
    }
}

/// Datos de una pista para evaluar las reglas.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Facts {
    pub bpm: Option<f64>,
    pub key: Option<String>,
    pub genre: Option<String>,
    pub year: Option<i32>,
    pub artist: Option<String>,
    pub lufs: Option<f64>,
    pub duration_s: Option<f64>,
    pub play_count: u32,
    pub last_played: Option<u64>,
    pub added: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SmartPlaylist {
    pub name: String,
    /// true = todas las reglas (Y); false = alguna (O).
    pub match_all: bool,
    pub rules: Vec<Rule>,
}

impl Default for SmartPlaylist {
    fn default() -> Self {
        Self { name: String::new(), match_all: true, rules: vec![Rule::new(Field::Bpm)] }
    }
}

/// Resultado de evaluar una pista.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Yes,
    No,
    /// No se puede decidir: falta el dato (sin analizar).
    NoData,
}

impl SmartPlaylist {
    pub fn active_rules(&self) -> impl Iterator<Item = &Rule> {
        self.rules.iter().filter(|r| !r.incomplete())
    }

    pub fn evaluate(&self, f: &Facts, now: u64) -> Verdict {
        let mut any_rule = false;
        let mut missing = false;
        let mut any_yes = false;
        let mut all_yes = true;
        for r in self.active_rules() {
            any_rule = true;
            match r.matches(f, now) {
                Some(true) => any_yes = true,
                Some(false) => all_yes = false,
                None => {
                    missing = true;
                    all_yes = false;
                }
            }
        }
        if !any_rule {
            return Verdict::No;
        }
        let ok = if self.match_all { all_yes } else { any_yes };
        if ok {
            Verdict::Yes
        } else if missing && (self.match_all || !any_yes) {
            Verdict::NoData
        } else {
            Verdict::No
        }
    }

    /// Texto corto: "BPM entre 120 y 128 · Y · Género contiene rock".
    pub fn summary(&self) -> String {
        let parts: Vec<String> = self
            .active_rules()
            .map(|r| match r.op.values() {
                0 => format!("{} {}", r.field.label(), r.op.label()),
                1 => format!("{} {} {}", r.field.label(), r.op.label(), r.value.trim()),
                _ => format!("{} {} {} y {}", r.field.label(), r.op.label(), r.value.trim(), r.value2.trim()),
            })
            .collect();
        if parts.is_empty() {
            return "sin reglas".into();
        }
        parts.join(if self.match_all { " · Y · " } else { " · O · " })
    }
}

/// Tonalidades que mezclan bien (rueda Camelot): la misma, ±1 número con
/// la misma letra, o el mismo número con la otra letra.
/// Las 24 tonalidades de la rueda Camelot (A = menor, B = mayor).
pub const CAMELOT_KEYS: [&str; 24] = [
    "1A", "2A", "3A", "4A", "5A", "6A", "7A", "8A", "9A", "10A", "11A", "12A", "1B", "2B", "3B", "4B", "5B", "6B",
    "7B", "8B", "9B", "10B", "11B", "12B",
];

/// Número para una casilla: sin decimales si el paso es entero.
pub fn fmt_num(v: f64, step: f64) -> String {
    if step >= 1.0 {
        format!("{}", v.round() as i64)
    } else {
        let r = (v / step).round() * step;
        let t = format!("{r:.1}");
        t.trim_end_matches(".0").to_string()
    }
}

pub fn camelot_compatible(a: &str, b: &str) -> bool {
    let parse = |c: &str| -> Option<(i32, char)> {
        let c = c.trim().to_uppercase();
        let letter = c.chars().last()?;
        if letter != 'A' && letter != 'B' {
            return None;
        }
        let n: i32 = c[..c.len() - 1].parse().ok()?;
        (1..=12).contains(&n).then_some((n, letter))
    };
    let (Some((na, la)), Some((nb, lb))) = (parse(a), parse(b)) else {
        return false;
    };
    if la == lb {
        let d = (na - nb).rem_euclid(12);
        d == 0 || d == 1 || d == 11
    } else {
        na == nb
    }
}

/// Las playlists inteligentes guardadas.
pub fn store_path() -> PathBuf {
    crate::config::AppConfig::config_dir().join("smart_playlists.json")
}

pub fn load_from(path: &Path) -> Vec<SmartPlaylist> {
    std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save_to(path: &Path, list: &[SmartPlaylist]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.part");
    std::fs::write(&tmp, serde_json::to_vec_pretty(list).map_err(std::io::Error::other)?)?;
    std::fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(field: Field, op: Op, v: &str, v2: &str) -> Rule {
        Rule { field, op, value: v.into(), value2: v2.into() }
    }

    fn facts() -> Facts {
        Facts {
            bpm: Some(124.0),
            key: Some("8A".into()),
            genre: Some("Indie Rock".into()),
            year: Some(1998),
            artist: Some("Band".into()),
            lufs: Some(-9.5),
            duration_s: Some(245.0),
            play_count: 3,
            last_played: Some(10_000_000 - 2 * 86_400),
            added: Some(10_000_000 - 40 * 86_400),
        }
    }

    #[test]
    fn rules_cover_every_field() {
        let f = facts();
        let now = 10_000_000;
        let yes = [
            rule(Field::Bpm, Op::Between, "120", "128"),
            rule(Field::Key, Op::MixesWith, "9A", ""),
            rule(Field::Key, Op::Is, "8a", ""),
            rule(Field::Genre, Op::Contains, "rock", ""),
            rule(Field::Year, Op::Between, "1990", "1999"),
            rule(Field::Artist, Op::Is, "band", ""),
            rule(Field::Loudness, Op::AtLeast, "-12", ""),
            rule(Field::Duration, Op::AtMost, "5", ""),
            rule(Field::PlayCount, Op::AtLeast, "3", ""),
            rule(Field::LastPlayed, Op::InLastDays, "7", ""),
            rule(Field::DateAdded, Op::NotInLastDays, "30", ""),
        ];
        for r in &yes {
            assert_eq!(r.matches(&f, now), Some(true), "{r:?}");
        }
        assert_eq!(rule(Field::Key, Op::MixesWith, "3B", "").matches(&f, now), Some(false));
        assert_eq!(rule(Field::LastPlayed, Op::Never, "", "").matches(&f, now), Some(false));
        let unanalyzed = Facts { bpm: None, ..facts() };
        assert_eq!(rule(Field::Bpm, Op::AtLeast, "100", "").matches(&unanalyzed, now), None);
    }

    #[test]
    fn and_or_and_missing_data() {
        let now = 10_000_000;
        let mut sp = SmartPlaylist {
            name: "x".into(),
            match_all: true,
            rules: vec![rule(Field::Bpm, Op::AtLeast, "130", ""), rule(Field::Genre, Op::Contains, "rock", "")],
        };
        assert_eq!(sp.evaluate(&facts(), now), Verdict::No);
        sp.match_all = false;
        assert_eq!(sp.evaluate(&facts(), now), Verdict::Yes);
        let unanalyzed = Facts { bpm: None, genre: Some("pop".into()), ..facts() };
        assert_eq!(sp.evaluate(&unanalyzed, now), Verdict::NoData);
        // Una regla a medio escribir no filtra; sin reglas no entra nada.
        sp.rules.push(rule(Field::Year, Op::Between, "1990", ""));
        assert_eq!(sp.evaluate(&facts(), now), Verdict::Yes);
        sp.rules.clear();
        assert_eq!(sp.evaluate(&facts(), now), Verdict::No);
    }

    #[test]
    fn saved_and_loaded() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("s.json");
        let list = vec![SmartPlaylist { name: "Run".into(), ..Default::default() }];
        save_to(&p, &list).unwrap();
        assert_eq!(load_from(&p), list);
        assert!(load_from(&dir.path().join("none.json")).is_empty());
    }

    #[test]
    fn camelot_neighbours_mix() {
        assert!(camelot_compatible("8A", "8A"));
        assert!(camelot_compatible("8A", "9A"));
        assert!(camelot_compatible("12B", "1B"));
        assert!(camelot_compatible("8A", "8B"));
        assert!(!camelot_compatible("8A", "10A"));
        assert!(!camelot_compatible("8A", "9B"));
    }
}

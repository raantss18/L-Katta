//! Émulation d'un terminal (alacritty_terminal) : des octets écrits par une commande deviennent
//! des cases colorées pour la carte du terminal. Le bureau la nourrit du journal d'une commande
//! d'ici (src/console.rs) ; Android, du journal recopié d'un ordinateur lié.

use std::sync::OnceLock;

use alacritty_terminal::Term;
use alacritty_terminal::event::VoidListener;
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::term::Config as TermConfig;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::test::TermSize;
use alacritty_terminal::vte::ansi::{Color, NamedColor, Processor};

use crate::terminal::{Case, Question, Teinte};

/// L'écran d'un terminal et son historique (3 000 lignes).
pub struct Emulation {
    term: Term<VoidListener>,
    parser: Processor,
    pub cols: usize,
    pub lignes: usize,
}

impl Emulation {
    pub fn new(cols: usize, lignes: usize) -> Emulation {
        let cfg = TermConfig { scrolling_history: 3000, ..Default::default() };
        Emulation { term: Term::new(cfg, &TermSize::new(cols, lignes), VoidListener), parser: Processor::new(), cols, lignes }
    }

    /// Ce que la commande vient d'écrire.
    pub fn avancer(&mut self, octets: &[u8]) {
        self.parser.advance(&mut self.term, octets);
    }

    pub fn redimensionner(&mut self, cols: usize, lignes: usize) {
        self.cols = cols;
        self.lignes = lignes;
        self.term.resize(TermSize::new(cols, lignes));
    }

    /// Revient en bas pour voir la suite.
    pub fn en_bas(&mut self) {
        self.term.scroll_display(Scroll::Bottom);
    }

    pub fn defiler(&mut self, lignes: i32) {
        self.term.scroll_display(Scroll::Delta(lignes));
    }

    pub fn defilee(&self) -> bool {
        self.term.grid().display_offset() > 0
    }

    /// Cases visibles, ligne par ligne, et position du curseur (ligne, colonne) s'il se voit
    /// (`en_cours` : la commande tourne encore).
    pub fn ecran(&self, en_cours: bool) -> (Vec<Vec<Case>>, Option<(usize, usize)>) {
        let g = self.term.grid();
        let off = g.display_offset();
        let mut l = vec![vec![Case { c: ' ', fg: Teinte::Defaut, bg: Teinte::Defaut, gras: false, large: false }; self.cols]; self.lignes];
        for ind in g.display_iter() {
            let y = (ind.point.line.0 + off as i32) as usize;
            let x = ind.point.column.0;
            if y >= self.lignes || x >= self.cols {
                continue;
            }
            let cell = ind.cell;
            if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                l[y][x].c = '\0';
                continue;
            }
            let (mut fg, mut bg) = (teinte(cell.fg), teinte(cell.bg));
            if cell.flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
                if fg == Teinte::Defaut {
                    fg = Teinte::Ansi(0);
                }
                if bg == Teinte::Defaut {
                    bg = Teinte::Ansi(7);
                }
            }
            l[y][x] = Case { c: if cell.c == '\t' { ' ' } else { cell.c }, fg, bg, gras: cell.flags.contains(Flags::BOLD), large: cell.flags.contains(Flags::WIDE_CHAR) };
        }
        let cur = self.term.grid().cursor.point;
        let y = cur.line.0 + off as i32;
        let curseur = (en_cours && off == 0 && (0..self.lignes as i32).contains(&y)).then_some((y as usize, cur.column.0.min(self.cols - 1)));
        (l, curseur)
    }

    /// Texte visible (lecteur d'écran, outil de lecture).
    pub fn texte_visible(&self) -> String {
        let (l, _) = self.ecran(false);
        let mut v: Vec<String> = l.iter().map(|r| r.iter().filter(|c| c.c != '\0').map(|c| c.c).collect::<String>().trim_end().to_string()).collect();
        while v.last().is_some_and(String::is_empty) {
            v.pop();
        }
        v.join("\n")
    }

    /// Ligne où se trouve le curseur (question en cours, invite de mot de passe).
    pub fn ligne_curseur(&self) -> String {
        let g = self.term.grid();
        let p = g.cursor.point;
        let row = &g[p.line];
        (0..g.columns()).map(|x| row[alacritty_terminal::index::Column(x)].c).collect::<String>().trim_end().to_string()
    }
}

/// Question fermée à la fin d'une ligne (« [O/n] », « (y/N) »).
pub fn question(ligne: &str) -> Option<Question> {
    static RE: OnceLock<regex_lite::Regex> = OnceLock::new();
    let re = RE.get_or_init(|| regex_lite::Regex::new(r"[\[(]\s*([A-Za-zÀ-ÿ])\s*/\s*([A-Za-zÀ-ÿ])\s*[\])]\s*[:?]?\s*$").expect("regex"));
    let c = re.captures(ligne.trim_end())?;
    let (a, b) = (c[1].to_string(), c[2].to_string());
    let defaut_oui = match (a.chars().all(char::is_uppercase), b.chars().all(char::is_uppercase)) {
        (true, false) => Some(true),
        (false, true) => Some(false),
        _ => None,
    };
    Some(Question { oui: a.to_lowercase(), non: b.to_lowercase(), defaut_oui })
}

/// Une invite de mot de passe à la dernière ligne (repli quand le terminal ne se laisse pas lire).
pub fn invite_mot_de_passe(ligne: &str) -> bool {
    let l = ligne.trim_end().to_lowercase();
    let mots = ["password", "mot de passe", "passwort", "contraseña", "senha", "passphrase", "teny miafina"];
    (l.ends_with(':') || l.ends_with(": ")) && mots.iter().any(|m| l.contains(m))
}

fn teinte(c: Color) -> Teinte {
    match c {
        Color::Named(n) => match n as usize {
            i @ 0..=15 => Teinte::Ansi(i as u8),
            _ => match n {
                NamedColor::DimBlack => Teinte::Ansi(8),
                NamedColor::DimRed => Teinte::Ansi(1),
                NamedColor::DimGreen => Teinte::Ansi(2),
                NamedColor::DimYellow => Teinte::Ansi(3),
                NamedColor::DimBlue => Teinte::Ansi(4),
                NamedColor::DimMagenta => Teinte::Ansi(5),
                NamedColor::DimCyan => Teinte::Ansi(6),
                NamedColor::DimWhite => Teinte::Ansi(7),
                _ => Teinte::Defaut,
            },
        },
        Color::Spec(r) => Teinte::Rgb(r.r, r.g, r.b),
        Color::Indexed(i) if i < 16 => Teinte::Ansi(i),
        Color::Indexed(i) if i >= 232 => {
            let v = 8 + (i - 232) * 10;
            Teinte::Rgb(v, v, v)
        }
        Color::Indexed(i) => {
            let i = i - 16;
            let k = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            Teinte::Rgb(k(i / 36), k((i / 6) % 6), k(i % 6))
        }
    }
}

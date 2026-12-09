//! Terminal de la bulle, vu par le dessin : cases colorées, question fermée, boutons. La
//! commande elle-même vit dans la plateforme (bureau : src/console.rs, sous `script`), qui
//! remplit le trait [`Terminal`].

use std::path::PathBuf;
use std::sync::atomic::Ordering;

/// Ce que le dessin lit d'un terminal.
pub trait Terminal {
    /// Commande affichée dans l'en-tête.
    fn titre(&self) -> &str;
    /// Code de sortie (`None` : en cours ; -1 : arrêté en route).
    fn code(&self) -> Option<i32>;
    fn cols(&self) -> usize;
    fn lignes(&self) -> usize;
    /// Le clavier va au terminal.
    fn focus(&self) -> bool;
    /// Carte repliée en une ligne.
    fn reduite(&self) -> bool;
    /// Petits points de l'animation « en cours ».
    fn points(&self) -> usize;
    /// Compteur des changements de l'écran (le calque n'est redessiné que s'il bouge).
    fn change(&self) -> u64;
    fn en_cours(&self) -> bool;
    /// La commande attend un mot de passe (écho coupé).
    fn mot_de_passe(&self) -> bool;
    /// Question fermée de la dernière ligne, s'il y en a une.
    fn question(&self) -> Option<Question>;
    /// L'affichage est remonté dans l'historique.
    fn defilee(&self) -> bool;
    /// Cases visibles (lignes × colonnes) et curseur.
    fn ecran(&self) -> (Vec<Vec<Case>>, Option<(usize, usize)>);
}

/// Un bouton de la carte du terminal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Act {
    Copier,
    Reduire,
    Afficher,
    Fermer,
    /// Ctrl+C.
    Interrompre,
    /// Réponse à la question fermée (true = oui).
    Repondre(bool),
    /// Clic dans le terminal : le clavier y va.
    Focus,
    /// Texte plus grand ou plus petit.
    Plus,
    Moins,
}

/// Couleur d'une case, à accorder au thème par le dessin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Teinte {
    Defaut,
    /// Couleur ANSI 0..15.
    Ansi(u8),
    Rgb(u8, u8, u8),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Case {
    pub c: char,
    pub fg: Teinte,
    pub bg: Teinte,
    pub gras: bool,
    pub large: bool,
}

/// Question fermée vue à la dernière ligne (« [O/n] », « (y/N) ») : ce que chaque bouton tape.
#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    pub oui: String,
    pub non: String,
    /// Réponse par défaut (la lettre en majuscule) : true = oui.
    pub defaut_oui: Option<bool>,
}

static ZOOM: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn zoom_file() -> PathBuf {
    lkatta_coeur::paths::data_dir().join("console").join("taille")
}

/// Facteur de taille du texte du terminal (0,8 à 1,8), gardé d'une fois sur l'autre.
pub fn facteur() -> f32 {
    let z = ZOOM.load(Ordering::Relaxed);
    if z != 0 {
        return f32::from_bits(z);
    }
    let f = std::fs::read_to_string(zoom_file()).ok().and_then(|s| s.trim().parse::<f32>().ok()).unwrap_or(1.0).clamp(0.8, 1.8);
    ZOOM.store(f.to_bits(), Ordering::Relaxed);
    f
}

pub fn zoom(d: f32) {
    let f = ((facteur() + d) * 10.0).round() / 10.0;
    let f = f.clamp(0.8, 1.8);
    ZOOM.store(f.to_bits(), Ordering::Relaxed);
    let _ = std::fs::create_dir_all(lkatta_coeur::paths::data_dir().join("console"));
    let _ = std::fs::write(zoom_file(), f.to_string());
}


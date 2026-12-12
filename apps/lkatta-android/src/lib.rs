//! L Katta sur Android (docs/ANDROID.md, étape 6b) : la bulle du bureau, dessinée par
//! lkatta-bulle dans une image que la coquille Java affiche, et la discussion avec le moteur
//! gratuit du cœur. La coquille Java (android/) appelle `jni.rs`.

#[macro_use]
extern crate lkatta_coeur;

pub mod avis;
pub mod bord;
pub mod discussion;
pub mod ecoute;
pub mod ecran;
pub mod fichiers;
pub mod hote;
pub mod jni;
pub mod liaison;
pub mod maj;
pub mod qr;
pub mod terminal;
pub mod sorties;

use std::path::PathBuf;
use std::sync::OnceLock;

/// Langue d'Android (« fr », « en »…), pour le réglage « Comme le système ».
static LANGUE_SYSTEME: OnceLock<String> = OnceLock::new();

/// Fichiers joints copiés par Java depuis le sélecteur d'Android (vidé à chaque démarrage).
static PIECES: OnceLock<PathBuf> = OnceLock::new();

pub fn dossier_pieces() -> PathBuf {
    PIECES.get().cloned().unwrap_or_else(|| std::env::temp_dir().join("lkatta-pieces"))
}

/// Règle la langue : celle choisie dans les réglages, sinon celle d'Android.
pub fn regler_langue(choix: &str) {
    let l = match choix.trim() {
        "" | "auto" => LANGUE_SYSTEME.get().map(String::as_str).unwrap_or("fr"),
        l => l,
    };
    lkatta_coeur::lang::regler(if l.starts_with("fr") { "fr" } else { "en" });
}

/// Installe l'hôte Android (dossiers de l'app) et règle la langue.
pub fn demarrer(dossier: PathBuf, langue: &str) {
    let _ = std::fs::create_dir_all(dossier.join("config"));
    let _ = std::fs::create_dir_all(dossier.join("donnees"));
    let pieces = dossier.join("pieces");
    let _ = std::fs::remove_dir_all(&pieces);
    let _ = PIECES.set(pieces);
    let _ = LANGUE_SYSTEME.set(langue.to_string());
    lkatta_coeur::hote::installer(Box::new(hote::Android { dossier }));
    let cfg = lkatta_coeur::config::Config::load();
    regler_langue(&cfg.langue);
    maj::nettoyer();
    // Catalogue des modèles gratuits : rafraîchi en arrière-plan s'il a plus de 12 h (comme
    // le démon du bureau), pour que la première question ne l'attende pas.
    if !cfg!(test) {
        std::thread::spawn(lkatta_coeur::moteur::refresh_if_old);
    }
}

/// Essais : un hôte dans un dossier temporaire (jamais les données de la personne).
#[cfg(test)]
pub(crate) mod essai {
    use std::sync::OnceLock;

    /// Les essais qui touchent à un état commun au processus (journal des notifications)
    /// passent un par un.
    pub fn seul() -> std::sync::MutexGuard<'static, ()> {
        static VERROU: std::sync::Mutex<()> = std::sync::Mutex::new(());
        VERROU.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn hote() {
        static FAIT: OnceLock<()> = OnceLock::new();
        FAIT.get_or_init(|| {
            let d = std::env::temp_dir().join(format!("lkatta-android-essai-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            super::demarrer(d, "fr");
        });
    }
}

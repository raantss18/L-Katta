//! L Katta sur Android (docs/ANDROID.md, étape 6b) : la bulle du bureau, dessinée par
//! lkatta-bulle dans une image que la coquille Java affiche, et la discussion avec le moteur
//! gratuit du cœur. La coquille Java (android/) appelle `jni.rs`.

#[macro_use]
extern crate lkatta_coeur;

pub mod discussion;
pub mod ecran;
pub mod hote;
pub mod jni;
pub mod sorties;

use std::path::PathBuf;

/// Installe l'hôte Android (dossiers de l'app) et règle la langue.
pub fn demarrer(dossier: PathBuf, langue: &str) {
    let _ = std::fs::create_dir_all(dossier.join("config"));
    let _ = std::fs::create_dir_all(dossier.join("donnees"));
    lkatta_coeur::hote::installer(Box::new(hote::Android { dossier }));
    let cfg = lkatta_coeur::config::Config::load();
    // Réglage de la personne, sinon la langue d'Android.
    let l = if cfg.langue.trim().is_empty() || cfg.langue == "auto" { langue } else { cfg.langue.as_str() };
    lkatta_coeur::lang::regler(if l.starts_with("fr") { "fr" } else if l == "auto" { "auto" } else { "en" });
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

    pub fn hote() {
        static FAIT: OnceLock<()> = OnceLock::new();
        FAIT.get_or_init(|| {
            let d = std::env::temp_dir().join(format!("lkatta-android-essai-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            super::demarrer(d, "fr");
        });
    }
}

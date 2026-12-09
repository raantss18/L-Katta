//! Ce que le cœur demande à la machine qui le porte.
//!
//! Le bureau Linux n'a rien à installer : sans hôte, les chemins suivent XDG comme avant.
//! L'app Android installe le sien au démarrage (dossiers de l'app, presse-papiers, Keystore,
//! ouverture d'une adresse), rempli par JNI.

use std::path::PathBuf;
use std::sync::OnceLock;

pub trait Hote: Send + Sync {
    /// Dossier des réglages (`config.toml`, règles, consignes).
    fn dossier_config(&self) -> PathBuf;
    /// Dossier des données (fils, rappels, index, liaison).
    fn dossier_donnees(&self) -> PathBuf;
    /// Dossier des sockets et verrous, vidé au redémarrage si la plateforme en a un.
    fn dossier_execution(&self) -> PathBuf {
        self.dossier_donnees().join("run")
    }
    /// Dossier personnel : point de départ de `~` et des chemins relatifs.
    fn dossier_personnel(&self) -> PathBuf;
    /// Texte du presse-papiers, s'il y en a un (jamais gardé s'il ressemble à un secret).
    fn presse_papiers(&self) -> Option<String> {
        None
    }
    /// Ouvre une adresse ou un fichier avec l'application prévue ; `false` si rien ne l'a pris.
    fn ouvrir(&self, _adresse: &str) -> bool {
        false
    }
    /// Lit un secret rangé par L Katta (trousseau du bureau, Keystore d'Android).
    fn secret(&self, _cle: &str) -> Option<String> {
        None
    }
    /// Range un secret ; `false` si la plateforme n'a pas pu le garder.
    fn ranger_secret(&self, _cle: &str, _valeur: &str) -> bool {
        false
    }
}

static HOTE: OnceLock<Box<dyn Hote>> = OnceLock::new();

/// Installe l'hôte, une fois, avant tout le reste. Rend `false` s'il y en avait déjà un.
pub fn installer(h: Box<dyn Hote>) -> bool {
    HOTE.set(h).is_ok()
}

/// L'hôte installé, s'il y en a un.
pub fn actuel() -> Option<&'static dyn Hote> {
    HOTE.get().map(|b| b.as_ref())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Essai;
    impl Hote for Essai {
        fn dossier_config(&self) -> PathBuf {
            PathBuf::from("/essai/reglages")
        }
        fn dossier_donnees(&self) -> PathBuf {
            PathBuf::from("/essai/donnees")
        }
        fn dossier_personnel(&self) -> PathBuf {
            PathBuf::from("/essai/maison")
        }
    }

    /// Le seul essai du cœur qui installe un hôte : les chemins suivent alors l'hôte.
    #[test]
    fn les_chemins_suivent_l_hote() {
        assert!(installer(Box::new(Essai)));
        assert!(!installer(Box::new(Essai)), "un seul hôte");
        assert_eq!(crate::paths::config_file(), PathBuf::from("/essai/reglages/config.toml"));
        assert_eq!(crate::paths::reminders_file(), PathBuf::from("/essai/donnees/rappels.json"));
        assert_eq!(crate::paths::socket_file(), PathBuf::from("/essai/donnees/run/lkatta.sock"));
        assert_eq!(crate::paths::expand("~/notes"), PathBuf::from("/essai/maison/notes"));
        let h = actuel().unwrap();
        assert!(h.presse_papiers().is_none() && !h.ouvrir("https://exemple.org") && h.secret("x").is_none());
    }
}

//! Ce que le cœur demande à la machine qui le porte.
//!
//! Chaque méthode est facultative : sans réponse de l'hôte, le cœur fait comme sous Linux
//! (XDG, PATH). Le bureau n'installe que ce qui change dans le Flatpak (src/hote.rs).
//! L'app Android installe le sien au démarrage (dossiers de l'app, presse-papiers, Keystore,
//! ouverture d'une adresse), rempli par JNI.

use std::path::PathBuf;
use std::sync::OnceLock;

pub trait Hote: Send + Sync {
    /// Dossier des réglages (`config.toml`, règles, consignes) ; `None` : XDG.
    fn dossier_config(&self) -> Option<PathBuf> {
        None
    }
    /// Dossier des données (fils, rappels, index, liaison) ; `None` : XDG.
    fn dossier_donnees(&self) -> Option<PathBuf> {
        None
    }
    /// Dossier des sockets et verrous ; `None` : XDG_RUNTIME_DIR, sinon le dossier des données.
    fn dossier_execution(&self) -> Option<PathBuf> {
        self.dossier_donnees().map(|d| d.join("run"))
    }
    /// Dossier personnel : point de départ de `~` et des chemins relatifs ; `None` : $HOME.
    fn dossier_personnel(&self) -> Option<PathBuf> {
        None
    }
    /// Chemin réel d'un fichier système (`/etc/passwd`…) vu depuis un bac à sable ; `None` : tel quel.
    fn fichier_systeme(&self, _chemin: &str) -> Option<String> {
        None
    }
    /// Le programme existe-t-il sur la machine ? `None` : cherché dans le PATH.
    fn existe(&self, _programme: &str) -> Option<bool> {
        None
    }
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

/// Chemin réel d'un fichier système, selon l'hôte.
pub fn fichier_systeme(chemin: &str) -> String {
    actuel().and_then(|h| h.fichier_systeme(chemin)).unwrap_or_else(|| chemin.to_string())
}

/// Le programme existe-t-il sur la machine ? (l'hôte, sinon le PATH)
pub fn existe(programme: &str) -> bool {
    if let Some(v) = actuel().and_then(|h| h.existe(programme)) {
        return v;
    }
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(programme).is_file()))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Essai;
    impl Hote for Essai {
        fn dossier_config(&self) -> Option<PathBuf> {
            Some(PathBuf::from("/essai/reglages"))
        }
        fn dossier_donnees(&self) -> Option<PathBuf> {
            Some(PathBuf::from("/essai/donnees"))
        }
        fn dossier_personnel(&self) -> Option<PathBuf> {
            Some(PathBuf::from("/essai/maison"))
        }
        fn existe(&self, programme: &str) -> Option<bool> {
            Some(programme == "outil-essai")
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
        assert!(existe("outil-essai") && !existe("sh"), "l'hôte répond avant le PATH");
        assert_eq!(fichier_systeme("/etc/passwd"), "/etc/passwd");
        let h = actuel().unwrap();
        assert!(h.presse_papiers().is_none() && !h.ouvrir("https://exemple.org") && h.secret("x").is_none());
    }
}

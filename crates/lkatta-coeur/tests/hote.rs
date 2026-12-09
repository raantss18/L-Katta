//! L'hôte s'installe une fois par processus : cet essai vit dans son propre binaire, pour que
//! les autres essais du cœur gardent les chemins par défaut.

use std::path::PathBuf;

use lkatta_coeur::hote::{Hote, actuel, existe, fichier_systeme, installer};
use serde_json::json;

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
    assert_eq!(lkatta_coeur::paths::config_file(), PathBuf::from("/essai/reglages/config.toml"));
    assert_eq!(lkatta_coeur::paths::reminders_file(), PathBuf::from("/essai/donnees/rappels.json"));
    assert_eq!(lkatta_coeur::paths::socket_file(), PathBuf::from("/essai/donnees/run/lkatta.sock"));
    assert_eq!(lkatta_coeur::paths::expand("~/notes"), PathBuf::from("/essai/maison/notes"));
    assert!(existe("outil-essai") && !existe("sh"), "l'hôte répond avant le PATH");
    assert_eq!(fichier_systeme("/etc/passwd"), "/etc/passwd");
    let h = actuel().unwrap();
    assert!(h.presse_papiers().is_none() && !h.ouvrir("https://exemple.org"));
    assert_eq!(h.outils(), json!([]));
}

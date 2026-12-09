//! Hôte Android du cœur : les dossiers de l'app, aucun programme à lancer, pas encore de
//! trousseau (le Keystore arrive avec la liaison, étape 6c), et les adresses ouvertes par la
//! coquille Java (`sorties`).

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::Command;

use lkatta_coeur::config::Config;

pub struct Android {
    /// Dossier privé de l'app (`Context.getFilesDir()`).
    pub dossier: PathBuf,
}

impl lkatta_coeur::hote::Hote for Android {
    fn dossier_config(&self) -> Option<PathBuf> {
        Some(self.dossier.join("config"))
    }
    fn dossier_donnees(&self) -> Option<PathBuf> {
        Some(self.dossier.join("donnees"))
    }
    fn dossier_personnel(&self) -> Option<PathBuf> {
        Some(self.dossier.clone())
    }
    fn existe(&self, _programme: &str) -> Option<bool> {
        Some(false)
    }
    fn commande(&self, programme: &OsStr) -> Command {
        // Aucun programme de la machine n'est lancé sur Android : la commande échouera.
        Command::new(programme)
    }
    fn ouvrir(&self, adresse: &str) -> bool {
        crate::sorties::pousser(crate::sorties::Sortie::Ouvrir(adresse.to_string()));
        true
    }
    fn secret(&self, _attributs: &[&str]) -> Option<String> {
        None
    }
    fn ranger_secret(&self, _libelle: &str, _attributs: &[&str], _valeur: &str) -> Result<(), String> {
        Err(t!("Pas encore de trousseau sur Android.").into())
    }
    fn effacer_secret(&self, _attributs: &[&str]) {}
    fn consignes(&self, cfg: &Config) -> String {
        let base = Defaut.consignes(cfg);
        format!("{base}\n{}", consignes_android())
    }
}

/// L'hôte par défaut du cœur, pour reprendre ses consignes.
struct Defaut;
impl lkatta_coeur::hote::Hote for Defaut {}

/// Ce que le modèle doit savoir de l'appareil (il n'y a pas encore d'outils sur Android).
fn consignes_android() -> &'static str {
    "Tu tournes dans l'app L Katta d'un appareil Android (téléphone ou tablette). Ici, tu n'as encore aucun outil : \
     ni fichiers, ni réglages, ni messages, ni applications de l'appareil. Si on te demande d'agir sur l'appareil, \
     dis simplement que ça arrive dans une prochaine version, puis aide avec ce que tu sais. Réponds court : l'écran est petit."
}

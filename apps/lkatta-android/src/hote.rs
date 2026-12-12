//! Hôte Android du cœur : les dossiers de l'app, aucun programme à lancer, pas encore de
//! trousseau (le Keystore arrive avec la liaison, étape 6c), les adresses ouvertes par la
//! coquille Java (`sorties`) et, dans la section Code, les outils de fichiers (`fichiers`).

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
        format!("{base}\n{}{}", consignes_android(), crate::fichiers::consignes())
    }
    /// Section Code dans un dossier de cette tablette : les outils de fichiers (bloc A5),
    /// limités à ce dossier. Ailleurs : aucun outil.
    fn outils(&self) -> serde_json::Value {
        crate::fichiers::schemas()
    }
    fn executer_outil(&self, nom: &str, args: &serde_json::Value, _cfg: &Config, host: &mut dyn lkatta_coeur::brain::Host) -> String {
        crate::fichiers::executer(nom, args, host).unwrap_or_else(|| format!("REFUSÉ : l'outil {nom} n'existe pas sur cette tablette."))
    }
}

/// L'hôte par défaut du cœur, pour reprendre ses consignes.
struct Defaut;
impl lkatta_coeur::hote::Hote for Defaut {}

/// Ce que le modèle doit savoir de l'appareil (hors de la section Code, aucun outil).
fn consignes_android() -> &'static str {
    "Tu tournes dans l'app L Katta d'un appareil Android (téléphone ou tablette). Hors de la section Code, tu n'as aucun outil : \
     ni réglages, ni messages, ni applications de l'appareil. Pour travailler sur des fichiers de la tablette, la personne ouvre \
     la section Code et choisit un dossier. Si on te demande autre chose sur l'appareil, dis simplement que ça arrive dans une \
     prochaine version, puis aide avec ce que tu sais. Réponds court : l'écran est petit."
}

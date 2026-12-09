//! Ce que le cœur demande à la machine qui le porte.
//!
//! Chaque méthode est facultative : sans réponse de l'hôte, le cœur fait comme sous Linux
//! (XDG, PATH, secret-tool, aucun outil). Le bureau installe `hote::Bureau` (src/hote.rs) :
//! Flatpak, outils Linux, consignes du système. L'app Android installe le sien au démarrage
//! (dossiers de l'app, Keystore, outils d'Android), rempli par JNI.

use std::ffi::OsStr;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use serde_json::{Value, json};

use crate::brain::Host;
use crate::config::Config;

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
    /// Commande qui lance un programme de la machine (hors du bac à sable s'il y en a un).
    fn commande(&self, programme: &OsStr) -> Command {
        Command::new(programme)
    }
    /// Texte du presse-papiers, s'il y en a un (jamais gardé s'il ressemble à un secret).
    fn presse_papiers(&self) -> Option<String> {
        None
    }
    /// Ouvre une adresse ou un fichier avec l'application prévue ; `false` si rien ne l'a pris.
    fn ouvrir(&self, _adresse: &str) -> bool {
        false
    }
    /// Lit un secret rangé par L Katta (attributs clé, valeur, clé, valeur…). Par défaut :
    /// le trousseau du bureau par `secret-tool` ; Android : le Keystore.
    fn secret(&self, attributs: &[&str]) -> Option<String> {
        let o = self.commande(OsStr::new("secret-tool")).arg("lookup").args(attributs).stderr(Stdio::null()).output().ok()?;
        let v = String::from_utf8_lossy(&o.stdout).trim_end_matches('\n').to_string();
        (!v.is_empty()).then_some(v)
    }
    /// Range un secret (passé sur l'entrée standard, jamais en argument).
    fn ranger_secret(&self, libelle: &str, attributs: &[&str], valeur: &str) -> Result<(), String> {
        let mut child = self
            .commande(OsStr::new("secret-tool"))
            .arg("store")
            .arg(format!("--label={libelle}"))
            .args(attributs)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|_| t!("secret-tool absent (paquet libsecret)").to_string())?;
        child.stdin.take().ok_or("stdin")?.write_all(valeur.as_bytes()).map_err(|e| e.to_string())?;
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        if out.status.success() { Ok(()) } else { Err(t!("trousseau : {}", String::from_utf8_lossy(&out.stderr).trim())) }
    }
    /// Efface un secret.
    fn effacer_secret(&self, attributs: &[&str]) {
        let _ = self.commande(OsStr::new("secret-tool")).arg("clear").args(attributs).status();
    }
    /// Consignes données au modèle avant la discussion (personnage, machine, règles, date).
    fn consignes(&self, cfg: &Config) -> String {
        let prenom = if cfg.prenom.trim().is_empty() { "toi" } else { cfg.prenom.as_str() };
        let profil = crate::memoire::profil();
        format!(
            "Tu es L Katta, un petit maki assistant, sobre et serviable. Tu parles à {prenom}.\n{profil}\nNous sommes le {}.{}",
            crate::fr::date_longue(&chrono::Local::now()),
            if crate::lang::en() { "\nRéponds TOUJOURS en anglais (English)." } else { "" }
        )
    }
    /// Outils de la plateforme proposés au modèle (schémas au format OpenAI).
    fn outils(&self) -> Value {
        json!([])
    }
    /// Exécute un outil de la plateforme ; les accords passent par `host`.
    fn executer_outil(&self, nom: &str, _args: &Value, _cfg: &Config, _host: &mut dyn Host) -> String {
        format!("REFUSÉ : l'outil {nom} n'existe pas ici.")
    }
}

/// Hôte quand rien n'est installé : tout par défaut (Linux, sans outils).
struct Defaut;
impl Hote for Defaut {}

static HOTE: OnceLock<Box<dyn Hote>> = OnceLock::new();

/// Installe l'hôte, une fois, avant tout le reste. Rend `false` s'il y en avait déjà un.
pub fn installer(h: Box<dyn Hote>) -> bool {
    HOTE.set(h).is_ok()
}

/// L'hôte installé, s'il y en a un.
pub fn actuel() -> Option<&'static dyn Hote> {
    HOTE.get().map(|b| b.as_ref())
}

/// L'hôte installé, sinon celui par défaut.
pub fn hote() -> &'static dyn Hote {
    static DEFAUT: Defaut = Defaut;
    actuel().unwrap_or(&DEFAUT)
}

/// Commande qui lance un programme de la machine (`hote::commande` du bureau dans le Flatpak).
pub fn commande(programme: impl AsRef<OsStr>) -> Command {
    hote().commande(programme.as_ref())
}

/// Chemin réel d'un fichier système, selon l'hôte.
pub fn fichier_systeme(chemin: &str) -> String {
    hote().fichier_systeme(chemin).unwrap_or_else(|| chemin.to_string())
}

/// Le programme existe-t-il sur la machine ? (l'hôte, sinon le PATH)
pub fn existe(programme: &str) -> bool {
    if let Some(v) = hote().existe(programme) {
        return v;
    }
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(programme).is_file()))
}

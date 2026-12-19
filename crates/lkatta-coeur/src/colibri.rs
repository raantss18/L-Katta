//! Colibrì installé par L Katta (F8c) : où il est, le lancer quand il va servir (quelques
//! secondes), l'arrêter quand il ne sert plus. L'installation elle-même (dépôt, construction,
//! modèle) est faite par le bureau, sur un clic (src/local.rs).
//!
//! Il vit dans le dossier de données de L Katta (`colibri/`), avec son propre dossier
//! personnel (`colibri/home`) : rien de ce qu'il écrit ne touche aux réglages de la personne,
//! ni à un Colibrì qu'elle aurait installé elle-même. Seul `coli serve` est lancé (jamais
//! `coli web` ni `coli start`, qui ouvrent le navigateur).

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Un Colibrì installé par L Katta.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Installe {
    /// Identifiant du catalogue de Colibrì (« bonsai-4b »).
    pub catalogue: String,
    /// Dossier du modèle téléchargé.
    pub modele_dir: PathBuf,
    pub port: u16,
    /// Nom du modèle tel que le serveur l'annonce (`/v1/models`).
    pub modele_id: String,
    /// Taille du modèle sur le disque (octets) : ce qu'il prend en mémoire, à peu près.
    pub taille: u64,
}

impl Installe {
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/v1", self.port)
    }
}

pub fn racine() -> PathBuf {
    crate::paths::data_dir().join("colibri")
}
/// Le dépôt de Colibrì (`git clone`).
pub fn source() -> PathBuf {
    racine().join("src")
}
/// Son dossier personnel à lui.
pub fn maison() -> PathBuf {
    racine().join("home")
}
fn fichier() -> PathBuf {
    racine().join("installe.json")
}

/// Le Colibrì installé par L Katta, s'il y en a un (et si son modèle est toujours là).
pub fn installe() -> Option<Installe> {
    let i: Installe = serde_json::from_str(&std::fs::read_to_string(fichier()).ok()?).ok()?;
    (i.port > 0 && i.modele_dir.is_dir() && source().join("c/coli").is_file()).then_some(i)
}

pub fn enregistrer(i: &Installe) -> Result<(), String> {
    let s = serde_json::to_string_pretty(i).map_err(|e| e.to_string())?;
    crate::paths::write_private(&fichier(), s.as_bytes()).map_err(|e| e.to_string())
}

fn agent(secs: u64) -> ureq::Agent {
    ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(1))).timeout_global(Some(Duration::from_secs(secs))).build().into()
}

/// Modèles annoncés par le serveur (`None` : il ne répond pas).
pub fn modeles(i: &Installe) -> Option<Vec<String>> {
    let v: serde_json::Value = agent(3).get(format!("{}/models", i.url())).call().ok()?.body_mut().read_json().ok()?;
    Some(v["data"].as_array()?.iter().filter_map(|m| m["id"].as_str().map(String::from)).collect())
}

pub fn repond(i: &Installe) -> bool {
    modeles(i).is_some()
}

/// Variables qui enferment Colibrì dans son dossier personnel : HOME et les dossiers XDG
/// (il suit `XDG_DATA_HOME` s'il est réglé ; sans elles, il écrirait chez la personne).
pub fn env_maison() -> Vec<std::ffi::OsString> {
    let m = maison();
    [("HOME", m.clone()), ("XDG_DATA_HOME", m.join(".local/share")), ("XDG_CONFIG_HOME", m.join(".config")), ("XDG_CACHE_HOME", m.join(".cache")), ("XDG_STATE_HOME", m.join(".local/state"))]
        .into_iter()
        .map(|(k, v)| {
            let mut a = std::ffi::OsString::from(format!("{k}="));
            a.push(v);
            a
        })
        .collect()
}

/// Commande `coli <args>` dans son dossier personnel (par `env` : les variables traversent
/// aussi `flatpak-spawn`).
fn coli(args: &[&std::ffi::OsStr]) -> std::process::Command {
    let mut c = crate::hote::commande("env");
    c.args(env_maison()).arg("python3").arg(source().join("c/coli")).args(args);
    c
}

/// Dernier usage (lancement ou réponse) : l'entretien l'arrête après un long repos.
fn dernier() -> &'static Mutex<Option<Instant>> {
    static D: Mutex<Option<Instant>> = Mutex::new(None);
    &D
}

pub fn noter_usage() {
    if let Ok(mut d) = dernier().lock() {
        *d = Some(Instant::now());
    }
}

/// Secondes depuis le dernier usage (infini s'il n'a jamais servi depuis le lancement).
pub fn repos() -> f64 {
    dernier().lock().ok().and_then(|d| d.map(|t| t.elapsed().as_secs_f64())).unwrap_or(f64::INFINITY)
}

/// Lance le serveur s'il ne répond pas, et l'attend (30 s au plus ; il démarre en 3 s
/// environ). Rend `true` s'il répond.
pub fn demarrer(i: &Installe) -> bool {
    noter_usage();
    if repond(i) {
        return true;
    }
    // Un seul lancement à la fois (deux demandes en même temps).
    static UN: Mutex<()> = Mutex::new(());
    let Ok(_g) = UN.lock() else { return false };
    if repond(i) {
        return true;
    }
    let journal = std::fs::OpenOptions::new().create(true).append(true).open(racine().join("serve.log"));
    let port = i.port.to_string();
    let mut c = coli(&["serve".as_ref(), "--model".as_ref(), i.modele_dir.as_os_str(), "--host".as_ref(), "127.0.0.1".as_ref(), "--port".as_ref(), port.as_ref(), "--auto-tier".as_ref()]);
    c.stdin(std::process::Stdio::null());
    match journal {
        Ok(f) => {
            let f2 = f.try_clone().ok();
            c.stdout(f);
            c.stderr(f2.map(std::process::Stdio::from).unwrap_or_else(std::process::Stdio::null));
        }
        Err(_) => {
            c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        }
    }
    let Ok(mut enfant) = c.spawn() else { return false };
    for _ in 0..150 {
        std::thread::sleep(Duration::from_millis(200));
        if repond(i) {
            // Le processus vit sa vie : `arreter` passe par `coli stop`. On ne garde pas de
            // zombie : un fil attend sa fin.
            std::thread::spawn(move || {
                let _ = enfant.wait();
            });
            return true;
        }
        if let Ok(Some(_)) = enfant.try_wait() {
            return false;
        }
    }
    let _ = enfant.kill();
    let _ = enfant.wait();
    false
}

/// Arrête le serveur (`coli stop` dans son dossier personnel : seulement le nôtre).
pub fn arreter() {
    let _ = coli(&["stop".as_ref()]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
}

/// Le modèle de Colibrì à proposer pour cette machine : (identifiant, Go à télécharger,
/// mémoire vive totale qu'il faut au moins). `None` : machine trop petite.
pub fn conseil(ram_go: f32, vram_go: Option<f32>) -> Option<(&'static str, f32)> {
    if ram_go >= 15.0 || vram_go.is_some_and(|v| v >= 6.0) {
        Some(("bonsai-9b", 2.6))
    } else if ram_go >= 5.0 {
        Some(("bonsai-4b", 1.2))
    } else {
        None
    }
}

/// Faut-il l'arrêter à l'entretien ? Il tourne, rien n'est en cours, il ne va pas servir
/// bientôt et il dort depuis plus de 15 min.
pub fn a_arreter(tourne: bool, occupe: bool, chaud: bool, repos: f64) -> bool {
    tourne && !occupe && !chaud && repos > 900.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conseil_et_arret() {
        assert_eq!(conseil(8.0, None).map(|c| c.0), Some("bonsai-4b"));
        assert_eq!(conseil(8.0, Some(2.0)).map(|c| c.0), Some("bonsai-4b"));
        assert_eq!(conseil(16.0, None).map(|c| c.0), Some("bonsai-9b"));
        assert_eq!(conseil(8.0, Some(8.0)).map(|c| c.0), Some("bonsai-9b"));
        assert_eq!(conseil(4.0, None), None);
        assert!(a_arreter(true, false, false, 1000.0));
        assert!(!a_arreter(true, true, false, 1000.0));
        assert!(!a_arreter(true, false, true, 1000.0));
        assert!(!a_arreter(true, false, false, 60.0));
        assert!(!a_arreter(false, false, false, 1000.0));
        assert!(env_maison().iter().any(|v| v.to_string_lossy().starts_with("XDG_DATA_HOME=") && v.to_string_lossy().ends_with("colibri/home/.local/share")));
        let i = Installe { port: 8011, ..Default::default() };
        assert_eq!(i.url(), "http://127.0.0.1:8011/v1");
    }
}

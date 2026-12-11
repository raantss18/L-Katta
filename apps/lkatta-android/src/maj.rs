//! Mise à jour de l'app (étape 6j) : l'APK de la dernière version publiée, vérifié comme sur
//! le bureau (`lkatta_coeur::maj` : SHA256SUMS signé Ed25519, puis SHA-256 du fichier), puis
//! remis à Android (`Sortie::Installer` → `Installation.java`, PackageInstaller), qui demande
//! son accord à la personne et refuse tout APK signé par une autre clé que celle de l'app.
//! Rien n'est téléchargé ni installé sans son geste : seule la recherche est automatique
//! (une fois par jour au plus, avec le relevé des ordinateurs liés).

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use lkatta_coeur::maj::Paquet;

use crate::sorties::{self, Sortie};

#[derive(Debug, Clone, PartialEq, Default)]
pub enum Etat {
    #[default]
    Rien,
    Recherche,
    AJour,
    Disponible(Paquet),
    Telechargement(String),
    /// Vérifiée et remise à Android (numéro de version).
    Remise(String),
    Echec(String),
}

static ETAT: Mutex<Etat> = Mutex::new(Etat::Rien);
/// Avance à chaque changement : la bulle se redessine (`Discussion::poll`).
static TOUR: AtomicU64 = AtomicU64::new(0);

/// Recherche automatique : une fois par jour au plus.
const ECART: i64 = 24 * 3600;

pub fn etat() -> Etat {
    ETAT.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn tour() -> u64 {
    TOUR.load(Ordering::Relaxed)
}

fn poser(e: Etat) {
    *ETAT.lock().unwrap_or_else(|e| e.into_inner()) = e;
    TOUR.fetch_add(1, Ordering::Relaxed);
}

pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// L'APK de l'app parmi les fichiers d'une version.
fn apk(nom: &str) -> bool {
    nom.starts_with("lkatta-android-") && nom.ends_with(".apk")
}

fn dossier() -> std::path::PathBuf {
    lkatta_coeur::paths::data_dir().join("maj")
}

fn maintenant() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Au démarrage : un APK téléchargé avant (installé ou non) ne reste pas sur la tablette.
pub fn nettoyer() {
    let _ = std::fs::remove_dir_all(dossier());
}

fn occupe() -> bool {
    matches!(etat(), Etat::Recherche | Etat::Telechargement(_))
}

/// « Vérifier maintenant » : en arrière-plan, le résultat se lit dans `etat`.
pub fn verifier() {
    if occupe() {
        return;
    }
    poser(Etat::Recherche);
    std::thread::spawn(|| {
        let r = lkatta_coeur::maj::chercher(version(), &apk);
        noter(maintenant(), None);
        poser(match r {
            Ok(Some(p)) => Etat::Disponible(p),
            Ok(None) => Etat::AJour,
            Err(e) => Etat::Echec(e),
        });
    });
}

/// « Installer la X » : télécharge, vérifie, puis demande à Java de la remettre à Android.
pub fn installer() {
    let Etat::Disponible(p) = etat() else { return };
    poser(Etat::Telechargement(p.version.clone()));
    std::thread::spawn(move || match lkatta_coeur::maj::telecharger(&p, &dossier()) {
        Ok(chemin) => {
            sorties::pousser(Sortie::Installer(chemin.to_string_lossy().into_owned()));
            poser(Etat::Remise(p.version));
        }
        Err(e) => poser(Etat::Echec(e)),
    });
}

/// Android n'a pas installé (`Installation.java`) : refus de la personne, place, autre clé…
pub fn refusee(message: &str) {
    nettoyer();
    poser(Etat::Echec(message.trim().to_string()));
}

/// Suivi sur disque : dernière recherche (heure réelle) et dernière version annoncée.
fn suivi() -> (i64, String) {
    let v: serde_json::Value = std::fs::read_to_string(lkatta_coeur::paths::data_dir().join("maj.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    (v["verifiee"].as_i64().unwrap_or(0), v["annoncee"].as_str().unwrap_or("").to_string())
}

fn noter(verifiee: i64, annoncee: Option<&str>) {
    let annoncee = annoncee.map(str::to_string).unwrap_or_else(|| suivi().1);
    let d = lkatta_coeur::paths::data_dir();
    let _ = std::fs::create_dir_all(&d);
    let _ = std::fs::write(d.join("maj.json"), serde_json::json!({"verifiee": verifiee, "annoncee": annoncee}).to_string());
}

/// Faut-il chercher maintenant ? (jamais cherché, un jour passé, ou horloge revenue en arrière)
fn a_chercher(verifiee: i64, t: i64) -> bool {
    verifiee == 0 || t < verifiee || t - verifiee >= ECART
}

/// Recherche automatique (fil du relevé, bloquant quelques secondes) : une fois par jour au
/// plus. Rend la notification à montrer, une seule fois par version.
pub fn ronde() -> Option<(String, String)> {
    let (verifiee, annoncee) = suivi();
    let t = maintenant();
    if !a_chercher(verifiee, t) || occupe() {
        return None;
    }
    let r = lkatta_coeur::maj::chercher(version(), &apk);
    noter(t, None);
    let Ok(Some(p)) = r else { return None };
    let v = p.version.clone();
    if !occupe() && !matches!(etat(), Etat::Remise(_)) {
        poser(Etat::Disponible(p));
    }
    if annoncee == v {
        return None;
    }
    noter(t, Some(&v));
    Some(("L Katta".to_string(), t!("Version {} disponible. Pour l'installer : bulle du maki › Réglages › À propos.", v)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconnait_l_apk_et_cherche_une_fois_par_jour() {
        assert!(apk("lkatta-android-0.4.1.apk"));
        assert!(!apk("LKatta-0.4.1-x86_64.AppImage"));
        assert!(!apk("lkatta-0.4.1-x86_64-linux.tar.gz"));
        assert!(!apk("SHA256SUMS"));
        let h = 3600;
        assert!(a_chercher(0, 1_000_000), "jamais cherché");
        assert!(!a_chercher(1_000_000, 1_000_000 + 23 * h));
        assert!(a_chercher(1_000_000, 1_000_000 + 24 * h));
        assert!(a_chercher(1_000_000, 999_000), "horloge revenue en arrière");
    }

    #[test]
    fn suivi_garde_la_version_annoncee() {
        crate::essai::hote();
        noter(42, Some("0.4.1"));
        assert_eq!(suivi(), (42, "0.4.1".to_string()));
        // Une recherche sans annonce garde la version déjà annoncée.
        noter(50, None);
        assert_eq!(suivi(), (50, "0.4.1".to_string()));
    }
}

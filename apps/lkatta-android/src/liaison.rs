//! Liaison d'Android avec les ordinateurs (docs/ANDROID.md, étape 6c ; docs/LIAISON.md).
//!
//! L'app n'ouvre aucun port : elle rejoint un ordinateur qui montre un code, puis l'appelle
//! quand elle a une question. Son identité (clé privée X25519 et clé du coffre) est gardée par
//! la coquille Java, chiffrée par une clé AES de l'Android Keystore qui ne sort jamais du
//! Keystore : Java la déchiffre au démarrage et la passe ici (`charger`) ; une identité neuve
//! repart vers Java (`a_garder`) qui la chiffre et l'écrit. Jamais en clair sur le disque.
//! La tablette ne reçoit jamais de clé ni de mot de passe : seuls les ordinateurs en reçoivent.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use lkatta_coeur::distant::Etat;
use lkatta_liaison::{Appareil, Coffre, Genre, Identite, Liaison};
use serde_json::Value;
use zeroize::Zeroizing;

use crate::sorties::{self, Sortie};

/// Identité déchiffrée par Java (clé privée de 32 octets, puis clé du coffre de 32 octets).
static BRUTE: Mutex<Option<Zeroizing<Vec<u8>>>> = Mutex::new(None);
/// Identité neuve que Java doit chiffrer et garder.
static A_GARDER: Mutex<Option<Zeroizing<Vec<u8>>>> = Mutex::new(None);
/// Nom et genre de cet appareil (modèle d'Android, téléphone ou tablette).
static APPAREIL: OnceLock<(String, Genre)> = OnceLock::new();
static LIAISON: OnceLock<Arc<Liaison>> = OnceLock::new();

/// L'identité, rangée par Java dans l'Android Keystore.
struct Keystore;

impl Coffre for Keystore {
    fn lire(&self) -> Option<(Zeroizing<Vec<u8>>, Option<Zeroizing<[u8; 32]>>)> {
        let g = BRUTE.lock().unwrap_or_else(|e| e.into_inner());
        let b = g.as_ref().filter(|b| b.len() == 64)?;
        let coffre: [u8; 32] = b[32..].try_into().ok()?;
        Some((Zeroizing::new(b[..32].to_vec()), Some(Zeroizing::new(coffre))))
    }

    fn ecrire(&self, prive: &[u8], coffre: &[u8; 32]) -> Result<(), String> {
        if prive.len() != 32 {
            return Err("clé privée de taille inattendue".into());
        }
        let mut b = Zeroizing::new(Vec::with_capacity(64));
        b.extend_from_slice(prive);
        b.extend_from_slice(coffre);
        *BRUTE.lock().unwrap_or_else(|e| e.into_inner()) = Some(b.clone());
        *A_GARDER.lock().unwrap_or_else(|e| e.into_inner()) = Some(b);
        sorties::pousser(Sortie::Identite);
        Ok(())
    }

    fn effacer(&self) {
        *BRUTE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// Démarrage : l'identité déchiffrée par Java (vide s'il n'y en a pas encore), le nom de
/// l'appareil et son genre.
pub fn charger(brute: Option<Zeroizing<Vec<u8>>>, nom: &str, telephone: bool) {
    if let Some(b) = brute.filter(|b| b.len() == 64) {
        *BRUTE.lock().unwrap_or_else(|e| e.into_inner()) = Some(b);
    }
    let nom = lkatta_liaison::nom_propre(nom);
    let nom = if nom.trim().is_empty() { "Android".to_string() } else { nom };
    let _ = APPAREIL.set((nom, if telephone { Genre::Telephone } else { Genre::Tablette }));
}

/// Identité neuve à chiffrer et garder (Java l'efface de sa mémoire après).
pub fn a_garder() -> Option<Zeroizing<Vec<u8>>> {
    A_GARDER.lock().unwrap_or_else(|e| e.into_inner()).take()
}

pub fn dossier() -> PathBuf {
    lkatta_coeur::paths::data_dir().join("liaison")
}

/// La liaison de cet appareil ; l'identité est créée à la première liaison.
pub fn locale() -> Result<Arc<Liaison>, String> {
    if let Some(l) = LIAISON.get() {
        return Ok(l.clone());
    }
    let i: Identite = lkatta_liaison::identite(&Keystore)?;
    let (nom, genre) = APPAREIL.get().cloned().unwrap_or_else(|| ("Android".into(), Genre::Tablette));
    let l = Liaison::new(dossier(), i, nom, genre, env!("CARGO_PKG_VERSION"));
    Ok(LIAISON.get_or_init(|| l).clone())
}

/// La liaison si elle est déjà chargée (le dessin ne crée jamais d'identité).
pub fn deja() -> Option<Arc<Liaison>> {
    LIAISON.get().cloned()
}

/// État de l'appairage, dans la langue de la personne.
pub fn etat() -> Etat {
    deja().map(|l| l.etat().into()).unwrap_or(Etat::Rien)
}

/// Appareils liés (relus dans `appareils.json` si la liaison n'est pas encore chargée).
pub fn appareils() -> Vec<Appareil> {
    match deja() {
        Some(l) => l.appareils(),
        None => std::fs::read_to_string(dossier().join("appareils.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default(),
    }
}

/// Rejoint l'ordinateur qui montre un code (adresse IP[:port], ou texte du code QR).
pub fn rejoindre(adresse: &str, code: &str) -> Result<(), String> {
    locale()?.rejoindre(adresse.trim(), code.trim());
    Ok(())
}

pub fn retirer(nom: &str) -> Result<(), String> {
    locale()?.retirer(nom).map(|_| ()).map_err(|e| lkatta_coeur::distant::traduire(&e))
}

/// Pose une question au maki de l'ordinateur lié `nom`.
pub fn demander(nom: &str, demande: &Value, host: &mut dyn lkatta_coeur::brain::Host) -> Result<String, String> {
    let l = locale()?;
    let a = l.appareils().into_iter().find(|a| a.nom == nom).ok_or_else(|| t!("aucun appareil lié ne s'appelle « {} »", nom).to_string())?;
    let mut c = l.connecter(&a).map_err(|e| lkatta_coeur::distant::traduire(&e))?;
    l.noter(&format!("question au maki de {}", a.nom));
    // Le terminal de là-bas ne s'affiche pas encore ici (étape 6c suivante).
    lkatta_coeur::distant::demander(&mut c, &a.nom, demande, host, &|| {})
}

/// Teste un ordinateur lié : connexion chiffrée et réponse.
pub fn tester(nom: &str) -> Result<String, String> {
    let l = locale()?;
    let a = l.appareils().into_iter().find(|a| a.nom == nom).ok_or_else(|| t!("aucun appareil lié ne s'appelle « {} »", nom).to_string())?;
    let debut = std::time::Instant::now();
    let mut c = l.connecter(&a).map_err(|e| lkatta_coeur::distant::traduire(&e))?;
    c.delai(Some(std::time::Duration::from_secs(10)));
    let tr = |e: lkatta_liaison::Erreur| lkatta_coeur::distant::traduire(&e);
    c.envoyer(&serde_json::json!({"type": "ping"})).map_err(tr)?;
    let r = c.recevoir().map_err(tr)?;
    Ok(t!("« {} » répond (L Katta {}) en {} ms, par un canal chiffré.", a.nom, r["version"].as_str().unwrap_or("?"), debut.elapsed().as_millis()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Une identité neuve part vers Java une seule fois, et se relit ensuite telle quelle.
    #[test]
    fn identite_gardee_par_java() {
        let i = lkatta_liaison::identite(&Keystore).unwrap();
        let b = a_garder().expect("identité à garder");
        assert_eq!(b.len(), 64);
        assert!(a_garder().is_none());
        assert_eq!(&b[..32], &i.prive[..]);
        let j = lkatta_liaison::identite(&Keystore).unwrap();
        assert_eq!(i.public, j.public);
        assert!(a_garder().is_none(), "une identité relue ne repart pas vers Java");
    }
}

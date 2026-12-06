//! Liaison entre appareils (docs/LIAISON.md), étape 1 : identité, appairage, canal chiffré.
//!
//! - Identité : paire X25519 propre à l'appareil ; la clé privée vit au trousseau (Secret
//!   Service), jamais dans un fichier. La clé publique est notée à côté des appareils liés.
//! - Canal : TCP (adresse Tailscale de préférence, sinon réseau local ; jamais publique), puis
//!   échange ML-KEM-768 et Noise `XXpsk0_25519_ChaChaPoly_BLAKE2s` (hybride post-quantique) :
//!   authentification mutuelle et secret persistant. Seuls les appareils liés (clé publique et
//!   secret de paire connus) sont acceptés.
//! - Appairage : code à usage unique (8 caractères, 5 minutes) qui donne la clé pré-partagée
//!   `psk3` d'un Noise `XXpsk0+psk3` ; puis un code de vérification à 6 chiffres, tiré de la
//!   poignée de main et de deux aléas engagés avant d'être révélés, doit être confirmé sur LES
//!   DEUX appareils. Une tentative ratée consomme
//!   l'invitation (pas d'essais en série).

use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::{STANDARD as B64, URL_SAFE_NO_PAD as B64URL};
use blake2::{Blake2s256, Digest};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zeroize::{Zeroize, Zeroizing};

use crate::paths;

pub const PORT: u16 = 47830;
// Échange hybride : X25519 (Noise XX) et ML-KEM-768 (FIPS 203). Le secret de ML-KEM entre dans
// Noise comme clé pré-partagée dès le premier message (psk0) : pour lire un échange enregistré,
// il faut casser les deux.
const NOISE: &str = "Noise_XXpsk0_25519_ChaChaPoly_BLAKE2s";
const NOISE_APPAIRAGE: &str = "Noise_XXpsk0+psk3_25519_ChaChaPoly_BLAKE2s";
const PROLOGUE: &[u8] = b"lkatta-liaison-v2";
const MODE_CANAL: u8 = b'C';
const MODE_APPAIRAGE: u8 = b'P';
/// Durée de validité d'une invitation.
pub const INVITATION: Duration = Duration::from_secs(5 * 60);
/// Temps laissé pour comparer et confirmer le code de vérification.
const CONFIRMATION: Duration = Duration::from_secs(120);
/// Temps laissé à toute la poignée de main (ML-KEM, SPAKE2, Noise), du premier octet au dernier :
/// envoyer un octet de temps en temps ne tient pas une connexion ouverte plus longtemps.
const POIGNEE: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 20 });
/// Taille de `journal.txt` au-delà de laquelle il passe en `journal.1.txt` (un seul ancien gardé).
const JOURNAL_MAX: u64 = 256 * 1024;

/// Un appareil lié.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Appareil {
    pub nom: String,
    /// Clé publique X25519, en base64.
    pub cle: String,
    /// Dernière adresse connue (IP:port).
    pub adresse: String,
    pub ajoute: String,
    #[serde(default)]
    pub vu: String,
    /// Clés et comptes copiés vers cet appareil (noms seulement) : à changer s'il est retiré.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recus: Vec<String>,
    /// Secret de cette paire d'appareils, créé à l'appairage et mêlé à chaque connexion
    /// (authentification qui résiste aux ordinateurs quantiques). Écrit ici masqué par la clé
    /// privée de cet appareil, qui reste au trousseau : le fichier seul ne donne rien.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub secret: String,
}

impl Appareil {
    /// Lié par une version sans secret de paire : il faut le retirer puis le relier.
    pub fn a_relier(&self) -> bool {
        self.secret.is_empty()
    }

    /// Empreinte courte de la clé (à comparer à l'œil si besoin).
    pub fn empreinte(&self) -> String {
        B64.decode(&self.cle).map(|k| empreinte(&k)).unwrap_or_default()
    }
}

/// Empreinte d'une clé publique : 16 octets du condensé BLAKE2s, en base64 « URL ».
pub fn empreinte(cle: &[u8]) -> String {
    let h = Blake2s256::digest([b"lkatta-empreinte".as_slice(), cle].concat());
    B64URL.encode(&h[..16])
}

/// Mot de passe de l'appairage, tiré du code d'invitation (majuscules, sans tiret ni espace). Il
/// ne sert jamais de clé : il entre dans SPAKE2 (`pake`), qui ne laisse à un attaquant qu'un
/// essai par invitation, sans recherche hors ligne possible.
fn psk(code: &str) -> [u8; 32] {
    let c: String = code.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).collect();
    Blake2s256::digest([b"lkatta-appairage-v1:".as_slice(), c.as_bytes()].concat()).into()
}

/// Code de vérification à 6 chiffres : le même des deux côtés seulement sans intermédiaire.
fn verification(h: &[u8]) -> String {
    let n = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) % 1_000_000;
    format!("{:03} {:03}", n / 1000, n % 1000)
}

/// Code d'invitation : 8 caractères (alphabet de Crockford, sans I L O U), « ABCD-EFGH ».
fn nouveau_code() -> String {
    const A: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let mut b = [0u8; 8];
    getrandom::fill(&mut b).expect("aléa du système");
    let c: String = b.iter().map(|x| A[(*x & 31) as usize] as char).collect();
    format!("{}-{}", &c[..4], &c[4..])
}

// --- Trames --------------------------------------------------------------------------------

fn ecrire_trame(s: &mut TcpStream, b: &[u8]) -> std::io::Result<()> {
    let n = u16::try_from(b.len()).map_err(|_| std::io::Error::other("trame trop longue"))?;
    s.write_all(&n.to_be_bytes())?;
    s.write_all(b)
}

thread_local! {
    /// Heure limite de la poignée de main en cours sur ce fil (aucune une fois le canal ouvert).
    static ECHEANCE: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
}

/// Tant qu'elle vit, toutes les lectures de ce fil doivent finir avant l'heure limite.
struct Echeance;

impl Echeance {
    fn dans(d: Duration) -> Echeance {
        ECHEANCE.set(Some(Instant::now() + d));
        Echeance
    }
}

impl Drop for Echeance {
    fn drop(&mut self) {
        ECHEANCE.set(None);
    }
}

/// `read_exact`, mais borné par l'échéance du fil : le délai de chaque lecture est le temps qui reste.
fn lire_tout(s: &mut TcpStream, b: &mut [u8]) -> std::io::Result<()> {
    let Some(fin) = ECHEANCE.get() else { return s.read_exact(b) };
    let trop_long = || std::io::Error::new(std::io::ErrorKind::TimedOut, "poignée de main trop longue");
    let mut lu = 0;
    while lu < b.len() {
        let reste = fin.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()).ok_or_else(trop_long)?;
        s.set_read_timeout(Some(reste))?;
        match s.read(&mut b[lu..]) {
            Ok(0) => return Err(std::io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => lu += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => return Err(trop_long()),
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn lire_trame(s: &mut TcpStream) -> std::io::Result<Vec<u8>> {
    let mut n = [0u8; 2];
    lire_tout(s, &mut n)?;
    let mut b = vec![0u8; u16::from_be_bytes(n) as usize];
    lire_tout(s, &mut b)?;
    Ok(b)
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

// --- Échange post-quantique ------------------------------------------------------------------

/// Tailles fixées par FIPS 203 pour ML-KEM-768.
const TAILLE_CLE_KEM: usize = 1184;
const TAILLE_CHIFFRE_KEM: usize = 1088;

/// Secret partagé par ML-KEM et prologue Noise qui lie toute la poignée de main à cet échange
/// (une clé ou un chiffré changés en route font échouer la poignée de main).
struct Kem {
    secret: [u8; 32],
    prologue: Vec<u8>,
}

impl Drop for Kem {
    fn drop(&mut self) {
        self.secret.zeroize();
    }
}

fn lier_kem(secret: &[u8], cle: &[u8], chiffre: &[u8]) -> Result<Kem, String> {
    use blake2::Digest;
    let mut h = blake2::Blake2s256::new();
    h.update(cle);
    h.update(chiffre);
    let mut prologue = PROLOGUE.to_vec();
    prologue.extend_from_slice(&h.finalize());
    Ok(Kem { secret: secret.try_into().map_err(|_| "secret ML-KEM de taille inattendue")?, prologue })
}

/// Côté qui appelle : envoie une clé d'encapsulation neuve (jetée après usage), reçoit le chiffré.
fn kem_initiateur(s: &mut TcpStream) -> Result<Kem, String> {
    use ml_kem::kem::{Decapsulate, KeyExport, Kem as _};
    let (dk, ek) = ml_kem::MlKem768::generate_keypair();
    let cle = ek.to_bytes();
    ecrire_trame(s, cle.as_slice()).map_err(err)?;
    let chiffre = lire_trame(s).map_err(err)?;
    if chiffre.len() != TAILLE_CHIFFRE_KEM {
        return Err(t!("l'autre appareil a une version trop ancienne de L Katta (échange post-quantique absent)").into());
    }
    let ct = ml_kem::ml_kem_768::Ciphertext::try_from(chiffre.as_slice()).map_err(|_| "chiffré ML-KEM illisible")?;
    let secret = dk.decapsulate(&ct);
    lier_kem(secret.as_slice(), cle.as_slice(), &chiffre)
}

/// Côté qui répond : reçoit la clé, renvoie le chiffré.
fn kem_repondeur(s: &mut TcpStream) -> Result<Kem, String> {
    use ml_kem::kem::{Encapsulate, Key};
    type Cle = ml_kem::ml_kem_768::EncapsulationKey;
    let cle = lire_trame(s).map_err(err)?;
    if cle.len() != TAILLE_CLE_KEM {
        return Err("version trop ancienne : échange post-quantique absent".into());
    }
    let ek = Cle::new(&Key::<Cle>::try_from(cle.as_slice()).map_err(|_| "clé ML-KEM illisible")?).map_err(|_| "clé ML-KEM refusée")?;
    let (ct, secret) = ek.encapsulate();
    ecrire_trame(s, ct.as_slice()).map_err(err)?;
    lier_kem(secret.as_slice(), &cle, ct.as_slice())
}

// --- Appairage : échange authentifié par le code (SPAKE2) -------------------------------------

/// SPAKE2 (RFC 9382, crate `spake2`) entre celui qui rejoint (A) et celui qui invite (B). Rend
/// la clé pré-partagée `psk3` de Noise et allonge le prologue des deux messages : un code faux
/// donne une autre clé, et la poignée de main échoue sans rien apprendre sur le code.
fn pake(s: &mut TcpStream, mot_de_passe: &[u8; 32], initiateur: bool, k: &mut Kem) -> Result<Zeroizing<[u8; 32]>, String> {
    use spake2::{Ed25519Group, Identity, Password, Spake2};
    let (mdp, a, b) = (Password::new(mot_de_passe), Identity::new(b"lkatta-rejoint"), Identity::new(b"lkatta-invite"));
    let (etat, mien) = if initiateur { Spake2::<Ed25519Group>::start_a(&mdp, &a, &b) } else { Spake2::<Ed25519Group>::start_b(&mdp, &a, &b) };
    let sien = if initiateur {
        ecrire_trame(s, &mien).map_err(err)?;
        lire_trame(s).map_err(err)?
    } else {
        let m = lire_trame(s).map_err(err)?;
        ecrire_trame(s, &mien).map_err(err)?;
        m
    };
    let cle = Zeroizing::new(etat.finish(&sien).map_err(|_| t!("l'autre appareil a une version trop ancienne de L Katta (échange post-quantique absent)").to_string())?);
    let (de_a, de_b) = if initiateur { (&mien, &sien) } else { (&sien, &mien) };
    k.prologue.extend_from_slice(&condense(&[b"lkatta-pake-messages", de_a, de_b]));
    Ok(Zeroizing::new(condense(&[b"lkatta-pake", &cle, &k.prologue])))
}

// --- Secret de paire (authentification post-quantique) ---------------------------------------

fn condense(parties: &[&[u8]]) -> [u8; 32] {
    let mut h = Blake2s256::new();
    for p in parties {
        // Longueur d'abord : deux découpages différents ne donnent jamais le même condensé.
        h.update((p.len() as u32).to_be_bytes());
        h.update(p);
    }
    h.finalize().into()
}

/// Secret de paire : les deux aléas échangés dans le canal d'appairage, liés à sa poignée de main.
fn secret_de_paire(alea_initiateur: &[u8], alea_repondeur: &[u8], poignee: &[u8]) -> Zeroizing<[u8; 32]> {
    Zeroizing::new(condense(&[b"lkatta-paire", alea_initiateur, alea_repondeur, poignee]))
}

/// Étiquette qui dit au répondeur quelle paire appelle, sans rien révéler : elle change à chaque
/// connexion (elle dépend de l'échange ML-KEM) et ne se calcule qu'avec le secret de paire.
fn etiquette(secret: &[u8; 32], k: &Kem) -> [u8; 32] {
    condense(&[b"lkatta-etiquette", secret, &k.prologue])
}

/// Clé pré-partagée de Noise : secret de ML-KEM et secret de paire ensemble.
fn cle_de_session(secret: &[u8; 32], k: &Kem) -> Zeroizing<[u8; 32]> {
    Zeroizing::new(condense(&[b"lkatta-session", &k.secret, secret]))
}

/// Engagement sur un aléa de l'appairage (révélé ensuite).
fn engagement(alea: &[u8; 32]) -> [u8; 32] {
    condense(&[b"lkatta-engagement", alea])
}

/// Nom annoncé par l'autre appareil : court, sans caractère de contrôle (journal, bulle).
fn nom_propre(n: &str) -> String {
    let n: String = n.chars().filter(|c| !c.is_control()).take(60).collect();
    let n = n.trim();
    if n.is_empty() { "?".into() } else { n.into() }
}

fn egaux(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |x, (p, q)| x | (p ^ q)) == 0
}

/// Poignée de main Noise (trois messages XX), des deux côtés.
fn poignee(s: &mut TcpStream, mut h: snow::HandshakeState, initiateur: bool) -> Result<(snow::HandshakeState, Vec<u8>), String> {
    let mut buf = vec![0u8; 65535];
    let mut tour = initiateur;
    while !h.is_handshake_finished() {
        if tour {
            let n = h.write_message(&[], &mut buf).map_err(err)?;
            ecrire_trame(s, &buf[..n]).map_err(err)?;
        } else {
            let m = lire_trame(s).map_err(err)?;
            h.read_message(&m, &mut buf).map_err(|_| t!("poignée de main refusée (code ou clé incorrects)").to_string())?;
        }
        tour = !tour;
    }
    let distante = h.get_remote_static().map(<[u8]>::to_vec).ok_or("clé distante absente")?;
    Ok((h, distante))
}

/// Canal chiffré et authentifié avec un appareil.
pub struct Canal {
    flux: TcpStream,
    noise: snow::TransportState,
    /// Clé publique de l'autre appareil (qui parle : notifications, outils, étapes 2 à 4).
    #[allow(dead_code)]
    pub distante: Vec<u8>,
    #[allow(dead_code)]
    pub pair: SocketAddr,
    /// Levé quand l'appareil est retiré : le canal ne lit ni n'écrit plus rien.
    coupe: Arc<std::sync::atomic::AtomicBool>,
}

impl Canal {
    fn retire(&self) -> Result<(), String> {
        if self.coupe.load(std::sync::atomic::Ordering::SeqCst) {
            let _ = self.flux.shutdown(std::net::Shutdown::Both);
            return Err(t!("cet appareil a été retiré").into());
        }
        Ok(())
    }

    pub fn envoyer(&mut self, v: &Value) -> Result<(), String> {
        self.retire()?;
        let texte = v.to_string();
        // Message découpé si besoin (une trame Noise : 65 535 octets au plus, étiquette comprise).
        let mut buf = vec![0u8; 65535];
        for morceau in texte.as_bytes().chunks(60_000) {
            let n = self.noise.write_message(morceau, &mut buf).map_err(err)?;
            ecrire_trame(&mut self.flux, &buf[..n]).map_err(err)?;
        }
        // Trame vide : fin du message.
        let n = self.noise.write_message(&[], &mut buf).map_err(err)?;
        ecrire_trame(&mut self.flux, &buf[..n]).map_err(err)
    }

    pub fn recevoir(&mut self) -> Result<Value, String> {
        let mut texte = vec![];
        let mut buf = vec![0u8; 65535];
        loop {
            let m = lire_trame(&mut self.flux).map_err(err)?;
            // Retiré pendant l'attente : ce qui vient d'arriver n'est pas lu.
            self.retire()?;
            let n = self.noise.read_message(&m, &mut buf).map_err(|_| "trame altérée".to_string())?;
            if n == 0 {
                break;
            }
            texte.extend_from_slice(&buf[..n]);
            if texte.len() > 16 << 20 {
                return Err("message trop long".into());
            }
        }
        serde_json::from_slice(&texte).map_err(err)
    }

    pub fn delai(&self, d: Option<Duration>) {
        let _ = self.flux.set_read_timeout(d);
    }
}

// --- État de l'appairage (montré par la bulle ou la ligne de commande) -----------------------

#[derive(Debug, Clone, PartialEq)]
pub enum Etat {
    Rien,
    /// Invitation ouverte : code à donner à l'autre appareil (et texte du code QR).
    Invitation { code: String, qr: String, expire: Instant },
    /// Connexion en cours avec l'autre appareil.
    Connexion,
    /// Comparer ce code avec celui de l'autre appareil, puis confirmer.
    Verifier { nom: String, code: String },
    /// En attente de la confirmation de l'autre appareil.
    AttenteAutre { nom: String },
    Lie { nom: String },
    Echec(String),
}

struct Invitation {
    psk: [u8; 32],
    expire: Instant,
}

impl Drop for Invitation {
    fn drop(&mut self) {
        self.psk.zeroize();
    }
}

/// La liaison d'un appareil : identité, dossier des appareils liés, appairage en cours.
pub struct Liaison {
    dossier: PathBuf,
    prive: Vec<u8>,
    /// Clé aléatoire gardée au trousseau, qui masque les secrets de paire écrits sur le disque.
    coffre: [u8; 32],
    pub public: Vec<u8>,
    pub nom: String,
    invitation: Mutex<Option<Invitation>>,
    etat: Mutex<Etat>,
    decision: Mutex<Option<Sender<bool>>>,
    /// Adresse d'écoute (pour le texte du code QR).
    pub ecoute: Mutex<Vec<SocketAddr>>,
    /// Copie de clés proposée par un autre appareil, en attente de décision ici.
    offre: Mutex<Option<Offre>>,
    decision_copie: Mutex<Option<Sender<bool>>>,
    /// Canaux ouverts (clé de l'autre appareil, signal de coupure) : retirer un appareil les ferme.
    canaux: Mutex<Vec<(Vec<u8>, std::sync::Weak<std::sync::atomic::AtomicBool>)>>,
}

impl Drop for Liaison {
    fn drop(&mut self) {
        self.prive.zeroize();
        self.coffre.zeroize();
    }
}

fn params(p: &str) -> snow::params::NoiseParams {
    p.parse().expect("paramètres Noise")
}

/// Nouvelle clé de coffre (32 octets au hasard).
fn nouveau_coffre() -> [u8; 32] {
    let mut c = [0u8; 32];
    getrandom::fill(&mut c).expect("aléa du système");
    c
}

/// Clé publique X25519 d'une clé privée : celle que Noise présente à l'autre appareil.
fn publique_de(prive: &[u8]) -> Option<Vec<u8>> {
    let p = Zeroizing::new(<[u8; 32]>::try_from(prive).ok()?);
    Some(curve25519_dalek::MontgomeryPoint::mul_base_clamped(*p).to_bytes().to_vec())
}

/// Nouvelle paire de clés X25519.
pub fn nouvelle_paire() -> (Vec<u8>, Vec<u8>) {
    let k = snow::Builder::new(params(NOISE)).generate_keypair().expect("aléa du système");
    (k.private, k.public)
}

impl Liaison {
    /// Liaison avec une identité et un dossier donnés (essais, et `charger`).
    pub fn new(dossier: PathBuf, prive: Vec<u8>, public: Vec<u8>, coffre: [u8; 32], nom: String) -> Arc<Liaison> {
        Arc::new(Liaison { dossier, prive, coffre, public, nom, invitation: Mutex::new(None), etat: Mutex::new(Etat::Rien), decision: Mutex::new(None), ecoute: Mutex::new(vec![]), offre: Mutex::new(None), decision_copie: Mutex::new(None), canaux: Mutex::new(vec![]) })
    }

    fn fichier(&self) -> PathBuf {
        self.dossier.join("appareils.json")
    }

    /// Note un canal ouvert avec cet appareil ; rend son signal de coupure.
    fn suivre(&self, cle: &[u8]) -> Arc<std::sync::atomic::AtomicBool> {
        let s = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut c = self.canaux.lock().unwrap_or_else(|e| e.into_inner());
        c.retain(|(_, w)| w.strong_count() > 0);
        c.push((cle.to_vec(), Arc::downgrade(&s)));
        s
    }

    pub fn appareils(&self) -> Vec<Appareil> {
        std::fs::read_to_string(self.fichier()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    fn sauver(&self, l: &[Appareil]) -> Result<(), String> {
        paths::write_private(&self.fichier(), serde_json::to_string_pretty(l).map_err(err)?.as_bytes()).map_err(err)
    }

    /// Retire un appareil (par nom ou empreinte) : il est refusé aussitôt.
    pub fn retirer(&self, qui: &str) -> Result<String, String> {
        let mut l = self.appareils();
        let recus: Vec<String> = l.iter().filter(|a| a.nom == qui || a.empreinte() == qui).flat_map(|a| a.recus.clone()).collect();
        let retires: Vec<Vec<u8>> = l.iter().filter(|a| a.nom == qui || a.empreinte() == qui).filter_map(|a| B64.decode(&a.cle).ok()).collect();
        let n = l.len();
        l.retain(|a| a.nom != qui && a.empreinte() != qui);
        if l.len() == n {
            return Err(t!("aucun appareil lié ne s'appelle « {} »", qui));
        }
        self.sauver(&l)?;
        // Ses canaux déjà ouverts sont coupés : plus rien n'y est lu ni écrit.
        for (cle, w) in self.canaux.lock().unwrap_or_else(|e| e.into_inner()).iter() {
            if retires.contains(cle)
                && let Some(s) = w.upgrade()
            {
                s.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }
        self.noter(&format!("retiré : {qui}"));
        let mut m = t!("« {} » est retiré : il ne peut plus se connecter.", qui).to_string();
        if !recus.is_empty() {
            m = format!("{m} {}", t!("Il avait reçu : {}. S'il est perdu ou vendu, change-les (page de chaque fournisseur, mot de passe du compte mail).", recus.join(", ")));
        }
        Ok(m)
    }

    fn ajouter(&self, nom: &str, cle: &[u8], adresse: SocketAddr, secret: &[u8; 32]) -> Result<(), String> {
        let mut l = self.appareils();
        let cle = B64.encode(cle);
        l.retain(|a| a.cle != cle);
        // Deux appareils du même nom : le second est numéroté.
        let mut n = nom.trim().chars().take(60).collect::<String>();
        if n.is_empty() {
            n = t!("appareil").into();
        }
        let base = n.clone();
        let mut k = 2;
        while l.iter().any(|a| a.nom == n) {
            n = format!("{base} ({k})");
            k += 1;
        }
        l.push(Appareil { nom: n, cle: cle.clone(), adresse: adresse.to_string(), ajoute: chrono::Local::now().to_rfc3339(), vu: chrono::Local::now().to_rfc3339(), recus: vec![], secret: self.masquer_secret(&cle, secret) });
        self.sauver(&l)
    }

    /// Masque du secret d'une paire dans `appareils.json` : il dépend du coffre (clé aléatoire
    /// au trousseau, sans lien avec X25519), d'un aléa propre à l'entrée et de l'autre appareil.
    fn masque(&self, alea: &[u8], cle_b64: &str) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(condense(&[b"lkatta-masque", &self.coffre, alea, cle_b64.as_bytes()]))
    }

    fn sceau(&self, alea: &[u8], cle_b64: &str, secret: &[u8; 32]) -> [u8; 32] {
        condense(&[b"lkatta-sceau", &self.coffre, alea, cle_b64.as_bytes(), secret])
    }

    /// Aléa (16 octets), secret masqué (32), sceau (16) : une entrée altérée ou recopiée d'un
    /// autre appareil est rejetée.
    fn masquer_secret(&self, cle_b64: &str, secret: &[u8; 32]) -> String {
        let mut alea = [0u8; 16];
        getrandom::fill(&mut alea).expect("aléa du système");
        let m = self.masque(&alea, cle_b64);
        let mut v = alea.to_vec();
        v.extend(secret.iter().zip(m.iter()).map(|(a, b)| a ^ b));
        v.extend_from_slice(&self.sceau(&alea, cle_b64, secret)[..16]);
        B64.encode(v)
    }

    /// Secret de la paire formée avec cet appareil ; absent s'il a été lié par une version sans ce secret.
    fn secret_de(&self, a: &Appareil) -> Option<Zeroizing<[u8; 32]>> {
        let b = B64.decode(&a.secret).ok()?;
        if b.len() != 64 {
            return None;
        }
        let (alea, reste) = b.split_at(16);
        let m = self.masque(alea, &a.cle);
        let mut s = Zeroizing::new([0u8; 32]);
        for i in 0..32 {
            s[i] = reste[i] ^ m[i];
        }
        egaux(&self.sceau(alea, &a.cle, &s)[..16], &reste[32..]).then_some(s)
    }

    fn connu(&self, cle: &[u8]) -> Option<Appareil> {
        let c = B64.encode(cle);
        self.appareils().into_iter().find(|a| a.cle == c)
    }

    fn vu(&self, cle: &[u8], adresse: SocketAddr) {
        let c = B64.encode(cle);
        let mut l = self.appareils();
        if let Some(a) = l.iter_mut().find(|a| a.cle == c) {
            a.vu = chrono::Local::now().to_rfc3339();
            // L'adresse Tailscale ou locale peut changer ; le port reste le sien.
            if let Ok(mut s) = a.adresse.parse::<SocketAddr>() {
                s.set_ip(adresse.ip());
                a.adresse = s.to_string();
            }
            let _ = self.sauver(&l);
        }
    }

    /// Journal des connexions (heure, adresse, ce qui s'est passé) : jamais de clé.
    fn noter(&self, quoi: &str) {
        let f = self.dossier.join("journal.txt");
        let ligne = format!("{} {quoi}\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
        let _ = std::fs::create_dir_all(&self.dossier);
        // Un inconnu qui frappe sans cesse ne remplit pas le disque : un seul ancien journal gardé.
        if std::fs::metadata(&f).is_ok_and(|m| m.len() > JOURNAL_MAX) {
            let _ = std::fs::rename(&f, self.dossier.join("journal.1.txt"));
        }
        use std::os::unix::fs::OpenOptionsExt;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).mode(0o600).open(f) {
            let _ = f.write_all(ligne.as_bytes());
        }
    }

    pub fn etat(&self) -> Etat {
        let mut e = self.etat.lock().unwrap_or_else(|e| e.into_inner());
        if let Etat::Invitation { expire, .. } = &*e
            && Instant::now() > *expire
        {
            *e = Etat::Echec(t!("invitation expirée : recommence").into());
            *self.invitation.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
        e.clone()
    }

    fn set_etat(&self, e: Etat) {
        *self.etat.lock().unwrap_or_else(|e| e.into_inner()) = e;
    }

    /// Réponse de l'utilisateur au code de vérification.
    pub fn decider(&self, oui: bool) {
        if let Some(tx) = self.decision.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = tx.send(oui);
        }
    }

    /// Ferme l'invitation en cours (bouton Annuler).
    pub fn annuler(&self) {
        *self.invitation.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.decider(false);
        self.set_etat(Etat::Rien);
    }

    /// Ouvre une invitation (5 minutes, une seule tentative). Rend le code et le texte du QR.
    pub fn inviter(&self) -> (String, String) {
        let code = nouveau_code();
        *self.invitation.lock().unwrap_or_else(|e| e.into_inner()) = Some(Invitation { psk: psk(&code), expire: Instant::now() + INVITATION });
        let adresse = self.ecoute.lock().unwrap_or_else(|e| e.into_inner()).first().map(ToString::to_string).unwrap_or_default();
        let qr = format!("lkatta://lier?a={adresse}&c={}&k={}", code.replace('-', ""), empreinte(&self.public));
        self.set_etat(Etat::Invitation { code: code.clone(), qr: qr.clone(), expire: Instant::now() + INVITATION });
        self.noter("invitation ouverte");
        (code, qr)
    }

    // --- Serveur ---------------------------------------------------------------------------

    /// Écoute sur ces adresses ; `gerer` reçoit chaque canal d'un appareil lié.
    pub fn ecouter(self: &Arc<Self>, adresses: &[SocketAddr], gerer: Arc<dyn Fn(Canal) + Send + Sync>) -> Result<Vec<SocketAddr>, String> {
        let mut ok = vec![];
        let mut erreurs = vec![];
        for a in adresses {
            match TcpListener::bind(a) {
                Ok(l) => {
                    let reelle = l.local_addr().map_err(err)?;
                    ok.push(reelle);
                    let moi = self.clone();
                    let g = gerer.clone();
                    std::thread::spawn(move || {
                        for flux in l.incoming().flatten() {
                            let moi = moi.clone();
                            let g = g.clone();
                            std::thread::spawn(move || moi.accueillir(flux, g));
                        }
                    });
                }
                Err(e) => erreurs.push(format!("{a} : {e}")),
            }
        }
        if ok.is_empty() {
            return Err(t!("impossible d'écouter ({})", erreurs.join(" ; ")));
        }
        *self.ecoute.lock().unwrap_or_else(|e| e.into_inner()) = ok.clone();
        Ok(ok)
    }

    fn accueillir(self: &Arc<Self>, mut flux: TcpStream, gerer: Arc<dyn Fn(Canal) + Send + Sync>) {
        let Ok(pair) = flux.peer_addr() else { return };
        // Pas plus de quelques connexions à la fois avant authentification (un inconnu ne peut
        // pas épuiser la machine en ouvrant des connexions qui traînent).
        static EN_ATTENTE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        struct Place;
        impl Drop for Place {
            fn drop(&mut self) {
                EN_ATTENTE.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
            }
        }
        if EN_ATTENTE.fetch_add(1, std::sync::atomic::Ordering::SeqCst) >= 16 {
            EN_ATTENTE.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
            return;
        }
        let place = Place;
        let _ = flux.set_read_timeout(Some(Duration::from_secs(10)));
        let _ = flux.set_write_timeout(Some(Duration::from_secs(10)));
        let mut mode = [0u8; 1];
        if flux.read_exact(&mut mode).is_err() {
            return;
        }
        match mode[0] {
            MODE_CANAL => match self.repondre_canal(flux, pair) {
                Ok(c) => {
                    // Authentifié : la place est rendue, le canal peut durer.
                    drop(place);
                    gerer(c)
                }
                Err(e) => self.noter(&format!("{pair} refusé : {e}")),
            },
            MODE_APPAIRAGE => {
                let inv = self.invitation.lock().unwrap_or_else(|e| e.into_inner()).take();
                match inv {
                    Some(i) if Instant::now() < i.expire => {
                        self.set_etat(Etat::Connexion);
                        let r = self.appairer(flux, pair, &i.psk, false, None, None);
                        self.fin_appairage(r, pair);
                    }
                    _ => self.noter(&format!("{pair} appairage refusé : pas d'invitation ouverte")),
                }
            }
            _ => self.noter(&format!("{pair} refusé : mode inconnu")),
        }
    }

    fn repondre_canal(&self, mut flux: TcpStream, pair: SocketAddr) -> Result<Canal, String> {
        let _limite = Echeance::dans(POIGNEE);
        let k = kem_repondeur(&mut flux)?;
        // Qui appelle ? Celui dont le secret de paire donne cette étiquette ; personne d'autre ne passe.
        let recue = lire_trame(&mut flux).map_err(err)?;
        let (a, secret) = self.appareils().into_iter().filter_map(|a| self.secret_de(&a).map(|s| (a, s))).find(|(_, s)| egaux(&etiquette(s, &k), &recue)).ok_or("aucun appareil lié ne correspond (secret de paire inconnu)")?;
        let h = snow::Builder::new(params(NOISE)).local_private_key(&self.prive).map_err(err)?.prologue(&k.prologue).map_err(err)?.psk(0, &cle_de_session(&secret, &k)).map_err(err)?.build_responder().map_err(err)?;
        let (h, distante) = poignee(&mut flux, h, false)?;
        if B64.encode(&distante) != a.cle {
            return Err(format!("clé {} différente de celle de {}", empreinte(&distante), a.nom));
        }
        self.vu(&distante, pair);
        let _ = flux.set_write_timeout(None);
        let _ = flux.set_read_timeout(None);
        let coupe = self.suivre(&distante);
        Ok(Canal { flux, noise: h.into_transport_mode().map_err(err)?, distante, pair, coupe })
    }

    /// Se connecte à un appareil lié (sa clé doit être celle notée à l'appairage).
    pub fn connecter(&self, a: &Appareil) -> Result<Canal, String> {
        let adr: SocketAddr = a.adresse.parse().map_err(err)?;
        let mut flux = TcpStream::connect_timeout(&adr, Duration::from_secs(5)).map_err(|e| t!("{} injoignable ({})", a.nom, e))?;
        let _ = flux.set_read_timeout(Some(Duration::from_secs(10)));
        flux.write_all(&[MODE_CANAL]).map_err(err)?;
        let _limite = Echeance::dans(POIGNEE);
        let attendue = B64.decode(&a.cle).map_err(err)?;
        let secret = self.secret_de(a).ok_or_else(|| t!("« {} » a été lié avec une version plus ancienne : retire-le puis relie-le, sur les deux appareils", a.nom))?;
        let k = kem_initiateur(&mut flux).map_err(|e| t!("{} : {}", a.nom, e))?;
        ecrire_trame(&mut flux, &etiquette(&secret, &k)).map_err(err)?;
        let h = snow::Builder::new(params(NOISE)).local_private_key(&self.prive).map_err(err)?.prologue(&k.prologue).map_err(err)?.psk(0, &cle_de_session(&secret, &k)).map_err(err)?.build_initiator().map_err(err)?;
        let (h, distante) = poignee(&mut flux, h, true).map_err(|e| t!("{} refuse la connexion (retiré de ses appareils liés ?) : {}", a.nom, e))?;
        if distante != attendue {
            self.noter(&format!("{adr} : clé différente de celle de {}", a.nom));
            return Err(t!("{} ne présente pas la clé notée à l'appairage : connexion refusée", a.nom));
        }
        self.vu(&distante, adr);
        let _ = flux.set_read_timeout(None);
        let coupe = self.suivre(&distante);
        Ok(Canal { flux, noise: h.into_transport_mode().map_err(err)?, distante, pair: adr, coupe })
    }

    // --- Appairage -------------------------------------------------------------------------

    /// Rejoint un appareil qui a ouvert une invitation. `adresse` : IP[:port] ou texte du QR.
    /// Tourne dans un fil : suivre `etat()`, répondre par `decider()`.
    pub fn rejoindre(self: &Arc<Self>, adresse: &str, code: &str) {
        let moi = self.clone();
        let (adresse, code, cle) = lire_qr(adresse).map(|(a, c, k)| (a, c, Some(k))).unwrap_or((adresse.to_string(), code.to_string(), None));
        self.set_etat(Etat::Connexion);
        std::thread::spawn(move || {
            let r = (|| {
                let adr = adresse_complete(&adresse)?;
                let mut flux = TcpStream::connect_timeout(&adr, Duration::from_secs(8)).map_err(|e| t!("{} injoignable ({})", adresse, e))?;
                let _ = flux.set_read_timeout(Some(Duration::from_secs(15)));
                flux.write_all(&[MODE_APPAIRAGE]).map_err(err)?;
                moi.appairer(flux, adr, &psk(&code), true, cle.as_deref(), Some(adr))
            })();
            let pair = adresse_complete(&adresse).unwrap_or_else(|_| SocketAddr::from(([0, 0, 0, 0], 0)));
            moi.fin_appairage(r, pair);
        });
    }

    fn fin_appairage(&self, r: Result<String, String>, pair: SocketAddr) {
        match r {
            Ok(nom) => {
                self.noter(&format!("{pair} lié : {nom}"));
                self.set_etat(Etat::Lie { nom });
            }
            Err(e) => {
                self.noter(&format!("{pair} appairage échoué : {e}"));
                self.set_etat(Etat::Echec(e));
            }
        }
        *self.decision.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// Poignée de main avec la clé pré-partagée, code de vérification, accord des deux côtés.
    fn appairer(&self, mut flux: TcpStream, pair: SocketAddr, psk: &[u8; 32], initiateur: bool, empreinte_attendue: Option<&str>, adresse_connue: Option<SocketAddr>) -> Result<String, String> {
        let limite = Echeance::dans(POIGNEE);
        let mut k = if initiateur { kem_initiateur(&mut flux) } else { kem_repondeur(&mut flux) }?;
        let psk3 = pake(&mut flux, psk, initiateur, &mut k)?;
        let b = snow::Builder::new(params(NOISE_APPAIRAGE)).local_private_key(&self.prive).map_err(err)?.prologue(&k.prologue).map_err(err)?.psk(0, &k.secret).map_err(err)?.psk(3, &psk3).map_err(err)?;
        let h = if initiateur { b.build_initiator() } else { b.build_responder() }.map_err(err)?;
        let (h, distante) = poignee(&mut flux, h, initiateur)?;
        // Le code était bon : la suite attend la personne (comparer, confirmer), avec ses propres délais.
        drop(limite);
        if let Some(k) = empreinte_attendue
            && empreinte(&distante) != k
        {
            return Err(t!("la clé de l'autre appareil ne correspond pas au code QR : appairage refusé").into());
        }
        let empreinte_poignee = h.get_handshake_hash().to_vec();
        let mut c = Canal { flux, noise: h.into_transport_mode().map_err(err)?, distante: distante.clone(), pair, coupe: Default::default() };
        c.delai(Some(CONFIRMATION + Duration::from_secs(10)));
        // Chacun donne son nom et son port d'écoute.
        let port = self.ecoute.lock().unwrap_or_else(|e| e.into_inner()).first().map(|a| a.port()).unwrap_or(PORT);
        // Et la moitié du secret de paire, tirée au hasard (le canal est déjà chiffré, hybride).
        let mut alea = Zeroizing::new([0u8; 32]);
        getrandom::fill(&mut *alea).map_err(err)?;
        // Chacun s'engage d'abord sur son aléa (son condensé), et ne le révèle qu'après avoir reçu
        // l'engagement de l'autre : le code de vérification en dépend, donc personne ne peut
        // l'orienter en essayant des clés jusqu'à tomber sur le même code des deux côtés.
        let trente_deux = |v: &Value, champ: &str| -> Result<[u8; 32], String> {
            v[champ].as_str().and_then(|x| B64.decode(x).ok()).and_then(|x| x.try_into().ok()).ok_or_else(|| t!("l'autre appareil a une version trop ancienne de L Katta (échange post-quantique absent)").to_string())
        };
        c.envoyer(&json!({"nom": self.nom, "port": port, "version": env!("CARGO_PKG_VERSION"), "engagement": B64.encode(engagement(&alea))}))?;
        let lui = c.recevoir()?;
        let son_engagement = trente_deux(&lui, "engagement")?;
        c.envoyer(&json!({"alea": B64.encode(*alea)}))?;
        let son_alea = Zeroizing::new(trente_deux(&c.recevoir()?, "alea")?);
        if !egaux(&engagement(&son_alea), &son_engagement) || egaux(&son_alea[..], &alea[..]) {
            return Err(t!("l'autre appareil n'a pas tenu son engagement : appairage refusé").into());
        }
        let (a_i, a_r) = if initiateur { (&alea, &son_alea) } else { (&son_alea, &alea) };
        let secret = secret_de_paire(&a_i[..], &a_r[..], &empreinte_poignee);
        let code = verification(&condense(&[b"lkatta-verification", &empreinte_poignee, &a_i[..], &a_r[..]]));
        let nom = nom_propre(lui["nom"].as_str().unwrap_or("?"));
        let son_port = lui["port"].as_u64().and_then(|p| u16::try_from(p).ok()).unwrap_or(PORT);
        // Comparer à l'œil, puis confirmer ici ; l'autre fait de même.
        let (tx, rx): (Sender<bool>, Receiver<bool>) = channel();
        *self.decision.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
        self.set_etat(Etat::Verifier { nom: nom.clone(), code });
        let oui = rx.recv_timeout(CONFIRMATION).unwrap_or(false);
        c.envoyer(&json!({"ok": oui}))?;
        if !oui {
            return Err(t!("appairage annulé ici").into());
        }
        self.set_etat(Etat::AttenteAutre { nom: nom.clone() });
        let autre = c.recevoir().map(|v| v["ok"].as_bool() == Some(true)).unwrap_or(false);
        if !autre {
            return Err(t!("appairage refusé sur « {} »", nom));
        }
        let mut adresse = adresse_connue.unwrap_or(pair);
        if adresse_connue.is_none() {
            adresse.set_port(son_port);
        }
        self.ajouter(&nom, &distante, adresse, &secret)?;
        Ok(nom)
    }
}

/// « 100.81.100.67 », « 100.81.100.67:47830 », « [fd7a::1]:47830 » ou un nom.
fn adresse_complete(a: &str) -> Result<SocketAddr, String> {
    let a = a.trim();
    if let Ok(s) = a.parse::<SocketAddr>() {
        return Ok(s);
    }
    if let Ok(ip) = a.parse::<IpAddr>() {
        return Ok(SocketAddr::new(ip, PORT));
    }
    use std::net::ToSocketAddrs;
    let avec_port = if a.contains(':') { a.to_string() } else { format!("{a}:{PORT}") };
    avec_port.to_socket_addrs().map_err(err)?.next().ok_or_else(|| t!("adresse inconnue : {}", a).to_string())
}

/// Texte d'un code QR : (adresse, code, empreinte de la clé).
pub fn lire_qr(t: &str) -> Option<(String, String, String)> {
    let q = t.trim().strip_prefix("lkatta://lier?")?;
    let mut a = None;
    let mut c = None;
    let mut k = None;
    for p in q.split('&') {
        let (n, v) = p.split_once('=')?;
        match n {
            "a" => a = Some(v.to_string()),
            "c" => c = Some(v.to_string()),
            "k" => k = Some(v.to_string()),
            _ => {}
        }
    }
    Some((a?, c?, k?))
}

/// Code QR en caractères (demi-blocs), pour la ligne de commande.
pub fn qr_texte(t: &str) -> String {
    let Ok(q) = qrcode::QrCode::new(t.as_bytes()) else { return String::new() };
    let w = q.width();
    let m = q.to_colors();
    let noir = |x: i64, y: i64| x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < w && m[y as usize * w + x as usize] == qrcode::Color::Dark;
    let mut s = String::new();
    let mut y = -2i64;
    while y < w as i64 + 2 {
        for x in -2..w as i64 + 2 {
            s.push(match (noir(x, y), noir(x, y + 1)) {
                (true, true) => ' ',
                (true, false) => '▄',
                (false, true) => '▀',
                (false, false) => '█',
            });
        }
        s.push('\n');
        y += 2;
    }
    s
}

/// Modules du code QR (pour le dessiner dans la bulle) : largeur et cases noires.
pub fn qr_modules(t: &str) -> Option<(usize, Vec<bool>)> {
    let q = qrcode::QrCode::new(t.as_bytes()).ok()?;
    Some((q.width(), q.to_colors().into_iter().map(|c| c == qrcode::Color::Dark).collect()))
}

// --- Identité de cet appareil et service du maki ---------------------------------------------

pub fn dossier() -> PathBuf {
    paths::data_dir().join("liaison")
}

/// Attributs du trousseau : propres au dossier de données (deux profils d'essai ne se
/// marchent pas dessus).
fn attrs_identite() -> Vec<String> {
    let d = Blake2s256::digest(paths::data_dir().to_string_lossy().as_bytes());
    vec!["service".into(), "lkatta".into(), "liaison".into(), "identite".into(), "profil".into(), B64URL.encode(&d[..9])]
}

/// Nom de cet appareil (nom de la machine).
pub fn nom_machine() -> String {
    std::fs::read_to_string("/etc/hostname").ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).or_else(|| std::env::var("HOSTNAME").ok()).unwrap_or_else(|| "Linux".into())
}

/// Identité de cet appareil : lue au trousseau, créée à la première liaison.
/// Au trousseau : « clé privée:coffre » (base64). Le coffre est une clé aléatoire sans lien avec
/// X25519 : retrouver la clé privée d'après la clé publique ne donne pas les secrets de paire.
fn identite() -> Result<(Vec<u8>, Vec<u8>, [u8; 32]), String> {
    let a = attrs_identite();
    let a: Vec<&str> = a.iter().map(String::as_str).collect();
    let pubf = dossier().join("identite.pub");
    let ranger = |prive: &[u8], coffre: &[u8; 32]| crate::cles::store(t!("L Katta : identité de cet appareil (liaison)"), &a, &format!("{}:{}", B64.encode(prive), B64.encode(coffre))).map_err(|e| t!("la liaison a besoin du trousseau du bureau : {}", e));
    if let Some(p) = crate::cles::lookup(&a) {
        let (p, c) = p.trim().split_once(':').unwrap_or((p.trim(), ""));
        if let Ok(prive) = B64.decode(p)
            && let Some(public) = publique_de(&prive)
        {
            // `identite.pub` n'est qu'une copie pour l'œil : la clé publique vient toujours de la
            // clé privée du trousseau, et le fichier est refait s'il manque ou s'il a été changé.
            if std::fs::read_to_string(&pubf).ok().and_then(|s| B64.decode(s.trim()).ok()).as_ref() != Some(&public) {
                let _ = paths::write_private(&pubf, B64.encode(&public).as_bytes());
            }
            let coffre = match B64.decode(c).ok().and_then(|c| <[u8; 32]>::try_from(c).ok()) {
                Some(c) => c,
                // Identité créée avant le coffre : on l'ajoute, la clé privée ne change pas.
                None => {
                    let c = nouveau_coffre();
                    ranger(&prive, &c)?;
                    c
                }
            };
            return Ok((prive, public, coffre));
        }
    }
    let (prive, public) = nouvelle_paire();
    let coffre = nouveau_coffre();
    ranger(&prive, &coffre)?;
    paths::write_private(&pubf, B64.encode(&public).as_bytes()).map_err(err)?;
    Ok((prive, public, coffre))
}

/// Efface l'identité (avant de tout délier, ou à la désinstallation).
pub fn oublier_identite() {
    let a = attrs_identite();
    crate::cles::clear(&a.iter().map(String::as_str).collect::<Vec<_>>());
    let _ = std::fs::remove_file(dossier().join("identite.pub"));
}

static LIAISON: OnceLock<Arc<Liaison>> = OnceLock::new();

/// La liaison de cet appareil (identité chargée au premier appel).
pub fn locale() -> Result<Arc<Liaison>, String> {
    if let Some(l) = LIAISON.get() {
        return Ok(l.clone());
    }
    let (prive, public, coffre) = identite()?;
    let l = Liaison::new(dossier(), prive, public, coffre, nom_machine());
    Ok(LIAISON.get_or_init(|| l).clone())
}

/// La liaison, si elle est déjà chargée (le dessin ne touche jamais au trousseau).
pub fn deja() -> Option<Arc<Liaison>> {
    LIAISON.get().cloned()
}

/// Aperçu (`lkatta apercu-appareils`) : une identité jetable, jamais au trousseau.
pub fn pour_apercu() -> Arc<Liaison> {
    let (p, q) = nouvelle_paire();
    LIAISON.get_or_init(|| Liaison::new(dossier(), p, q, nouveau_coffre(), nom_machine())).clone()
}

impl Liaison {
    /// Aperçu : force un état (code de vérification, invitation…).
    pub fn etat_apercu(&self, e: Etat) {
        self.set_etat(e);
    }

    /// Aperçu : une copie proposée par un autre appareil.
    pub fn offre_apercu(&self, o: Option<Offre>) {
        *self.offre.lock().unwrap_or_else(|e| e.into_inner()) = o;
    }
}

/// Teste un appareil lié : connexion chiffrée et réponse.
pub fn tester(nom: &str) -> Result<String, String> {
    let l = locale()?;
    let a = l.appareils().into_iter().find(|a| a.nom == nom).ok_or_else(|| t!("aucun appareil lié ne s'appelle « {} »", nom).to_string())?;
    let debut = Instant::now();
    let mut c = l.connecter(&a)?;
    c.delai(Some(Duration::from_secs(10)));
    c.envoyer(&json!({"type": "ping"}))?;
    let r = c.recevoir()?;
    Ok(t!("« {} » répond (L Katta {}) en {} ms, par un canal chiffré.", a.nom, r["version"].as_str().unwrap_or("?"), debut.elapsed().as_millis()))
}

/// Appareils en ligne sur Tailscale (nom, adresse), pour remplir l'adresse d'un clic. Relu
/// en arrière-plan au plus toutes les 30 s ; le dessin ne lit que le cache.
pub fn voisins() -> Vec<(String, String)> {
    type Voisins = (Option<Instant>, Vec<(String, String)>);
    static CACHE: Mutex<Voisins> = Mutex::new((None, vec![]));
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if c.0.is_none_or(|t| t.elapsed() > Duration::from_secs(30)) {
        c.0 = Some(Instant::now());
        std::thread::spawn(|| {
            let v = lire_voisins();
            CACHE.lock().unwrap_or_else(|e| e.into_inner()).1 = v;
        });
    }
    c.1.clone()
}

fn lire_voisins() -> Vec<(String, String)> {
    if !crate::config::which("tailscale") {
        return vec![];
    }
    let Ok(o) = crate::hote::commande("tailscale").arg("status").output() else { return vec![] };
    voisins_de(&String::from_utf8_lossy(&o.stdout))
}

/// Lignes de `tailscale status` → appareils en ligne, sauf celui-ci (testable).
fn voisins_de(t: &str) -> Vec<(String, String)> {
    t.lines()
        .enumerate()
        .filter_map(|(i, l)| {
            let c: Vec<&str> = l.split_whitespace().collect();
            let ip = c.first()?.parse::<IpAddr>().ok()?;
            // La première ligne est cet appareil ; les appareils hors ligne ne servent à rien.
            (i > 0 && !l.contains("offline")).then(|| (c.get(1).unwrap_or(&"?").to_string(), ip.to_string()))
        })
        .collect()
}

/// Adresses où écouter : celles de Tailscale s'il est là, sinon les adresses privées du réseau
/// local (jamais une adresse publique). `LKATTA_LIAISON_ADRESSE` les remplace (essais).
pub fn adresses_ecoute() -> Vec<SocketAddr> {
    let port = std::env::var("LKATTA_LIAISON_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(PORT);
    if let Ok(a) = std::env::var("LKATTA_LIAISON_ADRESSE") {
        return a.split(',').filter_map(|x| x.trim().parse::<IpAddr>().ok()).map(|ip| SocketAddr::new(ip, port)).collect();
    }
    let mut v = vec![];
    if crate::config::which("tailscale")
        && let Ok(o) = crate::hote::commande("tailscale").arg("ip").output()
    {
        v.extend(String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| l.trim().parse::<IpAddr>().ok()).filter(tailscale));
        // IPv4 d'abord : c'est elle qui va dans le code QR ; l'IPv6 sert aux réseaux sans IPv4.
        v.sort_by_key(IpAddr::is_ipv6);
    }
    if v.is_empty() {
        // Adresse locale principale (sans rien envoyer : `connect` UDP ne fait que choisir la route).
        if let Ok(s) = std::net::UdpSocket::bind("0.0.0.0:0")
            && s.connect("192.0.2.1:9").is_ok()
            && let Ok(a) = s.local_addr()
            && privee(&a.ip())
        {
            v.push(a.ip());
        }
    }
    v.into_iter().map(|ip| SocketAddr::new(ip, port)).collect()
}

/// Adresse Tailscale (100.64.0.0/10, ou fd7a:115c:a1e0::/48 en IPv6).
fn tailscale(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => v.octets()[0] == 100 && (64..128).contains(&v.octets()[1]),
        IpAddr::V6(v) => v.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
    }
}

/// Adresse privée (réseau local ou Tailscale), jamais publique.
pub fn privee(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => v.is_private() || v.is_loopback() || tailscale(ip),
        IpAddr::V6(v) => v.is_loopback() || (v.segments()[0] & 0xfe00) == 0xfc00,
    }
}

/// Ce que le maki répond à un appareil lié : présence, notifications.
pub fn gerer(c: Canal) {
    if let Ok(l) = locale() {
        repondre(&l, c);
    }
}

/// Réponses d'une liaison donnée (le maki : `gerer` ; les essais : leur propre liaison).
pub fn repondre(l: &Liaison, mut c: Canal) {
    while let Ok(m) = c.recevoir() {
        // Retiré pendant que le canal était ouvert : plus rien ne passe.
        if l.connu(&c.distante).is_none() {
            l.noter(&format!("{} : canal fermé, appareil retiré", c.pair));
            break;
        }
        let r = match m["type"].as_str() {
            Some("ping") => json!({"type": "pong", "nom": l.nom, "version": env!("CARGO_PKG_VERSION")}),
            Some("copie?") => {
                let de = l.connu(&c.distante).map(|a| a.nom).unwrap_or_else(|| t!("appareil").into());
                if l.accueillir_copie(&de, &m, &mut c, &ranger_trousseau).is_err() {
                    break;
                }
                continue;
            }
            Some("demande") => {
                let de = l.connu(&c.distante).map(|a| a.nom).unwrap_or_else(|| t!("appareil").into());
                let permis = crate::config::Config::load().liaison.demandes;
                if l.accueillir_demande(&de, &m, &mut c, permis, &repondre_ici).is_err() {
                    break;
                }
                continue;
            }
            Some("terminal") => {
                let de = l.connu(&c.distante).map(|a| a.nom).unwrap_or_else(|| t!("appareil").into());
                let permis = crate::config::Config::load().liaison.terminal;
                l.servir_terminal(&de, &m, permis, &crate::console::racine())
            }
            Some("notifs") => {
                let de = l.connu(&c.distante).map(|a| a.nom).unwrap_or_else(|| t!("appareil").into());
                let liste: Vec<Notif> = serde_json::from_value(m["liste"].clone()).unwrap_or_default();
                for n in liste.into_iter().take(50) {
                    l.recue(&de, n);
                }
                json!({"type": "ok"})
            }
            _ => json!({"type": "inconnu"}),
        };
        if c.envoyer(&r).is_err() {
            break;
        }
    }
}

/// Lance l'écoute du maki si un appareil est lié (ou pour une invitation).
pub fn demarrer() -> Result<Vec<SocketAddr>, String> {
    static DEMARRE: OnceLock<Result<Vec<SocketAddr>, String>> = OnceLock::new();
    DEMARRE
        .get_or_init(|| {
            let l = locale()?;
            let adr = adresses_ecoute();
            if adr.is_empty() {
                return Err(t!("aucune adresse Tailscale ni de réseau local où écouter").into());
            }
            l.ecouter(&adr, Arc::new(gerer))
        })
        .clone()
}

/// Le service doit-il tourner au démarrage du maki ? (au moins un appareil lié)
pub fn a_des_appareils() -> bool {
    std::fs::read_to_string(dossier().join("appareils.json")).ok().and_then(|s| serde_json::from_str::<Vec<Appareil>>(&s).ok()).is_some_and(|l| !l.is_empty())
}

/// `lkatta liaison [appareils | lier | rejoindre <adresse|QR> [code] | tester <nom> | retirer <nom> | oublier]`
pub fn cli(args: &[String]) -> Result<(), String> {
    let quoi = args.first().map(String::as_str).unwrap_or("appareils");
    match quoi {
        "appareils" => {
            let l = locale()?;
            println!("{}", t!("Cet appareil : {} · empreinte {}", l.nom, empreinte(&l.public)));
            let v = l.appareils();
            if v.is_empty() {
                println!("{}", t!("Aucun appareil lié."));
            }
            for a in v {
                println!("  {} · {} · {} · {}", a.nom, a.adresse, a.empreinte(), a.vu);
                if a.a_relier() {
                    println!("    {}", t!("À relier : lié avec une version plus ancienne. Retire-le puis relie-le, sur les deux appareils."));
                }
            }
            Ok(())
        }
        "lier" => {
            let l = locale()?;
            demarrer().map_err(|e| t!("{} (si le maki tourne, lie depuis la bulle : Réglages → Appareils)", e))?;
            let (code, qr) = l.inviter();
            println!("{}", qr_texte(&qr));
            println!("{}", t!("Code : {}   (adresse : {})", code, l.ecoute.lock().map(|v| v.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")).unwrap_or_default()));
            println!("{}", t!("Sur l'autre appareil : lkatta liaison rejoindre <adresse> {}", code));
            suivre_cli(&l)
        }
        "rejoindre" => {
            let adr = args.get(1).ok_or_else(|| t!("adresse de l'autre appareil (ou texte du code QR) manquante").to_string())?;
            let code = args.get(2).cloned().unwrap_or_default();
            let l = locale()?;
            // À l'écoute aussi, pour que l'autre puisse nous joindre (sans bloquer si le maki écoute déjà).
            let _ = demarrer();
            l.rejoindre(adr, &code);
            suivre_cli(&l)
        }
        "ecouter" => {
            // Sans le maki (serveur, machine sans écran) : reste joignable par les appareils liés.
            sur_notif(|_, m| println!("{}\n  {}", m.title, m.text.replace('\n', "\n  ")));
            sur_avis(|a| match a {
                Avis::Copie(de, noms) => println!("{}", t!("Rangé au trousseau (de « {} ») : {}.", de, noms.join(", "))),
                Avis::Demande(de, q) => println!("{}\n  {q}", t!("« {} » parle au maki d'ici", de)),
                Avis::Terminal(de, titre) => println!("{}", t!("« {} » suit le terminal d'ici : {}", de, titre)),
                Avis::Offre(..) => {}
            });
            let a = demarrer()?;
            let l = locale()?;
            println!("{}", t!("À l'écoute sur {} (chiffré de bout en bout). Ctrl+C pour arrêter.", a.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")));
            // Copie proposée : l'accord se tape ici.
            loop {
                if let Some(o) = l.offre() {
                    let noms: Vec<String> = o.elements.iter().map(|e| e.nom.clone()).collect();
                    println!("{}", t!("« {} » propose de copier ici : {}.", o.de, noms.join(", ")));
                    if !o.remplace.is_empty() {
                        println!("{}", t!("Remplacerait ce qui est déjà ici : {}.", o.remplace.join(", ")));
                    }
                    print!("{}", t!("Accepter ? [o/N] "));
                    let _ = std::io::stdout().flush();
                    let mut r = String::new();
                    let _ = std::io::stdin().read_line(&mut r);
                    l.decider_copie(matches!(r.trim(), "o" | "O" | "oui" | "y" | "yes"));
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        }
        "tester" => {
            println!("{}", tester(args.get(1).map(String::as_str).unwrap_or(""))?);
            Ok(())
        }
        "notifier" => {
            // Notification d'essai, livrée tout de suite à chaque appareil lié.
            let texte = args.get(1..).map(|a| a.join(" ")).filter(|t| !t.trim().is_empty()).unwrap_or_else(|| t!("Notification d'essai : la liaison marche.").into());
            let l = locale()?;
            let v = l.appareils();
            if v.is_empty() {
                return Err(t!("Aucun appareil lié.").into());
            }
            let n = Notif::nouvelle("rappel", t!("Essai"), &texte, vec![]);
            for a in &v {
                match l.livrer(a, std::slice::from_ref(&n)) {
                    Ok(()) => println!("{}", t!("« {} » : livrée.", a.nom)),
                    Err(e) => println!("{}", t!("« {} » : pas livrée ({}).", a.nom, e)),
                }
            }
            Ok(())
        }
        "copier" => {
            // lkatta liaison copier <appareil> [tout | groq openrouter moi@exemple.org …]
            let l = locale()?;
            let nom = args.get(1).ok_or_else(|| t!("usage : lkatta liaison copier <appareil> [tout | fournisseur | adresse mail …]").to_string())?;
            let a = l.appareils().into_iter().find(|a| &a.nom == nom).ok_or_else(|| t!("aucun appareil lié ne s'appelle « {} »", nom).to_string())?;
            let dispo = a_copier();
            let voulus = &args[2..];
            if voulus.is_empty() {
                println!("{}", t!("À copier (ajoute « tout » ou leurs noms) :"));
                for e in &dispo {
                    println!("  {}  ({})", e.id, e.nom);
                }
                return Ok(());
            }
            let choix: Vec<Element> = dispo.into_iter().filter(|e| voulus.iter().any(|v| v == "tout" || v == &e.id)).collect();
            println!("{}", t!("Accepte la copie sur « {} » (2 minutes)…", a.nom));
            println!("{}", l.copier(&a, &choix)?);
            Ok(())
        }
        "demander" => {
            // lkatta liaison demander <appareil> question… : le maki de là-bas répond ici.
            let code = args.iter().any(|a| a == "--code");
            let args: Vec<&String> = args.iter().filter(|a| *a != "--code").collect();
            let nom = args.get(1).ok_or_else(|| t!("usage : lkatta liaison demander <appareil> [--code] <question>").to_string())?;
            let question = args[2..].iter().map(|a| a.as_str()).collect::<Vec<_>>().join(" ");
            if question.trim().is_empty() {
                return Err(t!("usage : lkatta liaison demander <appareil> [--code] <question>").into());
            }
            struct Term;
            impl crate::brain::Host for Term {
                fn confirm(&mut self, q: &str) -> bool {
                    eprint!("{q}\n[o/N] ");
                    let mut s = String::new();
                    let _ = std::io::stdin().read_line(&mut s);
                    matches!(s.trim(), "o" | "O" | "oui" | "y" | "yes")
                }
                fn event(&mut self, e: crate::brain::Event) {
                    match e {
                        crate::brain::Event::Engine(t) | crate::brain::Event::Tool(_, t) => eprintln!("· {t}"),
                        _ => {}
                    }
                }
            }
            let cote = if code { crate::fils::Cote::Code } else { crate::fils::Cote::Discussion };
            let q = demande(&[json!({"role": "user", "content": question})], cote, crate::brain::Mode::Discussion);
            println!("{}", demander_a(nom, &q, &mut Term)?);
            Ok(())
        }
        "terminal" => {
            // lkatta liaison terminal <appareil> : suit le terminal de sa bulle ; chaque ligne tapée
            // ici y part (Entrée comprise). Le mot de passe se tape ici sans écho.
            let nom = args.get(1).ok_or_else(|| t!("usage : lkatta liaison terminal <appareil>").to_string())?;
            let l = locale()?;
            let a = l.appareils().into_iter().find(|a| &a.nom == nom).ok_or_else(|| t!("aucun appareil lié ne s'appelle « {} »", nom).to_string())?;
            let d = l.suivre_terminal_de(&a, false, &crate::console::racine())?;
            let dd = d.clone();
            std::thread::spawn(move || {
                use std::os::unix::fs::OpenOptionsExt as _;
                let mut ligne = String::new();
                while std::io::stdin().read_line(&mut ligne).is_ok_and(|n| n > 0) {
                    if let Ok(mut f) = std::fs::OpenOptions::new().write(true).custom_flags(libc::O_NONBLOCK).open(dd.join("entree")) {
                        let _ = f.write_all(format!("{}\r", ligne.trim_end_matches('\n')).as_bytes());
                    }
                    // La ligne (un mot de passe peut-être) est effacée avant la suivante.
                    unsafe { ligne.as_bytes_mut().fill(0) };
                    ligne.clear();
                }
            });
            // Texte lisible (en-tête de `script` et séquences de contrôle retirés), au fil de l'eau.
            let mut montre = String::new();
            loop {
                let t = crate::console::texte_journal(&std::fs::read(d.join("journal.txt")).unwrap_or_default());
                if t != montre {
                    match t.strip_prefix(montre.as_str()) {
                        Some(suite) => print!("{suite}"),
                        None => print!("\n{t}"),
                    }
                    let _ = std::io::stdout().flush();
                    montre = t;
                }
                if let Some(c) = crate::console::code(&d) {
                    println!("\n{}", t!("[fin, code {}]", c));
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        }
        "retirer" => {
            println!("{}", locale()?.retirer(args.get(1).map(String::as_str).unwrap_or(""))?);
            Ok(())
        }
        "oublier" => {
            oublier_identite();
            let _ = std::fs::remove_file(dossier().join("appareils.json"));
            println!("{}", t!("Identité et appareils liés oubliés sur cet appareil."));
            Ok(())
        }
        _ => Err(t!("usage : lkatta liaison [appareils | lier | rejoindre <adresse> <code> | ecouter | tester <nom> | notifier [texte] | copier <nom> [quoi] | demander <nom> <question> | terminal <nom> | retirer <nom> | oublier]").into()),
    }
}

/// Suit un appairage en ligne de commande (vérification tapée au clavier).
fn suivre_cli(l: &Arc<Liaison>) -> Result<(), String> {
    let mut vu = Etat::Rien;
    loop {
        let e = l.etat();
        if e != vu {
            match &e {
                Etat::Connexion => println!("{}", t!("Connexion chiffrée…")),
                Etat::Verifier { nom, code } => {
                    println!("{}", t!("Code de vérification : {}  (doit être le même sur « {} »)", code, nom));
                    print!("{}", t!("Identique ? [o/N] "));
                    let _ = std::io::stdout().flush();
                    let mut r = String::new();
                    let _ = std::io::stdin().read_line(&mut r);
                    l.decider(matches!(r.trim(), "o" | "O" | "oui" | "y" | "yes"));
                }
                Etat::AttenteAutre { nom } => println!("{}", t!("Confirme aussi sur « {} »…", nom)),
                Etat::Lie { nom } => {
                    println!("{}", t!("« {} » est lié.", nom));
                    return Ok(());
                }
                Etat::Echec(m) => return Err(t!("pas lié : {}", m)),
                _ => {}
            }
            vu = e;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

// --- Notifications en direct (étape 2) ---------------------------------------------------
//
// Chaque notification du maki (rappel, rendez-vous, nouveau mail, fin de mise à jour, santé de
// la machine) part vers les appareils liés par le canal chiffré. Un appareil injoignable la
// retrouve à son retour pendant une heure. L'appareil qui reçoit choisit ce qu'il affiche
// (réglages [liaison]) ; il n'exécute jamais rien : ni lien, ni action, seulement une bulle.

/// Une notification qui voyage entre appareils.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Notif {
    /// Identifiant aléatoire (une même notification n'est montrée qu'une fois).
    pub id: String,
    /// « rappel », « mail » ou « systeme ».
    pub genre: String,
    pub titre: String,
    pub texte: String,
    /// Sources (compte mail, agenda) sous forme d'empreintes : un appareil qui suit déjà les
    /// mêmes l'a affichée lui-même et ne la montre pas deux fois.
    #[serde(default)]
    pub sources: Vec<String>,
    /// Heure d'émission (secondes Unix).
    pub quand: i64,
}

/// Combien de temps une notification attend un appareil injoignable.
const GARDE: Duration = Duration::from_secs(3600);
/// Nouvel essai vers un appareil injoignable.
const REESSAI: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 60 });
const TITRE_MAX: usize = 160;
const TEXTE_MAX: usize = 1500;

/// Empreinte d'une source (adresse mail, agenda) : jamais l'adresse elle-même.
pub fn source(quoi: &str) -> String {
    let mut h = Blake2s256::new();
    h.update(b"lkatta-source:");
    h.update(quoi.trim().to_lowercase().as_bytes());
    B64URL.encode(&h.finalize()[..12])
}

/// Sources suivies par cet appareil (comptes mail et agendas des réglages).
pub fn sources_locales(cfg: &crate::config::Config) -> Vec<String> {
    cfg.mail.iter().map(|c| source(&format!("mail:{}", c.adresse))).chain(cfg.agenda.iter().map(|a| source(&format!("agenda:{a}")))).collect()
}

fn couper(t: &str, n: usize) -> String {
    let t = crate::souvenirs::masquer(t.trim());
    if t.chars().count() <= n {
        return t;
    }
    let mut c: String = t.chars().take(n - 1).collect();
    c.push('…');
    c
}

impl Notif {
    pub fn nouvelle(genre: &str, titre: &str, texte: &str, sources: Vec<String>) -> Notif {
        let mut id = [0u8; 9];
        let _ = getrandom::fill(&mut id);
        Notif { id: B64URL.encode(id), genre: genre.into(), titre: couper(titre, TITRE_MAX), texte: couper(texte, TEXTE_MAX), sources, quand: chrono::Local::now().timestamp() }
    }
}

/// Faut-il montrer ici une notification reçue ? (réglages, et sources déjà suivies ici)
pub fn a_montrer(cfg: &crate::config::LiaisonCfg, n: &Notif, locales: &[String]) -> bool {
    let genre = match n.genre.as_str() {
        "rappel" => cfg.rappels,
        "mail" => cfg.mails,
        "systeme" => cfg.systeme,
        _ => false,
    };
    cfg.recevoir && genre && !(!n.sources.is_empty() && n.sources.iter().all(|s| locales.contains(s)))
}

/// Bulle pour une notification reçue de `nom` : titre préfixé, jamais de lien ni d'action.
pub fn bulle(nom: &str, n: &Notif, maintenant: i64) -> crate::conseils::Message {
    use crate::conseils::{Kind, Message};
    let kind = match n.genre.as_str() {
        "rappel" => Kind::Reminder,
        "mail" => Kind::Mail,
        _ => Kind::Alert,
    };
    let titre = format!("{} · {}", couper(nom, 60), couper(&n.titre, TITRE_MAX));
    let mut texte = couper(&n.texte, TEXTE_MAX);
    let min = (maintenant - n.quand) / 60;
    if min >= 2 {
        let age = if min < 60 { t!("il y a {} min", min).to_string() } else { t!("il y a {} h", min / 60).to_string() };
        texte = format!("{texte}\n({age})");
    }
    Message::new(kind, titre, texte)
}

type Reception = Box<dyn Fn(&Notif, crate::conseils::Message) + Send + Sync>;
static RECEPTION: OnceLock<Reception> = OnceLock::new();

/// Ce que fait le maki d'une notification reçue et acceptée (bulle, notification du bureau).
pub fn sur_notif(f: impl Fn(&Notif, crate::conseils::Message) + Send + Sync + 'static) {
    let _ = RECEPTION.set(Box::new(f));
}

impl Liaison {
    /// Notification reçue de l'appareil `de` : filtrée, jamais montrée deux fois.
    fn recue(&self, de: &str, n: Notif) -> bool {
        if !premiere_fois(&n.id) {
            return false;
        }
        let cfg = crate::config::Config::load();
        if !a_montrer(&cfg.liaison, &n, &sources_locales(&cfg)) {
            return false;
        }
        let m = bulle(de, &n, chrono::Local::now().timestamp());
        if let Some(f) = RECEPTION.get() {
            f(&n, m);
        }
        true
    }

    /// Livre un lot de notifications à un appareil lié.
    pub fn livrer(&self, a: &Appareil, lot: &[Notif]) -> Result<(), String> {
        let mut c = self.connecter(a)?;
        c.delai(Some(Duration::from_secs(10)));
        c.envoyer(&json!({"type": "notifs", "liste": lot}))?;
        match c.recevoir()?["type"].as_str() {
            Some("ok") => Ok(()),
            _ => Err(t!("{} n'a pas pris les notifications", a.nom).into()),
        }
    }
}

/// Une notification déjà reçue (renvoyée après une coupure) n'est pas remontrée.
fn premiere_fois(id: &str) -> bool {
    static VUES: Mutex<Vec<String>> = Mutex::new(vec![]);
    let mut v = VUES.lock().unwrap_or_else(|e| e.into_inner());
    if id.is_empty() || v.iter().any(|x| x == id) {
        return false;
    }
    v.push(id.to_string());
    if v.len() > 300 {
        v.drain(..100);
    }
    true
}

static FACTEUR: OnceLock<Mutex<Sender<Notif>>> = OnceLock::new();

/// Envoie une notification du maki aux appareils liés (si l'envoi est permis). Ne bloque pas.
pub fn diffuser(genre: &str, titre: &str, texte: &str, sources: Vec<String>) {
    if !a_des_appareils() || !crate::config::Config::load().liaison.envoyer {
        return;
    }
    let n = Notif::nouvelle(genre, titre, texte, sources);
    let tx = FACTEUR.get_or_init(|| {
        let (tx, rx) = channel();
        std::thread::spawn(move || facteur(rx, || locale().ok()));
        Mutex::new(tx)
    });
    let _ = tx.lock().unwrap_or_else(|e| e.into_inner()).send(n);
}

/// Fil qui livre les notifications ; garde une heure celles d'un appareil injoignable.
fn facteur(rx: Receiver<Notif>, liaison: impl Fn() -> Option<Arc<Liaison>>) {
    use std::sync::mpsc::RecvTimeoutError;
    let mut attente: Vec<(String, Notif, Instant)> = vec![];
    loop {
        let delai = if attente.is_empty() { Duration::from_secs(24 * 3600) } else { REESSAI };
        let mut nouvelles = vec![];
        match rx.recv_timeout(delai) {
            Ok(n) => nouvelles.push(n),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        // Plusieurs à la fois (mails, rappels du même instant) : un seul passage.
        std::thread::sleep(Duration::from_millis(300));
        nouvelles.extend(rx.try_iter());
        let Some(l) = liaison() else { continue };
        let appareils = l.appareils();
        for n in nouvelles {
            for a in &appareils {
                attente.push((a.cle.clone(), n.clone(), Instant::now()));
            }
        }
        // Appareil retiré, ou notification trop ancienne : abandonnée.
        attente.retain(|(c, _, t)| t.elapsed() < GARDE && appareils.iter().any(|a| &a.cle == c));
        for a in &appareils {
            let lot: Vec<Notif> = attente.iter().filter(|(c, _, _)| c == &a.cle).map(|(_, n, _)| n.clone()).collect();
            if lot.is_empty() {
                continue;
            }
            if l.livrer(a, &lot).is_ok() {
                attente.retain(|(c, _, _)| c != &a.cle);
            }
        }
    }
}

// --- Copie des clés et des comptes mail (étape 3) -------------------------------------------
//
// L'appareil source choisit quoi copier (accord ici) ; l'offre part SANS les valeurs ;
// l'appareil cible montre la liste et attend l'accord de la personne devant lui (2 minutes au
// plus). Seulement alors les valeurs passent dans le canal Noise et vont droit au trousseau de
// la cible : rien sur disque. La cible doit se déclarer ordinateur : jamais de clé vers une
// tablette ou un téléphone (docs/LIAISON.md, point 5).

/// Une clé d'API ou un compte mail (jamais la valeur dans l'offre).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Element {
    /// « cle » ou « mail ».
    pub genre: String,
    /// Fournisseur (« groq ») ou adresse mail.
    pub id: String,
    pub nom: String,
    /// Réglages du compte mail (serveurs, identifiant) : rien de secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compte: Option<crate::mail::Compte>,
}

impl Element {
    fn attrs(&self) -> Option<[&str; 4]> {
        match self.genre.as_str() {
            "cle" => Some(["service", "lkatta", "fournisseur", &self.id]),
            "mail" => Some(["service", "lkatta", "compte", &self.id]),
            _ => None,
        }
    }

    /// Un élément qu'on accepte de ranger : fournisseur connu, adresse plausible.
    fn valide(&self) -> bool {
        match self.genre.as_str() {
            "cle" => crate::cles::fournisseur(&self.id).is_some(),
            "mail" => self.id.contains('@') && !self.id.contains(char::is_whitespace) && self.id.len() < 200 && self.compte.as_ref().is_none_or(|c| c.adresse == self.id),
            _ => false,
        }
    }
}

/// Copie proposée ici par un autre appareil, en attente de décision.
#[derive(Debug, Clone)]
pub struct Offre {
    pub de: String,
    pub elements: Vec<Element>,
    /// Ceux qui remplaceraient une clé ou un mot de passe déjà rangé ici.
    pub remplace: Vec<String>,
    pub expire: Instant,
}

/// Temps laissé pour accepter une copie sur l'appareil cible.
pub const ACCORD: Duration = Duration::from_secs(if cfg!(test) { 5 } else { 120 });

/// Clés et comptes de cet appareil qu'on peut copier (une valeur au trousseau).
pub fn a_copier() -> Vec<Element> {
    let mut v: Vec<Element> = crate::cles::FOURNISSEURS
        .iter()
        .filter(|f| crate::cles::cle(f.id).is_some())
        .map(|f| Element { genre: "cle".into(), id: f.id.into(), nom: f.nom.into(), compte: None })
        .collect();
    for c in crate::config::Config::load().mail {
        if crate::cles::lookup(&["service", "lkatta", "compte", &c.adresse]).is_some() {
            v.push(Element { genre: "mail".into(), id: c.adresse.clone(), nom: t!("compte mail {}", c.adresse).into(), compte: Some(c) });
        }
    }
    v
}

/// Valeur au trousseau de cet appareil (au moment d'envoyer, jamais avant).
fn valeur(e: &Element) -> Option<String> {
    match e.genre.as_str() {
        "cle" => crate::cles::cle(&e.id),
        _ => crate::cles::lookup(&e.attrs()?),
    }
}

/// Range au trousseau de cet appareil ; un compte mail inconnu ici est ajouté aux réglages.
fn ranger_trousseau(e: &Element, v: &str) -> Result<(), String> {
    match e.genre.as_str() {
        "cle" => crate::cles::set_cle(&e.id, v),
        "mail" => {
            if v.is_empty() {
                return Err(t!("mot de passe vide").into());
            }
            crate::mail::set_password(&e.id, v)?;
            let mut cfg = crate::config::Config::load();
            if let Some(c) = &e.compte
                && !cfg.mail.iter().any(|x| x.adresse == e.id)
            {
                cfg.mail.push(c.clone());
                cfg.save().map_err(err)?;
            }
            Ok(())
        }
        _ => Err(t!("inconnu").into()),
    }
}

/// Ce que le maki apprend d'une copie (bulle, rechargement des réglages).
pub enum Avis {
    /// Une copie attend l'accord ici : appareil, éléments.
    Offre(String, Vec<String>),
    /// Clés et comptes rangés ici : appareil, éléments.
    Copie(String, Vec<String>),
    /// Un appareil lié pose une question au maki d'ici : appareil, début de la question.
    Demande(String, String),
    /// Un appareil lié suit le terminal de la bulle : appareil, titre de la commande.
    Terminal(String, String),
}

type Avertir = Box<dyn Fn(Avis) + Send + Sync>;
static AVIS: OnceLock<Avertir> = OnceLock::new();

pub fn sur_avis(f: impl Fn(Avis) + Send + Sync + 'static) {
    let _ = AVIS.set(Box::new(f));
}

impl Liaison {
    /// Copie en attente d'accord ici.
    pub fn offre(&self) -> Option<Offre> {
        let o = self.offre.lock().unwrap_or_else(|e| e.into_inner());
        o.clone().filter(|o| Instant::now() < o.expire)
    }

    /// Accepte ou refuse la copie en attente.
    pub fn decider_copie(&self, oui: bool) {
        if let Some(tx) = self.decision_copie.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = tx.send(oui);
        }
        *self.offre.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// Copie vers un appareil lié : l'accord est demandé là-bas avant tout envoi de valeur.
    pub fn copier(&self, a: &Appareil, choix: &[Element]) -> Result<String, String> {
        self.copier_avec(a, choix, &valeur)
    }

    fn copier_avec(&self, a: &Appareil, choix: &[Element], lire: &dyn Fn(&Element) -> Option<String>) -> Result<String, String> {
        if choix.is_empty() {
            return Err(t!("rien de choisi à copier").into());
        }
        let mut c = self.connecter(a)?;
        c.delai(Some(ACCORD + Duration::from_secs(15)));
        c.envoyer(&json!({"type": "copie?", "liste": choix}))?;
        let r = c.recevoir().map_err(|_| t!("« {} » n'a pas répondu à temps", a.nom).to_string())?;
        match r["type"].as_str() {
            Some("accord") if r["ordinateur"] == true => {}
            Some("accord") => return Err(t!("« {} » n'est pas un ordinateur : les clés ne vont jamais vers une tablette ou un téléphone.", a.nom).into()),
            Some("occupe") => return Err(t!("« {} » a déjà une copie en attente.", a.nom).into()),
            _ => {
                self.noter(&format!("copie vers {} refusée", a.nom));
                return Err(t!("Copie refusée sur « {} » (ou pas de réponse dans les 2 minutes).", a.nom).into());
            }
        }
        let mut liste = vec![];
        let mut manque = vec![];
        for e in choix {
            match lire(e) {
                Some(v) => liste.push(json!({"element": e, "valeur": v})),
                None => manque.push(e.nom.clone()),
            }
        }
        c.envoyer(&json!({"type": "copie", "liste": liste}))?;
        drop(liste);
        let r = c.recevoir()?;
        let ranges: Vec<String> = serde_json::from_value(r["ranges"].clone()).unwrap_or_default();
        let erreurs: Vec<String> = serde_json::from_value(r["erreurs"].clone()).unwrap_or_default();
        // Noté pour pouvoir dire quoi changer si l'appareil est retiré un jour.
        let mut l = self.appareils();
        if let Some(x) = l.iter_mut().find(|x| x.cle == a.cle) {
            for n in &ranges {
                if !x.recus.contains(n) {
                    x.recus.push(n.clone());
                }
            }
            let _ = self.sauver(&l);
        }
        self.noter(&format!("copie vers {} : {} élément(s) rangé(s)", a.nom, ranges.len()));
        let mut m = if ranges.is_empty() { t!("Rien n'a été rangé sur « {} ».", a.nom).to_string() } else { t!("Rangé au trousseau de « {} » : {}.", a.nom, ranges.join(", ")) };
        manque.extend(erreurs);
        if !manque.is_empty() {
            m = format!("{m} {}", t!("Pas copié : {}.", manque.join(" ; ")));
        }
        Ok(m)
    }

    /// Copie proposée par l'appareil `de` : accord demandé ici, puis rangement.
    fn accueillir_copie(&self, de: &str, m: &Value, c: &mut Canal, ranger: &dyn Fn(&Element, &str) -> Result<(), String>) -> Result<(), String> {
        let elements: Vec<Element> = serde_json::from_value::<Vec<Element>>(m["liste"].clone()).unwrap_or_default().into_iter().filter(Element::valide).take(40).collect();
        if elements.is_empty() {
            return c.envoyer(&json!({"type": "refus"}));
        }
        let (tx, rx) = channel();
        {
            let mut o = self.offre.lock().unwrap_or_else(|e| e.into_inner());
            if o.as_ref().is_some_and(|o| Instant::now() < o.expire) {
                return c.envoyer(&json!({"type": "occupe"}));
            }
            let remplace = if cfg!(test) { vec![] } else { elements.iter().filter(|e| e.attrs().and_then(|a| crate::cles::lookup(&a)).is_some()).map(|e| e.nom.clone()).collect() };
            *o = Some(Offre { de: de.into(), elements: elements.clone(), remplace, expire: Instant::now() + ACCORD });
            *self.decision_copie.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
        }
        self.noter(&format!("copie proposée par {de} : {} élément(s)", elements.len()));
        if let Some(f) = AVIS.get() {
            f(Avis::Offre(de.into(), elements.iter().map(|e| e.nom.clone()).collect()));
        }
        let oui = rx.recv_timeout(ACCORD).unwrap_or(false);
        *self.offre.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *self.decision_copie.lock().unwrap_or_else(|e| e.into_inner()) = None;
        if !oui {
            self.noter(&format!("copie de {de} refusée ici"));
            return c.envoyer(&json!({"type": "refus"}));
        }
        c.envoyer(&json!({"type": "accord", "ordinateur": true}))?;
        c.delai(Some(Duration::from_secs(30)));
        let r = c.recevoir()?;
        let (mut ranges, mut erreurs) = (vec![], vec![]);
        if r["type"] == "copie" {
            for x in r["liste"].as_array().map(Vec::as_slice).unwrap_or_default().iter().take(40) {
                let (Ok(e), Some(v)) = (serde_json::from_value::<Element>(x["element"].clone()), x["valeur"].as_str()) else { continue };
                // Seulement ce qui a été montré et accepté ici.
                if !elements.contains(&e) {
                    continue;
                }
                match ranger(&e, v) {
                    Ok(()) => ranges.push(e.nom.clone()),
                    Err(er) => erreurs.push(format!("{} ({er})", e.nom)),
                }
            }
        }
        self.noter(&format!("copie de {de} : {} élément(s) rangé(s)", ranges.len()));
        if let Some(f) = AVIS.get() {
            f(Avis::Copie(de.into(), ranges.clone()));
        }
        c.envoyer(&json!({"type": "rangees", "ranges": ranges, "erreurs": erreurs}))
    }
}

// --- Parler au maki d'un autre appareil (étape 4) ---------------------------------------------

/// Temps laissé pour répondre « Oui / Non » à une action demandée par le maki d'en face.
pub const ACCORD_DISTANT: Duration = Duration::from_secs(if cfg!(test) { 5 } else { 5 * 60 });
/// Silence le plus long accepté pendant une réponse (un modèle local lent, une recherche).
const SILENCE: Duration = Duration::from_secs(if cfg!(test) { 10 } else { 10 * 60 });
/// Une seule question venue d'ailleurs à la fois sur cet appareil.
static DEMANDE_EN_COURS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Ce qui part avec la question : les derniers échanges (texte seulement), le côté et le mode.
pub fn demande(historique: &[Value], cote: crate::fils::Cote, mode: crate::brain::Mode) -> Value {
    let mut h: Vec<Value> = historique
        .iter()
        .filter(|m| (m["role"] == "user" || m["role"] == "assistant") && m["content"].as_str().is_some_and(|c| !c.trim().is_empty()))
        .map(|m| json!({"role": m["role"], "content": m["content"]}))
        .collect();
    if h.len() > 16 {
        h.drain(..h.len() - 16);
    }
    let cote = if cote == crate::fils::Cote::Code { "code" } else { "discussion" };
    let mode = match mode {
        crate::brain::Mode::Recherche => "recherche",
        crate::brain::Mode::Agent => "agent",
        crate::brain::Mode::Discussion => "discussion",
    };
    json!({"type": "demande", "historique": h, "cote": cote, "mode": mode})
}

/// Historique reçu, vérifié : rôles connus, textes bornés, la dernière entrée est une question.
fn historique_recu(m: &Value) -> Option<Vec<Value>> {
    let l = m["historique"].as_array()?;
    let mut h = vec![];
    for x in l.iter().rev().take(16).rev() {
        let role = x["role"].as_str()?;
        if role != "user" && role != "assistant" {
            return None;
        }
        let c: String = x["content"].as_str()?.chars().take(20_000).collect();
        h.push(json!({"role": role, "content": c}));
    }
    (h.last()?["role"] == "user").then_some(h)
}

/// Côté de l'appareil qui répond : les étapes et les demandes d'accord partent vers le demandeur.
struct Demandeur<'a> {
    c: &'a mut Canal,
    /// Le demandeur est parti (arrêt, réseau) : plus rien n'est accordé.
    parti: bool,
}

impl crate::brain::Host for Demandeur<'_> {
    fn confirm(&mut self, q: &str) -> bool {
        if self.parti {
            return false;
        }
        if self.c.envoyer(&json!({"type": "accord?", "question": crate::souvenirs::masquer(q)})).is_err() {
            self.parti = true;
            return false;
        }
        self.c.delai(Some(ACCORD_DISTANT));
        let r = self.c.recevoir();
        self.c.delai(Some(SILENCE));
        match r {
            Ok(r) => r["type"] == "accord" && r["oui"] == true,
            Err(_) => {
                self.parti = true;
                false
            }
        }
    }

    fn event(&mut self, e: crate::brain::Event) {
        use crate::brain::Event;
        if let Event::Tool(nom, _) = &e
            && crate::brain::OUTILS_TERMINAL.contains(&nom.as_str())
            && !self.parti
        {
            // Une commande va s'ouvrir dans le terminal de la bulle : le demandeur le suivra.
            let _ = self.c.envoyer(&json!({"type": "etape", "genre": "terminal"}));
        }
        let m = match e {
            Event::Engine(n) => json!({"type": "etape", "genre": "moteur", "texte": n}),
            Event::Tool(_, quoi) => json!({"type": "etape", "genre": "outil", "texte": couper(&quoi, 200)}),
            // Le texte en cours n'est pas envoyé : seule la réponse finie part, secrets masqués.
            _ => return,
        };
        if !self.parti && self.c.envoyer(&m).is_err() {
            self.parti = true;
        }
    }
}

/// Le vrai travail d'une question venue d'ailleurs : le cerveau d'ici, outils d'écran retirés.
fn repondre_ici(de: &str, m: &Value, hist: &mut Vec<Value>, host: &mut dyn crate::brain::Host) -> Result<String, String> {
    let n = crate::controle::nouvelle_demande();
    crate::controle::adopter(n);
    let mode = match m["mode"].as_str() {
        Some("recherche") => crate::brain::Mode::Recherche,
        Some("agent") => crate::brain::Mode::Agent,
        _ => crate::brain::Mode::Discussion,
    };
    let cote = if m["cote"] == "code" { crate::fils::Cote::Code } else { crate::fils::Cote::Discussion };
    let mode = if cote == crate::fils::Cote::Code && mode == crate::brain::Mode::Discussion { crate::brain::Mode::Agent } else { mode };
    let cfg = crate::config::Config::load();
    let terminal = cfg.liaison.terminal && crate::console::disponible();
    crate::brain::Brain::new(cfg).with_mode(mode).with_cote(cote, None).with_distant(de, terminal).reply(hist, host)
}

type Repondeur = dyn Fn(&str, &Value, &mut Vec<Value>, &mut dyn crate::brain::Host) -> Result<String, String>;

impl Liaison {
    /// Pose une question au maki de l'appareil `a` : ses étapes et ses demandes d'accord
    /// arrivent ici (`host`), sa réponse finie est rendue.
    pub fn demander(&self, a: &Appareil, demande: &Value, host: &mut dyn crate::brain::Host) -> Result<String, String> {
        use crate::brain::Event;
        let mut c = self.connecter(a)?;
        c.delai(Some(SILENCE + Duration::from_secs(30)));
        c.envoyer(demande)?;
        self.noter(&format!("question au maki de {}", a.nom));
        loop {
            let m = c.recevoir().map_err(|_| t!("« {} » ne répond plus.", a.nom).to_string())?;
            if crate::controle::arrete() {
                return Err(crate::controle::ARRETE.into());
            }
            match m["type"].as_str() {
                Some("etape") if m["genre"] == "terminal" => {
                    // Le terminal de là-bas va s'afficher ici, dès que la commande y tourne.
                    let nom = a.nom.clone();
                    std::thread::spawn(move || {
                        let _ = suivre_terminal(&nom, true);
                    });
                }
                Some("etape") if m["genre"] == "moteur" => host.event(Event::Engine(format!("{} · {}", a.nom, couper(m["texte"].as_str().unwrap_or(""), 80)))),
                Some("etape") => host.event(Event::Tool("distant".into(), format!("{} : {}", a.nom, couper(m["texte"].as_str().unwrap_or(""), 200)))),
                Some("accord?") => {
                    let q = couper(m["question"].as_str().unwrap_or(""), 600);
                    let oui = host.confirm(&t!("Le maki de « {} » demande : {}", a.nom, q));
                    c.envoyer(&json!({"type": "accord", "oui": oui}))?;
                }
                Some("reponse") => return Ok(m["texte"].as_str().unwrap_or("").to_string()),
                Some("erreur") => return Err(t!("« {} » : {}", a.nom, m["texte"].as_str().unwrap_or("")).to_string()),
                Some("refus") => return Err(t!("Le maki de « {} » ne répond pas aux appareils liés (Réglages → Appareils, là-bas).", a.nom).into()),
                Some("occupe") => return Err(t!("Le maki de « {} » répond déjà à une autre question d'un appareil lié ; réessaie dans un moment.", a.nom).into()),
                _ => return Err(t!("« {} » ne connaît pas encore cette demande (mets L Katta à jour là-bas).", a.nom).into()),
            }
        }
    }

    /// Question venue de l'appareil `de` : répondue ici, accords demandés là-bas.
    fn accueillir_demande(&self, de: &str, m: &Value, c: &mut Canal, permis: bool, travail: &Repondeur) -> Result<(), String> {
        if !permis {
            return c.envoyer(&json!({"type": "refus"}));
        }
        let Some(mut hist) = historique_recu(m) else {
            return c.envoyer(&json!({"type": "erreur", "texte": t!("question illisible")}));
        };
        if DEMANDE_EN_COURS.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return c.envoyer(&json!({"type": "occupe"}));
        }
        struct Fin;
        impl Drop for Fin {
            fn drop(&mut self) {
                DEMANDE_EN_COURS.store(false, std::sync::atomic::Ordering::SeqCst);
            }
        }
        let _fin = Fin;
        self.noter(&format!("question de {de}"));
        if let Some(f) = AVIS.get() {
            let q = hist.last().and_then(|x| x["content"].as_str()).unwrap_or("");
            f(Avis::Demande(de.into(), couper(q, 90)));
        }
        c.delai(Some(SILENCE));
        let mut host = Demandeur { c, parti: false };
        let r = travail(de, m, &mut hist, &mut host);
        if host.parti {
            return Ok(());
        }
        let r = match r {
            Ok(t) => json!({"type": "reponse", "texte": crate::souvenirs::masquer(&t)}),
            Err(e) => json!({"type": "erreur", "texte": crate::souvenirs::masquer(&e)}),
        };
        host.c.envoyer(&r)
    }
}

/// Noms des appareils liés, relus au plus toutes les 5 s (le dessin de la bulle l'appelle).
pub fn noms_appareils() -> Vec<String> {
    static CACHE: Mutex<Option<(Instant, Vec<String>)>> = Mutex::new(None);
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((t, v)) = c.as_ref()
        && t.elapsed() < Duration::from_secs(5)
    {
        return v.clone();
    }
    let v: Vec<String> = std::fs::read_to_string(dossier().join("appareils.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<Appareil>>(&s).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|a| a.nom)
        .collect();
    *c = Some((Instant::now(), v.clone()));
    v
}

/// Pose une question au maki de l'appareil lié `nom`.
pub fn demander_a(nom: &str, demande: &Value, host: &mut dyn crate::brain::Host) -> Result<String, String> {
    let l = locale()?;
    let a = l.appareils().into_iter().find(|a| a.nom == nom).ok_or_else(|| t!("aucun appareil lié ne s'appelle « {} »", nom).to_string())?;
    l.demander(&a, demande, host)
}


// --- Terminal de la bulle partagé (étape 4b) --------------------------------------------------

/// Octets du journal envoyés au plus par réponse.
const MORCEAU_TERMINAL: u64 = 256 * 1024;
/// Appareils dont le terminal est déjà recopié ici (un fil chacun).
static SUIVIS: Mutex<Vec<String>> = Mutex::new(vec![]);

/// Dossier de commande d'ici désigné par `id` (nom d'un dossier de `racine`, jamais un chemin
/// ni un terminal lui-même recopié d'ailleurs) ; sans `id` : la dernière commande.
fn dossier_terminal(racine: &std::path::Path, id: Option<&str>) -> Option<PathBuf> {
    let d = match id {
        Some(id) if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') => racine.join(id),
        Some(_) => return None,
        None => PathBuf::from(std::fs::read_to_string(racine.join("courante")).ok()?.trim()),
    };
    (d.starts_with(racine) && d.join("journal.txt").exists() && !crate::console::distant(&d)).then_some(d)
}

impl Liaison {
    /// Un appareil lié suit le terminal de la bulle : la suite du journal (à partir de `lu`),
    /// l'état, et ses touches écrites dans la commande si elle tourne encore.
    fn servir_terminal(&self, de: &str, m: &Value, permis: bool, racine: &std::path::Path) -> Value {
        static ANNONCES: Mutex<Vec<String>> = Mutex::new(vec![]);
        if !permis {
            return json!({"type": "refus"});
        }
        let Some(d) = dossier_terminal(racine, m["id"].as_str()) else {
            return json!({"type": "terminal", "aucun": true});
        };
        let id = d.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let titre = std::fs::read_to_string(d.join("titre")).unwrap_or_default().trim().to_string();
        let vivante = crate::console::vivante(&d);
        // Touches de l'appareil qui suit (mot de passe compris : il ne fait que passer).
        if let Some(t) = m["touches"].as_str().and_then(|t| B64.decode(t).ok())
            && !t.is_empty()
            && t.len() <= 4096
            && vivante
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            if let Ok(mut f) = std::fs::OpenOptions::new().write(true).custom_flags(libc::O_NONBLOCK).open(d.join("entree")) {
                let _ = f.write_all(&t);
            }
        }
        let lu = m["lu"].as_u64().unwrap_or(0);
        let mut octets = vec![];
        if let Ok(mut f) = std::fs::File::open(d.join("journal.txt")) {
            use std::io::Seek as _;
            if f.seek(std::io::SeekFrom::Start(lu)).is_ok() {
                let _ = (&mut f).take(MORCEAU_TERMINAL).read_to_end(&mut octets);
            }
        }
        let cle = format!("{de}\u{1}{id}");
        let mut a = ANNONCES.lock().unwrap_or_else(|e| e.into_inner());
        if !a.contains(&cle) {
            a.push(cle);
            self.noter(&format!("terminal suivi par {de}"));
            if let Some(f) = AVIS.get() {
                f(Avis::Terminal(de.into(), couper(&titre, 80)));
            }
        }
        let mdp = vivante && crate::console::echo_coupe(&d).unwrap_or(false);
        json!({
            "type": "terminal", "id": id, "titre": titre, "octets": B64.encode(&octets), "lu": lu + octets.len() as u64,
            "vivante": vivante, "code": crate::console::code(&d), "mdp": mdp,
        })
    }
}

/// Recopie ici le terminal de la bulle de l'appareil lié `nom`, et y renvoie ce qui est tapé.
/// `attendre` : attendre (30 s au plus) qu'une commande y tourne (lancée par son maki à notre
/// demande) ; sinon la dernière commande, même finie.
pub fn suivre_terminal(nom: &str, attendre: bool) -> Result<String, String> {
    let l = locale()?;
    let a = l.appareils().into_iter().find(|a| a.nom == nom).ok_or_else(|| t!("aucun appareil lié ne s'appelle « {} »", nom).to_string())?;
    l.suivre_terminal_de(&a, attendre, &crate::console::racine()).map(|_| t!("Terminal de « {} » affiché ici.", a.nom).to_string())
}

impl Liaison {
    /// Recopie le terminal de `a` dans un dossier neuf de `base` ; rend ce dossier.
    fn suivre_terminal_de(&self, a: &Appareil, attendre: bool, base: &std::path::Path) -> Result<PathBuf, String> {
        {
            let mut s = SUIVIS.lock().unwrap_or_else(|e| e.into_inner());
            if s.contains(&a.nom) {
                return Err(t!("Le terminal de « {} » est déjà affiché.", a.nom).into());
            }
            s.push(a.nom.clone());
        }
        struct Fin(String);
        impl Drop for Fin {
            fn drop(&mut self) {
                SUIVIS.lock().unwrap_or_else(|e| e.into_inner()).retain(|n| n != &self.0);
            }
        }
        let fin = Fin(a.nom.clone());
        let mut c = self.connecter(a)?;
        c.delai(Some(Duration::from_secs(15)));
        let debut = Instant::now();
        let premier = loop {
            c.envoyer(&json!({"type": "terminal", "lu": 0}))?;
            let r = c.recevoir()?;
            match r["type"].as_str() {
                Some("refus") => return Err(t!("« {} » ne partage pas le terminal de sa bulle (Réglages → Appareils, là-bas).", a.nom).into()),
                Some("terminal") if r["aucun"] != true && (!attendre || r["vivante"] == true) => break r,
                Some("terminal") if attendre && debut.elapsed() < Duration::from_secs(30) => std::thread::sleep(Duration::from_millis(700)),
                Some("terminal") => return Err(t!("Aucune commande dans le terminal de « {} ».", a.nom).into()),
                _ => return Err(t!("« {} » ne connaît pas encore cette demande (mets L Katta à jour là-bas).", a.nom).into()),
            }
        };
        let id = premier["id"].as_str().unwrap_or("").to_string();
        let d = crate::console::miroir(base, &a.nom, premier["titre"].as_str().unwrap_or(""))?;
        let dd = d.clone();
        std::thread::spawn(move || {
            let _fin = fin;
            recopier(&mut c, &dd, &id, premier);
        });
        Ok(d)
    }
}

/// Fil de recopie : applique chaque réponse au dossier miroir, renvoie les touches, jusqu'à la fin.
fn recopier(c: &mut Canal, d: &std::path::Path, id: &str, mut r: Value) {
    use std::os::unix::fs::OpenOptionsExt as _;
    // Le tube est ouvert en lecture-écriture : jamais de fin de fichier, jamais bloquant.
    let mut tube = std::fs::OpenOptions::new().read(true).write(true).custom_flags(libc::O_NONBLOCK).open(d.join("entree")).ok();
    let mut montre = false;
    loop {
        if let Some(o) = r["octets"].as_str().and_then(|o| B64.decode(o).ok())
            && !o.is_empty()
            && let Ok(mut f) = std::fs::OpenOptions::new().append(true).open(d.join("journal.txt"))
        {
            let _ = f.write_all(&o);
        }
        let _ = std::fs::write(d.join("vu"), b"");
        if r["mdp"] == true {
            let _ = std::fs::write(d.join("mdp"), b"");
        } else {
            let _ = std::fs::remove_file(d.join("mdp"));
        }
        if !montre {
            crate::console::montrer(d);
            montre = true;
        }
        let lu = r["lu"].as_u64().unwrap_or(0);
        if r["vivante"] != true {
            let code = r["code"].as_i64().unwrap_or(-1);
            let _ = std::fs::write(d.join("code"), code.to_string());
            return;
        }
        // Touches tapées ici depuis le dernier tour.
        let mut touches = vec![];
        if let Some(t) = &mut tube {
            let mut buf = [0u8; 4096];
            if let Ok(n) = t.read(&mut buf) {
                touches.extend_from_slice(&buf[..n]);
            }
        }
        // Plus vite quand ça bouge.
        let pause = if touches.is_empty() && r["octets"].as_str().is_none_or(str::is_empty) { 500 } else { 120 };
        std::thread::sleep(Duration::from_millis(pause));
        let mut q = json!({"type": "terminal", "id": id, "lu": lu});
        if !touches.is_empty() {
            q["touches"] = json!(B64.encode(&touches));
        }
        touches.fill(0);
        r = match c.envoyer(&q).and_then(|_| c.recevoir()) {
            Ok(r) if r["type"] == "terminal" && r["aucun"] != true => r,
            _ => {
                let _ = std::fs::write(d.join("code"), "-1");
                return;
            }
        };
    }
}

/// Une liaison d'essai entre deux instances du même processus.
#[cfg(test)]
pub(crate) fn essai_paire(dossier: &std::path::Path, nom: &str) -> Arc<Liaison> {
    let (p, q) = nouvelle_paire();
    Liaison::new(dossier.to_path_buf(), p, q, nouveau_coffre(), nom.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attendre(l: &Liaison, f: impl Fn(&Etat) -> bool) -> Etat {
        for _ in 0..200 {
            let e = l.etat();
            if f(&e) {
                return e;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        l.etat()
    }

    fn deux(nom: &str) -> (Arc<Liaison>, Arc<Liaison>, PathBuf) {
        deux_avec(nom, false)
    }

    /// `vraie` : A répond comme le maki (`repondre`) au lieu de renvoyer ce qu'il reçoit.
    fn deux_avec(nom: &str, vraie: bool) -> (Arc<Liaison>, Arc<Liaison>, PathBuf) {
        let d = std::env::temp_dir().join(format!("lkatta-liaison-{nom}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let a = essai_paire(&d.join("a"), "pc-a");
        let b = essai_paire(&d.join("b"), "tablette-b");
        let loc = SocketAddr::from(([127, 0, 0, 1], 0));
        if vraie {
            let moi = a.clone();
            a.ecouter(&[loc], Arc::new(move |c| repondre(&moi, c))).unwrap();
        } else {
            a.ecouter(&[loc], Arc::new(gerer_essai)).unwrap();
        }
        b.ecouter(&[loc], Arc::new(gerer_essai)).unwrap();
        (a, b, d)
    }

    fn gerer_essai(mut c: Canal) {
        while let Ok(m) = c.recevoir() {
            if c.envoyer(&json!({"echo": m})).is_err() {
                break;
            }
        }
    }

    #[test]
    fn appaire_puis_parle_chiffre() {
        let (a, b, d) = deux("ok");
        let (code, qr) = a.inviter();
        assert_eq!(code.len(), 9);
        let (adr, c, k) = lire_qr(&qr).unwrap();
        assert_eq!(k, empreinte(&a.public));
        // B scanne le QR : la clé de A est vérifiée en plus du code.
        b.rejoindre(&qr, "");
        let ea = attendre(&a, |e| matches!(e, Etat::Verifier { .. }));
        let eb = attendre(&b, |e| matches!(e, Etat::Verifier { .. }));
        let (Etat::Verifier { code: ca, nom: na }, Etat::Verifier { code: cb, nom: nb }) = (ea, eb) else { panic!("vérification attendue") };
        assert_eq!(ca, cb, "même code de vérification des deux côtés");
        assert_eq!((na.as_str(), nb.as_str()), ("tablette-b", "pc-a"));
        assert_eq!(c.len(), 8);
        let _ = adr;
        a.decider(true);
        b.decider(true);
        assert!(matches!(attendre(&a, |e| matches!(e, Etat::Lie { .. })), Etat::Lie { .. }));
        assert!(matches!(attendre(&b, |e| matches!(e, Etat::Lie { .. })), Etat::Lie { .. }));
        // Canal chiffré, dans les deux sens.
        let vers_a = b.appareils().pop().unwrap();
        let mut ch = b.connecter(&vers_a).unwrap();
        ch.envoyer(&json!({"type": "ping", "long": "x".repeat(100_000)})).unwrap();
        assert_eq!(ch.recevoir().unwrap()["echo"]["type"], "ping");
        let vers_b = a.appareils().pop().unwrap();
        let mut ch = a.connecter(&vers_b).unwrap();
        ch.envoyer(&json!({"type": "ping"})).unwrap();
        assert!(ch.recevoir().is_ok());
        // Les deux gardent le même secret de paire, masqué différemment dans chaque fichier.
        assert_eq!(a.secret_de(&vers_b), b.secret_de(&vers_a));
        assert!(a.secret_de(&vers_b).is_some() && vers_a.secret != vers_b.secret);
        assert!(!std::fs::read_to_string(a.fichier()).unwrap().contains(&B64.encode(a.secret_de(&vers_b).unwrap())));
        // La bonne clé X25519 mais un mauvais secret de paire (identité contrefaite) : refusé.
        let mut faux = vers_a.clone();
        faux.secret = b.masquer_secret(&faux.cle, &[9u8; 32]);
        let refuse = match b.connecter(&faux) {
            Err(_) => true,
            Ok(mut c) => c.envoyer(&json!({"type": "ping"})).is_err() || c.recevoir().is_err(),
        };
        assert!(refuse, "sans le secret de paire, la clé seule ne suffit pas");
        // Lié par une version sans secret de paire : à relier, dit clairement.
        crate::lang::regler("fr");
        faux.secret.clear();
        assert!(b.connecter(&faux).err().is_some_and(|e| e.contains("relie-le")));
        // Retiré : refusé aussitôt, même sur un canal déjà ouvert.
        let mut ouvert = b.connecter(&vers_a).unwrap();
        ouvert.envoyer(&json!({"type": "ping"})).unwrap();
        assert!(ouvert.recevoir().is_ok());
        a.retirer("tablette-b").unwrap();
        assert!(ouvert.envoyer(&json!({"type": "ping"})).is_err() || ouvert.recevoir().is_err(), "le canal ouvert se ferme au retrait");
        // Une entrée altérée ou recopiée d'un autre appareil est rejetée (sceau).
        let mut abime = vers_a.clone();
        let mut octets = B64.decode(&abime.secret).unwrap();
        octets[20] ^= 1;
        abime.secret = B64.encode(octets);
        assert!(b.secret_de(&abime).is_none());
        assert_ne!(b.masquer_secret(&vers_a.cle, &[1u8; 32]), b.masquer_secret(&vers_a.cle, &[1u8; 32]), "un aléa par entrée");
        assert_eq!(nom_propre("pc\n\u{1b}[31m-a  "), "pc[31m-a");
        let mut ch = b.connecter(&vers_a);
        let refuse = match &mut ch {
            Err(_) => true,
            Ok(c) => c.envoyer(&json!({"type": "ping"})).is_err() || c.recevoir().is_err(),
        };
        assert!(refuse, "un appareil retiré ne passe plus");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn notifications_livrees_et_filtrees() {
        let (a, b, d) = deux("notifs");
        let (code, _) = a.inviter();
        let adr = a.ecoute.lock().unwrap()[0].to_string();
        b.rejoindre(&adr, &code);
        attendre(&a, |e| matches!(e, Etat::Verifier { .. }));
        attendre(&b, |e| matches!(e, Etat::Verifier { .. }));
        a.decider(true);
        b.decider(true);
        attendre(&b, |e| matches!(e, Etat::Lie { .. }));
        // Livraison par le canal chiffré (le serveur d'essai renvoie ce qu'il reçoit).
        let n = Notif::nouvelle("rappel", "Rappel", "Appeler le garage", vec![]);
        let vers_a = b.appareils().pop().unwrap();
        let mut ch = b.connecter(&vers_a).unwrap();
        ch.envoyer(&json!({"type": "notifs", "liste": [n.clone()]})).unwrap();
        let r = ch.recevoir().unwrap();
        let recue: Vec<Notif> = serde_json::from_value(r["echo"]["liste"].clone()).unwrap();
        assert_eq!(recue, vec![n.clone()]);
        // Montrée une seule fois.
        assert!(premiere_fois(&n.id) && !premiere_fois(&n.id));
        // Bulle : nom de l'appareil, âge si elle a attendu, jamais de lien.
        let mut vieille = n.clone();
        vieille.quand -= 25 * 60;
        let m = bulle("Dell", &vieille, chrono::Local::now().timestamp());
        assert!(m.title.starts_with("Dell · ") && m.text.contains("25") && m.link.is_none());
        assert_eq!(m.kind, crate::conseils::Kind::Reminder);
        // Secrets masqués avant le départ.
        let s = Notif::nouvelle("mail", "Nouveau mail", concat!("mot de passe : ", "Xq7-essai-Lk42"), vec![]);
        assert!(!s.texte.contains("Lk42"));
        // Filtres de l'appareil qui reçoit.
        let mut cfg = crate::config::LiaisonCfg::default();
        assert!(a_montrer(&cfg, &n, &[]));
        cfg.rappels = false;
        assert!(!a_montrer(&cfg, &n, &[]));
        cfg = crate::config::LiaisonCfg::default();
        cfg.recevoir = false;
        assert!(!a_montrer(&cfg, &n, &[]));
        // Même compte mail suivi ici : déjà affiché localement, pas deux fois.
        let cfg = crate::config::LiaisonCfg::default();
        let src = source("mail:moi@exemple.org");
        let m = Notif::nouvelle("mail", "Nouveau mail", "Sujet", vec![src.clone()]);
        assert!(!a_montrer(&cfg, &m, std::slice::from_ref(&src)));
        assert!(a_montrer(&cfg, &m, &[source("mail:autre@exemple.org")]));
        assert_eq!(src, source("mail:MOI@exemple.org "));
        assert!(!a_montrer(&cfg, &Notif::nouvelle("inconnu", "x", "y", vec![]), &[]));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Un appareil injoignable reçoit la notification à son retour (file du facteur).
    #[test]
    fn notification_gardee_puis_livree() {
        static RECUES: Mutex<Vec<String>> = Mutex::new(vec![]);
        sur_notif(|n, _| RECUES.lock().unwrap().push(n.texte.clone()));
        let (a, b, d) = deux_avec("facteur", true);
        let (code, _) = a.inviter();
        let adr = a.ecoute.lock().unwrap()[0].to_string();
        b.rejoindre(&adr, &code);
        attendre(&a, |e| matches!(e, Etat::Verifier { .. }));
        attendre(&b, |e| matches!(e, Etat::Verifier { .. }));
        a.decider(true);
        b.decider(true);
        attendre(&b, |e| matches!(e, Etat::Lie { .. }));
        // A « éteint » : son adresse ne répond plus.
        let fichier = d.join("b").join("appareils.json");
        let vrai = std::fs::read_to_string(&fichier).unwrap();
        let mort = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string();
        std::fs::write(&fichier, vrai.replace(&adr, &mort)).unwrap();
        let (tx, rx) = channel();
        let bb = b.clone();
        let fil = std::thread::spawn(move || facteur(rx, move || Some(bb.clone())));
        let texte = format!("rappel d'essai {}", std::process::id());
        tx.send(Notif::nouvelle("rappel", "Rappel", &texte, vec![])).unwrap();
        std::thread::sleep(Duration::from_millis(1500));
        assert!(!RECUES.lock().unwrap().contains(&texte), "A est injoignable");
        // A revient : livrée au passage suivant, une seule fois.
        std::fs::write(&fichier, &vrai).unwrap();
        for _ in 0..50 {
            if RECUES.lock().unwrap().contains(&texte) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        std::thread::sleep(Duration::from_millis(1500));
        drop(tx);
        fil.join().unwrap();
        let n = RECUES.lock().unwrap().iter().filter(|t| **t == texte).count();
        // La configuration réelle peut couper l'affichage des rappels : alors rien n'est montré.
        if crate::config::Config::load().liaison.recevoir && crate::config::Config::load().liaison.rappels {
            assert_eq!(n, 1, "livrée une fois au retour");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Appaire A et B (A invite, B rejoint, les deux confirment).
    fn lier_paire(a: &Arc<Liaison>, b: &Arc<Liaison>) {
        let (code, _) = a.inviter();
        let adr = a.ecoute.lock().unwrap()[0].to_string();
        b.rejoindre(&adr, &code);
        attendre(a, |e| matches!(e, Etat::Verifier { .. }));
        attendre(b, |e| matches!(e, Etat::Verifier { .. }));
        a.decider(true);
        b.decider(true);
        attendre(a, |e| matches!(e, Etat::Lie { .. }));
        attendre(b, |e| matches!(e, Etat::Lie { .. }));
    }

    /// Décide sur A dès qu'une copie y attend ; renvoie l'offre vue (pour vérifier son contenu).
    fn decider_quand(a: &Arc<Liaison>, oui: bool) -> std::thread::JoinHandle<Option<Offre>> {
        let a = a.clone();
        std::thread::spawn(move || {
            for _ in 0..200 {
                if let Some(o) = a.offre() {
                    a.decider_copie(oui);
                    return Some(o);
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            None
        })
    }

    /// Parler au maki d'un autre appareil : étapes et demandes d'accord reviennent au
    /// demandeur ; secrets masqués ; refus si l'appareil ne répond pas aux appareils liés,
    /// question illisible ou déjà une en cours. Le cerveau est simulé (aucun modèle appelé).
    #[test]
    fn question_au_maki_d_un_autre_appareil() {
        use crate::brain::{Event, Host};
        static PERMIS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
        // Une demande à soi (comme le fil de la bulle) : un « arrêter » d'un autre essai ne la touche pas.
        crate::controle::adopter(u64::MAX);
        let d = std::env::temp_dir().join(format!("lkatta-liaison-demande-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let a = essai_paire(&d.join("a"), "pc-a");
        let b = essai_paire(&d.join("b"), "pc-b");
        let loc = SocketAddr::from(([127, 0, 0, 1], 0));
        let moi = a.clone();
        let cle = concat!("sk-", "or-v1-", "essaiessaiessai");
        a.ecouter(
            &[loc],
            Arc::new(move |mut c: Canal| {
                while let Ok(m) = c.recevoir() {
                    let permis = PERMIS.load(std::sync::atomic::Ordering::SeqCst);
                    let travail = |de: &str, _m: &Value, h: &mut Vec<Value>, host: &mut dyn Host| -> Result<String, String> {
                        assert_eq!(de, "pc-b");
                        host.event(Event::Engine("essai".into()));
                        host.event(Event::Tool("commande".into(), "$ ls".into()));
                        host.event(Event::Delta("texte en cours".into()));
                        let q = h.last().unwrap()["content"].as_str().unwrap().to_string();
                        let oui = host.confirm(&format!("Lancer « {q} » ? clé {}", concat!("sk-", "or-v1-", "essaiessaiessai")));
                        Ok(if oui { format!("fait, {}", concat!("sk-", "or-v1-", "essaiessaiessai")) } else { "pas fait".into() })
                    };
                    if moi.accueillir_demande("pc-b", &m, &mut c, permis, &travail).is_err() {
                        break;
                    }
                }
            }),
        )
        .unwrap();
        b.ecouter(&[loc], Arc::new(gerer_essai)).unwrap();
        lier_paire(&a, &b);
        let vers_a = b.appareils().pop().unwrap();

        struct H {
            oui: bool,
            vu: Vec<String>,
            questions: Vec<String>,
        }
        impl Host for H {
            fn confirm(&mut self, q: &str) -> bool {
                self.questions.push(q.to_string());
                self.oui
            }
            fn event(&mut self, e: Event) {
                match e {
                    Event::Engine(t) | Event::Tool(_, t) | Event::Delta(t) => self.vu.push(t),
                    _ => {}
                }
            }
        }
        let hist = vec![json!({"role": "user", "content": "bonjour"}), json!({"role": "assistant", "content": "salut"}), json!({"role": "tool", "content": "sortie"}), json!({"role": "user", "content": "nettoie /tmp"})];
        let q = demande(&hist, crate::fils::Cote::Code, crate::brain::Mode::Discussion);
        assert_eq!(q["historique"].as_array().unwrap().len(), 3, "les sorties d'outils ne partent pas");
        assert_eq!(q["cote"], "code");

        // Accepté ici : la réponse revient, la clé masquée partout.
        let mut h = H { oui: true, vu: vec![], questions: vec![] };
        let r = b.demander(&vers_a, &q, &mut h).unwrap();
        assert!(r.starts_with("fait"), "{r}");
        assert!(!r.contains(cle) && r.contains(crate::souvenirs::MASQUE), "{r}");
        assert_eq!(h.vu, vec!["pc-a · essai".to_string(), "pc-a : $ ls".to_string()], "étapes sans le texte en cours");
        assert_eq!(h.questions.len(), 1);
        assert!(h.questions[0].contains("pc-a") && h.questions[0].contains("nettoie /tmp"), "{:?}", h.questions);
        assert!(!h.questions[0].contains(cle));

        // Refusé ici : l'action ne se fait pas là-bas.
        let mut h = H { oui: false, vu: vec![], questions: vec![] };
        assert_eq!(b.demander(&vers_a, &q, &mut h).unwrap(), "pas fait");

        // Question mal formée (pas de question à la fin) : erreur, rien d'exécuté.
        let mut h = H { oui: true, vu: vec![], questions: vec![] };
        let mauvaise = json!({"type": "demande", "historique": [{"role": "assistant", "content": "x"}]});
        assert!(b.demander(&vers_a, &mauvaise, &mut h).is_err());
        assert!(h.questions.is_empty());

        // Déjà une question d'ailleurs en cours là-bas.
        DEMANDE_EN_COURS.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(b.demander(&vers_a, &q, &mut h).is_err());
        DEMANDE_EN_COURS.store(false, std::sync::atomic::Ordering::SeqCst);

        // L'appareil ne répond pas aux appareils liés (réglage coupé là-bas).
        PERMIS.store(false, std::sync::atomic::Ordering::SeqCst);
        assert!(b.demander(&vers_a, &q, &mut h).is_err());
        assert!(h.questions.is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Terminal partagé : le journal d'ici est recopié là-bas au fil de l'eau, les touches tapées
    /// là-bas arrivent dans la commande d'ici, la fin est vue ; refus si non partagé ; jamais un
    /// dossier hors de la racine ni un terminal lui-même recopié.
    #[test]
    fn terminal_partage_recopie_et_touches() {
        use std::os::unix::fs::OpenOptionsExt as _;
        static PERMIS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
        let d = std::env::temp_dir().join(format!("lkatta-liaison-terminal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let racine = d.join("console-a");
        let base = d.join("console-b");
        std::fs::create_dir_all(&base).unwrap();
        // Une commande qui tourne chez A (son processus : ce test).
        let cmd = racine.join("20261206-120000-000");
        std::fs::create_dir_all(&cmd).unwrap();
        let fifo = std::ffi::CString::new(cmd.join("entree").to_string_lossy().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        let mut tube_a = std::fs::OpenOptions::new().read(true).write(true).custom_flags(libc::O_NONBLOCK).open(cmd.join("entree")).unwrap();
        std::fs::write(cmd.join("titre"), "mise à jour").unwrap();
        std::fs::write(cmd.join("pid"), std::process::id().to_string()).unwrap();
        std::fs::write(cmd.join("debut"), chrono::Local::now().timestamp().to_string()).unwrap();
        std::fs::write(cmd.join("journal.txt"), "Script started\nbonjour\r\n").unwrap();
        std::fs::write(racine.join("courante"), cmd.to_string_lossy().as_bytes()).unwrap();

        let a = essai_paire(&d.join("a"), "pc-a");
        let b = essai_paire(&d.join("b"), "pc-b");
        let loc = SocketAddr::from(([127, 0, 0, 1], 0));
        let moi = a.clone();
        let r2 = racine.clone();
        a.ecouter(
            &[loc],
            Arc::new(move |mut c: Canal| {
                while let Ok(m) = c.recevoir() {
                    let r = moi.servir_terminal("pc-b", &m, PERMIS.load(std::sync::atomic::Ordering::SeqCst), &r2);
                    if c.envoyer(&r).is_err() {
                        break;
                    }
                }
            }),
        )
        .unwrap();
        b.ecouter(&[loc], Arc::new(gerer_essai)).unwrap();
        lier_paire(&a, &b);
        let vers_a = b.appareils().pop().unwrap();
        let attendre = |f: &dyn Fn() -> bool| {
            for _ in 0..100 {
                if f() {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            false
        };

        let m = b.suivre_terminal_de(&vers_a, false, &base).unwrap();
        assert!(crate::console::distant(&m));
        let journal = |p: &std::path::Path| std::fs::read_to_string(p.join("journal.txt")).unwrap_or_default();
        assert!(attendre(&|| journal(&m).contains("bonjour")));
        assert!(crate::console::vivante(&m));
        // Une seule recopie à la fois par appareil.
        assert!(b.suivre_terminal_de(&vers_a, false, &base).is_err());
        // La suite arrive.
        std::fs::OpenOptions::new().append(true).open(cmd.join("journal.txt")).unwrap().write_all(b"[O/n] ").unwrap();
        assert!(attendre(&|| journal(&m).ends_with("[O/n] ")));
        // Touches tapées ici (comme la bulle : dans le tube du miroir) : elles arrivent chez A.
        std::fs::OpenOptions::new().write(true).custom_flags(libc::O_NONBLOCK).open(m.join("entree")).unwrap().write_all(b"o\r").unwrap();
        let mut recu = vec![];
        for _ in 0..100 {
            let mut buf = [0u8; 64];
            if let Ok(n) = tube_a.read(&mut buf) {
                recu.extend_from_slice(&buf[..n]);
            }
            if recu == b"o\r" {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(recu, b"o\r");
        // Fin de la commande : vue ici, la recopie s'arrête.
        std::fs::write(cmd.join("code"), "0").unwrap();
        assert!(attendre(&|| crate::console::code(&m) == Some(0)));
        assert!(attendre(&|| !SUIVIS.lock().unwrap().contains(&"pc-a".to_string())));
        assert!(!crate::console::vivante(&m));

        // Jamais hors de la racine, jamais un terminal recopié.
        assert!(dossier_terminal(&racine, Some("../a")).is_none());
        assert!(dossier_terminal(&base, Some(m.file_name().unwrap().to_str().unwrap())).is_none());
        // Pas de commande vivante et on attend une : rien.
        PERMIS.store(false, std::sync::atomic::Ordering::SeqCst);
        assert!(b.suivre_terminal_de(&vers_a, false, &base).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn outils_hors_distance_existent() {
        let noms: Vec<String> = crate::tools::schemas().as_array().unwrap().iter().map(|t| t["function"]["name"].as_str().unwrap().to_string()).collect();
        for n in crate::brain::HORS_DISTANCE.iter().chain(crate::brain::OUTILS_TERMINAL.iter()) {
            assert!(noms.iter().any(|x| x == n), "outil inconnu : {n}");
        }
    }

    /// Copie des clés : rien ne part sans l'accord de la cible ; seul ce qui a été montré et
    /// accepté est rangé ; jamais vers un appareil qui ne se dit pas ordinateur. Le rangement
    /// est simulé : le vrai trousseau n'est jamais touché par les essais.
    #[test]
    fn copie_avec_accord_des_deux_cotes() {
        static RANGES: Mutex<Vec<(String, String)>> = Mutex::new(vec![]);
        let d = std::env::temp_dir().join(format!("lkatta-liaison-copie-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let a = essai_paire(&d.join("a"), "pc-a");
        let b = essai_paire(&d.join("b"), "pc-b");
        let loc = SocketAddr::from(([127, 0, 0, 1], 0));
        let moi = a.clone();
        a.ecouter(
            &[loc],
            Arc::new(move |mut c: Canal| {
                while let Ok(m) = c.recevoir() {
                    if m["type"] != "copie?" {
                        break;
                    }
                    let _ = moi.accueillir_copie("pc-b", &m, &mut c, &|e, v| {
                        RANGES.lock().unwrap().push((e.id.clone(), v.to_string()));
                        Ok(())
                    });
                }
            }),
        )
        .unwrap();
        b.ecouter(&[loc], Arc::new(gerer_essai)).unwrap();
        lier_paire(&a, &b);
        let vers_a = b.appareils().pop().unwrap();
        let groq = Element { genre: "cle".into(), id: "groq".into(), nom: "Groq".into(), compte: None };
        let compte = crate::mail::Compte { adresse: "moi@exemple.org".into(), ..Default::default() };
        let mail = Element { genre: "mail".into(), id: "moi@exemple.org".into(), nom: "compte mail moi@exemple.org".into(), compte: Some(compte) };
        let lire = |e: &Element| Some(format!("{}{}", concat!("valeur-", "essai-"), e.id));

        // Accepté là-bas : les deux sont rangés, et notés comme reçus par A.
        let vue = decider_quand(&a, true);
        let r = b.copier_avec(&vers_a, &[groq.clone(), mail.clone()], &lire).unwrap();
        let o = vue.join().unwrap().expect("offre montrée sur A");
        assert_eq!(o.de, "pc-b");
        assert_eq!(o.elements, vec![groq.clone(), mail.clone()], "l'offre ne porte que les noms");
        assert!(r.contains("Groq"));
        assert_eq!(RANGES.lock().unwrap().len(), 2);
        assert!(RANGES.lock().unwrap().contains(&("groq".into(), "valeur-essai-groq".into())));
        assert_eq!(b.appareils()[0].recus, vec!["Groq".to_string(), "compte mail moi@exemple.org".to_string()]);

        // Refusé là-bas : rien ne part.
        RANGES.lock().unwrap().clear();
        let vue = decider_quand(&a, false);
        assert!(b.copier_avec(&vers_a, std::slice::from_ref(&groq), &lire).is_err());
        vue.join().unwrap();
        assert!(RANGES.lock().unwrap().is_empty());

        // Un élément glissé après l'accord, qui n'était pas dans l'offre : ignoré.
        let vue = decider_quand(&a, true);
        let mut c = b.connecter(&vers_a).unwrap();
        c.delai(Some(Duration::from_secs(10)));
        c.envoyer(&json!({"type": "copie?", "liste": [groq.clone()]})).unwrap();
        assert_eq!(c.recevoir().unwrap()["type"], "accord");
        let openai = Element { genre: "cle".into(), id: "openai".into(), nom: "OpenAI".into(), compte: None };
        c.envoyer(&json!({"type": "copie", "liste": [{"element": groq, "valeur": "v1"}, {"element": openai, "valeur": "v2"}]})).unwrap();
        let r = c.recevoir().unwrap();
        vue.join().unwrap();
        assert_eq!(r["ranges"], json!(["Groq"]));
        assert_eq!(RANGES.lock().unwrap().iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), vec!["groq"]);

        // Éléments douteux : jamais montrés.
        assert!(!Element { genre: "cle".into(), id: "inconnu".into(), nom: "x".into(), compte: None }.valide());
        assert!(!Element { genre: "mail".into(), id: "pas une adresse".into(), nom: "x".into(), compte: None }.valide());
        let autre = crate::mail::Compte { adresse: "autre@exemple.org".into(), ..Default::default() };
        assert!(!Element { genre: "mail".into(), id: "moi@exemple.org".into(), nom: "x".into(), compte: Some(autre) }.valide());

        // Un appareil qui accepte sans se dire ordinateur (tablette) : aucune valeur envoyée.
        let tablette = a
            .ecouter(
                &[loc],
                Arc::new(|mut c: Canal| {
                    if c.recevoir().is_ok() {
                        let _ = c.envoyer(&json!({"type": "accord"}));
                        // Rien ne doit suivre : B ferme le canal.
                        assert!(c.recevoir().is_err(), "aucune valeur vers une tablette");
                    }
                }),
            )
            .unwrap();
        let mut vers_tablette = vers_a.clone();
        vers_tablette.adresse = tablette[0].to_string();
        let e = b.copier_avec(&vers_tablette, std::slice::from_ref(&groq), &lire).unwrap_err();
        assert!(e.contains("tablette") || e.contains("tablet"));

        // Retiré un jour : on rappelle ce qu'il avait reçu.
        let m = b.retirer(&vers_a.nom).unwrap();
        assert!(m.contains("Groq"));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Deux bouts d'une connexion locale.
    fn tuyau() -> (TcpStream, TcpStream) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let a = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        (a, l.accept().unwrap().0)
    }

    #[test]
    fn echange_post_quantique_lie_a_la_poignee() {
        let (mut a, mut b) = tuyau();
        let t = std::thread::spawn(move || kem_repondeur(&mut b).unwrap());
        let ka = kem_initiateur(&mut a).unwrap();
        let kb = t.join().unwrap();
        assert_eq!(ka.secret, kb.secret);
        assert_eq!(ka.prologue, kb.prologue);
        assert!(ka.prologue.starts_with(PROLOGUE) && ka.prologue.len() == PROLOGUE.len() + 32);
        assert_ne!(ka.secret, [0u8; 32]);
        // Chaque connexion a son secret : la clé ML-KEM ne sert qu'une fois.
        let (mut a, mut b) = tuyau();
        let t = std::thread::spawn(move || kem_repondeur(&mut b).unwrap());
        let k2 = kem_initiateur(&mut a).unwrap();
        t.join().unwrap();
        assert_ne!(k2.secret, ka.secret);
    }

    #[test]
    fn chiffre_modifie_en_route_fait_echouer_la_poignee() {
        use ml_kem::kem::{Decapsulate, Encapsulate, KeyExport, Kem as _};
        let (dk, ek) = ml_kem::MlKem768::generate_keypair();
        let (ct, secret) = ek.encapsulate();
        let mut faux = ct.to_vec();
        faux[7] ^= 1;
        let recu = dk.decapsulate(&ml_kem::ml_kem_768::Ciphertext::try_from(faux.as_slice()).unwrap());
        // ML-KEM rend alors un autre secret, sans erreur : c'est Noise qui refuse.
        assert_ne!(recu.as_slice(), secret.as_slice());
        let cle = ek.to_bytes();
        let (ka, kb) = (lier_kem(secret.as_slice(), cle.as_slice(), ct.as_slice()).unwrap(), lier_kem(recu.as_slice(), cle.as_slice(), &faux).unwrap());
        let (pa, pb) = (nouvelle_paire(), nouvelle_paire());
        let mut i = snow::Builder::new(params(NOISE)).local_private_key(&pa.0).unwrap().prologue(&ka.prologue).unwrap().psk(0, &ka.secret).unwrap().build_initiator().unwrap();
        let mut r = snow::Builder::new(params(NOISE)).local_private_key(&pb.0).unwrap().prologue(&kb.prologue).unwrap().psk(0, &kb.secret).unwrap().build_responder().unwrap();
        let (mut m, mut x) = (vec![0u8; 65535], vec![0u8; 65535]);
        let n = i.write_message(&[], &mut m).unwrap();
        // Dès le premier message (psk0), ou au plus tard au deuxième : jamais de canal ouvert.
        let ok = r.read_message(&m[..n], &mut x).is_ok() && {
            let n = r.write_message(&[], &mut m).unwrap();
            i.read_message(&m[..n], &mut x).is_ok()
        };
        assert!(!ok);
    }

    /// Un échange SPAKE2 entre deux bouts, chacun avec son code ; rend les deux clés `psk3`.
    fn essai_pake(code_a: &str, code_b: &str) -> ([u8; 32], [u8; 32], Vec<u8>, Vec<u8>) {
        let (mut a, mut b) = tuyau();
        let (pa, pb) = (psk(code_a), psk(code_b));
        let kem = || Kem { secret: [3u8; 32], prologue: PROLOGUE.to_vec() };
        let t = std::thread::spawn(move || {
            let mut k = kem();
            let c = pake(&mut b, &pb, false, &mut k).unwrap();
            (*c, k.prologue.clone())
        });
        let mut k = kem();
        let ca = *pake(&mut a, &pa, true, &mut k).unwrap();
        let (cb, prologue_b) = t.join().unwrap();
        (ca, cb, k.prologue.clone(), prologue_b)
    }

    #[test]
    fn code_d_invitation_par_spake2() {
        let (ca, cb, pa, pb) = essai_pake("abcd-efgh", "ABCDEFGH");
        assert_eq!(ca, cb, "même code : même clé");
        assert_eq!(pa, pb);
        assert_eq!(pa.len(), PROLOGUE.len() + 32, "les deux messages entrent dans le prologue");
        // Code faux : aucune erreur visible, seulement deux clés différentes (Noise refusera).
        let (ca, cb, _, _) = essai_pake("ABCDEFGH", "ABCDEFGJ");
        assert_ne!(ca, cb);
        // Chaque échange donne une autre clé, même avec le même code.
        assert_ne!(essai_pake("ABCDEFGH", "ABCDEFGH").0, essai_pake("ABCDEFGH", "ABCDEFGH").0);
    }

    /// Une poignée de main Noise entre deux bouts : un canal s'ouvre-t-il ?
    fn noise_passe(prologue_i: &[u8], psk_i: &[u8; 32], prologue_r: &[u8], psk_r: &[u8; 32]) -> bool {
        let (pa, pb) = (nouvelle_paire(), nouvelle_paire());
        let mut i = snow::Builder::new(params(NOISE)).local_private_key(&pa.0).unwrap().prologue(prologue_i).unwrap().psk(0, psk_i).unwrap().build_initiator().unwrap();
        let mut r = snow::Builder::new(params(NOISE)).local_private_key(&pb.0).unwrap().prologue(prologue_r).unwrap().psk(0, psk_r).unwrap().build_responder().unwrap();
        let (mut m, mut x) = (vec![0u8; 65535], vec![0u8; 65535]);
        let n = i.write_message(&[], &mut m).unwrap();
        if r.read_message(&m[..n], &mut x).is_err() {
            return false;
        }
        let n = r.write_message(&[], &mut m).unwrap();
        if i.read_message(&m[..n], &mut x).is_err() {
            return false;
        }
        let n = i.write_message(&[], &mut m).unwrap();
        r.read_message(&m[..n], &mut x).is_ok()
    }

    #[test]
    fn prologue_ou_cle_de_session_differents_pas_de_canal() {
        let k = Kem { secret: [3u8; 32], prologue: [PROLOGUE, &[9u8; 32]].concat() };
        let cle = cle_de_session(&[5u8; 32], &k);
        assert!(noise_passe(&k.prologue, &cle, &k.prologue, &cle), "mêmes valeurs : le canal s'ouvre");
        // Le prologue seul diffère (clé ML-KEM ou chiffré changés en route, secret intact).
        let mut autre = k.prologue.clone();
        *autre.last_mut().unwrap() ^= 1;
        assert!(!noise_passe(&k.prologue, &cle, &autre, &cle));
        // La clé de session seule diffère : mauvais secret de paire…
        assert!(!noise_passe(&k.prologue, &cle, &k.prologue, &cle_de_session(&[6u8; 32], &k)));
        // … ou mauvais secret ML-KEM.
        let k2 = Kem { secret: [4u8; 32], prologue: k.prologue.clone() };
        assert!(!noise_passe(&k.prologue, &cle, &k.prologue, &cle_de_session(&[5u8; 32], &k2)));
    }

    #[test]
    fn poignee_de_main_bornee_dans_le_temps() {
        let (a, _b, d) = deux("lenteur");
        let adr = a.ecoute.lock().unwrap()[0];
        let mut s = TcpStream::connect(adr).unwrap();
        s.write_all(&[MODE_CANAL]).unwrap();
        // Un octet de temps en temps : chaque lecture arrive bien avant son délai, mais l'ensemble
        // dépasse l'échéance, et la connexion est fermée.
        let debut = Instant::now();
        let mut ferme = false;
        s.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
        while debut.elapsed() < POIGNEE * 3 {
            let _ = s.write_all(&[4]);
            let mut b = [0u8; 1];
            if matches!(s.read(&mut b), Ok(0)) {
                ferme = true;
                break;
            }
        }
        assert!(ferme, "la connexion lente n'a pas été fermée");
        assert!(debut.elapsed() >= POIGNEE - Duration::from_millis(300) && debut.elapsed() < POIGNEE * 2, "{:?}", debut.elapsed());
        // Le refus est noté juste après la fermeture.
        let lire = || std::fs::read_to_string(d.join("a").join("journal.txt")).unwrap_or_default();
        for _ in 0..50 {
            if lire().contains("trop longue") {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(lire().contains("trop longue"), "{}", lire());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn cle_publique_tiree_de_la_cle_privee() {
        let (prive, public) = nouvelle_paire();
        assert_eq!(publique_de(&prive), Some(public));
        assert_eq!(publique_de(&prive[..31]), None);
    }

    #[test]
    fn journal_tourne_au_lieu_de_grossir() {
        let d = std::env::temp_dir().join(format!("lkatta-liaison-journal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let l = essai_paire(&d, "pc");
        l.noter("première ligne");
        std::fs::write(d.join("journal.txt"), vec![b'x'; JOURNAL_MAX as usize + 1]).unwrap();
        l.noter("après la rotation");
        assert_eq!(std::fs::metadata(d.join("journal.1.txt")).unwrap().len(), JOURNAL_MAX + 1);
        let j = std::fs::read_to_string(d.join("journal.txt")).unwrap();
        assert!(j.ends_with("après la rotation\n") && j.len() < 100);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn ancienne_version_refusee_sans_canal() {
        // Un appareil d'avant l'échange post-quantique envoie tout de suite son message Noise (32 octets).
        let (mut a, mut b) = tuyau();
        ecrire_trame(&mut a, &[7u8; 32]).unwrap();
        assert!(kem_repondeur(&mut b).is_err());
    }

    #[test]
    fn mauvais_code_et_refus() {
        let (a, b, d) = deux("refus");
        let (code, _) = a.inviter();
        let adr = a.ecoute.lock().unwrap()[0].to_string();
        let faux = if code.starts_with('A') { "BBBB-BBBB" } else { "AAAA-AAAA" };
        b.rejoindre(&adr, faux);
        assert!(matches!(attendre(&b, |e| matches!(e, Etat::Echec(_))), Etat::Echec(_)));
        assert!(a.appareils().is_empty() && b.appareils().is_empty());
        // L'invitation est consommée : même le bon code ne passe plus.
        b.rejoindre(&adr, &code);
        assert!(matches!(attendre(&b, |e| matches!(e, Etat::Echec(_))), Etat::Echec(_)));
        // Nouvelle invitation, bon code, mais refus d'un côté : personne n'est lié.
        let (code, _) = a.inviter();
        b.rejoindre(&adr, &code.to_lowercase());
        attendre(&a, |e| matches!(e, Etat::Verifier { .. }));
        attendre(&b, |e| matches!(e, Etat::Verifier { .. }));
        a.decider(true);
        b.decider(false);
        attendre(&a, |e| matches!(e, Etat::Echec(_)));
        assert!(a.appareils().is_empty() && b.appareils().is_empty());
        // Un inconnu (clé jamais appairée) est refusé sur le canal.
        let intrus = essai_paire(&d.join("c"), "intrus");
        let faux_a = Appareil { nom: "pc-a".into(), cle: B64.encode(&a.public), adresse: adr.clone(), ajoute: String::new(), vu: String::new(), recus: vec![], secret: intrus.masquer_secret(&B64.encode(&a.public), &[7u8; 32]) };
        let r = intrus.connecter(&faux_a);
        let refuse = match r {
            Err(_) => true,
            Ok(mut c) => c.envoyer(&json!({"type": "ping"})).is_err() || c.recevoir().is_err(),
        };
        assert!(refuse);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn adresses_et_codes() {
        assert!(privee(&"100.81.100.67".parse().unwrap()));
        assert!(privee(&"192.168.1.23".parse().unwrap()));
        assert!(!privee(&"8.8.8.8".parse().unwrap()));
        assert!(tailscale(&"fd7a:115c:a1e0::3835:1".parse().unwrap()) && privee(&"fd7a:115c:a1e0::3835:1".parse().unwrap()));
        assert!(!tailscale(&"fd00::1".parse().unwrap()) && !tailscale(&"2001:db8::1".parse().unwrap()) && !tailscale(&"192.168.1.23".parse().unwrap()));
        assert_eq!(adresse_complete("[fd7a:115c:a1e0::1]:47830").unwrap().port(), PORT);
        assert_eq!(adresse_complete("100.81.100.67").unwrap().port(), PORT);
        assert_eq!(psk("abcd-efgh"), psk("ABCDEFGH"));
        assert_ne!(psk("ABCDEFGH"), psk("ABCDEFGJ"));
        assert_eq!(verification(&[0, 1, 226, 64, 9]), "123 456");
        assert!(qr_texte("lkatta://lier?a=1&c=2&k=3").contains('█'));
        assert!(lire_qr("https://exemple.mg").is_none());
        let st = "100.81.100.67    pc-a  antsa@  linux  -\n100.110.95.106   dell  antsa@  linux  offline, last seen 8d ago\n100.82.37.99     pad   antsa@  android  -\n";
        assert_eq!(voisins_de(st), vec![("pad".to_string(), "100.82.37.99".to_string())]);
    }
}

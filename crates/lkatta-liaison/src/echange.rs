//! Échange de clés : ML-KEM-768 avant chaque poignée de main, SPAKE2 pour le code d'invitation,
//! secret de paire, condensés. Aucun algorithme n'est écrit ici : seulement l'assemblage de
//! primitives normalisées (X25519, ML-KEM, SPAKE2, BLAKE2s), sans repli vers un échange plus faible.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64URL;
use blake2::{Blake2s256, Digest};
use zeroize::{Zeroize, Zeroizing};

use crate::erreur::{Erreur, err};
use crate::trames::{Flux, ecrire_trame, lire_trame};

// Échange hybride : X25519 (Noise XX) et ML-KEM-768 (FIPS 203). Le secret de ML-KEM entre dans
// Noise comme clé pré-partagée dès le premier message (psk0) : pour lire un échange enregistré,
// il faut casser les deux.
pub(crate) const NOISE: &str = "Noise_XXpsk0_25519_ChaChaPoly_BLAKE2s";
pub(crate) const NOISE_APPAIRAGE: &str = "Noise_XXpsk0+psk3_25519_ChaChaPoly_BLAKE2s";
pub(crate) const PROLOGUE: &[u8] = b"lkatta-liaison-v2";

/// Empreinte d'une clé publique : 16 octets du condensé BLAKE2s, en base64 « URL ».
pub fn empreinte(cle: &[u8]) -> String {
    let h = Blake2s256::digest([b"lkatta-empreinte".as_slice(), cle].concat());
    B64URL.encode(&h[..16])
}

/// Mot de passe de l'appairage, tiré du code d'invitation (majuscules, sans tiret ni espace). Il
/// ne sert jamais de clé : il entre dans SPAKE2 (`pake`), qui ne laisse à un attaquant qu'un
/// essai par invitation, sans recherche hors ligne possible.
pub fn psk(code: &str) -> [u8; 32] {
    let c: String = code.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).collect();
    Blake2s256::digest([b"lkatta-appairage-v1:".as_slice(), c.as_bytes()].concat()).into()
}

/// Code de vérification à 6 chiffres : le même des deux côtés seulement sans intermédiaire.
pub fn verification(h: &[u8]) -> String {
    let n = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) % 1_000_000;
    format!("{:03} {:03}", n / 1000, n % 1000)
}

/// Code d'invitation : 8 caractères (alphabet de Crockford, sans I L O U), « ABCD-EFGH ».
pub fn nouveau_code() -> String {
    const A: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let mut b = [0u8; 8];
    getrandom::fill(&mut b).expect("aléa du système");
    let c: String = b.iter().map(|x| A[(*x & 31) as usize] as char).collect();
    format!("{}-{}", &c[..4], &c[4..])
}

// --- Échange post-quantique ------------------------------------------------------------------

/// Tailles fixées par FIPS 203 pour ML-KEM-768.
const TAILLE_CLE_KEM: usize = 1184;
const TAILLE_CHIFFRE_KEM: usize = 1088;

/// Secret partagé par ML-KEM et prologue Noise qui lie toute la poignée de main à cet échange
/// (une clé ou un chiffré changés en route font échouer la poignée de main).
pub struct Kem {
    pub(crate) secret: [u8; 32],
    pub(crate) prologue: Vec<u8>,
}

impl Drop for Kem {
    fn drop(&mut self) {
        self.secret.zeroize();
    }
}

pub fn lier_kem(secret: &[u8], cle: &[u8], chiffre: &[u8]) -> Result<Kem, Erreur> {
    use blake2::Digest;
    let mut h = blake2::Blake2s256::new();
    h.update(cle);
    h.update(chiffre);
    let mut prologue = PROLOGUE.to_vec();
    prologue.extend_from_slice(&h.finalize());
    Ok(Kem { secret: secret.try_into().map_err(|_| "secret ML-KEM de taille inattendue")?, prologue })
}

/// Côté qui appelle : envoie une clé d'encapsulation neuve (jetée après usage), reçoit le chiffré.
pub fn kem_initiateur<S: Flux + ?Sized>(s: &mut S) -> Result<Kem, Erreur> {
    use ml_kem::kem::{Decapsulate, KeyExport, Kem as _};
    let (dk, ek) = ml_kem::MlKem768::generate_keypair();
    let cle = ek.to_bytes();
    ecrire_trame(s, cle.as_slice()).map_err(err)?;
    let chiffre = lire_trame(s).map_err(err)?;
    if chiffre.len() != TAILLE_CHIFFRE_KEM {
        return Err(Erreur::TropAncien);
    }
    let ct = ml_kem::ml_kem_768::Ciphertext::try_from(chiffre.as_slice()).map_err(|_| "chiffré ML-KEM illisible")?;
    let secret = dk.decapsulate(&ct);
    lier_kem(secret.as_slice(), cle.as_slice(), &chiffre)
}

/// Côté qui répond : reçoit la clé, renvoie le chiffré.
pub fn kem_repondeur<S: Flux + ?Sized>(s: &mut S) -> Result<Kem, Erreur> {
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
pub fn pake<S: Flux + ?Sized>(s: &mut S, mot_de_passe: &[u8; 32], initiateur: bool, k: &mut Kem) -> Result<Zeroizing<[u8; 32]>, Erreur> {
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
    let cle = Zeroizing::new(etat.finish(&sien).map_err(|_| Erreur::TropAncien)?);
    let (de_a, de_b) = if initiateur { (&mien, &sien) } else { (&sien, &mien) };
    k.prologue.extend_from_slice(&condense(&[b"lkatta-pake-messages", de_a, de_b]));
    Ok(Zeroizing::new(condense(&[b"lkatta-pake", &cle, &k.prologue])))
}

// --- Secret de paire (authentification post-quantique) ---------------------------------------

pub fn condense(parties: &[&[u8]]) -> [u8; 32] {
    let mut h = Blake2s256::new();
    for p in parties {
        // Longueur d'abord : deux découpages différents ne donnent jamais le même condensé.
        h.update((p.len() as u32).to_be_bytes());
        h.update(p);
    }
    h.finalize().into()
}

/// Secret de paire : les deux aléas échangés dans le canal d'appairage, liés à sa poignée de main.
pub fn secret_de_paire(alea_initiateur: &[u8], alea_repondeur: &[u8], poignee: &[u8]) -> Zeroizing<[u8; 32]> {
    Zeroizing::new(condense(&[b"lkatta-paire", alea_initiateur, alea_repondeur, poignee]))
}

/// Étiquette qui dit au répondeur quelle paire appelle, sans rien révéler : elle change à chaque
/// connexion (elle dépend de l'échange ML-KEM) et ne se calcule qu'avec le secret de paire.
pub fn etiquette(secret: &[u8; 32], k: &Kem) -> [u8; 32] {
    condense(&[b"lkatta-etiquette", secret, &k.prologue])
}

/// Clé pré-partagée de Noise : secret de ML-KEM et secret de paire ensemble.
pub fn cle_de_session(secret: &[u8; 32], k: &Kem) -> Zeroizing<[u8; 32]> {
    Zeroizing::new(condense(&[b"lkatta-session", &k.secret, secret]))
}

/// Engagement sur un aléa de l'appairage (révélé ensuite).
pub fn engagement(alea: &[u8; 32]) -> [u8; 32] {
    condense(&[b"lkatta-engagement", alea])
}

/// Nom annoncé par l'autre appareil : court, sans caractère de contrôle (journal, bulle).
pub fn nom_propre(n: &str) -> String {
    let n: String = n.chars().filter(|c| !c.is_control()).take(60).collect();
    let n = n.trim();
    if n.is_empty() { "?".into() } else { n.into() }
}

pub fn egaux(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |x, (p, q)| x | (p ^ q)) == 0
}

/// Poignée de main Noise (trois messages XX), des deux côtés.
pub(crate) fn poignee<S: Flux + ?Sized>(s: &mut S, mut h: snow::HandshakeState, initiateur: bool) -> Result<(snow::HandshakeState, Vec<u8>), Erreur> {
    let mut buf = vec![0u8; 65535];
    let mut tour = initiateur;
    while !h.is_handshake_finished() {
        if tour {
            let n = h.write_message(&[], &mut buf).map_err(err)?;
            ecrire_trame(s, &buf[..n]).map_err(err)?;
        } else {
            let m = lire_trame(s).map_err(err)?;
            h.read_message(&m, &mut buf).map_err(|_| Erreur::PoigneeRefusee)?;
        }
        tour = !tour;
    }
    let distante = h.get_remote_static().map(<[u8]>::to_vec).ok_or("clé distante absente")?;
    Ok((h, distante))
}

pub(crate) fn params(p: &str) -> snow::params::NoiseParams {
    p.parse().expect("paramètres Noise")
}

/// Nouvelle clé de coffre (32 octets au hasard).
pub fn nouveau_coffre() -> [u8; 32] {
    let mut c = [0u8; 32];
    getrandom::fill(&mut c).expect("aléa du système");
    c
}

/// Clé publique X25519 d'une clé privée : celle que Noise présente à l'autre appareil.
pub fn publique_de(prive: &[u8]) -> Option<Vec<u8>> {
    let p = Zeroizing::new(<[u8; 32]>::try_from(prive).ok()?);
    Some(curve25519_dalek::MontgomeryPoint::mul_base_clamped(*p).to_bytes().to_vec())
}

/// Nouvelle paire de clés X25519 (privée, publique).
pub fn nouvelle_paire() -> (Vec<u8>, Vec<u8>) {
    let k = snow::Builder::new(params(NOISE)).generate_keypair().expect("aléa du système");
    (k.private, k.public)
}

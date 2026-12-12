//! Envoi à la demande vers un appareil lié (docs/LIAISON.md) : un fichier, ou le texte copié.
//!
//! Jamais automatique : une commande de la bulle (« /envoie <appareil> »), un outil du modèle
//! (accord Oui / Non) ou la ligne de commande. Tout passe par le canal chiffré de la liaison.
//!
//! Fichier : l'offre part SANS contenu (nom, taille, condensé BLAKE2s) ; l'appareil qui reçoit
//! demande l'accord de la personne devant lui (2 minutes au plus) ; seulement alors les morceaux
//! passent, écrits dans un fichier `.part` du dossier de téléchargement (sous-dossier
//! « L Katta »), vérifiés (taille, condensé), puis posés sous un nom libre, jamais exécutables.
//! Un fichier reçu n'est jamais ouvert ni lancé par L Katta.
//!
//! Texte copié : jamais un secret (`clipboard::secret`, vérifié au départ ET à l'arrivée) ; à
//! l'arrivée il va dans l'historique du presse-papiers, et une bulle propose « Copier » : le
//! presse-papiers du bureau n'est jamais remplacé en silence.

use std::io::{Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use serde_json::{Value, json};

use crate::liaison::{ACCORD, Appareil, Canal, Liaison};

// Ce qui est commun avec Android (départ, noms, tailles, secrets) : lkatta_coeur::envoi.
pub use lkatta_coeur::envoi::{apercu, hexa, nom_sur, taille_lisible, texte_refuse, verifier_texte};
/// Silence le plus long accepté entre deux morceaux (3 s dans les essais d'ici).
const SILENCE: std::time::Duration = std::time::Duration::from_secs(if cfg!(test) { 3 } else { 60 });
/// Place gardée libre sur le disque en plus de la taille du fichier.
const MARGE: u64 = 16 << 20;
/// Sous-dossier du dossier de téléchargement où vont les fichiers reçus.
pub const SOUS_DOSSIER: &str = "L Katta";

// --- Ce que la bulle (ou la ligne de commande) apprend ---------------------------------------

/// Un fichier proposé par un appareil lié, en attente d'accord ici.
#[derive(Debug, Clone, PartialEq)]
pub struct Attente {
    pub id: u64,
    pub de: String,
    /// Nom déjà nettoyé (celui qu'aura le fichier, à « (2) » près).
    pub nom: String,
    pub taille: u64,
    pub expire: Instant,
}

/// Ce qui vient d'arriver d'un appareil lié.
#[derive(Debug, Clone)]
pub enum Evenement {
    /// Un fichier attend l'accord ici.
    Offre(Attente),
    /// Fichier reçu et vérifié : appareil, nom final, dossier où il est rangé.
    Recu { id: u64, de: String, nom: String, dossier: PathBuf },
    /// Texte copié reçu (rangé dans l'historique) : appareil, début du texte.
    Texte { id: u64, de: String, apercu: String },
}

type Avertir = Box<dyn Fn(Evenement) + Send + Sync>;
static AVERTIR: OnceLock<Avertir> = OnceLock::new();

/// Ce que fait le maki de ce qui arrive (bulle) ; la ligne de commande l'affiche.
pub fn sur_evenement(f: impl Fn(Evenement) + Send + Sync + 'static) {
    let _ = AVERTIR.set(Box::new(f));
}

fn avertir(e: Evenement) {
    if let Some(f) = AVERTIR.get() {
        f(e);
    }
}

static NUMERO: AtomicU64 = AtomicU64::new(1);

/// Un transfert en cours avec un appareil (en attente d'accord, puis en réception).
struct Poste {
    /// Clé publique de la liaison d'ici (les essais en ont plusieurs dans le même processus).
    ici: Vec<u8>,
    /// Clé de l'appareil qui envoie : un seul transfert à la fois par appareil.
    cle: Vec<u8>,
    attente: Attente,
    /// Présent tant que l'accord n'est pas donné.
    decision: Option<Sender<bool>>,
}

static POSTES: Mutex<Vec<Poste>> = Mutex::new(vec![]);

fn postes() -> std::sync::MutexGuard<'static, Vec<Poste>> {
    POSTES.lock().unwrap_or_else(|e| e.into_inner())
}

/// Fichiers proposés ici, en attente d'accord (le plus ancien d'abord).
pub fn attentes() -> Vec<Attente> {
    postes().iter().filter(|p| p.decision.is_some() && Instant::now() < p.attente.expire).map(|p| p.attente.clone()).collect()
}

/// Accepte ou refuse le fichier proposé `id`. Faux : plus rien n'attend sous ce numéro.
pub fn decider(id: u64, oui: bool) -> bool {
    let tx = postes().iter_mut().find(|p| p.attente.id == id).and_then(|p| p.decision.take());
    tx.is_some_and(|tx| tx.send(oui).is_ok())
}

/// « /accepte » ou « /refuse » dans la discussion : le plus ancien fichier proposé.
pub fn decider_en_attente(oui: bool) -> String {
    let Some(a) = attentes().into_iter().next() else {
        return t!("Aucun fichier proposé par un appareil lié en ce moment.").into();
    };
    if !decider(a.id, oui) {
        return t!("Trop tard : la proposition a expiré.").into();
    }
    if oui { t!("Accepté : je reçois {} de « {} ».", a.nom, a.de) } else { t!("Refusé : {} n'est pas reçu.", a.nom) }
}

/// Ce qui a été reçu, gardé en mémoire pour les boutons de la bulle (« Copier », « Ouvrir le
/// dossier ») : jamais un chemin ni un texte venus du lien de la bulle.
enum Garde {
    Texte(String),
    Dossier(PathBuf),
}

static RECUS: Mutex<Vec<(u64, Garde)>> = Mutex::new(vec![]);

fn garder(g: Garde) -> u64 {
    let id = NUMERO.fetch_add(1, Ordering::Relaxed);
    let mut r = RECUS.lock().unwrap_or_else(|e| e.into_inner());
    r.push((id, g));
    if r.len() > 16 {
        r.remove(0);
    }
    id
}

/// Texte reçu sous ce numéro (bouton « Copier »).
pub fn texte_recu(id: u64) -> Option<String> {
    RECUS.lock().unwrap_or_else(|e| e.into_inner()).iter().find_map(|(i, g)| match g {
        Garde::Texte(t) if *i == id => Some(t.clone()),
        _ => None,
    })
}

/// Dossier du fichier reçu sous ce numéro (bouton « Ouvrir le dossier »).
pub fn dossier_recu(id: u64) -> Option<PathBuf> {
    RECUS.lock().unwrap_or_else(|e| e.into_inner()).iter().find_map(|(i, g)| match g {
        Garde::Dossier(d) if *i == id => Some(d.clone()),
        _ => None,
    })
}

// --- Petits outils -----------------------------------------------------------------------------

/// Dossier où ranger les fichiers reçus : téléchargements de l'utilisateur, sous « L Katta ».
pub fn dossier_reception() -> PathBuf {
    let home = crate::paths::home_dir();
    let xdg = crate::hote::commande("xdg-user-dir").arg("DOWNLOAD").stderr(std::process::Stdio::null()).output().ok().map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()));
    let base = match xdg {
        Some(p) if p.is_absolute() && p != home => p,
        _ if home.join("Téléchargements").is_dir() => home.join("Téléchargements"),
        _ => home.join("Downloads"),
    };
    base.join(SOUS_DOSSIER)
}

/// Place libre (octets) sur le disque de `p` ou de son premier dossier parent qui existe.
fn place_libre(p: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt as _;
    let mut d = p;
    while !d.exists() {
        d = d.parent()?;
    }
    let c = std::ffi::CString::new(d.as_os_str().as_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statvfs(c.as_ptr(), &mut s) } == 0).then(|| (s.f_bavail as u64).saturating_mul(s.f_frsize as u64))
}

/// Appareil lié de ce nom (casse ignorée).
pub fn appareil(l: &Liaison, nom: &str) -> Result<Appareil, String> {
    let nom = nom.trim();
    l.appareils().into_iter().find(|a| a.nom.eq_ignore_ascii_case(nom)).ok_or_else(|| t!("aucun appareil lié ne s'appelle « {} »", nom).to_string())
}

// --- Envoyer un fichier ---------------------------------------------------------------------

/// Fichier qu'on a le droit d'envoyer : hors des emplacements interdits par les règles (tel
/// quel ET après résolution des liens symboliques : un lien ne fait jamais sortir d'un
/// endroit permis), existant, ordinaire. Rend le vrai chemin, le fichier ouvert et sa taille.
pub fn ouvrir_source(chemin: &Path, regles: &crate::regles::Regles) -> Result<(PathBuf, std::fs::File, u64), String> {
    use std::os::unix::fs::OpenOptionsExt as _;
    let montre = chemin.display().to_string();
    if regles.path_forbidden(chemin) {
        return Err(t!("{} est dans un emplacement interdit par les règles", montre));
    }
    let reel = std::fs::canonicalize(chemin).map_err(|_| t!("{} est introuvable", montre).to_string())?;
    if regles.path_forbidden(&reel) {
        return Err(t!("{} est dans un emplacement interdit par les règles", montre));
    }
    // Le vrai chemin n'a plus de lien : s'il en redevient un entre-temps, l'ouverture échoue.
    // Sans blocage : un tube nommé ne fige pas l'envoi (il est refusé juste après).
    let f = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(&reel).map_err(|e| t!("{} ne se lit pas ({})", montre, e).to_string())?;
    let m = f.metadata().map_err(|e| e.to_string())?;
    if !m.is_file() {
        return Err(t!("{} n'est pas un fichier", montre));
    }
    Ok((reel, f, m.len()))
}

/// Envoie un fichier à un appareil lié : l'accord est demandé là-bas avant tout contenu.
pub fn envoyer_fichier(l: &Liaison, a: &Appareil, chemin: &Path) -> Result<String, String> {
    envoyer_fichier_avec(l, a, chemin, &crate::regles::load())
}

fn envoyer_fichier_avec(l: &Liaison, a: &Appareil, chemin: &Path, regles: &crate::regles::Regles) -> Result<String, String> {
    let (reel, mut f, taille) = ouvrir_source(chemin, regles)?;
    // Le nom montré là-bas : celui que la personne a choisi ici (pas la cible d'un lien).
    let nom = chemin.file_name().or(reel.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let somme = lkatta_coeur::envoi::condense(&mut f)?;
    f.rewind().map_err(|e| e.to_string())?;
    // Une tablette n'écoute pas : le fichier l'attend ici (le vrai chemin, revérifié à l'envoi).
    if !a.genre.ordinateur() {
        return garder_fichier(l, a, &nom, &reel, taille, somme);
    }
    let mut c = l.connecter(a)?;
    let r = lkatta_coeur::envoi::envoyer_fichier(&mut c.0, &a.nom, &mut f, &nom, taille, &somme);
    l.noter(&match &r {
        Ok(_) => format!("fichier envoyé à {} ({} octets)", a.nom, taille),
        Err(_) => format!("fichier vers {} : pas reçu", a.nom),
    });
    r
}

// --- Recevoir un fichier --------------------------------------------------------------------

/// Réglages de la réception (injectables : les essais n'écrivent que dans un dossier temporaire).
#[derive(Clone)]
pub struct Reception {
    /// `[liaison] fichiers` : recevoir des fichiers des appareils liés.
    pub fichiers: bool,
    /// Taille la plus grande acceptée, en octets (`[liaison] fichier_max_mo`).
    pub max: u64,
    /// Dossier où ranger (« …/Téléchargements/L Katta »), créé au besoin.
    pub dossier: PathBuf,
    /// Place libre sur le disque de ce dossier.
    pub place: fn(&Path) -> Option<u64>,
}

impl Reception {
    pub fn reglee(cfg: &crate::config::LiaisonCfg) -> Reception {
        Reception { fichiers: cfg.fichiers, max: cfg.fichier_max_mo.saturating_mul(1 << 20), dossier: dossier_reception(), place: place_libre }
    }
}

/// Retire le poste à la fin du transfert, quelle que soit l'issue.
struct FinPoste(u64);

impl Drop for FinPoste {
    fn drop(&mut self) {
        postes().retain(|p| p.attente.id != self.0);
    }
}

/// Fichier proposé par l'appareil `de` : accord demandé ici, puis réception vérifiée.
pub(crate) fn accueillir_fichier(l: &Liaison, de: &str, m: &Value, c: &mut Canal, r: &Reception) -> Result<(), String> {
    let refus = |c: &mut Canal, raison: &str| c.envoyer(&json!({"type": "refus", "raison": raison}));
    if !r.fichiers {
        return refus(c, "coupe");
    }
    let (Some(brut), Some(taille), Some(somme)) = (m["nom"].as_str(), m["taille"].as_u64(), m["blake2s"].as_str()) else {
        return refus(c, "illisible");
    };
    if somme.len() != 64 || !somme.chars().all(|x| x.is_ascii_hexdigit()) || brut.len() > 4096 {
        return refus(c, "illisible");
    }
    let nom = nom_sur(brut);
    if taille > r.max {
        return c.envoyer(&json!({"type": "refus", "raison": "trop_gros", "max": r.max}));
    }
    if (r.place)(&r.dossier).is_some_and(|libre| libre < taille.saturating_add(MARGE)) {
        return refus(c, "place");
    }
    let (tx, rx) = channel();
    let attente = Attente { id: NUMERO.fetch_add(1, Ordering::Relaxed), de: de.into(), nom: nom.clone(), taille, expire: Instant::now() + ACCORD };
    {
        // Un seul transfert à la fois par appareil (en attente d'accord ou en cours).
        let mut p = postes();
        if p.iter().any(|x| x.ici == l.public && x.cle == c.distante) {
            drop(p);
            return c.envoyer(&json!({"type": "occupe"}));
        }
        p.push(Poste { ici: l.public.clone(), cle: c.distante.clone(), attente: attente.clone(), decision: Some(tx) });
    }
    let _fin = FinPoste(attente.id);
    l.noter(&format!("fichier proposé par {de} ({taille} octets)"));
    avertir(Evenement::Offre(attente.clone()));
    let oui = rx.recv_timeout(ACCORD).unwrap_or(false);
    // Plus de décision possible : accepté, refusé ou trop tard.
    if let Some(p) = postes().iter_mut().find(|p| p.attente.id == attente.id) {
        p.decision = None;
    }
    if !oui {
        l.noter(&format!("fichier de {de} refusé ici"));
        return refus(c, "refuse");
    }
    match lkatta_coeur::envoi::recevoir_fichier(&mut c.0, &r.dossier, &nom, taille, somme, SILENCE) {
        Ok(chemin) => {
            let fini = chemin.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            l.noter(&format!("fichier reçu de {de} ({taille} octets)"));
            let id = garder(Garde::Dossier(r.dossier.clone()));
            avertir(Evenement::Recu { id, de: de.into(), nom: fini.clone(), dossier: r.dossier.clone() });
            c.envoyer(&json!({"type": "recu", "nom": fini}))
        }
        Err(e) => {
            l.noter(&format!("fichier de {de} : réception abandonnée ({})", e.raison));
            let dit = c.envoyer(&json!({"type": "erreur", "raison": e.raison}));
            // Canal déphasé (coupure, morceau inattendu) : il est fermé.
            if e.suite { dit } else { Err(e.raison.into()) }
        }
    }
}

// --- Texte copié, à la demande ------------------------------------------------------------------

/// Texte copié à envoyer, d'après les types annoncés par le presse-papiers et son contenu
/// (testable). Une copie marquée secrète par un gestionnaire de mots de passe ne part jamais.
fn presse_de(types: &str, octets: Option<Vec<u8>>) -> Result<String, String> {
    if types.contains("passwordManagerHint") {
        return Err(texte_refuse("secret"));
    }
    let t = octets.map(|b| crate::clipboard::decoder(&b)).unwrap_or_default();
    verifier_texte(&t).map_err(texte_refuse)?;
    Ok(t)
}

/// Le texte copié en ce moment (lu à la demande, jamais surveillé pour l'envoi).
pub fn presse_courant() -> Result<String, String> {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some() && crate::config::which("wl-paste");
    let types = if wayland { crate::hote::commande("wl-paste").arg("-l").stderr(std::process::Stdio::null()).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default() } else { String::new() };
    let octets = crate::clipboard::coller().filter(|b| !b.is_empty());
    // Presse-papiers illisible (outil absent) : la dernière copie de l'historique, jamais un secret.
    let octets = if octets.is_none() && types.trim().is_empty() { crate::clipboard::load().into_iter().next().map(|e| e.texte.into_bytes()) } else { octets };
    presse_de(&types, octets)
}

/// Envoie un texte à un appareil lié (jamais un secret ; vérifié encore là-bas).
pub fn envoyer_texte(l: &Liaison, a: &Appareil, texte: &str) -> Result<String, String> {
    verifier_texte(texte).map_err(texte_refuse)?;
    if !a.genre.ordinateur() {
        return Ok(garder_texte(l, a, texte));
    }
    let mut c = l.connecter(a)?;
    let r = lkatta_coeur::envoi::envoyer_texte(&mut c.0, &a.nom, texte);
    if r.is_ok() {
        l.noter(&format!("texte copié envoyé à {} ({} octets)", a.nom, texte.len()));
    }
    r
}

/// Texte reçu de l'appareil `de` : vérifié encore, rangé (historique), annoncé par une bulle.
/// Le presse-papiers du bureau n'est pas touché.
pub(crate) fn accueillir_texte(l: &Liaison, de: &str, m: &Value, c: &mut Canal, permis: bool, ranger: &dyn Fn(&str)) -> Result<(), String> {
    let refus = |c: &mut Canal, raison: &str| c.envoyer(&json!({"type": "refus", "raison": raison}));
    if !permis {
        return refus(c, "coupe");
    }
    let Some(t) = m["texte"].as_str() else { return refus(c, "vide") };
    if let Err(r) = verifier_texte(t) {
        l.noter(&format!("texte de {de} refusé ici ({r})"));
        return refus(c, r);
    }
    ranger(t);
    // Le journal ne garde jamais le texte lui-même.
    l.noter(&format!("texte copié reçu de {de} ({} octets)", t.len()));
    let id = garder(Garde::Texte(t.to_string()));
    avertir(Evenement::Texte { id, de: de.into(), apercu: apercu(t, 200) });
    c.envoyer(&json!({"type": "recu"}))
}

/// Range un texte reçu en tête de l'historique du presse-papiers (s'il est tenu, et léger).
fn ranger_presse(texte: &str, cfg: &crate::config::PressePapiers) {
    if !cfg.actif || texte.len() > 20_000 {
        return;
    }
    let mut l = crate::clipboard::load();
    crate::clipboard::push(&mut l, texte.to_string(), cfg.taille);
    let _ = crate::clipboard::save(&l);
}

/// Message « fichier? » ou « texte » d'un appareil lié (appelé par `liaison::repondre`).
pub(crate) fn accueillir(l: &Liaison, m: &Value, c: &mut Canal) -> Result<(), String> {
    let de = l.connu(&c.distante).map(|a| a.nom).unwrap_or_else(|| t!("appareil").into());
    let cfg = crate::config::Config::load();
    if m["type"] == "fichier?" {
        return accueillir_fichier(l, &de, m, c, &Reception::reglee(&cfg.liaison));
    }
    accueillir_texte(l, &de, m, c, cfg.liaison.presse_papiers, &|t| ranger_presse(t, &cfg.presse_papiers))
}

// --- Colis pour une tablette (elle n'écoute pas) --------------------------------------------------
//
// Une tablette ou un téléphone n'ouvre aucun port : ce qu'on lui envoie est gardé ici (fichier
// `colis.json` du dossier de la liaison, droits 600 : le maki et la ligne de commande le
// partagent), puis elle vient le chercher (`colis`). Un texte part avec la liste ; un fichier
// n'est noté que par son chemin, relu et revérifié quand la personne l'accepte là-bas (`prendre`).

/// Combien de temps un colis attend, et combien au plus par appareil.
const GARDE_COLIS: i64 = 12 * 3600;
const COLIS_PAR_APPAREIL: usize = 20;

#[derive(serde::Serialize, serde::Deserialize, Clone)]
struct ColisGarde {
    /// Clé de l'appareil à qui il est destiné.
    cle: String,
    colis: lkatta_coeur::envoi::Colis,
    /// Fichier : chemin choisi ici et condensé au moment de l'envoi.
    #[serde(default)]
    chemin: Option<PathBuf>,
    #[serde(default)]
    somme: String,
}

static COLIS_VERROU: Mutex<()> = Mutex::new(());

fn maintenant() -> i64 {
    chrono::Local::now().timestamp()
}

fn fichier_colis(l: &Liaison) -> PathBuf {
    l.dossier().join("colis.json")
}

/// Lit, change et réécrit les colis (les trop vieux partent ; rien n'est écrit sans changement).
fn colis_avec<R>(l: &Liaison, f: impl FnOnce(&mut Vec<ColisGarde>) -> R) -> R {
    let _v = COLIS_VERROU.lock().unwrap_or_else(|e| e.into_inner());
    let chemin = fichier_colis(l);
    let brut = std::fs::read(&chemin).unwrap_or_default();
    let mut v: Vec<ColisGarde> = serde_json::from_slice(&brut).unwrap_or_default();
    v.retain(|g| maintenant() - g.colis.quand < GARDE_COLIS);
    let r = f(&mut v);
    let neuf = serde_json::to_vec(&v).unwrap_or_default();
    if neuf != brut && !(brut.is_empty() && v.is_empty()) {
        let _ = lkatta_liaison::ecrire_prive(&chemin, &neuf);
    }
    r
}

fn nouvel_id() -> String {
    let mut b = [0u8; 9];
    let _ = getrandom::fill(&mut b);
    hexa(&b)
}

/// Garde un colis pour l'appareil `a` (le plus ancien part s'il y en a trop).
fn deposer_colis(l: &Liaison, a: &Appareil, colis: lkatta_coeur::envoi::Colis, chemin: Option<PathBuf>, somme: String) {
    let cle = a.cle.clone();
    colis_avec(l, |v| {
        v.push(ColisGarde { cle: cle.clone(), colis, chemin, somme });
        crate::liaison::sonner(&cle);
        while v.iter().filter(|g| g.cle == cle).count() > COLIS_PAR_APPAREIL {
            if let Some(i) = v.iter().position(|g| g.cle == cle) {
                v.remove(i);
            }
        }
    });
}

/// Identifiants des colis qui attendent l'appareil de clé `cle` (pour sa veille).
pub(crate) fn ids_colis(l: &Liaison, cle: &str) -> Vec<String> {
    colis_avec(l, |v| v.iter().filter(|g| g.cle == cle).map(|g| g.colis.id.clone()).collect())
}

/// Ce qu'on dit à la personne qui envoie à une tablette.
fn garde_pour(a: &Appareil, quoi: &str) -> String {
    t!("Gardé pour « {} » : {}. Elle le proposera dès que L Katta y est ouvert (gardé 12 h).", a.nom, quoi)
}

/// Fichier pour une tablette : vérifié ici (règles, taille), noté avec son condensé.
fn garder_fichier(l: &Liaison, a: &Appareil, nom: &str, chemin: &Path, taille: u64, somme: String) -> Result<String, String> {
    if taille > lkatta_coeur::envoi::COLIS_MAX {
        return Err(t!("Trop gros pour « {} » ({} au plus).", a.nom, taille_lisible(lkatta_coeur::envoi::COLIS_MAX)));
    }
    let colis = lkatta_coeur::envoi::Colis { id: nouvel_id(), genre: "fichier".into(), texte: String::new(), nom: nom.to_string(), taille, quand: maintenant() };
    deposer_colis(l, a, colis, Some(chemin.to_path_buf()), somme);
    l.noter(&format!("fichier gardé pour {} ({} octets)", a.nom, taille));
    Ok(garde_pour(a, &format!("{nom} ({})", taille_lisible(taille))))
}

/// Texte pour une tablette (déjà vérifié : jamais un secret).
fn garder_texte(l: &Liaison, a: &Appareil, texte: &str) -> String {
    let colis = lkatta_coeur::envoi::Colis { id: nouvel_id(), genre: "texte".into(), texte: texte.to_string(), nom: String::new(), taille: texte.len() as u64, quand: maintenant() };
    deposer_colis(l, a, colis, None, String::new());
    l.noter(&format!("texte copié gardé pour {} ({} octets)", a.nom, texte.len()));
    garde_pour(a, &format!("« {} »", apercu(texte, 80).replace('\n', " ")))
}

/// `colis` d'un appareil lié : sa liste, puis son accusé de réception (les textes partent).
pub(crate) fn servir_colis(l: &Liaison, c: &mut Canal) -> Result<(), String> {
    let Some(a) = l.connu(&c.distante) else { return Err("inconnu".into()) };
    let liste: Vec<lkatta_coeur::envoi::Colis> = colis_avec(l, |v| v.iter().filter(|g| g.cle == a.cle).map(|g| g.colis.clone()).collect());
    c.envoyer(&json!({"type": "colis", "liste": liste}))?;
    let r = c.recevoir()?;
    if r["type"] == "recu" {
        let ids: Vec<String> = r["ids"].as_array().into_iter().flatten().filter_map(|i| i.as_str().map(str::to_string)).collect();
        // Seuls les textes partent avec l'accusé de réception ; un fichier attend `prendre`.
        let n = colis_avec(l, |v| {
            let avant = v.len();
            v.retain(|g| g.cle != a.cle || g.colis.genre != "texte" || !ids.contains(&g.colis.id));
            avant - v.len()
        });
        if n > 0 {
            l.noter(&format!("{n} texte(s) relevé(s) par {}", a.nom));
        }
    }
    Ok(())
}

/// `laisser` : la personne a refusé ce fichier sur la tablette.
pub(crate) fn servir_laisser(l: &Liaison, m: &Value, c: &Canal) -> Value {
    let (Some(a), Some(id)) = (l.connu(&c.distante), m["id"].as_str()) else { return json!({"type": "ok"}) };
    if colis_avec(l, |v| {
        let avant = v.len();
        v.retain(|g| g.cle != a.cle || g.colis.id != id);
        avant != v.len()
    }) {
        l.noter(&format!("fichier refusé par {}", a.nom));
    }
    json!({"type": "ok"})
}

/// `prendre` : la personne a accepté ce fichier sur la tablette. Il est relu ici (mêmes règles
/// qu'à l'envoi, même condensé), puis envoyé comme d'habitude ; il quitte la liste une fois reçu.
pub(crate) fn servir_prendre(l: &Liaison, m: &Value, c: &mut Canal) -> Result<(), String> {
    servir_prendre_avec(l, m, c, &crate::regles::load())
}

fn servir_prendre_avec(l: &Liaison, m: &Value, c: &mut Canal, regles: &crate::regles::Regles) -> Result<(), String> {
    // Un envoi demandé par la tablette n'appartient à aucune question au modèle d'ici : un
    // « Arrêter » de la bulle (passé ou en cours) ne le coupe pas.
    crate::controle::adopter(u64::MAX);
    let Some(a) = l.connu(&c.distante) else { return Err("inconnu".into()) };
    let id = m["id"].as_str().unwrap_or("");
    let g = colis_avec(l, |v| v.iter().find(|g| g.cle == a.cle && g.colis.id == id && g.colis.genre == "fichier").cloned());
    let refus = |c: &mut Canal, r: &str| c.envoyer(&json!({"type": "refus", "raison": r}));
    let Some(g) = g else { return refus(c, "introuvable") };
    let Some(chemin) = g.chemin.clone() else { return refus(c, "introuvable") };
    let ouvert = ouvrir_source(&chemin, regles).and_then(|(_, mut f, taille)| {
        let somme = lkatta_coeur::envoi::condense(&mut f)?;
        f.rewind().map_err(|e| e.to_string())?;
        Ok((f, taille, somme))
    });
    let (mut f, taille, somme) = match ouvert {
        Ok((f, t, s)) if t == g.colis.taille && s == g.somme => (f, t, s),
        _ => {
            colis_avec(l, |v| v.retain(|x| x.colis.id != g.colis.id));
            l.noter(&format!("fichier pour {} : changé ou disparu depuis l'envoi", a.nom));
            return refus(c, "change");
        }
    };
    let r = lkatta_coeur::envoi::envoyer_fichier(&mut c.0, &a.nom, &mut f, &g.colis.nom, taille, &somme);
    match &r {
        Ok(_) => {
            colis_avec(l, |v| v.retain(|x| x.colis.id != g.colis.id));
            l.noter(&format!("fichier pris par {} ({} octets)", a.nom, taille));
        }
        Err(_) => l.noter(&format!("fichier pour {} : pas reçu", a.nom)),
    }
    // Le canal reste utilisable seulement si l'échange s'est fini proprement.
    r.map(|_| ())
}

// --- Bulle du maki ---------------------------------------------------------------------------

/// Bulle pour ce qui arrive ; ses boutons : `boutons`, leur effet : `action_bulle`.
pub fn bulle(e: &Evenement) -> crate::conseils::Message {
    use crate::conseils::{Kind, Message};
    match e {
        Evenement::Offre(a) => Message::new(
            Kind::Info,
            t!("« {} » veut t'envoyer un fichier", a.de),
            t!("{} ({}). Accepter ? Il ira dans ton dossier de téléchargement, sous « {} », sans être ouvert. Sans réponse dans les 2 minutes, il est refusé (dans la discussion : /accepte ou /refuse).", a.nom, taille_lisible(a.taille), SOUS_DOSSIER),
        )
        .with_link(format!("envoi:fichier:{}", a.id)),
        Evenement::Recu { id, de, nom, dossier } => {
            Message::new(Kind::Info, t!("Fichier reçu de « {} »", de), t!("{} est dans {}. Je ne l'ai pas ouvert : vérifie d'où il vient avant de l'ouvrir.", nom, dossier.display())).with_link(format!("envoi:dossier:{id}"))
        }
        Evenement::Texte { id, de, apercu } => Message::new(Kind::Info, t!("Texte reçu de « {} »", de), t!("{}\n(gardé dans /presse ; ton presse-papiers n'a pas changé)", apercu)).with_link(format!("envoi:texte:{id}")),
    }
}

/// Boutons d'une bulle d'envoi, d'après son lien (`envoi:fichier:…`, `envoi:dossier:…`, `envoi:texte:…`).
pub fn boutons(lien: &str) -> Vec<&'static str> {
    match lien.strip_prefix("envoi:").and_then(|l| l.split_once(':')).map(|x| x.0) {
        Some("fichier") => vec!["Accepter", "Refuser"],
        Some("dossier") => vec!["Ouvrir le dossier", "OK"],
        Some("texte") => vec!["Copier", "OK"],
        _ => vec![],
    }
}

/// Une offre de fichier reste affichée tant qu'on peut y répondre.
pub fn duree_bulle(m: &crate::conseils::Message) -> Option<f32> {
    m.link.as_deref().is_some_and(|l| l.starts_with("envoi:fichier:")).then_some(ACCORD.as_secs_f32())
}

/// Effet d'un bouton d'une bulle d'envoi ; rend ce que le maki dit ensuite.
pub fn action_bulle(lien: &str, bouton: &str) -> Option<String> {
    let (genre, id) = lien.strip_prefix("envoi:")?.split_once(':')?;
    let id: u64 = id.parse().ok()?;
    match (genre, bouton) {
        ("fichier", "Accepter") => Some(if decider(id, true) { t!("Accepté : je le range dans ton dossier de téléchargement.").into() } else { t!("Trop tard : la proposition a expiré.").into() }),
        ("fichier", "Refuser") => {
            decider(id, false);
            Some(t!("Refusé : rien n'est reçu.").into())
        }
        ("dossier", "Ouvrir le dossier") => {
            // Le dossier seulement (celui qu'on a créé), jamais le fichier reçu.
            let d = dossier_recu(id)?;
            if d.symlink_metadata().is_ok_and(|m| m.is_dir()) {
                let _ = crate::hote::commande("xdg-open").arg(&d).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
            }
            None
        }
        ("texte", "Copier") => {
            let t = texte_recu(id)?;
            Some(match crate::clipboard::copy(&t) {
                Ok(()) => t!("Copié : tu peux le coller.").into(),
                Err(e) => t!("Je n'ai pas pu le copier : {}", e),
            })
        }
        _ => None,
    }
}

/// « /envoie <appareil> » dans la bulle : les fichiers joints, sinon le texte copié. Le travail
/// se fait dans un fil ; `dire` reçoit chaque résultat. Rend ce qu'il faut afficher tout de suite.
pub fn lancer(nom: &str, pieces: &[PathBuf], dire: impl Fn(String) + Send + 'static) -> Result<String, String> {
    let noms = crate::liaison::noms_appareils();
    if nom.trim().is_empty() {
        return Err(if noms.is_empty() { t!("Aucun appareil lié : Réglages → Appareils pour en lier un.").into() } else { t!("/envoie <appareil> : les fichiers joints (trombone ou glisser-déposer), sinon le texte copié. Appareils : {}.", noms.join(", ")) });
    }
    let Some(vrai) = noms.into_iter().find(|n| n.eq_ignore_ascii_case(nom.trim())) else {
        return Err(t!("Aucun appareil lié ne s'appelle « {} ».", nom.trim()));
    };
    let pieces = pieces.to_vec();
    let fichiers: Vec<String> = pieces.iter().map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).collect();
    // Une tablette n'écoute pas : l'envoi l'attend ici, l'accord se donnera là-bas plus tard.
    let tablette = crate::liaison::locale().ok().and_then(|l| appareil(&l, &vrai).ok()).is_some_and(|a| !a.genre.ordinateur());
    let debut = match (pieces.is_empty(), tablette) {
        (true, _) => t!("J'envoie le texte copié à « {} »…", vrai),
        (false, true) => t!("Je garde {} pour « {} »…", fichiers.join(", "), vrai),
        (false, false) => t!("J'envoie {} à « {} » : accepte là-bas (2 minutes par fichier)…", fichiers.join(", "), vrai),
    };
    std::thread::spawn(move || {
        // Un envoi de la bulle n'appartient à aucune question au modèle : un « Arrêter » passé
        // (ou celui d'une réponse en cours) ne le coupe pas.
        crate::controle::adopter(u64::MAX);
        let (l, a) = match crate::liaison::locale().and_then(|l| appareil(&l, &vrai).map(|a| (l, a))) {
            Ok(x) => x,
            Err(e) => return dire(e),
        };
        if pieces.is_empty() {
            return dire(presse_courant().and_then(|t| envoyer_texte(&l, &a, &t)).unwrap_or_else(|e| e));
        }
        for (p, nom) in pieces.iter().zip(&fichiers) {
            dire(envoyer_fichier(&l, &a, p).unwrap_or_else(|e| t!("{} : pas envoyé. {}", nom, e)));
        }
    });
    Ok(debut)
}

// --- Outils du modèle -----------------------------------------------------------------------

/// Outils `envoyer_fichier` (appareil, chemin) et `envoyer_presse_papiers` (appareil) : l'accord
/// est demandé ici avant toute connexion ; les règles de chemins sont celles des autres outils.
pub fn outil(nom: &str, a: &Value, host: &mut dyn crate::brain::Host) -> Result<String, String> {
    let arg = |k: &str| a.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let l = crate::liaison::locale()?;
    let vers = appareil(&l, &arg("appareil"))?;
    if nom == "envoyer_presse_papiers" {
        let t = presse_courant()?;
        if !host.confirm(&t!("Envoyer ce texte copié à « {} » ?\n« {} »", vers.nom, apercu(&t, 300))) {
            return Ok("Refusé par l'utilisateur.".into());
        }
        return envoyer_texte(&l, &vers, &t);
    }
    let chemin = crate::paths::expand(&arg("chemin"));
    // Vérifié avant de demander : l'accord montre le vrai chemin (un lien y est résolu).
    let (reel, _, taille) = ouvrir_source(&chemin, &crate::regles::load())?;
    if !host.confirm(&t!("Envoyer ce fichier à « {} » ?\n{} ({})", vers.nom, reel.display(), taille_lisible(taille))) {
        return Ok("Refusé par l'utilisateur.".into());
    }
    envoyer_fichier(&l, &vers, &chemin)
}

// --- Ligne de commande ----------------------------------------------------------------------

/// `lkatta liaison envoyer <appareil> <fichier>…` ou `… <appareil> --texte <texte>`
pub fn cli(args: &[String]) -> Result<(), String> {
    let (Some(nom), true) = (args.first(), args.len() >= 2) else {
        return Err(t!("usage : lkatta liaison envoyer <appareil> <fichier>… (ou --texte <texte>)").into());
    };
    let l = crate::liaison::locale()?;
    let a = appareil(&l, nom)?;
    if args[1] == "--texte" {
        let m = envoyer_texte(&l, &a, &args[2..].join(" "))?;
        println!("{m}");
        return Ok(());
    }
    let ici = std::env::current_dir().unwrap_or_default();
    let mut echecs = 0;
    for f in &args[1..] {
        let p = if Path::new(f).is_absolute() { PathBuf::from(f) } else { ici.join(f) };
        if a.genre.ordinateur() {
            println!("{}", t!("{} : accepte sur « {} » (2 minutes)…", f, a.nom));
        }
        match envoyer_fichier(&l, &a, &p) {
            Ok(m) => println!("{m}"),
            Err(e) => {
                eprintln!("{e}");
                echecs += 1;
            }
        }
    }
    if echecs > 0 { Err(t!("{} fichier(s) pas envoyé(s)", echecs)) } else { Ok(()) }
}

/// `lkatta liaison ecouter` : ce qui arrive est affiché (les offres sont demandées par `demander_cli`).
pub fn ecouter_cli() {
    sur_evenement(|e| match e {
        Evenement::Offre(_) => {}
        Evenement::Recu { de, nom, dossier, .. } => println!("{}", t!("Fichier reçu de « {} » : {}", de, dossier.join(nom).display())),
        Evenement::Texte { de, apercu, .. } => println!("{}\n  {}", t!("Texte reçu de « {} »", de), apercu.replace('\n', "\n  ")),
    });
}

/// `lkatta liaison ecouter` : un fichier proposé ? L'accord se tape ici.
pub fn demander_cli() {
    let Some(a) = attentes().into_iter().next() else { return };
    println!("{}", t!("« {} » veut envoyer ici : {} ({}).", a.de, a.nom, taille_lisible(a.taille)));
    print!("{}", t!("Accepter ? [o/N] "));
    let _ = std::io::stdout().flush();
    let mut r = String::new();
    let _ = std::io::stdin().read_line(&mut r);
    decider(a.id, matches!(r.trim(), "o" | "O" | "oui" | "y" | "yes"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD as B64;
    use blake2::{Blake2s256, Digest};
    use lkatta_coeur::envoi::{NOM_MAX, TEXTE_MAX, chemin_libre, poser, preparer};
    use std::time::Duration;
    use crate::liaison::{Etat, essai_paire};
    use std::net::SocketAddr;
    use std::sync::Arc;

    fn attendre(l: &Liaison, f: impl Fn(&Etat) -> bool) {
        for _ in 0..200 {
            if f(&l.etat()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Deux appareils liés dans un dossier temporaire : A reçoit (réglages `r`, modifiables ;
    /// les textes acceptés vont dans `textes`), B envoie. Rend aussi l'appareil A vu de B.
    fn paire(nom: &str, r: Reception, textes: &'static Mutex<Vec<String>>) -> (Arc<Liaison>, Arc<Liaison>, Appareil, Arc<Mutex<Reception>>, PathBuf) {
        // Comme le fil de la bulle : un « arrêter » d'un autre essai ne touche pas ces envois.
        crate::controle::adopter(u64::MAX);
        let d = std::env::temp_dir().join(format!("lkatta-envoi-{nom}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let a = essai_paire(&d.join("a"), "pc-a");
        let b = essai_paire(&d.join("b"), "pc-b");
        let loc = SocketAddr::from(([127, 0, 0, 1], 0));
        let r = Arc::new(Mutex::new(Reception { dossier: d.join("recus").join(SOUS_DOSSIER), ..r }));
        let (moi, regl) = (a.clone(), r.clone());
        a.ecouter(
            &[loc],
            Arc::new(move |mut c: Canal| {
                while let Ok(m) = c.recevoir() {
                    let r = regl.lock().unwrap().clone();
                    let fait = match m["type"].as_str() {
                        Some("fichier?") => accueillir_fichier(&moi, "pc-b", &m, &mut c, &r),
                        // `max == 0` joue ici le réglage « presse_papiers » coupé.
                        Some("texte") => accueillir_texte(&moi, "pc-b", &m, &mut c, r.max > 0, &|t| textes.lock().unwrap().push(t.to_string())),
                        _ => break,
                    };
                    if fait.is_err() {
                        break;
                    }
                }
            }),
        )
        .unwrap();
        b.ecouter(&[loc], Arc::new(|_c: Canal| {})).unwrap();
        let (code, _) = a.inviter();
        let adr = a.ecoute.lock().unwrap()[0].to_string();
        b.rejoindre(&adr, &code);
        attendre(&a, |e| matches!(e, Etat::Verifier { .. }));
        attendre(&b, |e| matches!(e, Etat::Verifier { .. }));
        a.decider(true);
        b.decider(true);
        attendre(&a, |e| matches!(e, Etat::Lie { .. }));
        attendre(&b, |e| matches!(e, Etat::Lie { .. }));
        let vers_a = b.appareils().pop().expect("A lié à B");
        (a, b, vers_a, r, d)
    }

    fn reglages() -> Reception {
        Reception { fichiers: true, max: 64 << 20, dossier: PathBuf::new(), place: |_| Some(u64::MAX) }
    }

    /// Décide dès que le fichier `nom` est proposé ; rend l'offre vue.
    fn decider_quand(nom: &str, oui: bool) -> std::thread::JoinHandle<Option<Attente>> {
        let nom = nom.to_string();
        std::thread::spawn(move || {
            for _ in 0..300 {
                if let Some(a) = attentes().into_iter().find(|a| a.nom == nom) {
                    assert!(decider(a.id, oui));
                    return Some(a);
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            None
        })
    }

    /// Contenu d'essai qui ne se compresse ni ne se répète (plusieurs morceaux).
    fn contenu(n: usize) -> Vec<u8> {
        let mut x = 0x2545_f491u32;
        (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x as u8
            })
            .collect()
    }

    fn somme(b: &[u8]) -> String {
        hexa(&Blake2s256::digest(b))
    }

    /// Fichiers du dossier de réception (noms triés) ; vide s'il n'existe pas.
    fn ranges(d: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(d).map(|l| l.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        v.sort();
        v
    }

    fn vide(d: &Path) -> bool {
        for _ in 0..100 {
            if ranges(d).is_empty() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        false
    }

    /// Une tablette n'écoute pas : l'ordinateur A garde fichiers et textes pour B, qui vient les
    /// chercher (`colis`) ; un texte part tout de suite, un fichier à `prendre` (revérifié) ou à
    /// `laisser`. Rien d'un autre appareil ; un fichier changé depuis l'envoi n'est pas donné.
    #[test]
    fn colis_gardes_pour_une_tablette() {
        crate::controle::adopter(u64::MAX);
        let d = std::env::temp_dir().join(format!("lkatta-envoi-colis-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let a = essai_paire(&d.join("a"), "pc-a");
        let b = essai_paire(&d.join("b"), "tablette-b");
        let loc = SocketAddr::from(([127, 0, 0, 1], 0));
        let moi = a.clone();
        a.ecouter(
            &[loc],
            Arc::new(move |mut c: Canal| {
                while let Ok(m) = c.recevoir() {
                    let fait = match m["type"].as_str() {
                        Some("colis") => servir_colis(&moi, &mut c),
                        Some("prendre") => servir_prendre_avec(&moi, &m, &mut c, &crate::regles::Regles::default()),
                        Some("laisser") => {
                            let r = servir_laisser(&moi, &m, &c);
                            c.envoyer(&r)
                        }
                        _ => break,
                    };
                    if fait.is_err() {
                        break;
                    }
                }
            }),
        )
        .unwrap();
        b.ecouter(&[loc], Arc::new(|_c: Canal| {})).unwrap();
        let (code, _) = a.inviter();
        b.rejoindre(&a.ecoute.lock().unwrap()[0].to_string(), &code);
        attendre(&a, |e| matches!(e, Etat::Verifier { .. }));
        attendre(&b, |e| matches!(e, Etat::Verifier { .. }));
        a.decider(true);
        b.decider(true);
        attendre(&a, |e| matches!(e, Etat::Lie { .. }));
        attendre(&b, |e| matches!(e, Etat::Lie { .. }));
        let (vers_b, vers_a) = (a.appareils().pop().unwrap(), b.appareils().pop().unwrap());

        let src = d.join("src");
        std::fs::create_dir_all(&src).unwrap();
        let octets = contenu(300_000);
        let (f1, f2) = (src.join("photo.bin"), src.join("refusé.txt"));
        std::fs::write(&f1, &octets).unwrap();
        std::fs::write(&f2, b"non merci").unwrap();
        let m = garder_fichier(&a, &vers_b, "photo.bin", &f1, octets.len() as u64, somme(&octets)).unwrap();
        assert!(m.contains("tablette-b") && m.contains("photo.bin"), "{m}");
        garder_fichier(&a, &vers_b, "refusé.txt", &f2, 9, somme(b"non merci")).unwrap();
        garder_texte(&a, &vers_b, "Rendez-vous à 15 h devant la gare");
        // Pour un autre appareil : jamais montré à B.
        let autre = Appareil { cle: "une-autre-cle".into(), ..vers_b.clone() };
        garder_texte(&a, &autre, "pas pour B");
        assert!(garder_fichier(&a, &vers_b, "énorme.iso", &f1, lkatta_coeur::envoi::COLIS_MAX + 1, String::new()).is_err());

        let mut c = b.connecter(&vers_a).unwrap();
        let liste = lkatta_coeur::envoi::colis(&mut c.0).unwrap();
        let genres: Vec<(&str, &str)> = liste.iter().map(|x| (x.genre.as_str(), if x.genre == "texte" { x.texte.as_str() } else { x.nom.as_str() })).collect();
        assert_eq!(genres, vec![("fichier", "photo.bin"), ("fichier", "refusé.txt"), ("texte", "Rendez-vous à 15 h devant la gare")]);
        let (id1, id2) = (liste[0].id.clone(), liste[1].id.clone());
        // Le texte est parti ; les fichiers attendent l'accord.
        let liste = lkatta_coeur::envoi::colis(&mut c.0).unwrap();
        assert_eq!(liste.len(), 2);
        lkatta_coeur::envoi::laisser(&mut c.0, &id2).unwrap();
        let recus = d.join("tablette");
        let p = lkatta_coeur::envoi::prendre(&mut c.0, "pc-a", &id1, &recus, 1 << 20).unwrap();
        assert_eq!((p.file_name().unwrap().to_str(), std::fs::read(&p).unwrap()), (Some("photo.bin"), octets.clone()));
        drop(c);
        let mut c = b.connecter(&vers_a).unwrap();
        assert!(lkatta_coeur::envoi::colis(&mut c.0).unwrap().is_empty(), "pris et laissé : plus rien pour B");
        // Déjà pris : plus proposé.
        assert!(lkatta_coeur::envoi::prendre(&mut c.0, "pc-a", &id1, &recus, 1 << 20).unwrap_err().contains("ne le propose plus"));
        drop(c);

        // Changé depuis l'envoi : rien n'est donné, et le colis est oublié.
        garder_fichier(&a, &vers_b, "photo.bin", &f1, octets.len() as u64, somme(&octets)).unwrap();
        std::fs::write(&f1, b"autre chose").unwrap();
        let mut c = b.connecter(&vers_a).unwrap();
        let id = lkatta_coeur::envoi::colis(&mut c.0).unwrap()[0].id.clone();
        assert!(lkatta_coeur::envoi::prendre(&mut c.0, "pc-a", &id, &recus, 1 << 20).unwrap_err().contains("a changé"));
        assert!(lkatta_coeur::envoi::colis(&mut c.0).unwrap().is_empty());
        // Trop gros pour la tablette : refusé avant tout contenu.
        garder_fichier(&a, &vers_b, "x.bin", &f2, 9, somme(b"non merci")).unwrap();
        let id = lkatta_coeur::envoi::colis(&mut c.0).unwrap()[0].id.clone();
        assert!(lkatta_coeur::envoi::prendre(&mut c.0, "pc-a", &id, &recus, 4).is_err());
        assert_eq!(ranges(&recus), vec!["photo.bin"], "rien d'autre, pas de .part");
        // Le fichier des colis est privé.
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(std::fs::metadata(fichier_colis(&a)).unwrap().permissions().mode() & 0o777, 0o600);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Offre, accord, réception vérifiée ; jamais exécutable ; jamais écrasé ; nom nettoyé.
    #[test]
    fn fichier_offert_accepte_et_verifie() {
        use std::os::unix::fs::PermissionsExt as _;
        static TEXTES: Mutex<Vec<String>> = Mutex::new(vec![]);
        let (_a, b, vers_a, r, d) = paire("recu", reglages(), &TEXTES);
        let recus = r.lock().unwrap().dossier.clone();
        let src = d.join("src");
        std::fs::create_dir_all(&src).unwrap();
        let octets = contenu(500_000);
        let f = src.join("rapport-recu.bin");
        std::fs::write(&f, &octets).unwrap();
        // Exécutable ici : il ne le sera pas là-bas.
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
        let regles = crate::regles::Regles::default();

        let vue = decider_quand("rapport-recu.bin", true);
        let m = envoyer_fichier_avec(&b, &vers_a, &f, &regles).unwrap();
        let o = vue.join().unwrap().expect("offre montrée sur A");
        assert_eq!((o.de.as_str(), o.taille), ("pc-b", 500_000), "l'offre porte le nom et la taille, pas le contenu");
        assert!(m.contains("rapport-recu.bin"), "{m}");
        assert_eq!(ranges(&recus), vec!["rapport-recu.bin"], "plus de fichier .part");
        assert_eq!(std::fs::read(recus.join("rapport-recu.bin")).unwrap(), octets);
        assert_eq!(std::fs::metadata(recus.join("rapport-recu.bin")).unwrap().permissions().mode() & 0o777, 0o644);

        // Le même nom une deuxième fois : rien n'est écrasé.
        std::fs::write(&f, b"autre contenu").unwrap();
        let vue = decider_quand("rapport-recu.bin", true);
        envoyer_fichier_avec(&b, &vers_a, &f, &regles).unwrap();
        vue.join().unwrap();
        assert_eq!(ranges(&recus), vec!["rapport-recu (2).bin", "rapport-recu.bin"]);
        assert_eq!(std::fs::read(recus.join("rapport-recu.bin")).unwrap(), octets);
        assert_eq!(std::fs::read(recus.join("rapport-recu (2).bin")).unwrap(), b"autre contenu");

        // Fichier vide : accepté aussi.
        let v = src.join("vide-recu.txt");
        std::fs::write(&v, b"").unwrap();
        let vue = decider_quand("vide-recu.txt", true);
        envoyer_fichier_avec(&b, &vers_a, &v, &regles).unwrap();
        vue.join().unwrap();
        assert_eq!(std::fs::read(recus.join("vide-recu.txt")).unwrap(), b"");

        // Un nom qui voudrait sortir du dossier : seul le dernier morceau est gardé, dedans.
        let vue = decider_quand("cles-recu", true);
        let mut c = b.connecter(&vers_a).unwrap();
        c.delai(Some(Duration::from_secs(10)));
        c.envoyer(&json!({"type": "fichier?", "nom": "../../.ssh/.cles-recu", "taille": 3, "blake2s": somme(b"abc")})).unwrap();
        assert_eq!(c.recevoir().unwrap()["type"], "accord");
        vue.join().unwrap();
        c.envoyer(&json!({"type": "morceau", "octets": B64.encode(b"abc")})).unwrap();
        c.envoyer(&json!({"type": "fin"})).unwrap();
        let rep = c.recevoir().unwrap();
        assert_eq!((rep["type"].as_str(), rep["nom"].as_str()), (Some("recu"), Some("cles-recu")));
        assert_eq!(std::fs::read(recus.join("cles-recu")).unwrap(), b"abc");
        assert_eq!(ranges(&d.join("recus")), vec![SOUS_DOSSIER.to_string()], "rien hors du dossier de réception");
        assert!(!d.join(".ssh").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Refus, délai dépassé, un seul transfert à la fois : rien n'arrive, rien ne reste.
    #[test]
    fn fichier_refuse_ou_sans_reponse() {
        static TEXTES: Mutex<Vec<String>> = Mutex::new(vec![]);
        let (_a, b, vers_a, r, d) = paire("refus", reglages(), &TEXTES);
        let recus = r.lock().unwrap().dossier.clone();
        let src = d.join("src");
        std::fs::create_dir_all(&src).unwrap();
        let f = src.join("photo-refus.jpg");
        std::fs::write(&f, contenu(10_000)).unwrap();
        let regles = crate::regles::Regles::default();

        // Refusé là-bas : aucun contenu ne part.
        let vue = decider_quand("photo-refus.jpg", false);
        assert!(envoyer_fichier_avec(&b, &vers_a, &f, &regles).is_err());
        vue.join().unwrap();
        assert!(ranges(&recus).is_empty());

        // Personne ne répond : refusé au bout du délai ; pendant l'attente, une deuxième
        // proposition du même appareil reçoit « occupe ».
        let (b2, vers) = (b.clone(), vers_a.clone());
        let second = std::thread::spawn(move || {
            for _ in 0..200 {
                if attentes().iter().any(|a| a.nom == "photo-refus.jpg") {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            let mut c = b2.connecter(&vers).unwrap();
            c.delai(Some(Duration::from_secs(10)));
            c.envoyer(&json!({"type": "fichier?", "nom": "autre-refus.jpg", "taille": 1, "blake2s": somme(b"x")})).unwrap();
            c.recevoir().unwrap()
        });
        let debut = Instant::now();
        assert!(envoyer_fichier_avec(&b, &vers_a, &f, &regles).is_err());
        assert!(debut.elapsed() >= ACCORD, "refusé seulement après le délai");
        assert_eq!(second.join().unwrap()["type"], "occupe");
        assert!(ranges(&recus).is_empty());
        assert!(!attentes().iter().any(|a| a.nom == "photo-refus.jpg"), "l'offre expirée n'attend plus");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Réglage coupé, fichier trop gros, disque plein : refusé avant même de demander l'accord.
    #[test]
    fn fichier_limites_et_reglage_coupe() {
        static TEXTES: Mutex<Vec<String>> = Mutex::new(vec![]);
        let (_a, b, vers_a, r, d) = paire("limites", reglages(), &TEXTES);
        let recus = r.lock().unwrap().dossier.clone();
        let src = d.join("src");
        std::fs::create_dir_all(&src).unwrap();
        let f = src.join("gros-limites.iso");
        std::fs::write(&f, contenu(5000)).unwrap();
        let regles = crate::regles::Regles::default();
        let jamais_propose = || assert!(!attentes().iter().any(|a| a.nom == "gros-limites.iso"));

        r.lock().unwrap().max = 4999;
        let e = envoyer_fichier_avec(&b, &vers_a, &f, &regles).unwrap_err();
        assert!(e.contains("5 Ko"), "la limite de là-bas est dite : {e}");
        jamais_propose();

        r.lock().unwrap().max = 64 << 20;
        r.lock().unwrap().place = |_| Some(1 << 20);
        assert!(envoyer_fichier_avec(&b, &vers_a, &f, &regles).is_err());
        jamais_propose();

        r.lock().unwrap().place = |_| Some(u64::MAX);
        r.lock().unwrap().fichiers = false;
        assert!(envoyer_fichier_avec(&b, &vers_a, &f, &regles).is_err());
        jamais_propose();
        assert!(!recus.exists(), "rien n'a été créé");

        // Offre mal formée (condensé absent ou faux format) : refusée.
        r.lock().unwrap().fichiers = true;
        let mut c = b.connecter(&vers_a).unwrap();
        c.delai(Some(Duration::from_secs(10)));
        c.envoyer(&json!({"type": "fichier?", "nom": "x-limites", "taille": 1, "blake2s": "abc"})).unwrap();
        assert_eq!(c.recevoir().unwrap()["type"], "refus");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Contenu différent de l'offre, trop long, ou envoi coupé : le fichier partiel est effacé.
    #[test]
    fn fichier_altere_ou_coupe_est_efface() {
        static TEXTES: Mutex<Vec<String>> = Mutex::new(vec![]);
        let (_a, b, vers_a, r, d) = paire("altere", reglages(), &TEXTES);
        let recus = r.lock().unwrap().dossier.clone();
        let offrir = |nom: &str, taille: u64, de: &[u8]| {
            let vue = decider_quand(nom, true);
            let mut c = b.connecter(&vers_a).unwrap();
            c.delai(Some(Duration::from_secs(10)));
            c.envoyer(&json!({"type": "fichier?", "nom": nom, "taille": taille, "blake2s": somme(de)})).unwrap();
            assert_eq!(c.recevoir().unwrap()["type"], "accord");
            vue.join().unwrap();
            c
        };
        let morceau = |o: &[u8]| json!({"type": "morceau", "octets": B64.encode(o)});

        // Mauvais condensé.
        let mut c = offrir("faux-altere.bin", 4, b"vrai");
        c.envoyer(&morceau(b"faux")).unwrap();
        c.envoyer(&json!({"type": "fin"})).unwrap();
        let rep = c.recevoir().unwrap();
        assert_eq!((rep["type"].as_str(), rep["raison"].as_str()), (Some("erreur"), Some("condense")));
        assert!(vide(&recus), "{:?}", ranges(&recus));

        // Moins d'octets qu'annoncé.
        let mut c = offrir("court-altere.bin", 8, b"12345678");
        c.envoyer(&morceau(b"1234")).unwrap();
        c.envoyer(&json!({"type": "fin"})).unwrap();
        assert_eq!(c.recevoir().unwrap()["raison"], "taille");
        assert!(vide(&recus));

        // Plus d'octets qu'annoncé (et accepté) : arrêté tout de suite.
        let mut c = offrir("long-altere.bin", 4, b"1234");
        c.envoyer(&morceau(b"12345")).unwrap();
        assert_eq!(c.recevoir().unwrap()["raison"], "taille");
        assert!(vide(&recus));

        // L'appareil qui envoie disparaît en route.
        let mut c = offrir("coupe-altere.bin", 100, &[0u8; 100]);
        c.envoyer(&morceau(&[0u8; 40])).unwrap();
        assert_eq!(ranges(&recus).len(), 1, "le fichier partiel existe pendant la réception");
        assert!(ranges(&recus)[0].ends_with(".part"));
        drop(c);
        assert!(vide(&recus), "partiel effacé après la coupure");

        // Silence trop long après l'accord : pareil.
        let mut c = offrir("muet-altere.bin", 100, &[0u8; 100]);
        c.envoyer(&morceau(&[0u8; 40])).unwrap();
        std::thread::sleep(SILENCE + Duration::from_millis(500));
        assert!(vide(&recus), "partiel effacé après le délai");
        drop(c);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Texte copié : arrive dans l'historique (simulé), jamais un secret, ni au départ ni à
    /// l'arrivée ; réglage coupé : refusé. Le vrai presse-papiers n'est jamais touché.
    #[test]
    fn texte_copie_sans_secret() {
        static TEXTES: Mutex<Vec<String>> = Mutex::new(vec![]);
        let (_a, b, vers_a, r, d) = paire("texte", reglages(), &TEXTES);
        let m = envoyer_texte(&b, &vers_a, "Rendez-vous mardi à 9 h\ndevant la mairie").unwrap();
        assert!(m.contains("pc-a") && m.contains("Rendez-vous"), "{m}");
        assert_eq!(*TEXTES.lock().unwrap(), vec!["Rendez-vous mardi à 9 h\ndevant la mairie".to_string()]);

        // Secrets : refusés ici, sans connexion (rien n'arrive là-bas).
        let jeton = concat!("ghp_", "essai0essai1essai2essai3essai4");
        let phrase = format!("voici ma clé : {jeton} garde-la");
        for s in [concat!("Xq7-", "essai-Lk42"), jeton, concat!("mot de passe : ", "tulipe-verte"), phrase.as_str()] {
            assert!(envoyer_texte(&b, &vers_a, s).is_err(), "{s}");
        }
        assert!(envoyer_texte(&b, &vers_a, "  \n").is_err());
        assert!(envoyer_texte(&b, &vers_a, &"a ".repeat(TEXTE_MAX)).is_err());
        assert_eq!(TEXTES.lock().unwrap().len(), 1);

        // Un appareil qui enverrait quand même un secret : refusé à l'arrivée, jamais rangé.
        let mut c = b.connecter(&vers_a).unwrap();
        c.delai(Some(Duration::from_secs(10)));
        for (texte, raison) in [(json!(jeton), "secret"), (json!(phrase), "secret"), (json!("x".repeat(TEXTE_MAX + 1)), "trop_long"), (json!(""), "vide"), (json!(42), "vide")] {
            c.envoyer(&json!({"type": "texte", "texte": texte})).unwrap();
            let rep = c.recevoir().unwrap();
            assert_eq!((rep["type"].as_str(), rep["raison"].as_str()), (Some("refus"), Some(raison)));
        }
        assert_eq!(TEXTES.lock().unwrap().len(), 1);

        // Réglage coupé là-bas.
        r.lock().unwrap().max = 0;
        let e = envoyer_texte(&b, &vers_a, "bonjour de loin").unwrap_err();
        assert!(e.contains("pc-a"), "{e}");
        assert_eq!(TEXTES.lock().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn noms_recus_nettoyes() {
        assert_eq!(nom_sur("rapport.pdf"), "rapport.pdf");
        assert_eq!(nom_sur("/etc/passwd"), "passwd");
        assert_eq!(nom_sur("../../.bashrc"), "bashrc");
        assert_eq!(nom_sur("C:\\Users\\a\\photo.jpg"), "photo.jpg");
        assert_eq!(nom_sur("..."), "fichier");
        assert_eq!(nom_sur("dossier/"), "fichier");
        assert_eq!(nom_sur(" .cache \n"), "cache");
        assert_eq!(nom_sur("fac\u{0}tu\u{7}re\n.pdf"), "facture.pdf");
        // Ordre d'écriture inversé (« exe.fdp » montré « pdf.exe ») : marque retirée.
        assert_eq!(nom_sur("note\u{202e}fdp.exe"), "notefdp.exe");
        let long = nom_sur(&format!("{}.tar.gz", "é".repeat(400)));
        assert!(long.len() <= NOM_MAX && long.ends_with(".gz") && long.starts_with('é'), "{long}");
        assert!(nom_sur(&"x".repeat(1000)).len() <= NOM_MAX);

        let d = std::env::temp_dir().join(format!("lkatta-envoi-noms-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(chemin_libre(&d, "a.txt"), d.join("a.txt"));
        std::fs::write(d.join("a.txt"), "1").unwrap();
        assert_eq!(chemin_libre(&d, "a.txt"), d.join("a (2).txt"));
        // Un lien cassé compte comme pris : on n'écrit jamais à travers.
        std::os::unix::fs::symlink(d.join("nulle-part"), d.join("a (2).txt")).unwrap();
        assert_eq!(chemin_libre(&d, "a.txt"), d.join("a (3).txt"));
        std::fs::write(d.join("LISEZMOI"), "1").unwrap();
        assert_eq!(chemin_libre(&d, "LISEZMOI"), d.join("LISEZMOI (2)"));
        // `poser` n'écrase pas, même si le nom se prend entre-temps.
        std::fs::write(d.join("b.part"), "neuf").unwrap();
        std::fs::write(d.join("b"), "ancien").unwrap();
        assert_eq!(poser(&d.join("b.part"), &d, "b").unwrap(), d.join("b (2)"));
        assert_eq!(std::fs::read_to_string(d.join("b")).unwrap(), "ancien");
        assert!(!d.join("b.part").exists());
        // Dossier de réception remplacé par un lien : refusé.
        std::os::unix::fs::symlink(&d, d.join("lien")).unwrap();
        assert!(preparer(&d.join("lien")).is_err());
        assert!(place_libre(&d.join("pas/encore/là")).is_some());
        let _ = std::fs::remove_dir_all(&d);

        assert_eq!(taille_lisible(0), "0 Ko");
        assert_eq!(taille_lisible(1500), "2 Ko");
        assert_eq!(taille_lisible(2_516_582), "2,4 Mo");
        assert_eq!(taille_lisible(3 << 30), "3,0 Go");
    }

    /// Ce qu'on a le droit d'envoyer : règles de chemins des autres outils, liens résolus.
    #[test]
    fn source_soumise_aux_regles() {
        let d = std::env::temp_dir().join(format!("lkatta-envoi-source-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("prive")).unwrap();
        std::fs::create_dir_all(d.join("libre")).unwrap();
        std::fs::write(d.join("prive/secret.txt"), "x").unwrap();
        std::fs::write(d.join("libre/note.txt"), "bonjour").unwrap();
        std::os::unix::fs::symlink(d.join("prive/secret.txt"), d.join("libre/innocent.txt")).unwrap();
        std::os::unix::fs::symlink(d.join("libre/note.txt"), d.join("libre/alias.txt")).unwrap();
        let regles = crate::regles::Regles { dossiers_interdits: vec![d.join("prive").to_string_lossy().into_owned()], ..Default::default() };

        let (reel, _, taille) = ouvrir_source(&d.join("libre/note.txt"), &regles).unwrap();
        assert_eq!((reel, taille), (std::fs::canonicalize(d.join("libre/note.txt")).unwrap(), 7));
        // Un lien vers un fichier permis : suivi, et c'est le vrai chemin qui est rendu.
        assert_eq!(ouvrir_source(&d.join("libre/alias.txt"), &regles).unwrap().0, std::fs::canonicalize(d.join("libre/note.txt")).unwrap());
        // Emplacement interdit : directement, par « .. », ou par un lien posé dans un endroit permis.
        assert!(ouvrir_source(&d.join("prive/secret.txt"), &regles).is_err());
        assert!(ouvrir_source(&d.join("libre/../prive/secret.txt"), &regles).is_err());
        assert!(ouvrir_source(&d.join("libre/innocent.txt"), &regles).is_err());
        // Ni dossier, ni fichier absent.
        assert!(ouvrir_source(&d.join("libre"), &regles).is_err());
        assert!(ouvrir_source(&d.join("libre/absent.txt"), &regles).is_err());
        // Les emplacements toujours interdits le restent (aucun accès au disque : chemin refusé d'abord).
        assert!(ouvrir_source(&crate::paths::home_dir().join(".config/vivaldi/essai-absent"), &regles).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn presse_papiers_lu_a_la_demande() {
        assert_eq!(presse_de("text/plain\nUTF8_STRING\n", Some(b"bonjour".to_vec())).unwrap(), "bonjour");
        // Copie marquée secrète par un gestionnaire de mots de passe : jamais.
        assert!(presse_de("text/plain\nx-kde-passwordManagerHint\n", Some(b"bonjour".to_vec())).is_err());
        assert!(presse_de("", Some(concat!("Xq7-", "essai-Lk42").as_bytes().to_vec())).is_err());
        assert!(presse_de("image/png\n", None).is_err());
        assert!(presse_de("", Some(vec![])).is_err());
        assert!(apercu(&"a".repeat(500), 80).starts_with(&"a".repeat(80)) && apercu("court", 80) == "court");
    }

    #[test]
    fn bulles_et_boutons() {
        let a = Attente { id: 7, de: "portable".into(), nom: "rapport.pdf".into(), taille: 2_516_582, expire: Instant::now() };
        let m = bulle(&Evenement::Offre(a));
        assert!(m.title.contains("portable") && m.text.contains("rapport.pdf") && m.text.contains("2,4 Mo"), "{m:?}");
        assert_eq!(m.link.as_deref(), Some("envoi:fichier:7"));
        assert_eq!(boutons("envoi:fichier:7"), vec!["Accepter", "Refuser"]);
        assert_eq!(duree_bulle(&m), Some(ACCORD.as_secs_f32()));
        let m = bulle(&Evenement::Texte { id: 9, de: "portable".into(), apercu: "bonjour".into() });
        assert_eq!(boutons(m.link.as_deref().unwrap()), vec!["Copier", "OK"]);
        assert_eq!(duree_bulle(&m), None);
        let m = bulle(&Evenement::Recu { id: 3, de: "portable".into(), nom: "rapport.pdf".into(), dossier: PathBuf::from("/tmp/x") });
        assert_eq!(boutons(m.link.as_deref().unwrap()), vec!["Ouvrir le dossier", "OK"]);
        assert!(boutons("envoi:autre:1").is_empty() && boutons("maj:1").is_empty());
        // Numéro inconnu ou bouton sans effet : rien ne se passe (ni copie ni ouverture).
        assert_eq!(action_bulle("envoi:texte:999999999", "Copier"), None);
        assert_eq!(action_bulle("envoi:dossier:999999999", "Ouvrir le dossier"), None);
        assert_eq!(action_bulle("envoi:texte:1", "OK"), None);
        assert!(!decider(999_999_999, true));
        // Gardé pour les boutons : retrouvé par numéro, et seulement du bon genre.
        let id = garder(Garde::Texte("bonjour".into()));
        assert_eq!(texte_recu(id).as_deref(), Some("bonjour"));
        assert_eq!(dossier_recu(id), None);
    }
}

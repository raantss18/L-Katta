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

use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use blake2::{Blake2s256, Digest};
use serde_json::{Value, json};

use crate::liaison::{ACCORD, Appareil, Canal, Liaison};

/// Octets d'un fichier par message (le canal les découpe encore en trames Noise).
const MORCEAU: usize = 192 * 1024;
/// Texte copié envoyé au plus (256 Kio).
pub const TEXTE_MAX: usize = 256 * 1024;
/// Silence le plus long accepté entre deux morceaux.
const SILENCE: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 60 });
/// Place gardée libre sur le disque en plus de la taille du fichier.
const MARGE: u64 = 16 << 20;
/// Longueur d'un nom de fichier reçu, en octets (il reste de quoi ajouter « (2) » et `.part`).
const NOM_MAX: usize = 150;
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

/// Taille lisible (« 12 Ko », « 2,4 Mo », « 1,3 Go »).
pub fn taille_lisible(n: u64) -> String {
    let v = |x: f64, u: &str| format!("{x:.1} {u}").replace('.', ",");
    if n >= 1 << 30 {
        v(n as f64 / (1u64 << 30) as f64, "Go")
    } else if n >= 1 << 20 {
        v(n as f64 / (1u64 << 20) as f64, "Mo")
    } else {
        format!("{} Ko", n.div_ceil(1024))
    }
}

fn hexa(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Début d'un texte pour une bulle ou une demande d'accord ; ce qui dépasse est compté.
fn apercu(t: &str, max: usize) -> String {
    let n = t.chars().count();
    if n <= max {
        return t.to_string();
    }
    format!("{}… {}", t.chars().take(max).collect::<String>(), t!("(+ {} caractères)", n - max))
}

/// Caractères invisibles qui changent l'ordre ou l'allure d'un nom (« exe.fdp » montré « pdf.exe »).
fn invisible(c: char) -> bool {
    matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

/// Nom de fichier sûr pour ce qui arrive d'ailleurs : le dernier morceau du chemin seulement,
/// sans caractère de contrôle ni invisible, sans point au début, longueur bornée.
pub fn nom_sur(brut: &str) -> String {
    let base = brut.rsplit(['/', '\\']).next().unwrap_or("");
    let net: String = base.chars().filter(|c| !c.is_control() && !invisible(*c)).collect();
    let mut n = net.trim().trim_start_matches(['.', ' ']).trim_end_matches(['.', ' ']).to_string();
    if n.len() > NOM_MAX {
        // L'extension (courte) est gardée ; le reste est coupé sur une limite de caractère.
        let ext = n.rsplit_once('.').map(|(_, e)| format!(".{e}")).filter(|e| e.len() <= 16).unwrap_or_default();
        let mut fin = NOM_MAX - ext.len();
        while !n.is_char_boundary(fin) {
            fin -= 1;
        }
        n = format!("{}{ext}", n[..fin].trim_end());
    }
    if n.is_empty() { "fichier".into() } else { n }
}

/// Chemin libre : `rapport.pdf`, sinon `rapport (2).pdf`… (un lien cassé compte comme pris).
fn chemin_libre(dossier: &Path, nom: &str) -> PathBuf {
    let pris = |p: &Path| p.symlink_metadata().is_ok();
    let p = dossier.join(nom);
    if !pris(&p) {
        return p;
    }
    let (base, ext) = match nom.rsplit_once('.') {
        Some((b, e)) if !b.is_empty() => (b.to_string(), format!(".{e}")),
        _ => (nom.to_string(), String::new()),
    };
    (2..10_000).map(|i| dossier.join(format!("{base} ({i}){ext}"))).find(|p| !pris(p)).unwrap_or(p)
}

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

fn condense(f: &mut std::fs::File) -> Result<String, String> {
    let mut h = Blake2s256::new();
    let mut tampon = vec![0u8; MORCEAU];
    loop {
        let n = f.read(&mut tampon).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        h.update(&tampon[..n]);
    }
    Ok(hexa(&h.finalize()))
}

/// Pourquoi l'appareil d'en face n'a pas pris le fichier ou le texte.
fn raison(nom: &str, r: &Value) -> String {
    match r["raison"].as_str().unwrap_or("") {
        "coupe" => t!("« {} » n'accepte pas cet envoi (réglage coupé là-bas : Réglages → Appareils).", nom),
        "trop_gros" => t!("Trop gros pour « {} » (limite là-bas : {}).", nom, taille_lisible(r["max"].as_u64().unwrap_or(0))),
        "place" => t!("Pas assez de place libre sur « {} ».", nom),
        "secret" => t!("« {} » a refusé ce texte : il ressemble à un mot de passe, une clé ou un jeton.", nom),
        "trop_long" => t!("Texte trop long pour « {} » ({} au plus).", nom, taille_lisible(TEXTE_MAX as u64)),
        "condense" | "taille" => t!("« {} » a reçu un fichier différent de celui annoncé : il l'a effacé.", nom),
        "ecriture" => t!("« {} » n'a pas pu écrire le fichier.", nom),
        "refuse" => t!("Refusé sur « {} » (ou pas de réponse dans les 2 minutes).", nom),
        _ => t!("« {} » n'a pas pris l'envoi.", nom),
    }
}

/// Envoie un fichier à un appareil lié : l'accord est demandé là-bas avant tout contenu.
pub fn envoyer_fichier(l: &Liaison, a: &Appareil, chemin: &Path) -> Result<String, String> {
    envoyer_fichier_avec(l, a, chemin, &crate::regles::load())
}

fn envoyer_fichier_avec(l: &Liaison, a: &Appareil, chemin: &Path, regles: &crate::regles::Regles) -> Result<String, String> {
    let (reel, mut f, taille) = ouvrir_source(chemin, regles)?;
    // Le nom montré là-bas : celui que la personne a choisi ici (pas la cible d'un lien).
    let nom = chemin.file_name().or(reel.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let somme = condense(&mut f)?;
    f.rewind().map_err(|e| e.to_string())?;
    let mut c = l.connecter(a)?;
    c.delai(Some(ACCORD + Duration::from_secs(15)));
    c.envoyer(&json!({"type": "fichier?", "nom": nom, "taille": taille, "blake2s": somme}))?;
    let r = c.recevoir().map_err(|_| t!("« {} » n'a pas répondu à temps", a.nom).to_string())?;
    match r["type"].as_str() {
        Some("accord") => {}
        Some("occupe") => return Err(t!("« {} » reçoit déjà un fichier d'ici, ou attend encore une réponse ; réessaie dans un moment.", a.nom)),
        Some("refus") => {
            l.noter(&format!("fichier vers {} refusé", a.nom));
            return Err(raison(&a.nom, &r));
        }
        _ => return Err(t!("« {} » ne connaît pas encore cette demande (mets L Katta à jour là-bas).", a.nom)),
    }
    let pas = r["morceau"].as_u64().map(|n| n as usize).unwrap_or(MORCEAU).clamp(4096, MORCEAU);
    let mut tampon = vec![0u8; pas];
    let mut reste = taille;
    while reste > 0 {
        if crate::controle::arrete() {
            let _ = c.envoyer(&json!({"type": "annule"}));
            return Err(crate::controle::ARRETE.into());
        }
        let voulu = pas.min(usize::try_from(reste).unwrap_or(pas));
        let n = f.read(&mut tampon[..voulu]).map_err(|e| e.to_string())?;
        if n == 0 {
            let _ = c.envoyer(&json!({"type": "annule"}));
            return Err(t!("{} a changé pendant l'envoi : rien n'est gardé là-bas.", nom));
        }
        if c.envoyer(&json!({"type": "morceau", "octets": B64.encode(&tampon[..n])})).is_err() {
            // Coupé en route : l'appareil d'en face a peut-être dit pourquoi.
            c.delai(Some(Duration::from_secs(2)));
            return Err(c.recevoir().ok().filter(|r| r["type"] == "erreur").map(|r| raison(&a.nom, &r)).unwrap_or_else(|| t!("Envoi vers « {} » interrompu : rien n'est gardé là-bas.", a.nom)));
        }
        reste -= n as u64;
    }
    c.envoyer(&json!({"type": "fin"}))?;
    c.delai(Some(SILENCE));
    let r = c.recevoir().map_err(|_| t!("Envoi vers « {} » interrompu : rien n'est gardé là-bas.", a.nom).to_string())?;
    if r["type"] != "recu" {
        l.noter(&format!("fichier vers {} : pas reçu", a.nom));
        return Err(raison(&a.nom, &r));
    }
    l.noter(&format!("fichier envoyé à {} ({} octets)", a.nom, taille));
    Ok(t!("« {} » a reçu {} ({}).", a.nom, r["nom"].as_str().map(nom_sur).unwrap_or(nom), taille_lisible(taille)))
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

/// Efface le fichier partiel si la réception n'aboutit pas (refus, coupure, délai, erreur).
struct Partiel {
    chemin: PathBuf,
    garde: bool,
}

impl Drop for Partiel {
    fn drop(&mut self) {
        if !self.garde {
            let _ = std::fs::remove_file(&self.chemin);
        }
    }
}

/// Échec d'une réception : raison (pour l'autre appareil) ; `suite` : le canal est encore en
/// phase (l'erreur est vue à la fin), on peut continuer à l'écouter.
struct Echec {
    raison: &'static str,
    suite: bool,
}

fn echec(raison: &'static str) -> Echec {
    Echec { raison, suite: false }
}

/// Le dossier de réception : créé au besoin, jamais un lien vers ailleurs.
fn preparer(dossier: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dossier)?;
    let m = dossier.symlink_metadata()?;
    if m.file_type().is_symlink() || !m.is_dir() {
        return Err(std::io::Error::other("le dossier de réception n'est pas un vrai dossier"));
    }
    Ok(())
}

/// Fichier partiel neuf (`nom.part`, jamais un fichier existant ni un lien), droits 644.
fn creer_partiel(dossier: &Path, nom: &str) -> std::io::Result<(std::fs::File, PathBuf)> {
    use std::os::unix::fs::OpenOptionsExt as _;
    let mut dernier = None;
    for _ in 0..20 {
        let p = chemin_libre(dossier, &format!("{nom}.part"));
        match std::fs::OpenOptions::new().write(true).create_new(true).mode(0o644).open(&p) {
            Ok(f) => return Ok((f, p)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => dernier = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(dernier.unwrap_or_else(|| std::io::Error::other("pas de nom libre")))
}

/// Pose le fichier fini sous un nom libre, sans jamais écraser (lien dur : échoue si le nom
/// est pris ; renommage seulement sur un disque sans liens durs, le nom venant d'être vu libre).
fn poser(partiel: &Path, dossier: &Path, nom: &str) -> std::io::Result<PathBuf> {
    for _ in 0..50 {
        let cible = chemin_libre(dossier, nom);
        match std::fs::hard_link(partiel, &cible) {
            Ok(()) => {
                let _ = std::fs::remove_file(partiel);
                return Ok(cible);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => {
                std::fs::rename(partiel, &cible)?;
                return Ok(cible);
            }
        }
    }
    Err(std::io::Error::other("pas de nom libre"))
}

/// Après l'accord : reçoit les morceaux dans un fichier partiel, vérifie, pose le fichier.
fn recevoir_dans(c: &mut Canal, dossier: &Path, nom: &str, taille: u64, somme: &str) -> Result<PathBuf, Echec> {
    use std::os::unix::fs::PermissionsExt as _;
    preparer(dossier).map_err(|_| echec("ecriture"))?;
    let (mut f, chemin) = creer_partiel(dossier, nom).map_err(|_| echec("ecriture"))?;
    let mut partiel = Partiel { chemin, garde: false };
    // L'accord ne part qu'une fois le fichier partiel créé : sinon rien n'est envoyé pour rien.
    c.envoyer(&json!({"type": "accord", "morceau": MORCEAU})).map_err(|_| echec("coupure"))?;
    c.delai(Some(SILENCE));
    let mut h = Blake2s256::new();
    let mut recu = 0u64;
    loop {
        let m = c.recevoir().map_err(|_| echec("coupure"))?;
        match m["type"].as_str() {
            Some("morceau") => {
                let o = m["octets"].as_str().and_then(|o| B64.decode(o).ok()).ok_or_else(|| echec("taille"))?;
                // Jamais plus que la taille annoncée et acceptée.
                if o.is_empty() || recu + o.len() as u64 > taille {
                    return Err(echec("taille"));
                }
                f.write_all(&o).map_err(|_| echec("ecriture"))?;
                h.update(&o);
                recu += o.len() as u64;
            }
            Some("fin") => break,
            _ => return Err(echec("annule")),
        }
    }
    if recu != taille {
        return Err(Echec { raison: "taille", suite: true });
    }
    if !hexa(&h.finalize()).eq_ignore_ascii_case(somme) {
        return Err(Echec { raison: "condense", suite: true });
    }
    f.sync_all().map_err(|_| Echec { raison: "ecriture", suite: true })?;
    // Jamais exécutable, quel que soit le masque de création.
    f.set_permissions(std::fs::Permissions::from_mode(0o644)).map_err(|_| Echec { raison: "ecriture", suite: true })?;
    drop(f);
    let fini = poser(&partiel.chemin, dossier, nom).map_err(|_| Echec { raison: "ecriture", suite: true })?;
    partiel.garde = true;
    Ok(fini)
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
    match recevoir_dans(c, &r.dossier, &nom, taille, somme) {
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

/// Ce texte peut-il partir (ou être rangé à l'arrivée) ? Sinon la raison, comme sur le canal.
fn verifier_texte(t: &str) -> Result<(), &'static str> {
    if t.trim().is_empty() || t.contains('\0') {
        return Err("vide");
    }
    if t.len() > TEXTE_MAX {
        return Err("trop_long");
    }
    // Copie isolée (mot de passe, clé, jeton, code de récupération) ou secret dans un texte.
    if crate::clipboard::secret(t) || crate::souvenirs::masquer(t) != t {
        return Err("secret");
    }
    Ok(())
}

fn texte_refuse(r: &str) -> String {
    match r {
        "secret" => t!("Ce texte ressemble à un mot de passe, une clé ou un jeton (ou en contient un) : je ne l'envoie pas.").into(),
        "trop_long" => t!("Texte trop long : {} au plus.", taille_lisible(TEXTE_MAX as u64)),
        _ => t!("Rien à envoyer : le presse-papiers ne contient pas de texte.").into(),
    }
}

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
    let mut c = l.connecter(a)?;
    c.delai(Some(Duration::from_secs(15)));
    c.envoyer(&json!({"type": "texte", "texte": texte}))?;
    let r = c.recevoir().map_err(|_| t!("« {} » n'a pas répondu à temps", a.nom).to_string())?;
    match r["type"].as_str() {
        Some("recu") => {
            l.noter(&format!("texte copié envoyé à {} ({} octets)", a.nom, texte.len()));
            Ok(t!("Texte envoyé à « {} » : « {} »", a.nom, apercu(texte, 80).replace('\n', " ")))
        }
        Some("refus") => Err(raison(&a.nom, &r)),
        _ => Err(t!("« {} » ne connaît pas encore cette demande (mets L Katta à jour là-bas).", a.nom)),
    }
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
    let debut = if pieces.is_empty() { t!("J'envoie le texte copié à « {} »…", vrai) } else { t!("J'envoie {} à « {} » : accepte là-bas (2 minutes par fichier)…", fichiers.join(", "), vrai) };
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

/// `lkatta liaison envoyer <appareil> <fichier>…`
pub fn cli(args: &[String]) -> Result<(), String> {
    let (Some(nom), true) = (args.first(), args.len() >= 2) else {
        return Err(t!("usage : lkatta liaison envoyer <appareil> <fichier>…").into());
    };
    let l = crate::liaison::locale()?;
    let a = appareil(&l, nom)?;
    let ici = std::env::current_dir().unwrap_or_default();
    let mut echecs = 0;
    for f in &args[1..] {
        let p = if Path::new(f).is_absolute() { PathBuf::from(f) } else { ici.join(f) };
        println!("{}", t!("{} : accepte sur « {} » (2 minutes)…", f, a.nom));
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

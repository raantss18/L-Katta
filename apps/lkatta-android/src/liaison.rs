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
/// Ordinateur lié dont le maki vient d'ouvrir une commande dans son terminal.
static TERMINAL: Mutex<Option<String>> = Mutex::new(None);

/// Le maki d'un ordinateur lié a lancé une commande dans son terminal (pris une fois).
pub fn terminal_annonce() -> Option<String> {
    TERMINAL.lock().unwrap_or_else(|e| e.into_inner()).take()
}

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
    let l = locale()?;
    l.rejoindre(adresse.trim(), code.trim());
    // Une fois lié, la veille de ce nouvel ordinateur s'ouvre tout de suite (sans attendre le
    // tour suivant du relevé) : on suit l'appairage le temps qu'il dure, pas plus.
    std::thread::spawn(move || {
        let fin = std::time::Instant::now() + std::time::Duration::from_secs(5 * 60);
        while std::time::Instant::now() < fin {
            std::thread::sleep(std::time::Duration::from_millis(500));
            match l.etat() {
                lkatta_liaison::Etat::Lie { nom } => {
                    ARRIVEES.lock().unwrap_or_else(|e| e.into_inner()).push_back(Arrivee::Bord { de: nom });
                    return sonner();
                }
                lkatta_liaison::Etat::Echec(_) | lkatta_liaison::Etat::Rien => return,
                _ => {}
            }
        }
    });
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
    // Une commande s'ouvre dans le terminal de sa bulle : la discussion l'affiche ici.
    let n = a.nom.clone();
    lkatta_coeur::distant::demander(&mut c, &a.nom, demande, host, &move || {
        *TERMINAL.lock().unwrap_or_else(|e| e.into_inner()) = Some(n.clone());
    })
}

fn lie(l: &Liaison, nom: &str) -> Result<Appareil, String> {
    l.appareils().into_iter().find(|a| a.nom.eq_ignore_ascii_case(nom.trim())).ok_or_else(|| t!("aucun appareil lié ne s'appelle « {} »", nom).to_string())
}

/// Envoie un fichier (copié par Java depuis le sélecteur) à l'ordinateur lié `nom` : l'accord
/// est demandé là-bas avant tout contenu. La copie d'ici est effacée ensuite.
pub fn envoyer_fichier(nom: &str, chemin: &std::path::Path) -> Result<String, String> {
    use std::io::Seek as _;
    let l = locale()?;
    let a = lie(&l, nom)?;
    let affiche = chemin.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut f = std::fs::File::open(chemin).map_err(|e| t!("{} ne se lit pas ({})", affiche, e).to_string())?;
    let taille = f.metadata().map_err(|e| e.to_string())?.len();
    let somme = lkatta_coeur::envoi::condense(&mut f)?;
    f.rewind().map_err(|e| e.to_string())?;
    let mut c = l.connecter(&a).map_err(|e| lkatta_coeur::distant::traduire(&e))?;
    let r = lkatta_coeur::envoi::envoyer_fichier(&mut c, &a.nom, &mut f, &affiche, taille, &somme);
    l.noter(&match &r {
        Ok(_) => format!("fichier envoyé à {} ({} octets)", a.nom, taille),
        Err(_) => format!("fichier vers {} : pas reçu", a.nom),
    });
    let _ = std::fs::remove_file(chemin);
    r
}

/// Envoie un texte copié (jamais un secret) à l'ordinateur lié `nom`.
pub fn envoyer_texte(nom: &str, texte: &str) -> Result<String, String> {
    lkatta_coeur::envoi::verifier_texte(texte).map_err(lkatta_coeur::envoi::texte_refuse)?;
    let l = locale()?;
    let a = lie(&l, nom)?;
    let mut c = l.connecter(&a).map_err(|e| lkatta_coeur::distant::traduire(&e))?;
    let r = lkatta_coeur::envoi::envoyer_texte(&mut c, &a.nom, texte);
    if r.is_ok() {
        l.noter(&format!("texte copié envoyé à {} ({} octets)", a.nom, texte.len()));
    }
    r
}

/// Une vue de l'administration (`etat`, `services`, `journal`, `processus`) de l'ordinateur
/// lié `nom`, en phrases courtes (docs/ADMIN.md). Lecture seule : rien n'y change là-bas.
pub fn voir(nom: &str, quoi: &str) -> Result<String, String> {
    let l = locale()?;
    let a = lie(&l, nom)?;
    let v = voir_de(&l, &a, quoi)?;
    Ok(format!("**{}**\n{}", a.nom, lkatta_coeur::vues::texte(&v)))
}

fn voir_de(l: &Liaison, a: &Appareil, quoi: &str) -> Result<Value, String> {
    let mut c = l.connecter(a).map_err(|e| lkatta_coeur::distant::traduire(&e))?;
    c.delai(Some(std::time::Duration::from_secs(25)));
    let demande = if quoi == "etat" { serde_json::json!({"quoi": "etat", "maj": true}) } else { serde_json::json!({"quoi": quoi}) };
    c.envoyer(&serde_json::json!({"type": "admin", "voir": demande})).map_err(|e| lkatta_coeur::distant::traduire(&e))?;
    let mut r = c.recevoir().map_err(|_| t!("« {} » n'a pas répondu à temps", a.nom).to_string())?;
    match r["type"].as_str() {
        Some("admin") => Ok(r["vue"].take()),
        Some("refus") => Err(r["raison"].as_str().unwrap_or("refusé").to_string()),
        _ => Err(t!("« {} » ne sait pas encore faire ça : mets-y L Katta à jour", a.nom).to_string()),
    }
}

/// Tableau de bord : chaque ordinateur lié, interrogé en même temps (état et pannes).
pub fn tableau() -> String {
    let Ok(l) = locale() else { return t!("Aucun ordinateur lié : Réglages › Appareils pour en lier un.").into() };
    let appareils = l.appareils();
    if appareils.is_empty() {
        return t!("Aucun ordinateur lié : Réglages › Appareils pour en lier un.").into();
    }
    let fils: Vec<_> = appareils
        .iter()
        .cloned()
        .map(|a| {
            let l = l.clone();
            std::thread::spawn(move || {
                let e = voir_de(&l, &a, "etat");
                let s = if e.is_ok() { voir_de(&l, &a, "services").ok() } else { None };
                (e, s)
            })
        })
        .collect();
    let mut blocs = vec![];
    for (a, f) in appareils.iter().zip(fils) {
        let (e, s) = f.join().unwrap_or((Err("?".into()), None));
        blocs.push(match e {
            Err(err) => format!("**{}** — {}\n  {err}", a.nom, t!("hors ligne ou injoignable")),
            Ok(e) => {
                let mut t = format!("**{}** — {}", a.nom, lkatta_coeur::vues::ligne_etat(&e));
                if let Some(s) = s {
                    let p = lkatta_coeur::vues::pannes(&s);
                    t.push_str(&if p.is_empty() { format!("\n  {}", t!("Services : rien en panne.")) } else { format!("\n  {}", t!("En panne : {}.", p.join(", "))) });
                }
                t
            }
        });
    }
    blocs.push(t!("Pour le détail : /etat, /services, /journal ou /processus suivi du nom de l'ordinateur. Pour agir, parle à son maki (« relance tel service ») : il te demandera ton accord ici.").into());
    blocs.join("\n\n")
}

/// État en bref de chaque ordinateur lié, pour la section Notifications : joignable ? et sa
/// ligne d'état (processeur, mémoire, batterie…). Tous interrogés en même temps ; un
/// ordinateur éteint ne retarde pas les autres au-delà de son délai.
pub fn etats() -> Vec<(bool, String)> {
    let Ok(l) = locale() else { return vec![] };
    let fils: Vec<_> = l
        .appareils()
        .into_iter()
        .filter(|a| a.genre.ordinateur())
        .map(|a| {
            let l = l.clone();
            std::thread::spawn(move || match voir_de(&l, &a, "etat") {
                Ok(e) => (true, format!("{} — {}", a.nom, lkatta_coeur::vues::ligne_etat(&e))),
                Err(_) => (false, format!("{} — {}", a.nom, t!("hors ligne ou injoignable"))),
            })
        })
        .collect();
    fils.into_iter().filter_map(|f| f.join().ok()).collect()
}

/// Faut-il montrer ici une notification relevée ? Réglages `[liaison]` (recevoir, et le genre),
/// et jamais deux fois la même.
fn a_montrer(cfg: &lkatta_coeur::config::LiaisonCfg, n: &lkatta_liaison::Notif) -> bool {
    static VUES: Mutex<Vec<String>> = Mutex::new(vec![]);
    let genre = match n.genre.as_str() {
        "rappel" => cfg.rappels,
        "mail" => cfg.mails,
        "systeme" => cfg.systeme,
        _ => false,
    };
    let mut v = VUES.lock().unwrap_or_else(|e| e.into_inner());
    if n.id.is_empty() || v.contains(&n.id) {
        return false;
    }
    v.push(n.id.clone());
    if v.len() > 300 {
        v.drain(..100);
    }
    cfg.recevoir && genre
}

/// Ce qu'un ordinateur lié a envoyé à cette tablette (relevé avec les notifications), en
/// attendant que la discussion le propose : un texte à copier, un fichier à accepter ; ou,
/// juste après un appairage, le maki au bord de l'écran à proposer (`Bord`).
#[derive(Debug, Clone, PartialEq)]
pub enum Arrivee {
    Texte { de: String, texte: String },
    Fichier { de: String, id: String, nom: String, taille: u64 },
    /// Sans maki au bord, Android gèle l'app hors de l'écran : rien n'arrive avant qu'on la
    /// rouvre. Proposé une fois, après chaque appairage, si le maki n'y est pas déjà.
    Bord { de: String },
}

impl Arrivee {
    /// La question posée dans la bulle (Oui / Non).
    pub fn question(&self) -> String {
        match self {
            Arrivee::Texte { de, texte } => t!("Texte reçu de « {} » :\n« {} »\nLe copier dans le presse-papiers ?", de, lkatta_coeur::envoi::apercu(texte, 400)),
            Arrivee::Fichier { de, nom, taille, .. } => t!("« {} » veut t'envoyer {} ({}). L'accepter ? Il ira dans Téléchargements › L Katta, sans être ouvert.", de, nom, lkatta_coeur::envoi::taille_lisible(*taille)),
            Arrivee::Bord { de } => t!("« {} » est lié. Pour que ses notifications arrivent en quelques secondes même quand L Katta n'est pas à l'écran, je reste au bord de l'écran, par-dessus les autres applis. Sinon, Android m'endort et tout attend que tu me rouvres. Je m'y mets ?", de),
        }
    }
}

static ARRIVEES: Mutex<std::collections::VecDeque<Arrivee>> = Mutex::new(std::collections::VecDeque::new());

/// La prochaine chose arrivée d'un ordinateur lié, à proposer dans la bulle.
pub fn arrivee() -> Option<Arrivee> {
    ARRIVEES.lock().unwrap_or_else(|e| e.into_inner()).pop_front()
}

/// Remet en tête ce qui n'a pas pu être proposé jusqu'au bout.
pub fn remettre(a: Arrivee) {
    ARRIVEES.lock().unwrap_or_else(|e| e.into_inner()).push_front(a);
}

/// Fichier proposé déjà vu ici (il reste proposé là-bas jusqu'à l'accord ou au refus).
fn deja_propose(id: &str) -> bool {
    static VUS: Mutex<Vec<String>> = Mutex::new(vec![]);
    let mut v = VUS.lock().unwrap_or_else(|e| e.into_inner());
    if v.iter().any(|x| x == id) {
        return true;
    }
    v.push(id.to_string());
    if v.len() > 300 {
        v.drain(..100);
    }
    false
}

/// Où arrivent les fichiers acceptés, avant que Java les range dans Téléchargements.
pub fn dossier_recus() -> PathBuf {
    lkatta_coeur::paths::data_dir().join("recus")
}

/// Plus gros fichier accepté ici (réglage `[liaison] fichier_max_mo`, 2 Go au plus).
fn max_fichier() -> u64 {
    lkatta_coeur::config::Config::load().liaison.fichier_max_mo.saturating_mul(1 << 20).min(lkatta_coeur::envoi::COLIS_MAX)
}

/// La personne a accepté le fichier `id` de l'ordinateur `de` : il est reçu, vérifié, puis
/// Java le range dans Téléchargements › L Katta (`Sortie::Ranger`).
pub fn prendre(de: &str, id: &str) -> Result<String, String> {
    let l = locale()?;
    let a = lie(&l, de)?;
    let mut c = l.connecter(&a).map_err(|e| lkatta_coeur::distant::traduire(&e))?;
    let p = lkatta_coeur::envoi::prendre(&mut c, &a.nom, id, &dossier_recus(), max_fichier())?;
    l.noter(&format!("fichier reçu de {}", a.nom));
    let nom = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    sorties::pousser(Sortie::Ranger { chemin: p.to_string_lossy().into_owned(), de: a.nom.clone() });
    Ok(t!("Je range {} dans Téléchargements › L Katta…", nom))
}

/// La personne a refusé le fichier `id` : l'ordinateur `de` l'oublie.
pub fn laisser(de: &str, id: &str) {
    let Ok(l) = locale() else { return };
    let Ok(a) = lie(&l, de) else { return };
    if let Ok(mut c) = l.connecter(&a) {
        let _ = lkatta_coeur::envoi::laisser(&mut c, id);
    }
}

/// Fichiers rangés par Java (ou pas) : message pour la discussion.
static RANGES: Mutex<Vec<(bool, String)>> = Mutex::new(vec![]);

/// Java a rangé (ou pas) un fichier reçu de `de` ; `lieu` : où il est, vide en cas d'échec.
pub fn range(de: &str, nom: &str, lieu: &str) {
    let m = if lieu.is_empty() {
        (false, t!("{} (de « {} ») n'a pas pu être rangé dans Téléchargements.", nom, de))
    } else {
        (true, t!("Fichier reçu de « {} » : {}, dans {}. Je ne l'ai pas ouvert : vérifie d'où il vient avant de l'ouvrir.", de, nom, lieu))
    };
    RANGES.lock().unwrap_or_else(|e| e.into_inner()).push(m);
}

pub fn ranges() -> Vec<(bool, String)> {
    std::mem::take(&mut *RANGES.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Les colis d'un ordinateur : textes et fichiers mis de côté pour la discussion, et une
/// notification d'Android pour chacun (sans le contenu d'un fichier).
fn colis_de(c: &mut lkatta_liaison::Canal, a: &Appareil, cfg: &lkatta_coeur::config::LiaisonCfg, v: &mut Vec<(String, String)>) {
    let Ok(liste) = lkatta_coeur::envoi::colis(c) else { return };
    let de = lkatta_coeur::distant::couper(&a.nom, 60);
    for x in liste {
        match x.genre.as_str() {
            "texte" if cfg.presse_papiers => {
                v.push((t!("{} · Texte reçu", de), lkatta_coeur::envoi::apercu(&x.texte, 300)));
                ARRIVEES.lock().unwrap_or_else(|e| e.into_inner()).push_back(Arrivee::Texte { de: a.nom.clone(), texte: x.texte });
            }
            "fichier" if !deja_propose(&x.id) => {
                let nom = lkatta_coeur::envoi::nom_sur(&x.nom);
                if !cfg.fichiers || x.taille > max_fichier() {
                    // Réglage coupé ici, ou trop gros : refusé tout de suite, sans rien recevoir.
                    let _ = lkatta_coeur::envoi::laisser(c, &x.id);
                    continue;
                }
                v.push((t!("{} veut t'envoyer un fichier", de), t!("{} ({}). Ouvre L Katta pour l'accepter ou le refuser.", nom, lkatta_coeur::envoi::taille_lisible(x.taille))));
                ARRIVEES.lock().unwrap_or_else(|e| e.into_inner()).push_back(Arrivee::Fichier { de: a.nom.clone(), id: x.id, nom, taille: x.taille });
            }
            _ => {}
        }
    }
}

/// Veille (bloc A3) : un fil par ordinateur lié garde un canal ouvert ; l'ordinateur y fait
/// signe dès qu'une notification ou un colis attend. Le contenu passe toujours par `relever`.
struct Veilles {
    /// Clé de l'ordinateur → canal ouvert en ce moment.
    fils: std::collections::BTreeMap<String, bool>,
    /// Un signal est arrivé depuis le dernier `veille`.
    signal: bool,
    /// Dernier relevé (le relevé régulier continue, plus rare quand tout est veillé).
    dernier: Option<std::time::Instant>,
}

static VEILLES: Mutex<Veilles> = Mutex::new(Veilles { fils: std::collections::BTreeMap::new(), signal: false, dernier: None });
static SONNETTE: std::sync::Condvar = std::sync::Condvar::new();
/// Relevé de secours quand chaque ordinateur est veillé (sinon : à chaque `veille`, 2 min).
const SECOURS: std::time::Duration = std::time::Duration::from_secs(15 * 60);

fn veilles() -> std::sync::MutexGuard<'static, Veilles> {
    VEILLES.lock().unwrap_or_else(|e| e.into_inner())
}

fn sonner() {
    veilles().signal = true;
    SONNETTE.notify_all();
}

/// Attend au plus `max` ; vrai s'il faut relever maintenant : un ordinateur a fait signe, ou
/// l'un d'eux n'est pas veillé (relevé régulier), ou le relevé de secours est dû. Appelé par
/// le fil du relevé de Java ; lance les veilles qui manquent.
pub fn veille(max: std::time::Duration) -> bool {
    let ordinateurs: Vec<Appareil> = appareils().into_iter().filter(|a| a.genre.ordinateur()).collect();
    {
        let mut v = veilles();
        for a in &ordinateurs {
            if !v.fils.contains_key(&a.cle) {
                v.fils.insert(a.cle.clone(), false);
                let cle = a.cle.clone();
                std::thread::Builder::new().name("lkatta-veille".into()).spawn(move || veiller_sur(cle)).ok();
            }
        }
    }
    let debut = std::time::Instant::now();
    let mut v = veilles();
    while !v.signal {
        let reste = max.saturating_sub(debut.elapsed());
        if reste.is_zero() {
            break;
        }
        v = SONNETTE.wait_timeout(v, reste).unwrap_or_else(|e| e.into_inner()).0;
    }
    let signal = std::mem::take(&mut v.signal);
    let tous_veilles = !ordinateurs.is_empty() && ordinateurs.iter().all(|a| v.fils.get(&a.cle) == Some(&true));
    let du = v.dernier.is_none_or(|t| t.elapsed() >= SECOURS);
    let relever = signal || !tous_veilles || du;
    if relever {
        v.dernier = Some(std::time::Instant::now());
    }
    relever
}

/// Fil d'un ordinateur : canal de veille, reconnecté après une coupure (attente qui double
/// jusqu'à 5 minutes : un ordinateur éteint ne coûte presque rien). Finit quand il est retiré.
fn veiller_sur(cle: String) {
    use std::time::{Duration, Instant};
    let encore = || appareils().into_iter().find(|a| a.cle == cle);
    let mut pause = Duration::from_secs(5);
    while let Some(a) = encore() {
        if let Ok(l) = locale()
            && let Ok(mut c) = l.connecter(&a)
        {
            veilles().fils.insert(cle.clone(), true);
            let debut = Instant::now();
            // Reconnecté : ce qui est arrivé pendant la coupure sera signalé tout de suite.
            let _ = lkatta_coeur::distant::veiller(&mut c, &sonner, &|| encore().is_some());
            veilles().fils.insert(cle.clone(), false);
            if debut.elapsed() > Duration::from_secs(60) {
                pause = Duration::from_secs(5);
            }
        }
        std::thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_secs(300));
    }
    veilles().fils.remove(&cle);
}

/// Relève ce que chaque ordinateur lié garde pour cette tablette (elle n'écoute pas :
/// docs/LIAISON.md, `releve` et `colis`) : notifications, textes et fichiers envoyés. Rend
/// (titre, texte) des notifications d'Android à montrer. Appelé par Java dans un fil à part,
/// toutes les quelques minutes ; un ordinateur éteint est simplement sauté.
pub fn relever() -> Vec<(String, String)> {
    let ordinateurs: Vec<Appareil> = appareils().into_iter().filter(|a| a.genre.ordinateur()).collect();
    if ordinateurs.is_empty() {
        return vec![];
    }
    let Ok(l) = locale() else { return vec![] };
    let cfg = lkatta_coeur::config::Config::load().liaison;
    let mut v = vec![];
    for a in ordinateurs {
        let Ok(mut c) = l.connecter(&a) else { continue };
        colis_de(&mut c, &a, &cfg, &mut v);
        let Ok(liste) = lkatta_coeur::distant::relever(&mut c, &a.nom) else { continue };
        for n in liste.into_iter().filter(|n| a_montrer(&cfg, n)) {
            let titre = format!("{} · {}", lkatta_coeur::distant::couper(&a.nom, 60), lkatta_coeur::distant::couper(&n.titre, 120));
            let mut texte = lkatta_coeur::distant::couper(&n.texte, 600);
            let min = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64) - n.quand) / 60;
            if min >= 2 {
                let age = if min < 60 { t!("il y a {} min", min).to_string() } else { t!("il y a {} h", min / 60).to_string() };
                texte = format!("{texte}\n({age})");
            }
            // Aussi dans la section « Notifications » de la bulle.
            crate::avis::deposer(true, &format!("{titre}\n{texte}"));
            v.push((titre, texte));
        }
    }
    v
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

    /// Sans ordinateur lié, `veille` attend son délai puis demande le relevé régulier ; un signal
    /// la réveille tout de suite et n'est compté qu'une fois.
    #[test]
    fn veille_et_signal() {
        let _s = crate::essai::seul();
        crate::essai::hote();
        assert!(appareils().is_empty(), "dossier d'essai, aucun ordinateur");
        let debut = std::time::Instant::now();
        assert!(veille(std::time::Duration::from_millis(200)));
        assert!(debut.elapsed() >= std::time::Duration::from_millis(200));
        let t = std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            sonner();
        });
        let debut = std::time::Instant::now();
        assert!(veille(std::time::Duration::from_secs(10)));
        assert!(debut.elapsed() < std::time::Duration::from_secs(2), "réveillée par le signal");
        t.join().unwrap();
        assert!(!veilles().signal, "signal pris une fois");
    }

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

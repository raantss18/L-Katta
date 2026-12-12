//! Liaison entre appareils (docs/LIAISON.md), côté bureau.
//!
//! Le protocole (trames, appairage SPAKE2 + Noise + ML-KEM, canal chiffré, appareils liés) vit
//! dans le crate `lkatta-liaison` (crates/lkatta-liaison), partagé avec l'app Android. Ici, ce
//! qui est propre au maki de bureau :
//! - l'identité au trousseau (Secret Service), par le trait `Coffre` du crate ;
//! - l'écoute (adresse Tailscale de préférence, sinon réseau local ; jamais publique) ;
//! - ce qui passe sur le canal : notifications des sources d'ici, copie des clés au trousseau,
//!   questions au cerveau, terminal de la bulle ;
//! - la traduction des erreurs du protocole (`traduire`) et la ligne de commande.

use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::{STANDARD as B64, URL_SAFE_NO_PAD as B64URL};
use blake2::{Blake2s256, Digest};
use lkatta_liaison::{Coffre, Identite, tailscale};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::paths;

pub use lkatta_coeur::distant::{Etat, demande, traduire};
use lkatta_coeur::distant::{SILENCE, couper};
pub use lkatta_liaison::{Appareil, Genre, Notif, empreinte, lire_qr, privee, qr_texte};

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Canal chiffré avec un appareil lié : celui du crate, erreurs traduites.
pub struct Canal(pub lkatta_liaison::Canal);

impl std::ops::Deref for Canal {
    type Target = lkatta_liaison::Canal;

    fn deref(&self) -> &lkatta_liaison::Canal {
        &self.0
    }
}

impl Canal {
    pub fn envoyer(&mut self, v: &Value) -> Result<(), String> {
        self.0.envoyer(v).map_err(|e| traduire(&e))
    }

    pub fn recevoir(&mut self) -> Result<Value, String> {
        self.0.recevoir().map_err(|e| traduire(&e))
    }
}

// --- État de l'appairage (montré par la bulle ou la ligne de commande) -----------------------

/// La liaison de cet ordinateur : celle du crate (identité, appareils liés, appairage, canaux ;
/// atteinte par `Deref`), plus ce qui est propre au bureau (copie de clés en attente d'accord).
pub struct Liaison {
    coeur: Arc<lkatta_liaison::Liaison>,
    /// Copie de clés proposée par un autre appareil, en attente de décision ici.
    offre: Mutex<Option<Offre>>,
    decision_copie: Mutex<Option<Sender<bool>>>,
}

impl std::ops::Deref for Liaison {
    type Target = lkatta_liaison::Liaison;

    fn deref(&self) -> &lkatta_liaison::Liaison {
        &self.coeur
    }
}

impl Liaison {
    /// Liaison avec une identité et un dossier donnés (essais, et `locale`). Un maki de bureau
    /// s'annonce toujours comme ordinateur.
    pub fn new(dossier: PathBuf, identite: Identite, nom: String) -> Arc<Liaison> {
        let coeur = lkatta_liaison::Liaison::new(dossier, identite, nom, Genre::Ordinateur, env!("CARGO_PKG_VERSION"));
        Arc::new(Liaison { coeur, offre: Mutex::new(None), decision_copie: Mutex::new(None) })
    }

    pub fn etat(&self) -> Etat {
        self.coeur.etat().into()
    }

    /// Retire un appareil (par nom ou empreinte) : il est refusé aussitôt.
    pub fn retirer(&self, qui: &str) -> Result<String, String> {
        let recus = self.coeur.retirer(qui).map_err(|e| traduire(&e))?;
        let mut m = t!("« {} » est retiré : il ne peut plus se connecter.", qui).to_string();
        if !recus.is_empty() {
            m = format!("{m} {}", t!("Il avait reçu : {}. S'il est perdu ou vendu, change-les (page de chaque fournisseur, mot de passe du compte mail).", recus.join(", ")));
        }
        Ok(m)
    }

    /// Écoute sur ces adresses ; `gerer` reçoit chaque canal d'un appareil lié.
    pub fn ecouter(&self, adresses: &[SocketAddr], gerer: Arc<dyn Fn(Canal) + Send + Sync>) -> Result<Vec<SocketAddr>, String> {
        self.coeur.ecouter(adresses, Arc::new(move |c| gerer(Canal(c)))).map_err(|e| traduire(&e))
    }

    /// Se connecte à un appareil lié (sa clé doit être celle notée à l'appairage).
    pub fn connecter(&self, a: &Appareil) -> Result<Canal, String> {
        self.coeur.connecter(a).map(Canal).map_err(|e| traduire(&e))
    }

    /// Rejoint un appareil qui a ouvert une invitation. `adresse` : IP[:port] ou texte du QR.
    /// Tourne dans un fil : suivre `etat()`, répondre par `decider()`.
    pub fn rejoindre(&self, adresse: &str, code: &str) {
        self.coeur.rejoindre(adresse, code);
    }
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

/// Le trousseau du bureau (Secret Service) comme rangement de l'identité : « clé privée:coffre »
/// (base64) sous `attrs_identite`. Jamais dans un fichier de L Katta.
struct Trousseau;

impl Coffre for Trousseau {
    fn lire(&self) -> Option<(Zeroizing<Vec<u8>>, Option<Zeroizing<[u8; 32]>>)> {
        let a = attrs_identite();
        let p = Zeroizing::new(crate::cles::lookup(&a.iter().map(String::as_str).collect::<Vec<_>>())?);
        let (p, c) = p.trim().split_once(':').unwrap_or((p.trim(), ""));
        let prive = Zeroizing::new(B64.decode(p).ok()?);
        Some((prive, B64.decode(c).ok().and_then(|c| <[u8; 32]>::try_from(c).ok()).map(Zeroizing::new)))
    }

    fn ecrire(&self, prive: &[u8], coffre: &[u8; 32]) -> Result<(), String> {
        let a = attrs_identite();
        let a: Vec<&str> = a.iter().map(String::as_str).collect();
        let valeur = Zeroizing::new(format!("{}:{}", B64.encode(prive), B64.encode(coffre)));
        crate::cles::store(t!("L Katta : identité de cet appareil (liaison)"), &a, &valeur).map_err(|e| t!("la liaison a besoin du trousseau du bureau : {}", e))
    }

    fn effacer(&self) {
        let a = attrs_identite();
        crate::cles::clear(&a.iter().map(String::as_str).collect::<Vec<_>>());
    }
}

/// Identité de cet appareil : lue au trousseau, créée à la première liaison (`lkatta_liaison::identite`).
fn identite() -> Result<Identite, String> {
    let i = lkatta_liaison::identite(&Trousseau)?;
    // `identite.pub` n'est qu'une copie pour l'œil : la clé publique vient toujours de la
    // clé privée du trousseau, et le fichier est refait s'il manque ou s'il a été changé.
    let pubf = dossier().join("identite.pub");
    if std::fs::read_to_string(&pubf).ok().and_then(|s| B64.decode(s.trim()).ok()).as_ref() != Some(&i.public) {
        let _ = paths::write_private(&pubf, B64.encode(&i.public).as_bytes());
    }
    Ok(i)
}

/// Efface l'identité (avant de tout délier, ou à la désinstallation).
pub fn oublier_identite() {
    Trousseau.effacer();
    let _ = std::fs::remove_file(dossier().join("identite.pub"));
}

static LIAISON: OnceLock<Arc<Liaison>> = OnceLock::new();

/// La liaison de cet appareil (identité chargée au premier appel).
pub fn locale() -> Result<Arc<Liaison>, String> {
    if let Some(l) = LIAISON.get() {
        return Ok(l.clone());
    }
    let l = Liaison::new(dossier(), identite()?, nom_machine());
    Ok(LIAISON.get_or_init(|| l).clone())
}

/// La liaison, si elle est déjà chargée (le dessin ne touche jamais au trousseau).
pub fn deja() -> Option<Arc<Liaison>> {
    LIAISON.get().cloned()
}

/// Aperçu (`lkatta apercu-appareils`) : une identité jetable, jamais au trousseau.
pub fn pour_apercu() -> Arc<Liaison> {
    LIAISON.get_or_init(|| Liaison::new(dossier(), Identite::nouvelle(), nom_machine())).clone()
}

impl Liaison {
    /// Aperçu : force un état (code de vérification, invitation…).
    pub fn etat_apercu(&self, e: Etat) {
        self.coeur.forcer_etat(e.into());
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
    let port = std::env::var("LKATTA_LIAISON_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(lkatta_liaison::PORT);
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
            // Fichier ou texte copié envoyés à la demande : src/envoi.rs.
            Some("fichier?") | Some("texte") => {
                if crate::envoi::accueillir(l, &m, &mut c).is_err() {
                    break;
                }
                continue;
            }
            // Une tablette vient chercher ce qui l'attend : fichiers et textes (src/envoi.rs).
            Some("colis") => {
                if crate::envoi::servir_colis(l, &mut c).is_err() {
                    break;
                }
                continue;
            }
            Some("prendre") => {
                if crate::envoi::servir_prendre(l, &m, &mut c).is_err() {
                    break;
                }
                continue;
            }
            Some("laisser") => crate::envoi::servir_laisser(l, &m, &c),
            // Une tablette garde ce canal ouvert : on lui fait signe dès que quelque chose l'attend.
            Some("veille") => {
                l.servir_veille(&mut c, &crate::envoi::ids_colis);
                break;
            }
            // Une tablette vient chercher ses notifications (elle n'écoute pas).
            Some("releve") => {
                if l.servir_releve(&mut c).is_err() {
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
            // Administration à distance (src/distance.rs) : voir l'état, agir avec les contrôles d'ici.
            Some("admin") => {
                let de = l.connu(&c.distante).map(|a| a.nom).unwrap_or_else(|| t!("appareil").into());
                let niveau = crate::distance::Niveau::lire(&crate::config::Config::load().liaison.administration);
                crate::distance::servir(l, &de, &m, niveau, &crate::distance::refus_des_regles, &crate::admin::executer)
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
                Avis::Admin(de, quoi) => println!("{}\n  {quoi}", t!("« {} » agit sur cet ordinateur", de)),
                Avis::Offre(..) => {}
            });
            crate::envoi::ecouter_cli();
            let a = demarrer()?;
            let l = locale()?;
            // `ecouter texte…` : notification d'essai gardée pour les tablettes et téléphones liés,
            // qu'ils relèveront (ils n'écoutent pas).
            let essai = args.get(1..).map(|a| a.join(" ")).filter(|t| !t.trim().is_empty());
            if let Some(t) = essai {
                let n = nouvelle_notif("rappel", t!("Essai"), &t, vec![]);
                for a in l.appareils().into_iter().filter(|a| !a.genre.ordinateur()) {
                    deposer(&a.cle, n.clone());
                    println!("{}", t!("« {} » la relèvera (il vient chercher ses notifications).", a.nom));
                }
            }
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
                crate::envoi::demander_cli();
                std::thread::sleep(Duration::from_millis(200));
            }
        }
        "tester" => {
            println!("{}", tester(args.get(1).map(String::as_str).unwrap_or(""))?);
            Ok(())
        }
        // Administration à distance (src/distance.rs), sans la bulle.
        "tableau" => {
            println!("{}", crate::distance::tableau());
            Ok(())
        }
        "admin" => {
            let nom = args.get(1).ok_or_else(|| t!("usage : lkatta liaison admin <appareil> [etat|services|journal|processus]").to_string())?;
            let quoi = args.get(2).map(String::as_str).unwrap_or("etat");
            println!("{}", crate::admin::texte(&crate::distance::voir_sur(nom, &json!({"quoi": quoi}))?));
            Ok(())
        }
        "agir" => {
            let (Some(nom), Some(action)) = (args.get(1), args.get(2)) else {
                return Err(t!("usage : lkatta liaison agir <appareil> '{\"action\": …}' (voir docs/ADMIN.md)").to_string());
            };
            let action: Value = serde_json::from_str(action).map_err(err)?;
            print!("{} [o/N] ", crate::distance::question(nom, &action)?);
            let _ = std::io::stdout().flush();
            let mut r = String::new();
            let _ = std::io::stdin().read_line(&mut r);
            if !matches!(r.trim(), "o" | "O" | "oui" | "y" | "yes") {
                return Err(t!("annulé").to_string());
            }
            println!("{}", crate::distance::agir_sur(nom, &action)?);
            Ok(())
        }
        "reveiller" => {
            println!("{}", crate::distance::reveiller(args.get(1).map(String::as_str).unwrap_or(""))?);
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
            let n = nouvelle_notif("rappel", t!("Essai"), &texte, vec![]);
            for a in &v {
                match l.livrer(a, std::slice::from_ref(&n)) {
                    Ok(()) => println!("{}", t!("« {} » : livrée.", a.nom)),
                    Err(_) if !a.genre.ordinateur() => println!("{}", t!("« {} » n'écoute pas : il relève ses notifications auprès du maki (essai : lkatta liaison ecouter texte).", a.nom)),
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
        // lkatta liaison envoyer <appareil> <fichier>… : accord demandé là-bas pour chaque fichier.
        "envoyer" => crate::envoi::cli(&args[1..]),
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
        _ => Err(t!("usage : lkatta liaison [appareils | lier | rejoindre <adresse> <code> | ecouter [texte] | tester <nom> | notifier [texte] | copier <nom> [quoi] | demander <nom> <question> | terminal <nom> | retirer <nom> | oublier]").into()),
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

/// Notification du maki, prête à partir : secrets masqués, longueurs bornées.
pub fn nouvelle_notif(genre: &str, titre: &str, texte: &str, sources: Vec<String>) -> Notif {
    Notif::nouvelle(genre, couper(titre, TITRE_MAX), couper(texte, TEXTE_MAX), sources)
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

/// Notifications gardées pour les appareils qui ne sont pas des ordinateurs (tablette,
/// téléphone : aucun port ouvert) jusqu'à ce qu'ils viennent les relever (`releve`).
static BOITE: Mutex<Vec<(String, Notif, Instant)>> = Mutex::new(vec![]);
/// Combien de temps une notification attend d'être relevée, et combien au plus par appareil.
const GARDE_BOITE: Duration = Duration::from_secs(12 * 3600);
const BOITE_MAX: usize = 100;

fn boite() -> std::sync::MutexGuard<'static, Vec<(String, Notif, Instant)>> {
    BOITE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Garde une notification pour l'appareil de clé `cle` (les plus vieilles partent d'abord).
fn deposer(cle: &str, n: Notif) {
    let mut b = boite();
    b.retain(|(_, _, t)| t.elapsed() < GARDE_BOITE);
    b.push((cle.to_string(), n, Instant::now()));
    sonner(cle);
    let en_trop = b.iter().filter(|(c, _, _)| c == cle).count().saturating_sub(BOITE_MAX);
    for _ in 0..en_trop {
        if let Some(i) = b.iter().position(|(c, _, _)| c == cle) {
            b.remove(i);
        }
    }
}

/// Ce qui attend l'appareil de clé `cle` (rien n'est retiré avant son accusé de réception).
fn a_relever(cle: &str) -> Vec<Notif> {
    boite().iter().filter(|(c, _, t)| c == cle && t.elapsed() < GARDE_BOITE).map(|(_, n, _)| n.clone()).collect()
}

/// L'appareil a reçu ces notifications : elles quittent la boîte.
fn releve(cle: &str, ids: &[String]) {
    boite().retain(|(c, n, _)| c != cle || !ids.contains(&n.id));
}

impl Liaison {
    /// `releve` d'un appareil lié : sa boîte, puis son accusé de réception (`recu`).
    fn servir_releve(&self, c: &mut Canal) -> Result<(), String> {
        let Some(a) = self.connu(&c.distante) else { return Err("inconnu".into()) };
        let liste = a_relever(&a.cle);
        c.envoyer(&json!({"type": "notifs", "liste": liste}))?;
        let r = c.recevoir()?;
        if r["type"] == "recu" {
            let ids: Vec<String> = r["ids"].as_array().into_iter().flatten().filter_map(|i| i.as_str().map(str::to_string)).collect();
            if !ids.is_empty() {
                self.noter(&format!("{} notification(s) relevée(s) par {}", ids.len(), a.nom));
            }
            releve(&a.cle, &ids);
        }
        Ok(())
    }
}

/// Canaux gardés ouverts par les tablettes (`veille`, bloc A3) : une sonnette par appareil.
static VEILLEURS: Mutex<Vec<(String, u64, Sender<()>)>> = Mutex::new(vec![]);
/// Silence le plus long sur un canal de veille : un battement montre à la tablette que
/// l'ordinateur est toujours là (elle se reconnecte si rien n'arrive pendant `veille::MUET`).
const BATTEMENT: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 120 });
/// Les colis peuvent venir d'un autre processus (`lkatta liaison envoyer`) : relus ce souvent.
const RELIRE_COLIS: Duration = Duration::from_millis(if cfg!(test) { 200 } else { 10_000 });

/// Quelque chose attend l'appareil de clé `cle` : sa tablette en veille est prévenue tout de suite.
pub(crate) fn sonner(cle: &str) {
    VEILLEURS.lock().unwrap_or_else(|e| e.into_inner()).retain(|(c, _, tx)| c != cle || tx.send(()).is_ok());
}

impl Liaison {
    /// `veille` d'une tablette : le canal reste ouvert ; `signal` dès qu'une notification ou un
    /// colis nouveau l'attend (elle vient alors le chercher par `releve` et `colis`, avec leurs
    /// accusés de réception), `battement` après `BATTEMENT` de silence. Rien d'autre ne passe
    /// par ce canal. Une nouvelle veille du même appareil remplace l'ancienne.
    fn servir_veille(&self, c: &mut Canal, colis: &dyn Fn(&Liaison, &str) -> Vec<String>) {
        use std::collections::HashSet;
        use std::sync::mpsc::RecvTimeoutError;
        let Some(a) = self.connu(&c.distante) else { return };
        static NUMERO: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let moi = NUMERO.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let (tx, rx) = channel();
        {
            let mut v = VEILLEURS.lock().unwrap_or_else(|e| e.into_inner());
            v.retain(|(k, _, _)| k != &a.cle);
            v.push((a.cle.clone(), moi, tx));
        }
        self.noter(&format!("{} garde un canal ouvert (veille)", a.nom));
        let mut vus: HashSet<String> = HashSet::new();
        let mut dernier = Instant::now();
        loop {
            // Appareil retiré pendant la veille : on se tait.
            if self.connu(&c.distante).is_none() {
                break;
            }
            let mut neufs = false;
            let ids = a_relever(&a.cle).into_iter().map(|n| n.id).chain(colis(self, &a.cle));
            for id in ids {
                neufs |= vus.insert(id);
            }
            let message = if neufs {
                Some(json!({"type": "signal"}))
            } else if dernier.elapsed() >= BATTEMENT {
                Some(json!({"type": "battement"}))
            } else {
                None
            };
            if let Some(m) = message {
                if c.envoyer(&m).is_err() {
                    break;
                }
                dernier = Instant::now();
            }
            match rx.recv_timeout(RELIRE_COLIS.min(BATTEMENT)) {
                Ok(()) | Err(RecvTimeoutError::Timeout) => {}
                // Remplacée par une veille plus récente du même appareil.
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        // Retire sa sonnette (celle d'une veille plus récente reste).
        VEILLEURS.lock().unwrap_or_else(|e| e.into_inner()).retain(|(_, n, _)| *n != moi);
        self.noter(&format!("{} : canal de veille fermé", a.nom));
    }
}

static FACTEUR: OnceLock<Mutex<Sender<Notif>>> = OnceLock::new();

/// Envoie une notification du maki aux appareils liés (si l'envoi est permis). Ne bloque pas.
pub fn diffuser(genre: &str, titre: &str, texte: &str, sources: Vec<String>) {
    if !a_des_appareils() || !crate::config::Config::load().liaison.envoyer {
        return;
    }
    let n = nouvelle_notif(genre, titre, texte, sources);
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
        // Une tablette ou un téléphone n'écoute pas (aucun port ouvert, docs/ANDROID.md) : il
        // n'est jamais appelé, il viendra chercher ce qui le concerne.
        let (appareils, releveurs): (Vec<Appareil>, Vec<Appareil>) = l.appareils().into_iter().partition(|a| a.genre.ordinateur());
        for n in &nouvelles {
            for a in &releveurs {
                deposer(&a.cle, n.clone());
            }
        }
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
    /// Un appareil lié fait une action d'administration ici : appareil, action.
    Admin(String, String),
}

type Avertir = Box<dyn Fn(Avis) + Send + Sync>;
static AVIS: OnceLock<Avertir> = OnceLock::new();

pub fn sur_avis(f: impl Fn(Avis) + Send + Sync + 'static) {
    let _ = AVIS.set(Box::new(f));
}

/// Montre un avis à qui est devant cet écran (bulle du maki, ou ligne de `lkatta liaison ecouter`).
pub fn avertir(a: Avis) {
    if let Some(f) = AVIS.get() {
        f(a);
    }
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
        // Genre noté à l'appairage : rien n'est même proposé à une tablette ou à un téléphone
        // (et sa réponse devra encore dire `ordinateur`, plus bas).
        if !a.genre.ordinateur() {
            return Err(t!("« {} » n'est pas un ordinateur : les clés ne vont jamais vers une tablette ou un téléphone.", a.nom));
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
/// Une seule question venue d'ailleurs à la fois sur cet appareil.
static DEMANDE_EN_COURS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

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

/// Projet demandé par l'autre appareil pour le côté Code : vérifié ici par `dossier_valide`.
fn dossier_demande(m: &Value, cote: crate::fils::Cote) -> Result<Option<String>, String> {
    match m["dossier"].as_str().filter(|_| cote == crate::fils::Cote::Code) {
        Some(d) if d.chars().count() <= 300 && !d.split('/').any(|x| x == "..") => crate::fils::dossier_valide(d).map(Some),
        Some(_) => Err(t!("Donne le chemin d'un dossier (ex. ~/GitHub/mon-projet).").into()),
        None => Ok(None),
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
    // Côté Code : le projet demandé par l'autre appareil, vérifié ici (il doit exister, jamais
    // un dossier système) ; refusé, rien ne commence.
    let dossier = dossier_demande(m, cote)?;
    let cfg = crate::config::Config::load();
    let terminal = cfg.liaison.terminal && crate::console::disponible();
    crate::brain::Brain::new(cfg).with_mode(mode).with_cote(cote, dossier).with_distant(de, terminal).reply(hist, host)
}

type Repondeur = dyn Fn(&str, &Value, &mut Vec<Value>, &mut dyn crate::brain::Host) -> Result<String, String>;

impl Liaison {
    /// Pose une question au maki de l'appareil `a` : ses étapes et ses demandes d'accord
    /// arrivent ici (`host`), sa réponse finie est rendue. Son terminal s'affiche ici dès
    /// qu'une commande y tourne.
    pub fn demander(&self, a: &Appareil, demande: &Value, host: &mut dyn crate::brain::Host) -> Result<String, String> {
        let mut c = self.connecter(a)?;
        self.noter(&format!("question au maki de {}", a.nom));
        let nom = a.nom.clone();
        lkatta_coeur::distant::demander(&mut c.0, &a.nom, demande, host, &move || {
            let nom = nom.clone();
            std::thread::spawn(move || {
                let _ = suivre_terminal(&nom, true);
            });
        })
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
    Liaison::new(dossier.to_path_buf(), Identite::nouvelle(), nom.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lkatta_liaison::Erreur;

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

    /// Le projet demandé par une tablette est vérifié ici : il doit exister, jamais un dossier
    /// système ni un retour en arrière ; ignoré hors du côté Code.
    #[test]
    fn projet_demande_verifie() {
        use crate::fils::Cote;
        let d = std::env::temp_dir().join(format!("lkatta-projet-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let bon = d.display().to_string();
        assert!(dossier_demande(&json!({"dossier": bon}), Cote::Code).unwrap().is_some());
        assert_eq!(dossier_demande(&json!({"dossier": bon}), Cote::Discussion), Ok(None));
        assert_eq!(dossier_demande(&json!({}), Cote::Code), Ok(None));
        for mauvais in ["/", "/etc", "/dossier/qui/n/existe/pas", &format!("{bon}/../..")] {
            assert!(dossier_demande(&json!({"dossier": mauvais}), Cote::Code).is_err(), "{mauvais}");
        }
        let _ = std::fs::remove_dir(&d);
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
        let n = nouvelle_notif("rappel", "Rappel", "Appeler le garage", vec![]);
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
        let m = bulle("portable", &vieille, chrono::Local::now().timestamp());
        assert!(m.title.starts_with("portable · ") && m.text.contains("25") && m.link.is_none());
        assert_eq!(m.kind, crate::conseils::Kind::Reminder);
        // Secrets masqués avant le départ.
        let s = nouvelle_notif("mail", "Nouveau mail", concat!("mot de passe : ", "Xq7-essai-Lk42"), vec![]);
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
        let m = nouvelle_notif("mail", "Nouveau mail", "Sujet", vec![src.clone()]);
        assert!(!a_montrer(&cfg, &m, std::slice::from_ref(&src)));
        assert!(a_montrer(&cfg, &m, &[source("mail:autre@exemple.org")]));
        assert_eq!(src, source("mail:MOI@exemple.org "));
        assert!(!a_montrer(&cfg, &nouvelle_notif("inconnu", "x", "y", vec![]), &[]));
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
        tx.send(nouvelle_notif("rappel", "Rappel", &texte, vec![])).unwrap();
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

    /// Veille (bloc A3) : la tablette garde un canal ouvert ; un signal arrive dès qu'une
    /// notification l'attend, un battement quand rien ne se passe, et une nouvelle veille du
    /// même appareil ferme l'ancienne.
    #[test]
    fn veille_previent_la_tablette() {
        let (a, b, d) = deux_avec("veille", true);
        lier_paire(&a, &b);
        let cle_b = a.appareils()[0].cle.clone();
        let vers_a = b.appareils()[0].clone();
        let mut c = b.connecter(&vers_a).unwrap();
        c.delai(Some(Duration::from_secs(5)));
        c.envoyer(&json!({"type": "veille"})).unwrap();
        // Rien n'attend encore : d'abord un battement.
        assert_eq!(c.recevoir().unwrap()["type"], "battement");
        let debut = Instant::now();
        deposer(&cle_b, nouvelle_notif("rappel", "Rappel", "réunion", vec![]));
        let mut m = c.recevoir().unwrap();
        while m["type"] == "battement" {
            m = c.recevoir().unwrap();
        }
        assert_eq!(m["type"], "signal");
        assert!(debut.elapsed() < Duration::from_millis(900), "prévenue tout de suite");
        // Déjà signalée : pas de second signal pour la même notification.
        assert_eq!(c.recevoir().unwrap()["type"], "battement");
        // Une seconde veille remplace la première, qui se ferme.
        let mut c2 = b.connecter(&vers_a).unwrap();
        c2.delai(Some(Duration::from_secs(5)));
        c2.envoyer(&json!({"type": "veille"})).unwrap();
        // La notification non relevée est signalée à la nouvelle veille.
        assert_eq!(c2.recevoir().unwrap()["type"], "signal");
        let mut ferme = false;
        for _ in 0..5 {
            if c.recevoir().is_err() {
                ferme = true;
                break;
            }
        }
        assert!(ferme, "l'ancienne veille est fermée");
        assert_eq!(VEILLEURS.lock().unwrap().iter().filter(|(k, _, _)| k == &cle_b).count(), 1);
        drop(c2);
        let _ = lkatta_coeur::distant::relever(&mut b.connecter(&vers_a).unwrap().0, "pc-a");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Une tablette n'écoute pas : ce qui lui est destiné attend dans la boîte de l'ordinateur,
    /// qu'elle relève ; une notification n'en sort qu'après son accusé de réception.
    #[test]
    fn notifications_relevees_par_une_tablette() {
        let (a, b, d) = deux_avec("releve", true);
        lier_paire(&a, &b);
        let cle_b = a.appareils()[0].cle.clone();
        let n1 = nouvelle_notif("rappel", "Rappel", "réunion à 10 h", vec![]);
        let n2 = nouvelle_notif("systeme", "Système", "mise à jour finie", vec![]);
        deposer(&cle_b, n1.clone());
        deposer(&cle_b, n2.clone());
        deposer("une-autre-cle", nouvelle_notif("mail", "Mail", "pas pour B", vec![]));
        let vers_a = b.appareils()[0].clone();
        let mut c = b.connecter(&vers_a).unwrap();
        let liste = lkatta_coeur::distant::relever(&mut c.0, "pc-a").unwrap();
        assert_eq!(liste, vec![n1, n2]);
        drop(c);
        // Accusé reçu : la boîte de B est vide, celle d'un autre appareil n'a pas bougé.
        for _ in 0..50 {
            if a_relever(&cle_b).is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(a_relever(&cle_b).is_empty());
        assert_eq!(a_relever("une-autre-cle").len(), 1);
        let mut c = b.connecter(&vers_a).unwrap();
        assert!(lkatta_coeur::distant::relever(&mut c.0, "pc-a").unwrap().is_empty());
        releve("une-autre-cle", &[a_relever("une-autre-cle")[0].id.clone()]);
        // Bornée : les plus vieilles partent.
        for i in 0..BOITE_MAX + 5 {
            deposer("borne", nouvelle_notif("rappel", "R", &format!("n{i}"), vec![]));
        }
        let v = a_relever("borne");
        assert_eq!((v.len(), v[0].texte.as_str()), (BOITE_MAX, "n5"));
        releve("borne", &v.iter().map(|n| n.id.clone()).collect::<Vec<_>>());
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
            // Sans Konsole (machine d'intégration continue), ces deux outils ne sont pas proposés.
            if matches!(*n, "terminal_lire" | "terminal_ecrire") && !crate::terminal::konsole() {
                continue;
            }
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

    /// Un appareil lié comme tablette ou téléphone : la copie n'est même pas proposée (aucune
    /// connexion), quoi qu'il réponde ; un appareil lié avant le genre reste un ordinateur.
    #[test]
    fn copie_jamais_proposee_a_une_tablette() {
        let d = std::env::temp_dir().join(format!("lkatta-liaison-genre-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let b = essai_paire(&d, "pc-b");
        // À cette adresse, quelqu'un écoute : si B appelait, on le verrait.
        let ecoute = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        ecoute.set_nonblocking(true).unwrap();
        let groq = Element { genre: "cle".into(), id: "groq".into(), nom: "Groq".into(), compte: None };
        let lire = |_: &Element| -> Option<String> { panic!("aucune valeur ne doit être lue") };
        for genre in [Genre::Tablette, Genre::Telephone, Genre::Autre] {
            let a = Appareil { nom: "pad".into(), cle: B64.encode([7u8; 32]), adresse: ecoute.local_addr().unwrap().to_string(), ajoute: String::new(), vu: String::new(), recus: vec![], secret: String::new(), genre };
            let e = b.copier_avec(&a, std::slice::from_ref(&groq), &lire).unwrap_err();
            assert!(e.contains("tablette") || e.contains("tablet"), "{e}");
            assert!(ecoute.accept().is_err(), "aucune connexion vers {genre:?}");
        }
        // Lié par la 0.3.8 (pas de genre dans le fichier) : un ordinateur, la copie est tentée
        // (ici elle échoue plus loin : cet appareil d'essai n'a pas de secret de paire).
        let ancien: Appareil = serde_json::from_value(json!({"nom": "portable", "cle": B64.encode([7u8; 32]), "adresse": ecoute.local_addr().unwrap().to_string(), "ajoute": ""})).unwrap();
        assert_eq!(ancien.genre, Genre::Ordinateur);
        let e = b.copier_avec(&ancien, std::slice::from_ref(&groq), &lire).unwrap_err();
        assert!(e.contains("relie-le"), "{e}");
        assert!(ecoute.accept().is_ok());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Les textes du crate (français) et ceux traduits ici sont les mêmes : chaque erreur du
    /// protocole garde sa traduction anglaise (les littéraux de `traduire` sont dans src/lang).
    #[test]
    fn erreurs_du_protocole_traduites() {
        let n = || "portable".to_string();
        let toutes = [
            Erreur::TropAncien,
            Erreur::PoigneeRefusee,
            Erreur::Retire,
            Erreur::Inconnu(n()),
            Erreur::InvitationExpiree,
            Erreur::EcouteImpossible("127.0.0.1:1 : refusé".into()),
            Erreur::Injoignable { qui: n(), cause: "délai".into() },
            Erreur::ARelier(n()),
            Erreur::De { nom: n(), cause: Box::new(Erreur::TropAncien) },
            Erreur::Refuse { nom: n(), cause: Box::new(Erreur::PoigneeRefusee) },
            Erreur::CleDifferente(n()),
            Erreur::CleQr,
            Erreur::Engagement,
            Erreur::AnnuleIci,
            Erreur::RefuseSur(n()),
            Erreur::AdresseInconnue("nulle-part".into()),
            Erreur::Autre("trame altérée".into()),
        ];
        for e in toutes {
            assert_eq!(traduire(&e), e.to_string());
        }
        assert_eq!(Etat::from(lkatta_liaison::Etat::Echec(Erreur::AnnuleIci)), Etat::Echec("appairage annulé ici".into()));
        assert_eq!(lkatta_liaison::Etat::from(Etat::Echec("x".into())), lkatta_liaison::Etat::Echec(Erreur::Autre("x".into())));
    }

    #[test]
    fn voisins_tailscale() {
        let st = "100.64.0.11    pc-a  antsa@  linux  -\n100.64.0.12   portable  antsa@  linux  offline, last seen 8d ago\n100.64.0.13     pad   antsa@  android  -\n";
        assert_eq!(voisins_de(st), vec![("pad".to_string(), "100.64.0.13".to_string())]);
    }
}

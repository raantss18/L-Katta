//! Couper les popups de notification du bureau quand L Katta s'en occupe (`tri.rs`), puis les
//! rendre. Chaque service de notification a sa façon de se taire ; on ne touche qu'à son réglage
//! « ne pas déranger », jamais à son historique : les notifications restent dans le centre de
//! notifications du bureau.
//!
//! - Plasma : inhibition tenue par notre connexion au bus (elle tombe d'elle-même si L Katta
//!   s'arrête ou plante).
//! - GNOME, Cinnamon, MATE (gsettings), Xfce (xfconf), dunst, swaync, mako, fnott : le réglage
//!   d'avant est noté dans `silence.json` et remis à l'arrêt, ou au lancement suivant après un
//!   plantage.
//! - Autre service : rien n'est coupé, les notifications sont seulement lues.

use std::process::Stdio;
use std::sync::mpsc::Sender;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::paths;

const SERVICE: &str = "org.freedesktop.Notifications";
const CHEMIN: &str = "/org/freedesktop/Notifications";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moteur {
    Plasma,
    /// Schéma, clé, valeur qui coupe les popups.
    Gsettings(&'static str, &'static str, &'static str),
    Xfce,
    Dunst,
    Swaync,
    Mako,
    Fnott,
}

const GNOME: Moteur = Moteur::Gsettings("org.gnome.desktop.notifications", "show-banners", "false");
const CINNAMON: Moteur = Moteur::Gsettings("org.cinnamon.desktop.notifications", "display-notifications", "false");
const MATE: Moteur = Moteur::Gsettings("org.mate.NotificationDaemon", "do-not-disturb", "true");

impl Moteur {
    pub fn nom(&self) -> &'static str {
        match self {
            Moteur::Plasma => "Plasma",
            Moteur::Gsettings(s, _, _) if s.contains("gnome") => "GNOME",
            Moteur::Gsettings(s, _, _) if s.contains("cinnamon") => "Cinnamon",
            Moteur::Gsettings(..) => "MATE",
            Moteur::Xfce => "Xfce",
            Moteur::Dunst => "dunst",
            Moteur::Swaync => "swaync",
            Moteur::Mako => "mako",
            Moteur::Fnott => "fnott",
        }
    }

    fn de_nom(n: &str) -> Option<Moteur> {
        [Moteur::Plasma, GNOME, CINNAMON, MATE, Moteur::Xfce, Moteur::Dunst, Moteur::Swaync, Moteur::Mako, Moteur::Fnott].into_iter().find(|m| m.nom() == n)
    }
}

/// Le moteur qui correspond au service de notification (son nom et son éditeur, en minuscules),
/// sinon au bureau annoncé par la session.
pub fn choisir(serveur: &str, bureau: &str) -> Option<Moteur> {
    let (s, b) = (serveur.to_lowercase(), bureau.to_lowercase());
    let dans = |mots: &[&str]| mots.iter().any(|m| s.contains(m));
    if dans(&["plasma", "kde"]) {
        Some(Moteur::Plasma)
    } else if dans(&["cinnamon"]) {
        // Avant GNOME : Cinnamon se dit édité par GNOME.
        Some(CINNAMON)
    } else if dans(&["mate"]) {
        Some(MATE)
    } else if dans(&["gnome"]) {
        Some(GNOME)
    } else if dans(&["xfce"]) {
        Some(Moteur::Xfce)
    } else if dans(&["dunst"]) {
        Some(Moteur::Dunst)
    } else if dans(&["swaync", "swaynotificationcenter"]) {
        Some(Moteur::Swaync)
    } else if dans(&["mako"]) {
        Some(Moteur::Mako)
    } else if dans(&["fnott"]) {
        Some(Moteur::Fnott)
    } else if !s.is_empty() {
        // Un service connu de personne : on ne devine pas d'après le bureau.
        None
    } else if b.contains("kde") {
        Some(Moteur::Plasma)
    } else if b.contains("gnome") || b.contains("unity") {
        Some(GNOME)
    } else if b.contains("cinnamon") {
        Some(CINNAMON)
    } else if b.contains("mate") {
        Some(MATE)
    } else if b.contains("xfce") {
        Some(Moteur::Xfce)
    } else {
        None
    }
}

/// Nom et éditeur du service de notification qui tourne (« Plasma KDE », « dunst knopwob »…).
fn serveur() -> String {
    zbus::block_on(async {
        let c = zbus::Connection::session().await.ok()?;
        let r = c.call_method(Some(SERVICE), CHEMIN, Some(SERVICE), "GetServerInformation", &()).await.ok()?;
        let (nom, editeur, _, _) = r.body().deserialize::<(String, String, String, String)>().ok()?;
        Some(format!("{nom} {editeur}"))
    })
    .unwrap_or_default()
}

pub fn moteur() -> Option<Moteur> {
    choisir(&serveur(), &std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default())
}

fn sortie(cmd: &str, args: &[&str]) -> Option<String> {
    if !crate::config::which(cmd) {
        return None;
    }
    let o = crate::hote::commande(cmd).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

fn lancer(cmd: &str, args: &[&str]) -> Result<(), String> {
    sortie(cmd, args).map(|_| ()).ok_or_else(|| t!("la commande {} a échoué", cmd))
}

/// Mako ne se tait que si son fichier de réglages décrit le mode « do-not-disturb ».
fn mako_a_le_mode() -> bool {
    let f = std::env::var_os("XDG_CONFIG_HOME").map(std::path::PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| paths::home_dir().join(".config")).join("mako/config");
    std::fs::read_to_string(f).is_ok_and(|s| s.replace(' ', "").contains("[mode=do-not-disturb]"))
}

impl Moteur {
    /// Les popups sont-ils coupés en ce moment (réglage du service) ?
    fn coupe(&self) -> Option<bool> {
        match self {
            Moteur::Plasma => None,
            Moteur::Gsettings(s, c, v) => sortie("gsettings", &["get", s, c]).map(|x| x == *v),
            Moteur::Xfce => Some(sortie("xfconf-query", &["-c", "xfce4-notifyd", "-p", "/do-not-disturb"]).is_some_and(|x| x == "true")),
            Moteur::Dunst => sortie("dunstctl", &["is-paused"]).map(|x| x == "true"),
            Moteur::Swaync => sortie("swaync-client", &["-D"]).map(|x| x == "true"),
            Moteur::Mako => sortie("makoctl", &["mode"]).map(|x| x.lines().any(|l| l.trim() == "do-not-disturb")),
            Moteur::Fnott => Some(false),
        }
    }

    fn regler(&self, couper: bool) -> Result<(), String> {
        match self {
            Moteur::Plasma => Ok(()),
            Moteur::Gsettings(s, c, v) => {
                let autre = if *v == "true" { "false" } else { "true" };
                lancer("gsettings", &["set", s, c, if couper { v } else { autre }])
            }
            Moteur::Xfce => lancer("xfconf-query", &["-c", "xfce4-notifyd", "-p", "/do-not-disturb", "-n", "-t", "bool", "-s", if couper { "true" } else { "false" }]),
            Moteur::Dunst => lancer("dunstctl", &["set-paused", if couper { "true" } else { "false" }]),
            Moteur::Swaync => lancer("swaync-client", &[if couper { "-dn" } else { "-df" }]),
            Moteur::Mako if couper && !mako_a_le_mode() => Err(t!("mako n'a pas de mode « do-not-disturb » dans ses réglages").into()),
            Moteur::Mako => lancer("makoctl", &["mode", if couper { "-a" } else { "-r" }, "do-not-disturb"]),
            Moteur::Fnott => lancer("fnottctl", &[if couper { "pause" } else { "unpause" }]),
        }
    }
}

/// Ce qu'on a changé, pour le remettre : gardé sur le disque (un plantage ne laisse pas le
/// bureau muet après le lancement suivant).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct Etat {
    moteur: String,
    /// Les popups étaient déjà coupés avant nous (« ne pas déranger » de la personne).
    deja_coupe: bool,
}

fn fichier() -> std::path::PathBuf {
    paths::data_dir().join("silence.json")
}

fn lire_etat() -> Option<Etat> {
    serde_json::from_str(&std::fs::read_to_string(fichier()).ok()?).ok()
}

/// Inhibition tenue chez Plasma : fermer le canal la rend.
static PLASMA: Mutex<Option<Sender<()>>> = Mutex::new(None);
static ACTIF: Mutex<Option<Moteur>> = Mutex::new(None);

fn inhiber_plasma() -> Result<(), String> {
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let (pret_tx, pret_rx) = std::sync::mpsc::channel::<Result<(), String>>();
    std::thread::spawn(move || {
        let r = zbus::block_on(async {
            let c = zbus::Connection::session().await.map_err(|e| e.to_string())?;
            let vide: std::collections::HashMap<&str, zbus::Variant<'_>> = Default::default();
            let raison = t!("L Katta s'occupe des notifications").to_string();
            let r = c.call_method(Some(SERVICE), CHEMIN, Some(SERVICE), "Inhibit", &("lkatta", raison.as_str(), vide)).await.map_err(|e| e.to_string())?;
            let jeton = r.body().deserialize::<u32>().map_err(|e| e.to_string())?;
            Ok::<_, String>((c, jeton))
        });
        match r {
            Ok((c, jeton)) => {
                let _ = pret_tx.send(Ok(()));
                // Tenue jusqu'à ce qu'on rende la main ; la connexion fermée, Plasma la lève seul.
                let _ = rx.recv();
                let _ = zbus::block_on(c.call_method(Some(SERVICE), CHEMIN, Some(SERVICE), "UnInhibit", &(jeton,)));
            }
            Err(e) => {
                let _ = pret_tx.send(Err(e));
            }
        }
    });
    pret_rx.recv_timeout(std::time::Duration::from_secs(5)).map_err(|_| t!("le service de notification ne répond pas").to_string())??;
    if let Ok(mut p) = PLASMA.lock() {
        *p = Some(tx);
    }
    Ok(())
}

/// L Katta coupe-t-il les popups en ce moment ?
pub fn actif() -> Option<Moteur> {
    ACTIF.lock().ok().and_then(|a| *a)
}

/// Coupe les popups du bureau. Rend le moteur utilisé, ou `None` si ce service de notification
/// ne sait pas se taire (les notifications sont alors seulement lues).
pub fn couper() -> Result<Option<Moteur>, String> {
    if let Some(m) = actif() {
        return Ok(Some(m));
    }
    let Some(m) = moteur() else { return Ok(None) };
    if m == Moteur::Plasma {
        inhiber_plasma()?;
    } else {
        let deja = m.coupe().ok_or_else(|| t!("le réglage des notifications de {} est illisible", m.nom()))?;
        if !deja {
            // Noté avant de changer : si l'on plante entre les deux, le lancement suivant le remet.
            let e = Etat { moteur: m.nom().into(), deja_coupe: false };
            let _ = paths::write_private(&fichier(), serde_json::to_string(&e).unwrap_or_default().as_bytes());
            if let Err(e) = m.regler(true) {
                let _ = std::fs::remove_file(fichier());
                return Err(e);
            }
        } else if lire_etat().is_none() {
            let e = Etat { moteur: m.nom().into(), deja_coupe: true };
            let _ = paths::write_private(&fichier(), serde_json::to_string(&e).unwrap_or_default().as_bytes());
        }
    }
    if let Ok(mut a) = ACTIF.lock() {
        *a = Some(m);
    }
    Ok(Some(m))
}

/// Rend les popups au bureau, tels qu'ils étaient. Sert aussi au lancement, après un plantage.
pub fn rendre() {
    if let Ok(mut p) = PLASMA.lock() {
        // Le fil rend l'inhibition quand le canal se ferme.
        p.take();
    }
    if let Some(e) = lire_etat() {
        if !e.deja_coupe {
            if let Some(m) = Moteur::de_nom(&e.moteur) {
                let _ = m.regler(false);
            }
        }
        let _ = std::fs::remove_file(fichier());
    }
    if let Ok(mut a) = ACTIF.lock() {
        *a = None;
    }
}

/// « Ne pas déranger » voulu par la personne elle-même, pendant que nous coupons les popups.
pub fn voulu_par_la_personne(m: Moteur) -> bool {
    match m {
        Moteur::Plasma => plasma_jusqu_a(&std::fs::read_to_string(paths::home_dir().join(".config/plasmanotifyrc")).unwrap_or_default()).is_some_and(|d| d > chrono::Local::now().naive_local()),
        _ => lire_etat().is_some_and(|e| e.deja_coupe),
    }
}

/// Fin du « Ne pas déranger » réglé dans Plasma (`[DoNotDisturb] Until=2026,12,6,23,0,0`).
fn plasma_jusqu_a(rc: &str) -> Option<chrono::NaiveDateTime> {
    let mut dans = false;
    for l in rc.lines() {
        let l = l.trim();
        if l.starts_with('[') {
            dans = l == "[DoNotDisturb]";
        } else if let Some(v) = l.strip_prefix("Until=").filter(|_| dans) {
            let n: Vec<u32> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            if n.len() >= 5 {
                return chrono::NaiveDate::from_ymd_opt(n[0] as i32, n[1], n[2])?.and_hms_opt(n[3], n[4], *n.get(5).unwrap_or(&0));
            }
            return chrono::NaiveDateTime::parse_from_str(v, "%Y-%m-%dT%H:%M:%S").ok();
        }
    }
    None
}

/// Une phrase sur ce qui se passe, pour les réglages et `lkatta notifs`.
pub fn etat_texte(gerer: bool) -> String {
    if !gerer {
        return t!("Le bureau affiche ses notifications comme d'habitude.").into();
    }
    match actif().or_else(moteur) {
        Some(m) => t!("Les popups de {} sont coupés tant que L Katta tourne ; les notifications restent dans le centre de notifications.", m.nom()),
        None => t!("Ce service de notification ne sait pas se taire : L Katta lit les notifications, mais le bureau les affiche encore.").into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_moteur_par_bureau() {
        assert_eq!(choisir("Plasma KDE", "KDE"), Some(Moteur::Plasma));
        assert_eq!(choisir("gnome-shell GNOME", "GNOME"), Some(GNOME));
        assert_eq!(choisir("cinnamon GNOME", "X-Cinnamon"), Some(CINNAMON));
        assert_eq!(choisir("Notification Daemon MATE", "MATE"), Some(MATE));
        assert_eq!(choisir("Xfce Notify Daemon Xfce", "XFCE"), Some(Moteur::Xfce));
        // Un service indépendant passe avant le bureau annoncé.
        assert_eq!(choisir("dunst knopwob", "KDE"), Some(Moteur::Dunst));
        assert_eq!(choisir("SwayNotificationCenter ErikReider", "sway"), Some(Moteur::Swaync));
        assert_eq!(choisir("mako emersion", "sway"), Some(Moteur::Mako));
        assert_eq!(choisir("fnott dnkl", "river"), Some(Moteur::Fnott));
        // Service inconnu : on ne coupe rien, même sur un bureau connu.
        assert_eq!(choisir("Deepin Notifications", "KDE"), None);
        // Service muet : le bureau décide.
        assert_eq!(choisir("", "ubuntu:GNOME"), Some(GNOME));
        assert_eq!(choisir("", "LXQt"), None);
        for m in [Moteur::Plasma, GNOME, CINNAMON, MATE, Moteur::Xfce, Moteur::Dunst, Moteur::Swaync, Moteur::Mako, Moteur::Fnott] {
            assert_eq!(Moteur::de_nom(m.nom()), Some(m));
        }
    }

    /// Essai réel sur le bureau (coupe les popups deux secondes) :
    /// `cargo test silence_reel -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn silence_reel() {
        let inhibe = || crate::hote::commande("gdbus").args(["call", "--session", "--dest", SERVICE, "--object-path", CHEMIN, "--method", "org.freedesktop.DBus.Properties.Get", SERVICE, "Inhibited"]).output().map(|o| String::from_utf8_lossy(&o.stdout).contains("true")).unwrap_or(false);
        println!("service : « {} » → {:?}", serveur(), moteur());
        let m = couper().expect("couper").expect("un moteur");
        std::thread::sleep(std::time::Duration::from_millis(500));
        println!("coupé par {} ; inhibé (Plasma) : {} ; voulu par la personne : {}", m.nom(), inhibe(), voulu_par_la_personne(m));
        assert!(m != Moteur::Plasma || inhibe());
        assert!(m.coupe().unwrap_or(true));
        rendre();
        std::thread::sleep(std::time::Duration::from_millis(800));
        assert!(actif().is_none());
        assert!(m != Moteur::Plasma || !inhibe());
        assert!(!m.coupe().unwrap_or(false));
    }

    #[test]
    fn fin_du_ne_pas_deranger_de_plasma() {
        let rc = "[Applications][x]\nSeen=true\n\n[DoNotDisturb]\nUntil=2031,3,4,23,30,0\n";
        assert_eq!(plasma_jusqu_a(rc).map(|d| d.to_string()), Some("2031-03-04 23:30:00".into()));
        assert_eq!(plasma_jusqu_a("[Autre]\nUntil=2031,3,4,23,30,0\n"), None);
    }
}

//! Notifications reçues par le bureau, écoutées localement sur le bus de session (appels
//! `org.freedesktop.Notifications.Notify` de tous les bureaux, et `org.gtk.Notifications` des
//! applications GNOME) et gardées 24 h dans un fichier privé, pour les résumer (`/notifs`,
//! outil `notifications_recentes`, tri de `tri.rs`). L'écoute passe par zbus ; à défaut, par
//! `dbus-monitor`.

use std::io::{BufRead, BufReader};
use std::process::Stdio;

use serde::{Deserialize, Serialize};

use crate::paths;

const MAX: usize = 60;
const DUREE_H: i64 = 24;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Notif {
    pub app: String,
    pub titre: String,
    pub texte: String,
    /// Horodatage RFC 3339.
    pub quand: String,
    /// Urgence annoncée par l'application : 0 basse, 1 normale, 2 critique.
    #[serde(default = "normale")]
    pub urgence: u8,
    /// Identifiant de l'application (fichier .desktop), quand elle le donne.
    #[serde(default)]
    pub id: String,
}

fn normale() -> u8 {
    1
}

impl Notif {
    pub fn new(app: &str, titre: &str, texte: &str) -> Self {
        Self { app: app.trim().into(), titre: titre.trim().into(), texte: nettoyer(texte), quand: chrono::Local::now().to_rfc3339(), urgence: 1, id: String::new() }
    }

    /// Les nôtres et les vides n'ont pas à être gardées.
    fn a_garder(&self) -> bool {
        let a = self.app.to_lowercase();
        !(a == "l katta" || a == "lkatta" || self.id.eq_ignore_ascii_case("lkatta") || (self.titre.is_empty() && self.texte.is_empty()))
    }
}

fn fichier() -> std::path::PathBuf {
    paths::data_dir().join("notifications.json")
}

/// Notifications des dernières 24 h, la plus récente d'abord.
pub fn load() -> Vec<Notif> {
    let l: Vec<Notif> = std::fs::read_to_string(fichier()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let limite = chrono::Local::now() - chrono::Duration::hours(DUREE_H);
    l.into_iter().filter(|n| chrono::DateTime::parse_from_rfc3339(&n.quand).is_ok_and(|d| d > limite)).collect()
}

fn ajouter(n: Notif) {
    let mut l = load();
    // Une même notification répétée (mise à jour d'un téléchargement…) remplace l'ancienne.
    l.retain(|x| !(x.app == n.app && x.titre == n.titre));
    l.insert(0, n);
    l.truncate(MAX);
    if let Ok(s) = serde_json::to_string(&l) {
        let _ = paths::write_private(&fichier(), s.as_bytes());
    }
}

/// Ce que le maki a dit d'une notification ou d'un lot (alerte, point régulier) : gardé 24 h
/// pour en reparler (clic droit, `/notifs`, outil `notifications_recentes`). Texte déjà masqué.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub quand: String,
    pub titre: String,
    pub texte: String,
}

const MAX_POINTS: usize = 40;

fn fichier_points() -> std::path::PathBuf {
    paths::data_dir().join("notifications-dites.json")
}

fn points_de(f: &std::path::Path) -> Vec<Point> {
    let l: Vec<Point> = std::fs::read_to_string(f).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let limite = chrono::Local::now() - chrono::Duration::hours(DUREE_H);
    l.into_iter().filter(|p| chrono::DateTime::parse_from_rfc3339(&p.quand).is_ok_and(|d| d > limite)).collect()
}

fn noter_point_dans(f: &std::path::Path, titre: &str, texte: &str) {
    let mut l = points_de(f);
    l.insert(0, Point { quand: chrono::Local::now().to_rfc3339(), titre: titre.trim().into(), texte: texte.trim().into() });
    l.truncate(MAX_POINTS);
    if let Ok(s) = serde_json::to_string(&l) {
        let _ = paths::write_private(f, s.as_bytes());
    }
}

/// Ce que le maki a dit ces dernières 24 h, le plus récent d'abord.
pub fn points() -> Vec<Point> {
    points_de(&fichier_points())
}

/// Garde ce que le maki vient de dire (bulle urgente ou point régulier).
pub fn noter_point(titre: &str, texte: &str) {
    noter_point_dans(&fichier_points(), titre, texte);
}

/// Les `n` derniers points, lisibles : « • 14:20 titre — texte ».
pub fn texte_points(l: &[Point], n: usize) -> String {
    l.iter()
        .take(n)
        .map(|p| {
            let h = chrono::DateTime::parse_from_rfc3339(&p.quand).map(|d| d.format("%H:%M").to_string()).unwrap_or_default();
            let corps = p.texte.replace('\n', " ");
            if p.titre.is_empty() { format!("• {h} {corps}") } else if corps.is_empty() { format!("• {h} {}", p.titre) } else { format!("• {h} {} — {corps}", p.titre) }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Notifications et points à donner au modèle pour en discuter (`/notifs`, outil).
pub fn pour_discuter(n: usize) -> String {
    let (l, p) = (load(), points());
    assembler(&texte(&l, n), &texte_points(&p, 12))
}

fn assembler(liste: &str, dits: &str) -> String {
    if dits.is_empty() {
        return liste.to_string();
    }
    format!("{}\n{dits}\n\n{}\n{liste}", t!("Ce que je t'ai déjà signalé (alertes et points réguliers) :"), t!("Les notifications reçues :"))
}

/// Écoute les notifications (bloquant : à lancer dans un fil du démon). `nouvelle` est
/// appelée pour chacune (échéances repérées, tri).
pub fn ecouter(mut nouvelle: impl FnMut(&Notif)) {
    // Une même notification vue deux fois de suite (portail puis service) ne compte qu'une fois.
    let mut derniere: Option<(String, String, std::time::Instant)> = None;
    let mut recue = move |n: Notif| {
        if !n.a_garder() {
            return;
        }
        if derniere.as_ref().is_some_and(|(t, x, q)| *t == n.titre && *x == n.texte && q.elapsed() < std::time::Duration::from_secs(2)) {
            return;
        }
        derniere = Some((n.titre.clone(), n.texte.clone(), std::time::Instant::now()));
        nouvelle(&n);
        ajouter(n);
    };
    if ecouter_bus(&mut recue).is_ok() {
        return;
    }
    ecouter_moniteur(&mut recue);
}

type Indices = std::collections::HashMap<String, zbus::OwnedVariant>;

fn chaine(h: &Indices, cle: &str) -> String {
    h.get(cle).and_then(|v| v.downcast_ref::<&str>().ok()).unwrap_or("").to_string()
}

/// Écoute par zbus (connexion « moniteur » du bus de session). Ne rend la main qu'en cas d'échec.
fn ecouter_bus(recue: &mut dyn FnMut(Notif)) -> Result<(), String> {
    use futures_lite::StreamExt;
    zbus::block_on(async {
        let c = zbus::Connection::session().await.map_err(|e| e.to_string())?;
        let regle = |interface: &'static str, membre: &'static str| -> Result<zbus::MatchRule<'static>, String> {
            zbus::MatchRule::builder().msg_type(zbus::message::Type::MethodCall).interface(interface).member(membre).build().map_err(|e| e.to_string())
        };
        let regles = [regle("org.freedesktop.Notifications", "Notify")?, regle("org.gtk.Notifications", "AddNotification")?];
        let p = zbus::fdo::MonitoringProxy::new(&c).await.map_err(|e| e.to_string())?;
        p.become_monitor(&regles, 0).await.map_err(|e| e.to_string())?;
        let mut flux = zbus::MessageStream::from(c);
        let mut vu = false;
        while let Some(m) = flux.next().await {
            let Ok(m) = m else { break };
            vu = true;
            let h = m.header();
            match (h.interface().map(|i| i.as_str()), h.member().map(|i| i.as_str())) {
                (Some("org.freedesktop.Notifications"), Some("Notify")) => {
                    let Ok((app, _, _, titre, texte, _, ind, _)) = m.body().deserialize::<(String, u32, String, String, String, Vec<String>, Indices, i32)>() else { continue };
                    let mut n = Notif::new(&app, &titre, &texte);
                    n.urgence = ind.get("urgency").and_then(|v| v.downcast_ref::<u8>().ok()).unwrap_or(1);
                    n.id = chaine(&ind, "desktop-entry");
                    if n.app.is_empty() {
                        n.app = n.id.clone();
                    }
                    recue(n);
                }
                (Some("org.gtk.Notifications"), Some("AddNotification")) => {
                    let Ok((id, _, ind)) = m.body().deserialize::<(String, String, Indices)>() else { continue };
                    let mut n = Notif::new(id.rsplit('.').next().unwrap_or(&id), &chaine(&ind, "title"), &chaine(&ind, "body"));
                    n.urgence = match chaine(&ind, "priority").as_str() {
                        "urgent" => 2,
                        "low" => 0,
                        _ => 1,
                    };
                    n.id = id;
                    recue(n);
                }
                _ => {}
            }
        }
        // Coupée après avoir marché : le bus s'est arrêté (fin de session), rien à reprendre.
        if vu { Ok(()) } else { Err("bus".into()) }
    })
}

/// Repli : `dbus-monitor` (urgence et identifiant non lus).
fn ecouter_moniteur(recue: &mut dyn FnMut(Notif)) {
    if !crate::config::which("dbus-monitor") {
        return;
    }
    let Ok(mut child) = paths::mourir_avec_parent(&mut crate::hote::commande("dbus-monitor"))
        .args(["--session", "type='method_call',interface='org.freedesktop.Notifications',member='Notify'"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return;
    };
    let Some(out) = child.stdout.take() else { return };
    let mut p = Analyseur::default();
    for line in BufReader::new(out).lines() {
        let Ok(line) = line else { break };
        if let Some(n) = p.ligne(&line) {
            recue(n);
        }
    }
}

/// Lit la sortie de `dbus-monitor` ligne à ligne : après « member=Notify », les chaînes de
/// premier niveau sont, dans l'ordre, l'application, l'icône, le titre et le texte.
#[derive(Default)]
pub struct Analyseur {
    dans: bool,
    chaines: Vec<String>,
    /// Chaîne sur plusieurs lignes en cours.
    ouverte: Option<String>,
}

impl Analyseur {
    pub fn ligne(&mut self, l: &str) -> Option<Notif> {
        if l.starts_with("method call") {
            self.dans = l.contains("member=Notify");
            self.chaines.clear();
            self.ouverte = None;
            return None;
        }
        if !self.dans {
            return None;
        }
        if let Some(cur) = &mut self.ouverte {
            cur.push('\n');
            if let Some(fin) = l.strip_suffix('"') {
                cur.push_str(fin);
                let s = self.ouverte.take().unwrap_or_default();
                return self.pousser(s);
            }
            cur.push_str(l);
            return None;
        }
        // Chaînes de premier niveau seulement (3 espaces) : pas celles des actions ni des indices.
        let Some(v) = l.strip_prefix("   string \"") else { return None };
        match v.strip_suffix('"') {
            Some(s) => self.pousser(s.to_string()),
            None => {
                self.ouverte = Some(v.to_string());
                None
            }
        }
    }

    fn pousser(&mut self, s: String) -> Option<Notif> {
        self.chaines.push(s);
        if self.chaines.len() < 4 {
            return None;
        }
        self.dans = false;
        let c = std::mem::take(&mut self.chaines);
        let n = Notif::new(&c[0], &c[2], &c[3]);
        n.a_garder().then_some(n)
    }
}

/// Texte de notification sans balises (certaines applis envoient du HTML simple).
fn nettoyer(s: &str) -> String {
    crate::web::strip_tags(s).trim().chars().take(600).collect()
}

/// Liste lisible (pour le cerveau ou la bulle), des plus récentes aux plus anciennes. Le bruit
/// (publicités, mises à jour d'applis du téléphone…) est écarté et seulement compté.
pub fn texte(l: &[Notif], n: usize) -> String {
    if l.is_empty() {
        return t!("Aucune notification ces dernières 24 heures.").into();
    }
    let (bruit, utiles): (Vec<&Notif>, Vec<&Notif>) = l.iter().partition(|x| crate::echeances::bruit(&x.titre, &x.texte));
    let mut s = lignes(&utiles, n);
    if !bruit.is_empty() {
        if !s.is_empty() {
            s.push('\n');
        }
        s.push_str(&t!("({} notification(s) sans intérêt écartée(s) : publicités, mises à jour d'applis, rappels du téléphone.)", bruit.len()));
    }
    s
}

fn lignes(l: &[&Notif], n: usize) -> String {
    l.iter()
        .take(n)
        .map(|x| {
            let h = chrono::DateTime::parse_from_rfc3339(&x.quand).map(|d| d.format("%H:%M").to_string()).unwrap_or_default();
            let corps = if x.texte.is_empty() { String::new() } else { format!(" — {}", x.texte.replace('\n', " ")) };
            format!("• {h} {} : {}{corps}", x.app, x.titre)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Compte par application : « Signal ×3, Thunderbird ×2 ».
pub fn compte(l: &[Notif]) -> String {
    let mut c: Vec<(String, usize)> = vec![];
    for n in l {
        match c.iter_mut().find(|(a, _)| *a == n.app) {
            Some((_, k)) => *k += 1,
            None => c.push((n.app.clone(), 1)),
        }
    }
    c.sort_by(|a, b| b.1.cmp(&a.1));
    c.iter().map(|(a, k)| if *k > 1 { format!("{a} ×{k}") } else { a.clone() }).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_gardes_puis_relus() {
        let f = std::env::temp_dir().join(format!("lkatta-points-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&f);
        assert!(points_de(&f).is_empty());
        noter_point_dans(&f, "3 notifications en 10 min", "Deux messages de Signal.\nUn téléchargement fini.");
        noter_point_dans(&f, "", "Disque presque plein");
        for i in 0..MAX_POINTS {
            noter_point_dans(&f, &format!("point {i}"), "");
        }
        let l = points_de(&f);
        assert_eq!(l.len(), MAX_POINTS);
        assert_eq!(l[0].titre, format!("point {}", MAX_POINTS - 1));
        // Un point de plus de 24 h n'est plus relu.
        let vieux = Point { quand: (chrono::Local::now() - chrono::Duration::hours(25)).to_rfc3339(), titre: "vieux".into(), texte: String::new() };
        std::fs::write(&f, serde_json::to_string(&[vieux, Point { quand: chrono::Local::now().to_rfc3339(), titre: "3 notifications".into(), texte: "a\nb".into() }]).unwrap()).unwrap();
        let l = points_de(&f);
        assert_eq!(l.len(), 1);
        let t = texte_points(&l, 5);
        assert!(t.starts_with("• ") && t.ends_with("3 notifications — a b"), "{t}");
        assert_eq!(assembler("liste", ""), "liste");
        let tout = assembler("liste", &t);
        assert!(tout.contains("3 notifications — a b") && tout.ends_with("liste"));
        let _ = std::fs::remove_file(&f);
    }

    /// Essai réel sur le bus de session : `cargo test ecoute_reelle -- --ignored`.
    #[test]
    #[ignore]
    fn ecoute_reelle() {
        std::thread::spawn(|| ecouter(|_| {}));
        std::thread::sleep(std::time::Duration::from_millis(800));
        let _ = crate::hote::commande("notify-send").args(["-a", "Essai L Katta", "-u", "low", "-t", "1500", "Titre d'essai", "Corps d'essai"]).status();
        std::thread::sleep(std::time::Duration::from_millis(1200));
        assert!(load().iter().any(|n| n.app == "Essai L Katta" && n.titre == "Titre d'essai" && n.texte == "Corps d'essai" && n.urgence == 0), "{:?}", load());
    }

    #[test]
    fn parses_dbus_monitor_output() {
        let sortie = r#"signal time=1.0 sender=org.freedesktop.DBus -> destination=:1.9 serial=2 path=/org/freedesktop/DBus; interface=org.freedesktop.DBus; member=NameAcquired
   string ":1.9"
method call time=1731171234.1 sender=:1.45 -> destination=:1.20 serial=12 path=/org/freedesktop/Notifications; interface=org.freedesktop.Notifications; member=Notify
   string "Thunderbird"
   uint32 0
   string "thunderbird"
   string "Réunion demain"
   string "Bonjour,
la réunion est <b>déplacée</b> à 10 h."
   array [
      string "default"
      string "Ouvrir"
   ]
   array [
      dict entry(
         string "urgency"
         variant             byte 1
      )
   ]
   int32 -1
method call time=2.0 sender=:1.50 -> destination=:1.20 serial=3 path=/org/freedesktop/Notifications; interface=org.freedesktop.Notifications; member=Notify
   string "L Katta"
   uint32 0
   string ""
   string "Rappel"
   string "Boire de l'eau"
"#;
        let mut a = Analyseur::default();
        let n: Vec<Notif> = sortie.lines().filter_map(|l| a.ligne(l)).collect();
        assert_eq!(n.len(), 1, "{n:?}");
        assert_eq!((n[0].app.as_str(), n[0].titre.as_str()), ("Thunderbird", "Réunion demain"));
        assert_eq!(n[0].texte, "Bonjour,\nla réunion est déplacée à 10 h.");
        let l = vec![n[0].clone(), Notif::new("Signal", "Hery", ""), Notif::new("Signal", "Mamy", "")];
        assert_eq!(compte(&l), "Signal ×2, Thunderbird");
        assert!(texte(&l, 5).contains("Thunderbird : Réunion demain — Bonjour, la réunion"));
    }
}

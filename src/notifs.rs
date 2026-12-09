//! Écoute des notifications du bureau sur le bus de session (appels
//! `org.freedesktop.Notifications.Notify` de tous les bureaux, et `org.gtk.Notifications` des
//! applications GNOME) ; à défaut, par `dbus-monitor`. Le stockage, les résumés et `Notif`
//! vivent dans le cœur partagé (lkatta-coeur::notifs), réexporté ici.

use std::io::{BufRead, BufReader};
use std::process::Stdio;

pub use lkatta_coeur::notifs::*;

use crate::paths;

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
        recevoir(n);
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

#[cfg(test)]
mod tests {
    use super::*;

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

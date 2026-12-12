//! Notifications de cette tablette triées par le maki (bloc A4, = 6d ; docs/ANDROID.md).
//!
//! `Ecoute.java` (service d'écoute des notifications, actif seulement si la personne a donné
//! « l'accès aux notifications » dans Android) remet chaque notification par `recevoir`. Le
//! tri est celui du bureau (`lkatta_coeur::tri`) : l'urgent (rendez-vous, mail, appel, alarme,
//! panne) va tout de suite dans la section Notifications de la bulle ; le reste est résumé d'un
//! bloc toutes les `[notifs] minutes` (10 par défaut), par un simple décompte. Rien ne quitte la
//! tablette : aucun modèle ne lit ces notifications, aucun ordinateur ne les reçoit ; les codes
//! de connexion sont masqués avant d'être écrits.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use lkatta_coeur::notifs::Notif;
use lkatta_coeur::tri::File;

/// Android a-t-il donné l'accès aux notifications ? (Java le dit à chaque retour à l'écran.)
static ACCES: AtomicBool = AtomicBool::new(false);

/// Ce qui attend le prochain point, et depuis quand.
static ATTENTE: Mutex<(File, Option<Instant>)> = Mutex::new((File { urgentes: vec![], autres: vec![], depuis: None }, None));

pub fn acces() -> bool {
    ACCES.load(Ordering::SeqCst)
}

pub fn regler_acces(oui: bool) {
    ACCES.store(oui, Ordering::SeqCst);
}

/// Indice tiré de la catégorie d'Android (`Notification.category`) : le tri du bureau
/// reconnaît « mail » et « agenda » dans l'identifiant ; un appel ou une alarme est critique.
fn notif(paquet: &str, app: &str, titre: &str, texte: &str, categorie: &str) -> Notif {
    let mut n = Notif::new(if app.trim().is_empty() { paquet } else { app }, titre, texte);
    let indice = match categorie {
        "email" => "mail",
        "event" | "reminder" => "agenda",
        _ => "",
    };
    n.id = format!("{paquet} {indice}").trim().to_string();
    if matches!(categorie, "call" | "alarm") {
        n.urgence = 2;
    }
    n
}

/// Une notification d'Android vient d'arriver (fil de Java ; ne bloque pas).
pub fn recevoir(paquet: &str, app: &str, titre: &str, texte: &str, categorie: &str) {
    regler_acces(true);
    if paquet == "io.github.raantss18.lkatta" {
        return;
    }
    let n = notif(paquet, app, titre, texte, categorie);
    if !n.a_garder() {
        return;
    }
    // Gardée 24 h (60 au plus), dans le dossier privé de l'app, pour en reparler ; un code de
    // connexion n'y est jamais écrit.
    let mut gardee = n.clone();
    gardee.titre = lkatta_coeur::tri::masquer(&gardee.titre);
    gardee.texte = lkatta_coeur::tri::masquer(&gardee.texte);
    lkatta_coeur::notifs::recevoir(gardee);
    let urgentes = {
        let mut g = ATTENTE.lock().unwrap_or_else(|e| e.into_inner());
        g.0.recevoir(&n);
        if !g.0.autres.is_empty() {
            g.1.get_or_insert_with(Instant::now);
        }
        g.0.depuis = None;
        std::mem::take(&mut g.0.urgentes)
    };
    for (n, t) in urgentes {
        crate::avis::deposer(true, &urgente(&n, &t));
    }
    tour();
}

/// La ligne d'une notification urgente. Une panne est dite telle quelle : les solutions du
/// bureau (vider les caches, baisser la luminosité…) ne sont pas à la portée de l'app ici.
fn urgente(n: &Notif, t: &lkatta_coeur::tri::Tri) -> String {
    if t.genre == lkatta_coeur::tri::Genre::Systeme {
        let (titre, texte) = (lkatta_coeur::tri::masquer(&n.titre), lkatta_coeur::tri::masquer(&n.texte));
        let corps = [titre.trim(), texte.trim()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" — ");
        return ligne(&t!("Un souci signalé par {}", n.app), &corps);
    }
    let m = lkatta_coeur::tri::bulle_urgente(n, t, false);
    ligne(&m.title, &m.text)
}

fn ligne(titre: &str, texte: &str) -> String {
    let texte = texte.trim();
    if texte.is_empty() { titre.trim().to_string() } else { format!("{}\n{texte}", titre.trim()) }
}

/// Le point régulier, s'il est dû : un résumé de ce qui n'était pas urgent (appelé à chaque
/// notification et par le fil du relevé, au moins toutes les deux minutes).
pub fn tour() {
    let minutes = lkatta_coeur::config::Config::load().notifs.minutes.clamp(1, 24 * 60);
    tour_apres(Duration::from_secs(u64::from(minutes) * 60), minutes);
}

fn tour_apres(attente: Duration, minutes: u32) {
    let lot = {
        let mut g = ATTENTE.lock().unwrap_or_else(|e| e.into_inner());
        if g.1.is_none_or(|t| t.elapsed() < attente) {
            return;
        }
        g.1 = None;
        std::mem::take(&mut g.0.autres)
    };
    if let Some(m) = lkatta_coeur::tri::bilan(&lot, minutes, false) {
        crate::avis::deposer(true, &ligne(&m.title, &m.text));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lignes du journal, sans l'heure ni la phrase d'un journal vide.
    fn lignes() -> Vec<String> {
        crate::avis::entrees()
            .into_iter()
            .filter_map(|e| match e {
                lkatta_coeur::fils::Entry::Info(t) | lkatta_coeur::fils::Entry::Error(t) => Some(t),
                _ => None,
            })
            .filter(|t| !t.starts_with("Rien pour"))
            .collect()
    }

    /// L'urgent va tout de suite dans la section ; le reste attend le point, qui le résume ;
    /// un code de connexion n'est jamais écrit ; les nôtres sont ignorées.
    #[test]
    fn urgent_tout_de_suite_le_reste_au_point() {
        crate::essai::hote();
        let _g = crate::essai::seul();
        crate::avis::vider();
        *ATTENTE.lock().unwrap() = (File::default(), None);
        recevoir("com.exemple.mail", "Courrier", "Rova", "Le dossier pour lundi", "email");
        recevoir("com.exemple.tel", "Téléphone", "Appel manqué", "Hery", "call");
        recevoir("android", "Système", "Batterie faible", "8 % restants", "");
        recevoir("com.exemple.chat", "Bavard", "Mamy", "Tu viens ce soir ?", "msg");
        recevoir("com.exemple.banque", "Banque", "Code de connexion", "Votre code : 482913", "msg");
        recevoir("io.github.raantss18.lkatta", "L Katta", "Le maki", "à nous", "");
        let l = lignes();
        assert_eq!(l.len(), 3, "le mail, l'appel et la panne, tout de suite : {l:?}");
        let panne = l.iter().find(|x| x.contains("Batterie faible")).unwrap();
        assert!(panne.contains("Système") && !panne.contains("luminosité"), "pas de solution du bureau : {panne}");
        assert!(l.iter().any(|x| x.contains("Rova")) && l.iter().any(|x| x.contains("Appel manqué")));
        // Le point n'est pas encore dû.
        tour_apres(Duration::from_secs(3600), 10);
        assert_eq!(lignes().len(), 3);
        tour_apres(Duration::ZERO, 10);
        let l = lignes();
        assert_eq!(l.len(), 4, "un seul point pour le reste : {l:?}");
        let point = l.iter().find(|x| x.contains("Bavard")).expect("le point cite l'appli");
        assert!(point.contains("Banque") && !point.contains("482913"), "code masqué : {point}");
        assert!(!l.iter().any(|x| x.contains("à nous")));
        // Gardées 24 h pour en reparler (sans la nôtre).
        let gardees = lkatta_coeur::notifs::load();
        assert!(gardees.iter().any(|n| n.app == "Bavard") && !gardees.iter().any(|n| n.app == "L Katta"));
        assert!(!gardees.iter().any(|n| n.texte.contains("482913")), "code masqué sur le disque aussi");
        crate::avis::vider();
    }
}

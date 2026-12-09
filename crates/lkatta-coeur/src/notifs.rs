//! Notifications reçues (bureau : bus de session, src/notifs.rs ; Android : écoute des
//! notifications du système), gardées 24 h dans un fichier privé pour les résumer (`/notifs`,
//! outil `notifications_recentes`, tri de `tri.rs`). La plateforme les remet par `recevoir`.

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
    pub fn a_garder(&self) -> bool {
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

/// Garde une notification reçue (après `a_garder` et le filtre des doublons de la plateforme).
pub fn recevoir(n: Notif) {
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

}

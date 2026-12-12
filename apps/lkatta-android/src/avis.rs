//! Section « Notifications » de l'app : ce qui arrive des ordinateurs liés (leurs notifications,
//! les fichiers et textes reçus, la suite des réceptions) est rangé ici, pas dans la discussion.
//!
//! Journal gardé sur la tablette (`avis.json` du dossier de l'app, 200 lignes au plus, texte déjà
//! coupé et sans secrets par `distant::couper`). Les fils de fond (relevé, réception) y déposent
//! par `deposer` ; la bulle le relit quand `tour` a avancé.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use lkatta_coeur::fils::Entry;
use serde::{Deserialize, Serialize};

/// Lignes gardées.
const MAX: usize = 200;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ligne {
    /// Secondes depuis 1970.
    pub quand: i64,
    pub ok: bool,
    pub texte: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Etat {
    lignes: Vec<Ligne>,
    /// Lignes arrivées depuis la dernière ouverture de la section.
    non_lues: usize,
}

static ETAT: Mutex<Option<Etat>> = Mutex::new(None);
/// Avance à chaque dépôt : la bulle se redessine (`Discussion::poll`).
static TOUR: AtomicU64 = AtomicU64::new(0);

fn fichier() -> std::path::PathBuf {
    lkatta_coeur::paths::data_dir().join("avis.json")
}

fn maintenant() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn avec<R>(f: impl FnOnce(&mut Etat) -> R) -> R {
    let mut g = ETAT.lock().unwrap_or_else(|e| e.into_inner());
    let e = g.get_or_insert_with(|| std::fs::read_to_string(fichier()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default());
    f(e)
}

/// Écrit le journal : fichier temporaire puis renommage, pour ne jamais laisser un fichier coupé.
fn sauver(e: &Etat) {
    let f = fichier();
    if let Some(d) = f.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let tmp = f.with_extension("json.tmp");
    if serde_json::to_string(e).ok().and_then(|s| std::fs::write(&tmp, s).ok()).is_some() {
        let _ = std::fs::rename(&tmp, &f);
    }
}

pub fn tour() -> u64 {
    TOUR.load(Ordering::Relaxed)
}

/// Dépose une ligne (de n'importe quel fil). `ok` faux : un échec, montré comme une erreur.
pub fn deposer(ok: bool, texte: &str) {
    let texte = texte.trim();
    if texte.is_empty() {
        return;
    }
    avec(|e| {
        e.lignes.push(Ligne { quand: maintenant(), ok, texte: texte.to_string() });
        if e.lignes.len() > MAX {
            let trop = e.lignes.len() - MAX;
            e.lignes.drain(..trop);
        }
        e.non_lues = (e.non_lues + 1).min(MAX);
        sauver(e);
    });
    TOUR.fetch_add(1, Ordering::Relaxed);
}

pub fn non_lues() -> usize {
    avec(|e| e.non_lues)
}

/// La section vient d'être ouverte (ou est regardée) : plus rien à signaler.
pub fn lues() {
    avec(|e| {
        if e.non_lues != 0 {
            e.non_lues = 0;
            sauver(e);
        }
    });
}

/// « Tout effacer ».
pub fn vider() {
    avec(|e| {
        e.lignes.clear();
        e.non_lues = 0;
        sauver(e);
    });
    TOUR.fetch_add(1, Ordering::Relaxed);
}

/// Les lignes à montrer, la plus ancienne en haut, chacune avec son heure.
pub fn entrees() -> Vec<Entry> {
    avec(|e| {
        if e.lignes.is_empty() {
            return vec![Entry::Info(t!("Rien pour l'instant. Les notifications de tes ordinateurs liés, les fichiers et les textes qu'ils t'envoient arriveront ici, et celles de cet appareil si tu me le permets (Réglages › Toi).").into())];
        }
        e.lignes
            .iter()
            .map(|l| {
                let t = format!("{} · {}", lkatta_coeur::distant::heure_de(l.quand), l.texte);
                if l.ok { Entry::Info(t) } else { Entry::Error(t) }
            })
            .collect()
    })
}

/// Essais : repart d'un journal vide, relu du disque au prochain appel.
#[cfg(test)]
pub(crate) fn oublier() {
    *ETAT.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn journal_garde_borne_et_relu() {
        crate::essai::hote();
        let _g = crate::essai::seul();
        vider();
        assert!(matches!(entrees().as_slice(), [Entry::Info(_)]), "une ligne d'accueil quand il est vide");
        assert_eq!(non_lues(), 0);
        let t = tour();
        deposer(true, "  pc · Rappel : réunion à 10 h  ");
        deposer(false, "photo.jpg : pas reçu.");
        deposer(true, "   ");
        assert_eq!(non_lues(), 2);
        assert!(tour() > t);
        let v = entrees();
        assert_eq!(v.len(), 2);
        assert!(matches!(&v[0], Entry::Info(x) if x.ends_with("· pc · Rappel : réunion à 10 h")));
        assert!(matches!(&v[1], Entry::Error(x) if x.ends_with("pas reçu.")));
        // Relu du disque tel quel (l'app a été fermée entre-temps).
        oublier();
        assert_eq!(entrees(), v);
        assert_eq!(non_lues(), 2);
        lues();
        assert_eq!(non_lues(), 0);
        // Jamais plus de MAX lignes : les plus anciennes partent.
        for n in 0..MAX + 5 {
            deposer(true, &format!("ligne {n}"));
        }
        let v = entrees();
        assert_eq!(v.len(), MAX);
        assert!(matches!(v.last(), Some(Entry::Info(x)) if x.ends_with(&format!("ligne {}", MAX + 4))));
        vider();
        assert_eq!(entrees().len(), 1);
    }
}

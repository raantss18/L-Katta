//! Ce que la partie Rust demande à la coquille Java (ouvrir une adresse, copier, montrer ou
//! cacher le clavier, fermer la bulle, choisir des fichiers, maki flottant ou non, page de la
//! permission de superposition). Java les relève après chaque image : Rust
//! n'appelle jamais Java depuis ses fils.

use std::sync::Mutex;

#[derive(Debug, Clone, PartialEq)]
pub enum Sortie {
    Ouvrir(String),
    Copier(String),
    Clavier(bool),
    /// Fermer la bulle (flottante) ou passer l'app en arrière-plan (plein écran).
    Fermer,
    /// Ouvrir le sélecteur de fichiers d'Android (trombone) ; Java rend les copies par `pieces`.
    /// Vrai : pour envoyer à un ordinateur lié (gros fichiers permis), sinon pour les joindre.
    Choisir(bool),
    /// Le réglage « maki flottant » vient de changer.
    Flottant(bool),
    /// Ouvrir la page d'Android qui autorise « afficher par-dessus les autres applis ».
    Superposition,
    /// Ouvrir la page d'Android de « l'accès aux notifications » (bloc A4).
    PageNotifs,
    /// Choisir le dossier d'un projet de cette tablette (bloc A5) : Java demande d'abord
    /// « l'accès à tous les fichiers » s'il manque, puis ouvre le sélecteur de dossier et rend
    /// le chemin par `Natif.dossier`.
    Dossier,
    /// La langue vient de changer (« fr », « en ») : Java refait ses textes (notification).
    Langue(String),
    /// Lire le texte copié (Java le rend par `Natif.presse`) : seulement à la demande.
    LirePresse,
    /// Une identité de liaison neuve attend d'être chiffrée par le Keystore (`identiteAGarder`).
    Identite,
    /// Fichier reçu d'un ordinateur lié et vérifié (dossier privé de l'app) : Java le range dans
    /// Téléchargements › L Katta, l'efface d'ici et le dit par `Natif.range`.
    Ranger { chemin: String, de: String },
    /// Ouvrir l'appareil photo pour lire le code QR de l'ordinateur ; Java rend le texte par
    /// `Natif.qrLu`.
    Scanner,
    /// APK d'une version plus récente, téléchargé et vérifié (dossier privé) : Java le remet à
    /// l'installeur d'Android, qui demande son accord à la personne.
    Installer(String),
}

static FILE: Mutex<Vec<Sortie>> = Mutex::new(vec![]);

pub fn pousser(s: Sortie) {
    FILE.lock().unwrap_or_else(|e| e.into_inner()).push(s);
}

pub fn prendre() -> Vec<Sortie> {
    std::mem::take(&mut *FILE.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Pour Java : une sortie par enregistrement, séparés par \u{1} ; type et valeur par \u{2}.
pub fn encoder(v: &[Sortie]) -> String {
    v.iter()
        .map(|s| match s {
            Sortie::Ouvrir(u) => format!("ouvrir\u{2}{u}"),
            Sortie::Copier(t) => format!("copier\u{2}{t}"),
            Sortie::Clavier(o) => format!("clavier\u{2}{}", if *o { "1" } else { "0" }),
            Sortie::Fermer => "fermer\u{2}".to_string(),
            Sortie::Choisir(envoi) => format!("choisir\u{2}{}", if *envoi { "1" } else { "0" }),
            Sortie::Flottant(o) => format!("flottant\u{2}{}", if *o { "1" } else { "0" }),
            Sortie::Superposition => "superposition\u{2}".to_string(),
            Sortie::PageNotifs => "pagenotifs\u{2}".to_string(),
            Sortie::Dossier => "dossier\u{2}".to_string(),
            Sortie::Langue(l) => format!("langue\u{2}{l}"),
            Sortie::Identite => "identite\u{2}".to_string(),
            Sortie::LirePresse => "presse\u{2}".to_string(),
            Sortie::Scanner => "scanner\u{2}".to_string(),
            Sortie::Installer(c) => format!("installer\u{2}{c}"),
            Sortie::Ranger { chemin, de } => format!("ranger\u{2}{chemin}\u{3}{}", de.replace(['\u{1}', '\u{2}', '\u{3}'], " ")),
        })
        .collect::<Vec<_>>()
        .join("\u{1}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_pour_java() {
        let v = [Sortie::Ouvrir("https://exemple.org".into()), Sortie::Clavier(true), Sortie::Fermer, Sortie::Flottant(false), Sortie::Langue("en".into())];
        assert_eq!(encoder(&v), "ouvrir\u{2}https://exemple.org\u{1}clavier\u{2}1\u{1}fermer\u{2}\u{1}flottant\u{2}0\u{1}langue\u{2}en");
        assert_eq!(encoder(&[]), "");
        assert_eq!(encoder(&[Sortie::Choisir(true), Sortie::Ranger { chemin: "/d/a.pdf".into(), de: "pc\u{2}x".into() }, Sortie::Scanner, Sortie::Installer("/d/maj/a.apk".into())]), "choisir\u{2}1\u{1}ranger\u{2}/d/a.pdf\u{3}pc x\u{1}scanner\u{2}\u{1}installer\u{2}/d/maj/a.apk");
    }
}

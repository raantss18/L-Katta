//! Mails de Vivaldi Mail, lus sur place en lecture seule : Vivaldi garde chaque mail reçu dans
//! un fichier `.eml` (`<profil>/Mail/<compte>/<année>/<mois>/<jour>/<n>.eml`) avec deux en-têtes
//! à lui : `X-Vivaldi-Location` (dossiers : « Inbox, [Gmail]/Important… ») et
//! `X-Vivaldi-Status` (drapeaux ; le premier vaut 1 quand le mail est lu).
//!
//! Sert quand aucun compte IMAP n'est relié à L Katta : pas de mot de passe d'application à
//! créer. Seuls les fichiers `.eml` sont lus (le reste du profil — cookies, mots de passe —
//! reste interdit aux outils du modèle, `regles.rs`). Le modèle ne voit que des numéros, jamais
//! de chemins ; rien n'est modifié (ni « lu », ni déplacé). Règle `lire_mails` respectée.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Duration, FixedOffset, Local};

#[derive(Debug, Clone, PartialEq)]
pub struct MailV {
    pub chemin: PathBuf,
    /// Adresse du compte (celle qui reçoit).
    pub compte: String,
    pub de: String,
    pub sujet: String,
    pub date: Option<DateTime<FixedOffset>>,
    pub lu: bool,
    /// Envoi en masse (désinscription en un clic : `List-Unsubscribe-Post`).
    pub masse: bool,
}

/// Dossiers `Mail` des profils Vivaldi (paquet de la distribution, snapshot, Flatpak).
fn racines() -> Vec<PathBuf> {
    let home = crate::paths::home_dir();
    let mut bases = vec![home.join(".config/vivaldi"), home.join(".config/vivaldi-snapshot"), home.join(".var/app/com.vivaldi.Vivaldi/config/vivaldi")];
    bases.retain(|b| b.is_dir());
    let mut out = vec![];
    for b in bases {
        let Ok(rd) = std::fs::read_dir(&b) else { continue };
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n == "Default" || n.starts_with("Profile ") {
                let m = e.path().join("Mail");
                if m.is_dir() {
                    out.push(m);
                }
            }
        }
    }
    out
}

/// Dossiers de comptes (noms courts en hexadécimal ; `attached-pending` écarté).
fn comptes(racine: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(racine) else { return vec![] };
    let mut v: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir() && p.file_name().is_some_and(|n| n.to_string_lossy().chars().all(|c| c.is_ascii_hexdigit()))).collect();
    v.sort();
    v
}

/// Vivaldi Mail est-il utilisé sur cette machine ?
pub fn disponible() -> bool {
    racines().iter().any(|r| !comptes(r).is_empty())
}

/// En-têtes d'un fichier (jusqu'à la première ligne vide, 64 Ko au plus).
fn entetes(chemin: &Path) -> Option<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(chemin).ok()?;
    let mut buf = vec![0u8; 64 * 1024];
    let n = f.read(&mut buf).ok()?;
    let s = String::from_utf8_lossy(&buf[..n]).replace("\r\n", "\n");
    Some(s.split("\n\n").next().unwrap_or("").to_string())
}

/// Boîte de réception seulement : ni indésirables, ni envoyés, ni brouillons, ni corbeille.
pub fn dans_la_boite(location: &str) -> bool {
    let l = location.to_lowercase();
    l.is_empty() || l.split(',').any(|x| x.trim() == "inbox")
}

/// Le premier drapeau de `X-Vivaldi-Status` dit si le mail est lu.
pub fn lu(status: &str) -> bool {
    status.trim().starts_with('1')
}

fn lire_entetes(chemin: &Path, compte: &str) -> Option<MailV> {
    let h = entetes(chemin)?;
    if !dans_la_boite(&crate::mail::header_value(&h, "X-Vivaldi-Location")) {
        return None;
    }
    Some(MailV {
        chemin: chemin.to_path_buf(),
        compte: compte.to_string(),
        de: crate::mail::decode_header(&crate::mail::header_value(&h, "From")),
        sujet: crate::mail::decode_header(&crate::mail::header_value(&h, "Subject")),
        date: DateTime::parse_from_rfc2822(crate::mail::header_value(&h, "Date").split(" (").next().unwrap_or("")).ok(),
        lu: lu(&crate::mail::header_value(&h, "X-Vivaldi-Status")),
        masse: !crate::mail::header_value(&h, "List-Unsubscribe-Post").is_empty(),
    })
}

/// Adresse d'un compte : le destinataire le plus fréquent de ses derniers mails.
fn adresse(dossier: &Path, fichiers: &[PathBuf]) -> String {
    let mut c: Vec<(String, usize)> = vec![];
    for f in fichiers.iter().take(30) {
        let Some(h) = entetes(f) else { continue };
        let to = crate::mail::header_value(&h, "To");
        if let Some(a) = crate::mail::adresses(&to).into_iter().next() {
            match c.iter_mut().find(|(x, _)| *x == a) {
                Some((_, n)) => *n += 1,
                None => c.push((a, 1)),
            }
        }
    }
    c.sort_by(|a, b| b.1.cmp(&a.1));
    c.first().map(|x| x.0.clone()).unwrap_or_else(|| dossier.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
}

/// Fichiers `.eml` des `jours` derniers jours (dossiers par date : rapide même avec des milliers
/// de mails), les plus récents d'abord.
fn recents(compte: &Path, jours: i64) -> Vec<PathBuf> {
    let aujourdhui = Local::now().date_naive();
    let mut v = vec![];
    for d in 0..=jours {
        let j = aujourdhui - Duration::days(d);
        let dir = compte.join(j.format("%Y/%m/%d").to_string());
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        let mut f: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "eml")).collect();
        f.sort_by_key(|p| std::cmp::Reverse(p.file_stem().and_then(|s| s.to_string_lossy().parse::<u64>().ok()).unwrap_or(0)));
        v.extend(f);
    }
    v
}

/// Mails de la boîte de réception des `jours` derniers jours, tous comptes, les plus récents
/// d'abord (non lus seulement si `non_lus`).
pub fn liste(jours: i64, non_lus: bool, max: usize) -> Vec<MailV> {
    let mut v = vec![];
    for r in racines() {
        for c in comptes(&r) {
            let fichiers = recents(&c, jours);
            if fichiers.is_empty() {
                continue;
            }
            let a = adresse(&c, &fichiers);
            v.extend(fichiers.iter().filter_map(|f| lire_entetes(f, &a)).filter(|m| !non_lus || !m.lu));
        }
    }
    v.sort_by(|a, b| b.date.cmp(&a.date));
    v.truncate(max);
    v
}

/// Numéros donnés au modèle → fichiers (la dernière liste ; jamais un chemin dans la réponse).
fn fichier_numeros() -> PathBuf {
    crate::paths::data_dir().join("vivaldi-numeros.json")
}

/// Liste lisible pour le modèle ou la bulle, numérotée à partir de 1.
pub fn texte_liste(l: &[MailV]) -> String {
    let chemins: Vec<String> = l.iter().map(|m| m.chemin.to_string_lossy().into_owned()).collect();
    if let Ok(s) = serde_json::to_string(&chemins) {
        let _ = crate::paths::write_private(&fichier_numeros(), s.as_bytes());
    }
    formater(l)
}

fn formater(l: &[MailV]) -> String {
    l.iter()
        .enumerate()
        .map(|(i, m)| {
            let quand = m.date.map(|d| d.with_timezone(&Local).format("%d/%m %H:%M").to_string()).unwrap_or_default();
            format!("n°{} {} {} — {} — {} ({})", i + 1, if m.lu { " " } else { "●" }, quand, m.de, m.sujet, m.compte)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Le mail n° `n` de la dernière liste : en-têtes utiles et texte (8 000 signes au plus).
pub fn lire(n: u64) -> Result<String, String> {
    let l: Vec<String> = std::fs::read_to_string(fichier_numeros()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let chemin = l.get((n as usize).wrapping_sub(1)).ok_or_else(|| t!("numéro inconnu : liste d'abord les mails").to_string())?;
    // Uniquement un fichier .eml sous un dossier Mail de Vivaldi (le fichier des numéros pourrait
    // avoir été modifié).
    let p = Path::new(chemin);
    let canon = std::fs::canonicalize(p).map_err(|e| e.to_string())?;
    if canon.extension().is_none_or(|x| x != "eml") || !racines().iter().any(|r| std::fs::canonicalize(r).is_ok_and(|r| canon.starts_with(r))) {
        return Err(t!("ce mail n'est pas dans Vivaldi Mail").into());
    }
    let brut = std::fs::read(&canon).map_err(|e| e.to_string())?;
    let brut = String::from_utf8_lossy(&brut);
    let h = brut.replace("\r\n", "\n");
    let h = h.split("\n\n").next().unwrap_or("");
    let corps: String = crate::mail::body_text(&brut).chars().take(8000).collect();
    Ok(format!(
        "De : {}\nÀ : {}\nDate : {}\nObjet : {}\n\n{}",
        crate::mail::decode_header(&crate::mail::header_value(h, "From")),
        crate::mail::decode_header(&crate::mail::header_value(h, "To")),
        crate::mail::header_value(h, "Date"),
        crate::mail::decode_header(&crate::mail::header_value(h, "Subject")),
        corps
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inbox_and_read_flags() {
        assert!(dans_la_boite("Inbox, [Gmail]/Tous les messages"));
        assert!(dans_la_boite("[Gmail]/Tous les messages, Inbox"));
        assert!(dans_la_boite("Inbox"));
        assert!(!dans_la_boite("[Gmail]/Spam"));
        assert!(!dans_la_boite("Bulk"));
        assert!(!dans_la_boite("[Gmail]/Sent Mail, [Gmail]/All Mail"));
        assert!(lu("110000000000--------"));
        assert!(!lu("000000000010--------"));
    }

    #[test]
    fn reads_a_vivaldi_eml() {
        let d = std::env::temp_dir().join(format!("lkatta-vivaldi-{}", std::process::id()));
        let f = d.join("x.eml");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(
            &f,
            "X-Vivaldi-Status: 000000000000--------\r\nX-Vivaldi-Location: Inbox, [Gmail]/Important\r\nDate: Sat, 28 Nov 2026 22:10:00 +0300\r\n\
             From: \"Unicaen\" <tuteur@unicaen.fr>\r\nTo: Antsa <antsa@exemple.mg>\r\nSubject: =?UTF-8?B?UmVtaXNlIGR1IHRyYXZhaWw=?=\r\n\r\nBonjour,\r\nÀ rendre avant le 1er décembre.\r\n",
        )
        .unwrap();
        let m = lire_entetes(&f, "antsa@exemple.mg").unwrap();
        assert_eq!(m.sujet, "Remise du travail");
        assert!(m.de.contains("tuteur@unicaen.fr") && !m.lu && m.date.is_some());
        let l = formater(std::slice::from_ref(&m));
        assert!(l.starts_with("n°1 ●") && l.contains("Remise du travail") && !l.contains("x.eml"), "{l}");
        std::fs::write(&f, std::fs::read_to_string(&f).unwrap().replace("Inbox, [Gmail]/Important", "[Gmail]/Spam")).unwrap();
        assert!(lire_entetes(&f, "a").is_none(), "spam écarté");
        let _ = std::fs::remove_dir_all(&d);
    }
}



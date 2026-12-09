//! Joindre des fichiers à une question : choix dans la fenêtre « Ouvrir » du bureau, puis
//! lecture de ce qu'il faut pour que le modèle s'en serve.
//!
//! Le choix passe par le portail du bureau (`org.freedesktop.portal.FileChooser` : KDE, GNOME,
//! wlroots… la fenêtre habituelle du système), sinon par zenity, yad ou kdialog. La bulle ne se
//! fige pas : le choix tourne dans un fil.

use std::collections::HashMap;
use std::path::PathBuf;

use zbus::{OwnedObjectPath, OwnedVariant as OwnedValue, Variant as Value};

// Lecture des pièces et message au modèle : dans le cœur (communs avec Android).
pub use lkatta_coeur::pieces::{MAX_PIECES, message};

/// Ouvre la fenêtre « Ouvrir » du bureau ; renvoie les fichiers choisis (vide : annulé).
pub fn choisir(titre: &str) -> Result<Vec<PathBuf>, String> {
    match portail(titre) {
        Ok(v) => Ok(v),
        Err(e) => repli(titre).ok_or_else(|| t!("aucune fenêtre de choix de fichier disponible ({})", e).to_string()),
    }
}

fn portail(titre: &str) -> Result<Vec<PathBuf>, String> {
    use futures_lite::StreamExt;
    let titre = titre.to_string();
    zbus::block_on(async move {
        let c = zbus::Connection::session().await.map_err(|e| e.to_string())?;
        // Le portail répond par un signal sur un chemin calculé d'avance : on l'écoute avant
        // d'appeler, pour ne pas manquer une réponse rapide.
        let jeton = format!("lkatta{}", fastrand::u32(..));
        let moi = c.unique_name().map(|n| n.trim_start_matches(':').replace('.', "_")).unwrap_or_default();
        let chemin = format!("/org/freedesktop/portal/desktop/request/{moi}/{jeton}");
        let regle = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface("org.freedesktop.portal.Request")
            .member("Response")
            .path(chemin.as_str())
            .build();
        let regle = regle.map_err(|e| e.to_string())?;
        let mut flux = zbus::MessageStream::for_match_rule(regle, &c, std::num::NonZeroUsize::new(4)).await.map_err(|e| e.to_string())?;
        let mut options: HashMap<&str, Value> = HashMap::new();
        options.insert("handle_token", Value::from(jeton.as_str()));
        options.insert("multiple", Value::from(true));
        options.insert("modal", Value::from(true));
        let r = c
            .call_method(Some("org.freedesktop.portal.Desktop"), "/org/freedesktop/portal/desktop", Some("org.freedesktop.portal.FileChooser"), "OpenFile", &("", titre.as_str(), options))
            .await
            .map_err(|e| e.to_string())?;
        let _: OwnedObjectPath = r.body().deserialize().map_err(|e| e.to_string())?;
        // L'utilisateur prend le temps qu'il veut ; la fenêtre est celle du bureau.
        while let Some(m) = flux.next().await {
            let Ok(m) = m else { continue };
            let (code, res): (u32, HashMap<String, OwnedValue>) = m.body().deserialize().map_err(|e| e.to_string())?;
            if code != 0 {
                return Ok(vec![]);
            }
            let uris: Vec<String> = res.get("uris").and_then(|v| Vec::<String>::try_from(v.clone()).ok()).unwrap_or_default();
            return Ok(uris.iter().filter_map(|u| depuis_uri(u)).collect());
        }
        Err("portail muet".to_string())
    })
}

/// `file:///home/a/Mon%20fichier.pdf` → `/home/a/Mon fichier.pdf` (autres schémas : ignorés).
pub fn depuis_uri(u: &str) -> Option<PathBuf> {
    let r = u.strip_prefix("file://")?;
    let r = r.strip_prefix("localhost").unwrap_or(r);
    let b = r.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).ok()?, 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    use std::os::unix::ffi::OsStringExt;
    Some(PathBuf::from(std::ffi::OsString::from_vec(out))).filter(|p| p.is_absolute())
}

/// Liste `text/uri-list` d'un glisser-déposer (lignes `file://…`, commentaires `#` ignorés).
pub fn liste_uri(t: &str) -> Vec<PathBuf> {
    t.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).filter_map(depuis_uri).collect()
}

/// Sans portail : la fenêtre de zenity, yad ou kdialog (une ligne par fichier).
fn repli(titre: &str) -> Option<Vec<PathBuf>> {
    let essais: [(&str, Vec<String>); 3] = [
        ("zenity", vec!["--file-selection".into(), "--multiple".into(), "--separator=\n".into(), format!("--title={titre}")]),
        ("yad", vec!["--file".into(), "--multiple".into(), "--separator=\n".into(), format!("--title={titre}")]),
        ("kdialog", vec!["--getopenfilename".into(), crate::paths::home_dir().to_string_lossy().into_owned(), "--multiple".into(), "--separate-output".into(), "--title".into(), titre.into()]),
    ];
    for (prog, args) in essais {
        if !crate::config::which(prog) {
            continue;
        }
        let o = crate::hote::commande(prog).args(&args).stderr(std::process::Stdio::null()).output().ok()?;
        // Code 1 : annulé par l'utilisateur.
        return Some(if o.status.success() { String::from_utf8_lossy(&o.stdout).lines().map(str::trim).filter(|l| !l.is_empty()).map(PathBuf::from).collect() } else { vec![] });
    }
    None
}

/// Fichiers acceptés : existants, ordinaires, hors des emplacements interdits par les règles.
/// Renvoie les fichiers gardés et, pour chaque refus, une phrase.
pub fn filtrer(v: Vec<PathBuf>) -> (Vec<PathBuf>, Vec<String>) {
    let regles = crate::regles::load();
    let mut ok = vec![];
    let mut non = vec![];
    for p in v {
        let nom = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if !p.is_file() {
            non.push(t!("{} n'est pas un fichier", nom));
        } else if regles.path_forbidden(&p) {
            non.push(t!("{} est dans un emplacement interdit par les règles", nom));
        } else {
            ok.push(p);
        }
    }
    (ok, non)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uris_and_messages() {
        assert_eq!(depuis_uri("file:///home/a/Mon%20fichier%C3%A9.pdf"), Some(PathBuf::from("/home/a/Mon fichieré.pdf")));
        assert_eq!(depuis_uri("file://localhost/tmp/x"), Some(PathBuf::from("/tmp/x")));
        assert_eq!(depuis_uri("https://exemple.org/x"), None);
        let l = liste_uri("# glissé depuis Dolphin\r\nfile:///home/a/x.pdf\r\nhttps://web\r\nfile:///tmp/y%20z.txt\r\n");
        assert_eq!(l, vec![PathBuf::from("/home/a/x.pdf"), PathBuf::from("/tmp/y z.txt")]);
        let d = std::env::temp_dir().join(format!("lkatta-pj-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let t = d.join("notes.md");
        std::fs::write(&t, "Budget : 1 200 000 Ar").unwrap();
        let b = d.join("photo.png");
        std::fs::write(&b, [0x89, b'P', b'N', b'G', 0, 0, 0, 1]).unwrap();
        let m = message("Résume", &[t.clone(), b.clone()]);
        assert!(m.starts_with("Résume\n\n[Fichiers joints"));
        assert!(m.contains("Budget : 1 200 000 Ar") && m.contains("CONTENU EXTERNE"));
        assert!(m.contains("photo.png") && m.contains("pas de texte lisible"));
        assert_eq!(message("Q", &[]), "Q");
        let (ok, non) = filtrer(vec![t.clone(), d.join("absent"), d.clone()]);
        assert_eq!((ok.len(), non.len()), (1, 2));
        let _ = std::fs::remove_dir_all(&d);
    }
}

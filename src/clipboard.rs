//! Historique du presse-papiers via `wl-paste --watch` (wl-clipboard).
//!
//! Les copies marquées secrètes par les gestionnaires de mots de passe
//! (`x-kde-passwordManagerHint`) ne sont jamais enregistrées, ni ce qui ressemble à un mot de
//! passe, une clé ou un jeton (`secret`) : beaucoup de copies de mots de passe ne portent pas
//! l'indice (champ de navigateur, fichier texte), et le texte copié peut être proposé à un
//! modèle (traduire, résumer…).

use std::io::{BufRead, BufReader};
use std::process::Stdio;

use base64::Engine;
use serde::{Deserialize, Serialize};

use crate::paths;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Entree {
    pub texte: String,
    /// Horodatage RFC 3339.
    pub quand: String,
}

/// Historique, sans jamais un secret (même enregistré par une version plus ancienne).
pub fn load() -> Vec<Entree> {
    let l: Vec<Entree> = std::fs::read_to_string(paths::clipboard_file()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    l.into_iter().filter(|e| !secret(&e.texte)).collect()
}

/// Retire de l'historique enregistré les secrets gardés par une version plus ancienne.
/// Renvoie le nombre d'entrées effacées.
pub fn purger_secrets() -> usize {
    let Ok(s) = std::fs::read_to_string(paths::clipboard_file()) else { return 0 };
    let Ok(avant) = serde_json::from_str::<Vec<Entree>>(&s) else { return 0 };
    let apres: Vec<Entree> = avant.iter().filter(|e| !secret(&e.texte)).cloned().collect();
    let n = avant.len() - apres.len();
    if n > 0 {
        let _ = save(&apres);
    }
    n
}


// Reconnaître un secret : dans le cœur (l'envoi d'Android s'en sert aussi).
pub use lkatta_coeur::envoi::secret;

/// Texte d'une copie : UTF-8, ou UTF-16 (certaines applications copient « h\0t\0t\0p\0… »).
pub fn decoder(bytes: &[u8]) -> String {
    let zeros = bytes.iter().skip(1).step_by(2).filter(|b| **b == 0).count();
    if bytes.len() >= 4 && bytes.len() % 2 == 0 && zeros * 2 >= bytes.len() / 2 {
        let u: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        return String::from_utf16_lossy(&u).trim_end_matches(['\0', '\r', '\n']).to_string();
    }
    String::from_utf8_lossy(bytes).into_owned()
}

pub fn save(list: &[Entree]) -> std::io::Result<()> {
    let s = serde_json::to_string(list).map_err(std::io::Error::other)?;
    paths::write_private(&paths::clipboard_file(), s.as_bytes())
}

/// Ajoute une entrée en tête (sans doublon), borne la taille.
pub fn push(list: &mut Vec<Entree>, texte: String, max: usize) {
    if texte.trim().is_empty() {
        return;
    }
    list.retain(|e| e.texte != texte);
    list.insert(0, Entree { texte, quand: chrono::Local::now().to_rfc3339() });
    list.truncate(max.max(1));
}

/// Session Wayland avec wl-clipboard ; sinon X11 (xclip ou xsel).
fn wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some() && crate::config::which("wl-copy")
}

/// Place du texte dans le presse-papiers (wl-copy, sinon xclip ou xsel sous X11).
pub fn copy(texte: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut cmd = if wayland() {
        crate::hote::commande("wl-copy")
    } else if crate::config::which("xclip") {
        let mut c = crate::hote::commande("xclip");
        c.args(["-selection", "clipboard"]);
        c
    } else {
        let mut c = crate::hote::commande("xsel");
        c.arg("-ib");
        c
    };
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    child.stdin.take().expect("stdin").write_all(texte.as_bytes())?;
    child.wait()?;
    Ok(())
}

/// Texte du presse-papiers (wl-paste, sinon xclip ou xsel sous X11).
pub fn coller() -> Option<Vec<u8>> {
    let mut cmd = if wayland() {
        let mut c = crate::hote::commande("wl-paste");
        c.args(["--no-newline", "--type", "text"]);
        c
    } else if crate::config::which("xclip") {
        let mut c = crate::hote::commande("xclip");
        c.args(["-selection", "clipboard", "-o"]);
        c
    } else {
        let mut c = crate::hote::commande("xsel");
        c.arg("-ob");
        c
    };
    cmd.stderr(Stdio::null()).output().ok().filter(|o| o.status.success()).map(|o| o.stdout)
}

const WATCH_SCRIPT: &str = "if wl-paste -l 2>/dev/null | grep -q passwordManagerHint; then cat >/dev/null; echo SECRET; \
                            else base64 -w0; echo; fi";

/// Surveille le presse-papiers (bloquant : à lancer dans un fil). Appelle `on_new`
/// pour chaque nouvelle copie texte.
pub fn watch(max: usize, mut on_new: impl FnMut(&str)) {
    if !crate::config::which("wl-paste") {
        eprintln!("{}", t!("lkatta : wl-paste absent, historique du presse-papiers désactivé"));
        return;
    }
    // Meurt avec le maki : sinon une relance laisse un surveillant orphelin.
    let child = crate::paths::mourir_avec_parent(&mut crate::hote::commande("wl-paste"))
        .args(["--type", "text", "--watch", "sh", "-c", WATCH_SCRIPT])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else { return };
    // Secrets gardés par une version plus ancienne : effacés une fois au démarrage.
    purger_secrets();
    let out = child.stdout.take().expect("stdout");
    for line in BufReader::new(out).lines() {
        let Ok(line) = line else { break };
        if line == "SECRET" || line.is_empty() {
            continue;
        }
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(line.trim()) else { continue };
        let texte = decoder(&bytes);
        if texte.len() > 20_000 || secret(&texte) {
            continue; // trop gros pour un historique léger, ou secret : jamais gardé
        }
        // Recharger : le panneau a pu vider l'historique.
        let mut list = load();
        push(&mut list, texte.clone(), max);
        let _ = save(&list);
        on_new(&texte);
    }
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_recognised_but_ordinary_copies_kept() {
        for s in [
            "Xk9#mPq2vL",
            "Rq4mZt8sLw2V",
            "Bonjour@2026x!",
            concat!("sk", "-proj-", "factice1234567890abcdefgh"),
            concat!("ghp", "_", "Factice0123456789abcdefABCDEF0123"),
            concat!("AQ", ".", "Factice0Jeton1Pour2Essai3Seulement4xyz"),
            "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0In0.abc123def456",
            "-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXk\n-----END OPENSSH PRIVATE KEY-----",
            "password = hunter2hunter2",
            "Mot de passe : soleil",
            "7KQ2M9XW4P",
            "ABCD-1234-EFGH-5678",
        ] {
            assert!(secret(s), "secret non reconnu : {s}");
        }
        for s in [
            "Bonjour, voici le cours de demain.",
            "https://docs.google.com/document/d/1hTvgnAYcNTtvy3sMGn3XY9GfyEnk9B8I/edit",
            "antsa.exemple@univ-antananarivo.mg",
            "/home/antsa/Documents/cours.pdf",
            "Paris2024",
            "MonFichier2",
            "2026-11-29",
            "#4a6fa5",
            "lkatta",
            "Host aur.archlinux.org\n  IdentityFile ~/.ssh/aur\n  User aur",
            "fn main() { println!(\"salut\"); }",
            "chatgpt-desktop",
            "TVA",
            "UE2",
            "COVID-19",
            "MP3",
        ] {
            assert!(!secret(s), "copie ordinaire prise pour un secret : {s}");
        }
    }

    #[test]
    fn utf16_copies_are_decoded() {
        let u: Vec<u8> = "https://exemple.org".encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
        assert_eq!(decoder(&u), "https://exemple.org");
        assert_eq!(decoder("éàç ordinaire".as_bytes()), "éàç ordinaire");
    }

    #[test]
    fn push_dedup_and_truncate() {
        let mut l = vec![];
        push(&mut l, "a".into(), 2);
        push(&mut l, "b".into(), 2);
        push(&mut l, "a".into(), 2);
        assert_eq!(l.iter().map(|e| e.texte.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        push(&mut l, "c".into(), 2);
        assert_eq!(l.len(), 2);
        push(&mut l, "  ".into(), 2);
        assert_eq!(l[0].texte, "c");
    }
}

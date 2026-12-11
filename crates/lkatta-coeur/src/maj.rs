//! Vérification des versions publiées, commune au bureau et à l'app Android.
//!
//! Une version n'est acceptée que si `SHA256SUMS` est signé par la clé Ed25519 des versions
//! (la clé privée : `release-keys/ed25519.pem`, hors Git) et si le fichier téléchargé a
//! l'empreinte SHA-256 qui y est écrite sous son nom exact. Le bureau garde son installation
//! (src/maj.rs) ; l'app Android cherche son APK ici (`chercher`, `telecharger`), puis laisse
//! Android l'installer avec l'accord de la personne.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

pub const DEPOT: &str = "raantss18/L-Katta";

/// Clé publique Ed25519 des versions.
pub const CLE_PUBLIQUE: [u8; 32] = [
    0x52, 0x41, 0xc7, 0xcb, 0xe0, 0x1d, 0x0f, 0x06, 0xdf, 0x7c, 0x89, 0xcf, 0xd7, 0x5d, 0x7c, 0xec, 0x09, 0x6c, 0xc8, 0x44, 0x8c, 0x48, 0x41, 0xdd, 0x11, 0x1f,
    0x31, 0x92, 0x50, 0x7d, 0x29, 0x29,
];

/// `sommes` (contenu de SHA256SUMS) est-il signé par `cle` ? `sig_b64` : 64 octets en base64.
pub fn signature_valide(cle: &[u8; 32], sommes: &[u8], sig_b64: &str) -> bool {
    use base64::Engine;
    let Ok(sig) = base64::engine::general_purpose::STANDARD.decode(sig_b64.split_whitespace().collect::<String>()) else { return false };
    let (Ok(pk), Ok(sig)) = (ed25519_compact::PublicKey::from_slice(cle), ed25519_compact::Signature::from_slice(&sig)) else { return false };
    pk.verify(sommes, &sig).is_ok()
}

/// Empreinte attendue d'un fichier : la ligne de SHA256SUMS qui porte exactement son nom.
pub fn empreinte_attendue(sommes: &str, nom: &str) -> Option<String> {
    sommes.lines().find_map(|l| {
        let (h, n) = l.split_once(char::is_whitespace)?;
        let n = n.trim().trim_start_matches('*');
        (n == nom && h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit())).then(|| h.to_lowercase())
    })
}

/// « 0.0.10 » > « 0.0.9 » ; préfixe « v » ignoré.
pub fn newer(remote: &str, local: &str) -> bool {
    let parse = |v: &str| v.trim_start_matches('v').split('.').map(|x| x.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>();
    parse(remote) > parse(local)
}

/// SHA-256 d'un fichier, en hexadécimal (lu par morceaux : un APK ne tient pas en mémoire
/// sur une petite tablette).
pub fn sha256(chemin: &Path) -> std::io::Result<String> {
    use sha2::Digest;
    use std::io::Read;
    let mut f = std::fs::File::open(chemin)?;
    let mut h = sha2::Sha256::new();
    let mut b = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut b)?;
        if n == 0 {
            break;
        }
        h.update(&b[..n]);
    }
    Ok(h.finalize().iter().map(|o| format!("{o:02x}")).collect())
}

/// Vérifie un fichier téléchargé : signature des empreintes par `cle`, puis empreinte du fichier
/// sous son nom exact `nom`.
pub fn verifier(cle: &[u8; 32], sommes: &[u8], sig: &str, chemin: &Path, nom: &str) -> Result<(), String> {
    if !signature_valide(cle, sommes, sig) {
        return Err(t!("signature de la version incorrecte : mise à jour refusée").into());
    }
    let refus = || t!("empreinte SHA-256 incorrecte : mise à jour refusée").to_string();
    let attendue = empreinte_attendue(&String::from_utf8_lossy(sommes), nom).ok_or_else(refus)?;
    if sha256(chemin).map_err(|e| e.to_string())? != attendue {
        return Err(refus());
    }
    Ok(())
}

/// Un fichier d'une version publiée, avec de quoi le vérifier.
#[derive(Debug, Clone, PartialEq)]
pub struct Paquet {
    pub version: String,
    /// Nom exact du fichier (celui de SHA256SUMS).
    pub nom: String,
    pub taille: u64,
    url: String,
    sums: String,
    sig: String,
}

/// Dans la description d'une version (JSON de GitHub), le fichier que `choisit` reconnaît, si
/// la version est plus récente que `courante`. Sans ce fichier : rien (le bureau peut être
/// publié sans l'app). Sans SHA256SUMS ou sans signature : refus.
pub fn paquet_de(v: &Value, courante: &str, choisit: &dyn Fn(&str) -> bool) -> Result<Option<Paquet>, String> {
    let tag = v["tag_name"].as_str().unwrap_or("");
    if tag.is_empty() || !newer(tag, courante) {
        return Ok(None);
    }
    let vide = vec![];
    let assets = v["assets"].as_array().unwrap_or(&vide);
    let url = |pred: &dyn Fn(&str) -> bool| assets.iter().find(|a| pred(a["name"].as_str().unwrap_or(""))).and_then(|a| a["browser_download_url"].as_str()).unwrap_or("").to_string();
    let Some(a) = assets.iter().find(|a| choisit(a["name"].as_str().unwrap_or(""))) else { return Ok(None) };
    let (sums, sig) = (url(&|n| n == "SHA256SUMS"), url(&|n| n == "SHA256SUMS.sig"));
    let adresse = a["browser_download_url"].as_str().unwrap_or("").to_string();
    // Seulement des fichiers de ce dépôt, en HTTPS.
    let base = format!("https://github.com/{DEPOT}/releases/download/");
    if sums.is_empty() || sig.is_empty() || ![&adresse, &sums, &sig].iter().all(|u| u.starts_with(&base)) {
        return Err(t!("la version {} n'est pas signée : mise à jour refusée", tag));
    }
    Ok(Some(Paquet { version: tag.trim_start_matches('v').to_string(), nom: a["name"].as_str().unwrap_or("").to_string(), taille: a["size"].as_u64().unwrap_or(0), url: adresse, sums, sig }))
}

/// Connexion lente : le téléchargement peut durer plusieurs minutes. On abandonne seulement si
/// le serveur ne répond pas, ou au bout de 30 minutes.
fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .timeout_global(Some(Duration::from_secs(30 * 60)))
        .user_agent(concat!("lkatta/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

/// Dernière version publiée : le fichier que `choisit` reconnaît, si elle est plus récente
/// que `courante`.
pub fn chercher(courante: &str, choisit: &dyn Fn(&str) -> bool) -> Result<Option<Paquet>, String> {
    let mut r = agent().get(format!("https://api.github.com/repos/{DEPOT}/releases/latest")).header("Accept", "application/vnd.github+json").call().map_err(|e| e.to_string())?;
    let v: Value = r.body_mut().read_json().map_err(|e| e.to_string())?;
    paquet_de(&v, courante, choisit)
}

/// Plus gros fichier accepté.
const MAX: u64 = 200 * 1024 * 1024;

/// Télécharge le paquet dans `dossier` (vidé d'abord de ses anciens téléchargements) et le
/// vérifie. Rend son chemin ; un fichier refusé est effacé.
pub fn telecharger(p: &Paquet, dossier: &Path) -> Result<PathBuf, String> {
    let nom = Path::new(&p.nom).file_name().and_then(|n| n.to_str()).filter(|n| *n == p.nom).ok_or_else(|| t!("empreinte SHA-256 incorrecte : mise à jour refusée").to_string())?;
    let _ = std::fs::remove_dir_all(dossier);
    std::fs::create_dir_all(dossier).map_err(|e| e.to_string())?;
    let lire = |u: &str, max: u64| -> Result<Vec<u8>, String> { agent().get(u).call().map_err(|e| e.to_string())?.body_mut().with_config().limit(max).read_to_vec().map_err(|e| e.to_string()) };
    let sommes = lire(&p.sums, 1 << 20)?;
    let sig = String::from_utf8_lossy(&lire(&p.sig, 1 << 16)?).to_string();
    // La signature d'abord : rien de gros n'est téléchargé pour une version non signée.
    if !signature_valide(&CLE_PUBLIQUE, &sommes, &sig) {
        return Err(t!("signature de la version incorrecte : mise à jour refusée").into());
    }
    let chemin = dossier.join(nom);
    let mut r = agent().get(&p.url).call().map_err(|e| e.to_string())?;
    let mut f = std::fs::File::create(&chemin).map_err(|e| e.to_string())?;
    let copie = std::io::copy(&mut r.body_mut().with_config().limit(MAX).reader(), &mut f).map_err(|e| e.to_string());
    drop(f);
    if let Err(e) = copie.and_then(|_| verifier(&CLE_PUBLIQUE, &sommes, &sig, &chemin, nom)) {
        let _ = std::fs::remove_file(&chemin);
        return Err(e);
    }
    Ok(chemin)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cles() -> (ed25519_compact::KeyPair, [u8; 32]) {
        let kp = ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new([7u8; 32]));
        let pk: [u8; 32] = kp.pk.as_ref().try_into().unwrap();
        (kp, pk)
    }

    fn signer(kp: &ed25519_compact::KeyPair, sommes: &[u8]) -> String {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(kp.sk.sign(sommes, None).as_ref())
    }

    #[test]
    fn signature_and_checksums() {
        let (kp, pk) = cles();
        let sommes = b"aaaa  autre\n0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef  LKatta-0.2.1-x86_64.AppImage\n";
        let sig = signer(&kp, sommes);
        assert!(signature_valide(&pk, sommes, &format!("{sig}\n")));
        // Un octet changé, une autre clé, une signature abîmée : refus.
        assert!(!signature_valide(&pk, b"aaaa  autre\n", &sig));
        assert!(!signature_valide(&CLE_PUBLIQUE, sommes, &sig));
        assert!(!signature_valide(&pk, sommes, "pas-du-base64"));
        assert!(!signature_valide(&pk, sommes, ""));
        let s = String::from_utf8_lossy(sommes);
        assert_eq!(empreinte_attendue(&s, "LKatta-0.2.1-x86_64.AppImage").as_deref(), Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"));
        // Le nom doit être exact (un fichier absent de la liste n'est jamais accepté).
        assert_eq!(empreinte_attendue(&s, "LKatta-0.2.1"), None);
        assert_eq!(empreinte_attendue(&s, "autre"), None);
    }

    #[test]
    fn versions() {
        assert!(newer("v0.0.2", "0.0.1"));
        assert!(newer("0.1.0", "0.0.9"));
        assert!(newer("1.0.0", "0.9.9"));
        assert!(!newer("v0.0.1", "0.0.1"));
        assert!(!newer("0.0.1", "0.0.2"));
    }

    #[test]
    fn fichier_verifie_ou_refuse() {
        let d = std::env::temp_dir().join(format!("lkatta-maj-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("lkatta-android-0.4.1.apk");
        std::fs::write(&f, b"contenu de l'apk").unwrap();
        let h = sha256(&f).unwrap();
        assert_eq!(h.len(), 64);
        let (kp, pk) = cles();
        let sommes = format!("{h}  lkatta-android-0.4.1.apk\n");
        let sig = signer(&kp, sommes.as_bytes());
        assert!(verifier(&pk, sommes.as_bytes(), &sig, &f, "lkatta-android-0.4.1.apk").is_ok());
        // Signature d'une autre clé, fichier changé, nom absent des empreintes : refus.
        assert!(verifier(&CLE_PUBLIQUE, sommes.as_bytes(), &sig, &f, "lkatta-android-0.4.1.apk").is_err());
        assert!(verifier(&pk, sommes.as_bytes(), &sig, &f, "autre.apk").is_err());
        std::fs::write(&f, b"contenu change").unwrap();
        assert!(verifier(&pk, sommes.as_bytes(), &sig, &f, "lkatta-android-0.4.1.apk").is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn paquet_d_une_version() {
        let apk = |n: &str| n.starts_with("lkatta-android-") && n.ends_with(".apk");
        let base = "https://github.com/raantss18/L-Katta/releases/download/v0.4.1";
        let fichier = |n: &str| serde_json::json!({"name": n, "size": 17, "browser_download_url": format!("{base}/{n}")});
        let v = serde_json::json!({"tag_name": "v0.4.1", "assets": [fichier("LKatta-0.4.1-x86_64.AppImage"), fichier("lkatta-android-0.4.1.apk"), fichier("SHA256SUMS"), fichier("SHA256SUMS.sig")]});
        let p = paquet_de(&v, "0.4.0", &apk).unwrap().unwrap();
        assert_eq!((p.version.as_str(), p.nom.as_str(), p.taille), ("0.4.1", "lkatta-android-0.4.1.apk", 17));
        // Même version ou plus ancienne : rien.
        assert_eq!(paquet_de(&v, "0.4.1", &apk).unwrap(), None);
        assert_eq!(paquet_de(&v, "0.5.0", &apk).unwrap(), None);
        // Version sans APK : rien (ce n'est pas une erreur).
        let sans = serde_json::json!({"tag_name": "v0.4.1", "assets": [fichier("SHA256SUMS"), fichier("SHA256SUMS.sig")]});
        assert_eq!(paquet_de(&sans, "0.4.0", &apk).unwrap(), None);
        // Sans signature, ou fichier hors du dépôt : refus.
        let non_signee = serde_json::json!({"tag_name": "v0.4.1", "assets": [fichier("lkatta-android-0.4.1.apk"), fichier("SHA256SUMS")]});
        assert!(paquet_de(&non_signee, "0.4.0", &apk).is_err());
        let ailleurs = serde_json::json!({"tag_name": "v0.4.1", "assets": [{"name": "lkatta-android-0.4.1.apk", "size": 1, "browser_download_url": "https://exemple.org/x.apk"}, fichier("SHA256SUMS"), fichier("SHA256SUMS.sig")]});
        assert!(paquet_de(&ailleurs, "0.4.0", &apk).is_err());
    }
}

//! Envoi à la demande vers un appareil lié, côté de celui qui envoie (bureau et Android) :
//! un fichier ou un texte copié, par un canal déjà ouvert (docs/LIAISON.md). L'arrivée, et ce
//! qui est propre à une plateforme (règles de chemins, presse-papiers), restent chez elle.
//!
//! Fichier : l'offre part SANS contenu (nom, taille, condensé BLAKE2s) ; l'appareil d'en face
//! demande l'accord de la personne devant lui ; seulement alors les morceaux passent.
//! Texte copié : jamais un secret ([`secret`], vérifié au départ ET à l'arrivée).

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use blake2::{Blake2s256, Digest};
use lkatta_liaison::{Canal, Flux};
use serde_json::{Value, json};

use crate::cles::PREFIXES_JETON;
use crate::distant::traduire;

/// Octets d'un fichier par message (le canal les découpe encore en trames Noise).
pub const MORCEAU: usize = 192 * 1024;
/// Texte copié envoyé au plus (256 Kio).
pub const TEXTE_MAX: usize = 256 * 1024;
/// Silence le plus long accepté entre deux morceaux (et avant le reçu final).
pub const SILENCE: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 60 });
/// Longueur d'un nom de fichier reçu, en octets (il reste de quoi ajouter « (2) » et `.part`).
pub const NOM_MAX: usize = 150;
/// Temps laissé à la personne d'en face pour accepter un fichier.
pub const ACCORD: Duration = Duration::from_secs(if cfg!(test) { 5 } else { 120 });

/// Taille lisible (« 12 Ko », « 2,4 Mo », « 1,3 Go »).
pub fn taille_lisible(n: u64) -> String {
    let v = |x: f64, u: &str| format!("{x:.1} {u}").replace('.', ",");
    if n >= 1 << 30 {
        v(n as f64 / (1u64 << 30) as f64, "Go")
    } else if n >= 1 << 20 {
        v(n as f64 / (1u64 << 20) as f64, "Mo")
    } else {
        format!("{} Ko", n.div_ceil(1024))
    }
}

pub fn hexa(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Début d'un texte pour une bulle ou une demande d'accord ; ce qui dépasse est compté.
pub fn apercu(t: &str, max: usize) -> String {
    let n = t.chars().count();
    if n <= max {
        return t.to_string();
    }
    format!("{}… {}", t.chars().take(max).collect::<String>(), t!("(+ {} caractères)", n - max))
}

/// Caractères invisibles qui changent l'ordre ou l'allure d'un nom (« exe.fdp » montré « pdf.exe »).
fn invisible(c: char) -> bool {
    matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

/// Nom de fichier sûr pour ce qui arrive d'ailleurs : le dernier morceau du chemin seulement,
/// sans caractère de contrôle ni invisible, sans point au début, longueur bornée.
pub fn nom_sur(brut: &str) -> String {
    let base = brut.rsplit(['/', '\\']).next().unwrap_or("");
    let net: String = base.chars().filter(|c| !c.is_control() && !invisible(*c)).collect();
    let mut n = net.trim().trim_start_matches(['.', ' ']).trim_end_matches(['.', ' ']).to_string();
    if n.len() > NOM_MAX {
        // L'extension (courte) est gardée ; le reste est coupé sur une limite de caractère.
        let ext = n.rsplit_once('.').map(|(_, e)| format!(".{e}")).filter(|e| e.len() <= 16).unwrap_or_default();
        let mut fin = NOM_MAX - ext.len();
        while !n.is_char_boundary(fin) {
            fin -= 1;
        }
        n = format!("{}{ext}", n[..fin].trim_end());
    }
    if n.is_empty() { "fichier".into() } else { n }
}

/// Condensé BLAKE2s-256 en hexadécimal de tout ce qui reste à lire.
pub fn condense(f: &mut impl Read) -> Result<String, String> {
    let mut h = Blake2s256::new();
    let mut tampon = vec![0u8; MORCEAU];
    loop {
        let n = f.read(&mut tampon).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        h.update(&tampon[..n]);
    }
    Ok(hexa(&h.finalize()))
}

/// Ce texte ressemble-t-il à un mot de passe, une clé ou un jeton ? Mieux vaut perdre une
/// copie anodine que garder (ou envoyer) un vrai mot de passe.
pub fn secret(texte: &str) -> bool {
    let t = texte.trim();
    let bas = t.to_lowercase();
    if bas.contains("-----begin") && bas.contains("private key") {
        return true;
    }
    // « password = … », « mot de passe : … », « token: … » sur une ligne.
    let cles = ["password", "passwd", "mot de passe", "mdp", "secret", "token", "api_key", "apikey", "api-key"];
    if t.lines().any(|l| {
        let l = l.to_lowercase();
        cles.iter().any(|k| l.find(k).is_some_and(|i| l[i + k.len()..].trim_start().starts_with([':', '='])))
    }) {
        return true;
    }
    // Un seul « mot » : mot de passe ou jeton possibles.
    if t.is_empty() || t.chars().any(char::is_whitespace) {
        return false;
    }
    let n = t.chars().count();
    if !(8..=512).contains(&n) {
        return false;
    }
    if PREFIXES_JETON.iter().any(|p| bas.starts_with(p)) && n >= 16 {
        return true;
    }
    // Adresses, chemins, courriels, nombres, versions, couleurs : jamais des secrets.
    let lien = t.contains("://") || t.starts_with(['/', '~', '.']) || bas.starts_with("www.") || bas.starts_with("file:");
    let courriel = t.matches('@').count() == 1 && t.rsplit('@').next().is_some_and(|d| d.contains('.') && !d.ends_with('.')) && !t.starts_with('@');
    let chiffres = t.chars().all(|c| c.is_ascii_digit() || ".,:-+/ ".contains(c));
    if lien || courriel || chiffres || t.starts_with('#') {
        return false;
    }
    let (min, maj, num) = (t.chars().any(|c| c.is_lowercase()), t.chars().any(|c| c.is_uppercase()), t.chars().any(|c| c.is_ascii_digit()));
    let sym = t.chars().any(|c| c.is_ascii_punctuation() && !"-_.".contains(c));
    let classes = [min, maj, num, sym].iter().filter(|b| **b).count();
    // Mot de passe : court, au moins trois sortes de caractères, chiffres mêlés aux lettres
    // (« Paris2024 » ou « MonFichier2 » gardés : chiffres seulement à la fin).
    let chiffres_au_milieu = t.trim_end_matches(|c: char| c.is_ascii_digit()).chars().any(|c| c.is_ascii_digit());
    if n <= 64 && classes >= 3 && (chiffres_au_milieu || sym) {
        return true;
    }
    // Code de récupération ou clé de licence : majuscules et chiffres mêlés (« 7KQ2M9XW4P »).
    if (8..=40).contains(&n) && maj && num && !min && chiffres_au_milieu && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return true;
    }
    // Jeton long : 24 signes ou plus, alphabet base64 / hexadécimal, lettres et chiffres mêlés.
    let alphabet = t.chars().all(|c| c.is_ascii_alphanumeric() || "-_.+/=".contains(c));
    n >= 24 && alphabet && num && (min || maj) && chiffres_au_milieu
}

/// Un texte copié qu'on peut envoyer (ou recevoir) ; sinon la raison du protocole.
pub fn verifier_texte(t: &str) -> Result<(), &'static str> {
    if t.trim().is_empty() || t.contains('\0') {
        return Err("vide");
    }
    if t.len() > TEXTE_MAX {
        return Err("trop_long");
    }
    // Copie isolée (mot de passe, clé, jeton, code de récupération) ou secret dans un texte.
    if secret(t) || crate::souvenirs::masquer(t) != t {
        return Err("secret");
    }
    Ok(())
}

/// Pourquoi un texte n'est pas parti d'ici.
pub fn texte_refuse(r: &str) -> String {
    match r {
        "secret" => t!("Ce texte ressemble à un mot de passe, une clé ou un jeton (ou en contient un) : je ne l'envoie pas.").into(),
        "trop_long" => t!("Texte trop long : {} au plus.", taille_lisible(TEXTE_MAX as u64)),
        _ => t!("Rien à envoyer : le presse-papiers ne contient pas de texte.").into(),
    }
}

/// Pourquoi l'appareil d'en face n'a pas pris le fichier ou le texte.
pub fn raison(nom: &str, r: &Value) -> String {
    match r["raison"].as_str().unwrap_or("") {
        "coupe" => t!("« {} » n'accepte pas cet envoi (réglage coupé là-bas : Réglages → Appareils).", nom),
        "trop_gros" => t!("Trop gros pour « {} » (limite là-bas : {}).", nom, taille_lisible(r["max"].as_u64().unwrap_or(0))),
        "place" => t!("Pas assez de place libre sur « {} ».", nom),
        "secret" => t!("« {} » a refusé ce texte : il ressemble à un mot de passe, une clé ou un jeton.", nom),
        "trop_long" => t!("Texte trop long pour « {} » ({} au plus).", nom, taille_lisible(TEXTE_MAX as u64)),
        "condense" | "taille" => t!("« {} » a reçu un fichier différent de celui annoncé : il l'a effacé.", nom),
        "ecriture" => t!("« {} » n'a pas pu écrire le fichier.", nom),
        "refuse" => t!("Refusé sur « {} » (ou pas de réponse dans les 2 minutes).", nom),
        _ => t!("« {} » n'a pas pris l'envoi.", nom),
    }
}

fn ancien(nom: &str) -> String {
    t!("« {} » ne connaît pas encore cette demande (mets L Katta à jour là-bas).", nom)
}

/// Envoie un fichier ouvert (`taille` octets à lire depuis sa position, déjà au début) à
/// l'appareil `vers`, par le canal `c`. `nom` : celui montré là-bas. Rend la phrase de réussite.
pub fn envoyer_fichier<F: Flux>(c: &mut Canal<F>, vers: &str, f: &mut impl Read, nom: &str, taille: u64, somme: &str) -> Result<String, String> {
    let tr = |e: lkatta_liaison::Erreur| traduire(&e);
    c.delai(Some(ACCORD + Duration::from_secs(15)));
    c.envoyer(&json!({"type": "fichier?", "nom": nom, "taille": taille, "blake2s": somme})).map_err(tr)?;
    let r = c.recevoir().map_err(|_| t!("« {} » n'a pas répondu à temps", vers).to_string())?;
    match r["type"].as_str() {
        Some("accord") => {}
        Some("occupe") => return Err(t!("« {} » reçoit déjà un fichier d'ici, ou attend encore une réponse ; réessaie dans un moment.", vers)),
        Some("refus") => return Err(raison(vers, &r)),
        _ => return Err(ancien(vers)),
    }
    let pas = r["morceau"].as_u64().map(|n| n as usize).unwrap_or(MORCEAU).clamp(4096, MORCEAU);
    let mut tampon = vec![0u8; pas];
    let mut reste = taille;
    while reste > 0 {
        if crate::demandes::arrete() {
            let _ = c.envoyer(&json!({"type": "annule"}));
            return Err(crate::demandes::ARRETE.into());
        }
        let voulu = pas.min(usize::try_from(reste).unwrap_or(pas));
        let n = f.read(&mut tampon[..voulu]).map_err(|e| e.to_string())?;
        if n == 0 {
            let _ = c.envoyer(&json!({"type": "annule"}));
            return Err(t!("{} a changé pendant l'envoi : rien n'est gardé là-bas.", nom));
        }
        if c.envoyer(&json!({"type": "morceau", "octets": B64.encode(&tampon[..n])})).is_err() {
            // Coupé en route : l'appareil d'en face a peut-être dit pourquoi.
            c.delai(Some(Duration::from_secs(2)));
            return Err(c.recevoir().ok().filter(|r| r["type"] == "erreur").map(|r| raison(vers, &r)).unwrap_or_else(|| t!("Envoi vers « {} » interrompu : rien n'est gardé là-bas.", vers)));
        }
        reste -= n as u64;
    }
    c.envoyer(&json!({"type": "fin"})).map_err(tr)?;
    c.delai(Some(SILENCE));
    let r = c.recevoir().map_err(|_| t!("Envoi vers « {} » interrompu : rien n'est gardé là-bas.", vers).to_string())?;
    if r["type"] != "recu" {
        return Err(raison(vers, &r));
    }
    let final_ = r["nom"].as_str().map(nom_sur).unwrap_or_else(|| nom.to_string());
    Ok(t!("« {} » a reçu {} ({}).", vers, final_, taille_lisible(taille)))
}

// --- Réception d'un fichier (après l'accord de la personne) -------------------------------------

/// Chemin libre : `rapport.pdf`, sinon `rapport (2).pdf`… (un lien cassé compte comme pris).
pub fn chemin_libre(dossier: &Path, nom: &str) -> PathBuf {
    let pris = |p: &Path| p.symlink_metadata().is_ok();
    let p = dossier.join(nom);
    if !pris(&p) {
        return p;
    }
    let (base, ext) = match nom.rsplit_once('.') {
        Some((b, e)) if !b.is_empty() => (b.to_string(), format!(".{e}")),
        _ => (nom.to_string(), String::new()),
    };
    (2..10_000).map(|i| dossier.join(format!("{base} ({i}){ext}"))).find(|p| !pris(p)).unwrap_or(p)
}

/// Efface le fichier partiel si la réception n'aboutit pas (refus, coupure, délai, erreur).
struct Partiel {
    chemin: PathBuf,
    garde: bool,
}

impl Drop for Partiel {
    fn drop(&mut self) {
        if !self.garde {
            let _ = std::fs::remove_file(&self.chemin);
        }
    }
}

/// Échec d'une réception : raison (pour l'autre appareil) ; `suite` : le canal est encore en
/// phase (l'erreur est vue à la fin), on peut continuer à l'écouter.
#[derive(Debug)]
pub struct Echec {
    pub raison: &'static str,
    pub suite: bool,
}

fn echec(raison: &'static str) -> Echec {
    Echec { raison, suite: false }
}

/// Le dossier de réception : créé au besoin, jamais un lien vers ailleurs.
pub fn preparer(dossier: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dossier)?;
    let m = dossier.symlink_metadata()?;
    if m.file_type().is_symlink() || !m.is_dir() {
        return Err(std::io::Error::other("le dossier de réception n'est pas un vrai dossier"));
    }
    Ok(())
}

/// Fichier partiel neuf (`nom.part`, jamais un fichier existant ni un lien), droits 644.
fn creer_partiel(dossier: &Path, nom: &str) -> std::io::Result<(std::fs::File, PathBuf)> {
    use std::os::unix::fs::OpenOptionsExt as _;
    let mut dernier = None;
    for _ in 0..20 {
        let p = chemin_libre(dossier, &format!("{nom}.part"));
        match std::fs::OpenOptions::new().write(true).create_new(true).mode(0o644).open(&p) {
            Ok(f) => return Ok((f, p)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => dernier = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(dernier.unwrap_or_else(|| std::io::Error::other("pas de nom libre")))
}

/// Pose le fichier fini sous un nom libre, sans jamais écraser (lien dur : échoue si le nom
/// est pris ; renommage seulement sur un disque sans liens durs, le nom venant d'être vu libre).
pub fn poser(partiel: &Path, dossier: &Path, nom: &str) -> std::io::Result<PathBuf> {
    for _ in 0..50 {
        let cible = chemin_libre(dossier, nom);
        match std::fs::hard_link(partiel, &cible) {
            Ok(()) => {
                let _ = std::fs::remove_file(partiel);
                return Ok(cible);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => {
                std::fs::rename(partiel, &cible)?;
                return Ok(cible);
            }
        }
    }
    Err(std::io::Error::other("pas de nom libre"))
}

/// Après l'accord de la personne : dit `accord` à l'appareil d'en face, reçoit les morceaux dans
/// un fichier partiel de `dossier`, vérifie (jamais plus que `taille`, condensé `somme`), puis
/// pose le fichier sous `nom` (ou un nom libre), jamais exécutable. `silence` : attente la plus
/// longue entre deux morceaux. Rien ne reste en cas d'échec.
pub fn recevoir_fichier<F: Flux>(c: &mut Canal<F>, dossier: &Path, nom: &str, taille: u64, somme: &str, silence: Duration) -> Result<PathBuf, Echec> {
    use std::io::Write as _;
    use std::os::unix::fs::PermissionsExt as _;
    preparer(dossier).map_err(|_| echec("ecriture"))?;
    let (mut f, chemin) = creer_partiel(dossier, nom).map_err(|_| echec("ecriture"))?;
    let mut partiel = Partiel { chemin, garde: false };
    // L'accord ne part qu'une fois le fichier partiel créé : sinon rien n'est envoyé pour rien.
    c.envoyer(&json!({"type": "accord", "morceau": MORCEAU})).map_err(|_| echec("coupure"))?;
    c.delai(Some(silence));
    let mut h = Blake2s256::new();
    let mut recu = 0u64;
    loop {
        let m = c.recevoir().map_err(|_| echec("coupure"))?;
        match m["type"].as_str() {
            Some("morceau") => {
                let o = m["octets"].as_str().and_then(|o| B64.decode(o).ok()).ok_or_else(|| echec("taille"))?;
                // Jamais plus que la taille annoncée et acceptée.
                if o.is_empty() || recu + o.len() as u64 > taille {
                    return Err(echec("taille"));
                }
                f.write_all(&o).map_err(|_| echec("ecriture"))?;
                h.update(&o);
                recu += o.len() as u64;
            }
            Some("fin") => break,
            _ => return Err(echec("annule")),
        }
    }
    if recu != taille {
        return Err(Echec { raison: "taille", suite: true });
    }
    if !hexa(&h.finalize()).eq_ignore_ascii_case(somme) {
        return Err(Echec { raison: "condense", suite: true });
    }
    f.sync_all().map_err(|_| Echec { raison: "ecriture", suite: true })?;
    // Jamais exécutable, quel que soit le masque de création.
    f.set_permissions(std::fs::Permissions::from_mode(0o644)).map_err(|_| Echec { raison: "ecriture", suite: true })?;
    drop(f);
    let fini = poser(&partiel.chemin, dossier, nom).map_err(|_| Echec { raison: "ecriture", suite: true })?;
    partiel.garde = true;
    Ok(fini)
}

/// Envoie un texte copié (vérifié ici d'abord) à l'appareil `vers`, par le canal `c`.
pub fn envoyer_texte<F: Flux>(c: &mut Canal<F>, vers: &str, texte: &str) -> Result<String, String> {
    verifier_texte(texte).map_err(texte_refuse)?;
    c.delai(Some(Duration::from_secs(15)));
    c.envoyer(&json!({"type": "texte", "texte": texte})).map_err(|e| traduire(&e))?;
    let r = c.recevoir().map_err(|_| t!("« {} » n'a pas répondu à temps", vers).to_string())?;
    match r["type"].as_str() {
        Some("recu") => Ok(t!("Texte envoyé à « {} » : « {} »", vers, apercu(texte, 80).replace('\n', " "))),
        Some("refus") => Err(raison(vers, &r)),
        _ => Err(ancien(vers)),
    }
}

// --- Colis : ce qu'un ordinateur garde pour un appareil qui n'écoute pas ----------------------

/// Plus gros fichier qu'une tablette accepte d'un ordinateur lié.
pub const COLIS_MAX: u64 = 2 << 30;

/// Un envoi gardé par un ordinateur pour une tablette (elle n'ouvre aucun port : elle vient le
/// chercher, `colis`). Un texte voyage dans la liste ; un fichier seulement après l'accord de
/// la personne devant la tablette (`prendre`), ou il est laissé (`laisser`).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct Colis {
    pub id: String,
    /// « texte » ou « fichier ».
    pub genre: String,
    #[serde(default)]
    pub texte: String,
    #[serde(default)]
    pub nom: String,
    #[serde(default)]
    pub taille: u64,
    /// Heure du dépôt (secondes Unix).
    pub quand: i64,
}

/// Côté tablette : ce que l'ordinateur garde pour elle. Les textes sont rendus (et l'ordinateur
/// les oublie) ; les fichiers restent là-bas jusqu'à `prendre` ou `laisser`. Un ordinateur qui
/// ne connaît pas encore `colis` rend une liste vide.
pub fn colis<F: Flux>(c: &mut Canal<F>) -> Result<Vec<Colis>, String> {
    c.delai(Some(Duration::from_secs(15)));
    c.envoyer(&json!({"type": "colis"})).map_err(|e| traduire(&e))?;
    let r = c.recevoir().map_err(|e| traduire(&e))?;
    if r["type"] != "colis" {
        return Ok(vec![]);
    }
    let liste: Vec<Colis> = serde_json::from_value(r["liste"].clone()).unwrap_or_default();
    // Jamais un secret, même venu d'un ordinateur lié : un texte refusé est oublié là-bas aussi.
    let liste: Vec<Colis> = liste.into_iter().filter(|x| x.genre != "texte" || verifier_texte(&x.texte).is_ok()).collect();
    let ids: Vec<&str> = r["liste"].as_array().into_iter().flatten().filter(|x| x["genre"] == "texte").filter_map(|x| x["id"].as_str()).collect();
    c.envoyer(&json!({"type": "recu", "ids": ids})).map_err(|e| traduire(&e))?;
    Ok(liste)
}

/// Côté tablette : la personne a refusé ce fichier ; l'ordinateur l'oublie.
pub fn laisser<F: Flux>(c: &mut Canal<F>, id: &str) -> Result<(), String> {
    c.delai(Some(Duration::from_secs(15)));
    c.envoyer(&json!({"type": "laisser", "id": id})).map_err(|e| traduire(&e))?;
    c.recevoir().map(|_| ()).map_err(|e| traduire(&e))
}

/// Côté tablette, après l'accord de la personne : demande le fichier `id` à l'ordinateur `de`,
/// le reçoit et le vérifie dans `dossier` (`max` octets au plus). Rend son chemin.
pub fn prendre<F: Flux>(c: &mut Canal<F>, de: &str, id: &str, dossier: &Path, max: u64) -> Result<PathBuf, String> {
    c.delai(Some(SILENCE));
    c.envoyer(&json!({"type": "prendre", "id": id})).map_err(|e| traduire(&e))?;
    let m = c.recevoir().map_err(|_| t!("« {} » n'a pas répondu à temps", de).to_string())?;
    if m["type"] == "refus" {
        return Err(match m["raison"].as_str() {
            Some("introuvable") => t!("« {} » ne le propose plus (gardé 12 h au plus, ou déjà pris).", de),
            Some("change") => t!("Le fichier a changé ou disparu sur « {} » depuis l'envoi : rien n'est reçu.", de),
            _ => raison(de, &m),
        });
    }
    let (Some(brut), Some(taille), Some(somme)) = (m["nom"].as_str(), m["taille"].as_u64(), m["blake2s"].as_str()) else {
        let _ = c.envoyer(&json!({"type": "refus", "raison": "illisible"}));
        return Err(ancien(de));
    };
    if somme.len() != 64 || !somme.chars().all(|x| x.is_ascii_hexdigit()) {
        let _ = c.envoyer(&json!({"type": "refus", "raison": "illisible"}));
        return Err(ancien(de));
    }
    if taille > max {
        let _ = c.envoyer(&json!({"type": "refus", "raison": "trop_gros", "max": max}));
        return Err(t!("Trop gros pour cet appareil ({} au plus).", taille_lisible(max)));
    }
    let nom = nom_sur(brut);
    match recevoir_fichier(c, dossier, &nom, taille, somme, SILENCE) {
        Ok(p) => {
            let fini = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let _ = c.envoyer(&json!({"type": "recu", "nom": fini}));
            Ok(p)
        }
        Err(e) => {
            let _ = c.envoyer(&json!({"type": "erreur", "raison": e.raison}));
            Err(match e.raison {
                "condense" | "taille" => t!("Fichier différent de celui annoncé par « {} » : effacé.", de),
                "ecriture" => t!("Je n'ai pas pu écrire le fichier ici (place ?).").into(),
                _ => t!("Réception depuis « {} » interrompue : rien n'est gardé.", de),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tailles_et_textes() {
        assert_eq!(taille_lisible(1), "1 Ko");
        assert_eq!(taille_lisible(5 << 20), "5,0 Mo");
        assert_eq!(verifier_texte("  "), Err("vide"));
        assert_eq!(verifier_texte("Kx9#mP2q!"), Err("secret"));
        assert_eq!(verifier_texte("Rendez-vous à 15 h devant la gare"), Ok(()));
        assert_eq!(condense(&mut &b""[..]).unwrap(), "69217a3079908094e11121d042354a7c1f55b6482ca1a51e1b250dfd1ed0eef9");
    }
}

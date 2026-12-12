//! Section Code sur les fichiers de cette tablette (bloc A5 ; docs/ANDROID.md).
//!
//! Choix d'Antsa (2026-12-12) : l'app demande « l'accès à tous les fichiers » d'Android, et le
//! maki se limite lui-même, par ce module, au dossier du projet choisi par la personne
//! (`Dossier.java`, sélecteur de dossier d'Android). Chaque chemin est résolu (liens compris)
//! puis comparé au dossier du projet : tout ce qui en sort est refusé. Lire et lister sont
//! libres dans le projet ; créer, remplacer, modifier, déplacer ou supprimer un fichier est
//! demandé à la personne à chaque fois, et l'ancienne version est gardée dans le dossier privé
//! de l'app (`anciennes/`). Aucun programme n'est lancé : Android n'en a pas pour nous.

use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use lkatta_coeur::brain::{Event, Host};
use lkatta_coeur::paths;
use serde_json::{Value, json};

/// Android donne-t-il l'accès aux fichiers ? (Java le dit à chaque retour à l'écran.)
static ACCES: AtomicBool = AtomicBool::new(false);

pub fn acces() -> bool {
    ACCES.load(Ordering::SeqCst)
}

pub fn regler_acces(oui: bool) {
    ACCES.store(oui, Ordering::SeqCst);
}

/// Texte lu au plus dans un fichier.
const LECTURE_MAX: usize = 16_000;
/// Taille d'un fichier écrit au plus.
const ECRITURE_MAX: usize = 1_000_000;
/// Dossiers sautés par les recherches.
const SAUTES: [&str; 6] = [".git", "node_modules", "target", "build", ".gradle", "__pycache__"];

/// Outils proposés au modèle, dans un projet de cette tablette seulement.
pub const NOMS: [&str; 9] = ["lister_dossier", "lire_fichier", "chercher_fichiers", "chercher_texte", "creer_fichier", "modifier_fichier", "creer_dossier", "deplacer", "supprimer"];

/// Chemin d'un dossier de cette tablette (stockage partagé ou carte SD), pas de l'ordinateur.
pub fn est_local(dossier: &str) -> bool {
    dossier.starts_with("/storage/") || dossier == "/sdcard" || dossier.starts_with("/sdcard/")
}

/// Un dossier choisi peut-il servir de projet ? Pas la racine d'un stockage entier, pas les
/// dossiers des autres applis (`Android/data`, `Android/obb`).
pub fn projet_valide(dossier: &str) -> Result<String, String> {
    let d = dossier.trim().trim_end_matches('/');
    if !est_local(d) || d.split('/').any(|x| x == "..") {
        return Err(t!("Ce dossier n'est pas sur cette tablette.").into());
    }
    let parties: Vec<&str> = d.split('/').filter(|x| !x.is_empty()).collect();
    // /storage/emulated/0, /storage/XXXX-XXXX, /sdcard : tout le stockage.
    let racine = match parties.first() {
        Some(&"sdcard") => parties.len() <= 1,
        _ if parties.get(1) == Some(&"emulated") => parties.len() <= 3,
        _ => parties.len() <= 2,
    };
    if racine {
        return Err(t!("Choisis un dossier de projet, pas tout le stockage de la tablette.").into());
    }
    if d.contains("/Android/data") || d.contains("/Android/obb") || d.ends_with("/Android") {
        return Err(t!("Ce dossier appartient aux autres applis : choisis un dossier à toi.").into());
    }
    Ok(d.to_string())
}

/// Schémas des outils (format OpenAI), seulement si le fil travaille dans un projet d'ici.
pub fn schemas() -> Value {
    if !paths::projet().is_some_and(|p| est_local(&p.to_string_lossy())) {
        return json!([]);
    }
    schemas_tous()
}

fn outil(nom: &str, desc: &str, props: Value, requis: &[&str]) -> Value {
    json!({"type": "function", "function": {"name": nom, "description": desc, "parameters": {"type": "object", "properties": props, "required": requis}}})
}

fn s(desc: &str) -> Value {
    json!({"type": "string", "description": desc})
}

fn schemas_tous() -> Value {
    json!([
        outil("lister_dossier", "Liste un dossier du projet (taille, date). Chemin relatif au projet ; vide : le projet.", json!({"chemin": s("dossier, relatif au projet")}), &[]),
        outil("lire_fichier", "Lit un fichier texte du projet (à partir d'une ligne si besoin).", json!({"chemin": s("fichier, relatif au projet"), "ligne": {"type": "integer", "description": "première ligne lue (1 par défaut)"}}), &["chemin"]),
        outil("chercher_fichiers", "Cherche des fichiers ou dossiers du projet par nom (motif insensible à la casse, * accepté).", json!({"motif": s("ex. « *.md » ou « notes »")}), &["motif"]),
        outil("chercher_texte", "Cherche les lignes des fichiers texte du projet qui contiennent un texte.", json!({"texte": s("texte recherché")}), &["texte"]),
        outil("creer_fichier", "Crée (ou remplace si ecraser) un fichier texte du projet. La personne confirme ; l'ancienne version est gardée.", json!({"chemin": s("fichier, relatif au projet"), "contenu": s("contenu complet"), "ecraser": {"type": "boolean"}}), &["chemin", "contenu"]),
        outil("modifier_fichier", "Remplace un passage exact (une seule fois dans le fichier) par un autre. La personne confirme ; l'ancienne version est gardée.", json!({"chemin": s("fichier, relatif au projet"), "ancien": s("passage exact à remplacer"), "nouveau": s("nouveau passage")}), &["chemin", "ancien", "nouveau"]),
        outil("creer_dossier", "Crée un dossier dans le projet.", json!({"chemin": s("dossier, relatif au projet")}), &["chemin"]),
        outil("deplacer", "Déplace ou renomme un fichier ou un dossier dans le projet (jamais par-dessus un autre). La personne confirme.", json!({"de": s("chemin actuel"), "vers": s("nouveau chemin")}), &["de", "vers"]),
        outil("supprimer", "Supprime un fichier du projet (pas un dossier). La personne confirme ; une copie est gardée.", json!({"chemin": s("fichier, relatif au projet")}), &["chemin"]),
    ])
}

/// Consignes du côté Code sur cette tablette.
pub fn consignes() -> String {
    match paths::projet().filter(|p| est_local(&p.to_string_lossy())) {
        Some(p) => format!(
            "\nSection Code de cette tablette : tu travailles dans le dossier {} avec les outils de fichiers (lister, lire, chercher, créer, modifier, déplacer, supprimer). \
             Chemins relatifs à ce dossier ; tout ce qui en sort est refusé. Aucune commande ni programme ne peut être lancé ici. \
             Chaque changement est confirmé par la personne : annonce d'abord ton plan en une ou deux lignes, puis fais-le, puis résume ce qui a changé.",
            p.display()
        ),
        None => String::new(),
    }
}

/// Exécute un outil ; `None` si ce n'est pas un des nôtres.
pub fn executer(nom: &str, a: &Value, host: &mut dyn Host) -> Option<String> {
    if !NOMS.contains(&nom) {
        return None;
    }
    let arg = |k: &str| a.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let quoi = match nom {
        "lister_dossier" | "lire_fichier" => t!("je lis {}", if arg("chemin").is_empty() { ".".into() } else { arg("chemin") }),
        "chercher_fichiers" => t!("je cherche « {} »", arg("motif")),
        "chercher_texte" => t!("je cherche « {} »", arg("texte")),
        "creer_fichier" => t!("j'écris {}", arg("chemin")),
        "modifier_fichier" => t!("je modifie {}", arg("chemin")),
        "creer_dossier" => t!("je crée le dossier {}", arg("chemin")),
        "deplacer" => t!("je déplace {}", arg("de")),
        _ => t!("je supprime {}", arg("chemin")),
    };
    host.event(Event::Tool(nom.to_string(), quoi));
    let r = match nom {
        "lister_dossier" => lister(&arg("chemin")),
        "lire_fichier" => lire(&arg("chemin"), a.get("ligne").and_then(Value::as_u64).unwrap_or(1) as usize),
        "chercher_fichiers" => chercher_noms(&arg("motif")),
        "chercher_texte" => chercher_texte(&arg("texte")),
        "creer_fichier" => creer(&arg("chemin"), &arg("contenu"), a.get("ecraser").and_then(Value::as_bool).unwrap_or(false), host),
        "modifier_fichier" => modifier(&arg("chemin"), &arg("ancien"), &arg("nouveau"), host),
        "creer_dossier" => dans_projet(&arg("chemin")).and_then(|p| std::fs::create_dir_all(&p).map(|_| format!("Dossier créé : {}", relatif(&p))).map_err(|e| erreur(&e))),
        "deplacer" => deplacer(&arg("de"), &arg("vers"), host),
        _ => supprimer(&arg("chemin"), host),
    };
    Some(r.unwrap_or_else(|e| format!("ERREUR : {e}")))
}

/// Racine du projet de ce fil, résolue.
fn racine() -> Result<PathBuf, String> {
    let p = paths::projet().ok_or("aucun dossier de projet choisi")?;
    p.canonicalize().map_err(|e| format!("{} : {}", p.display(), erreur(&e)))
}

/// Résout un chemin (relatif au projet, ou absolu) et refuse ce qui sort du projet, liens
/// symboliques compris. Le chemin rendu n'existe pas forcément.
fn dans_projet(chemin: &str) -> Result<PathBuf, String> {
    let racine = racine()?;
    let c = chemin.trim();
    let c = if c.is_empty() { "." } else { c };
    if c.starts_with('~') {
        // « ~ » n'a pas de sens ici (ce serait le dossier privé de l'app).
        return Err(format!("REFUSÉ : {chemin} : donne un chemin relatif au dossier du projet."));
    }
    let brut = if Path::new(c).is_absolute() { PathBuf::from(c) } else { racine.join(c) };
    let mut net = PathBuf::new();
    for x in brut.components() {
        match x {
            Component::ParentDir => {
                net.pop();
            }
            Component::CurDir => {}
            autre => net.push(autre),
        }
    }
    // La partie qui existe est résolue (liens compris), le reste y est ajouté tel quel.
    let mut base = net.clone();
    let mut reste = vec![];
    while std::fs::symlink_metadata(&base).is_err() {
        match base.file_name() {
            Some(n) => reste.push(n.to_owned()),
            None => break,
        }
        if !base.pop() {
            break;
        }
    }
    let mut reel = base.canonicalize().map_err(|e| erreur(&e))?;
    for r in reste.iter().rev() {
        reel.push(r);
    }
    if !reel.starts_with(&racine) {
        return Err(format!("REFUSÉ : {chemin} est hors du dossier du projet ({}).", racine.display()));
    }
    Ok(reel)
}

/// Chemin montré : relatif au projet.
fn relatif(p: &Path) -> String {
    match racine().ok().and_then(|r| p.strip_prefix(&r).ok().map(Path::to_path_buf)) {
        Some(r) if r.as_os_str().is_empty() => ".".into(),
        Some(r) => r.display().to_string(),
        None => p.display().to_string(),
    }
}

fn erreur(e: &std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::PermissionDenied && !acces() {
        return t!("Android refuse l'accès aux fichiers : accorde « l'accès à tous les fichiers » à L Katta (Réglages › Toi).").into();
    }
    e.to_string()
}

fn humain(b: u64) -> String {
    match b {
        0..1024 => format!("{b} o"),
        1024..1_048_576 => format!("{:.0} Ko", b as f64 / 1024.0),
        _ => format!("{:.1} Mo", b as f64 / 1_048_576.0),
    }
}

fn lister(chemin: &str) -> Result<String, String> {
    let p = dans_projet(chemin)?;
    let mut lignes = vec![];
    for e in std::fs::read_dir(&p).map_err(|e| erreur(&e))?.flatten() {
        let md = e.metadata().ok();
        let dossier = md.as_ref().is_some_and(|m| m.is_dir());
        let taille = md.as_ref().map_or(0, |m| m.len());
        let date = md.and_then(|m| m.modified().ok()).map(|t| chrono::DateTime::<chrono::Local>::from(t).format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default();
        lignes.push((dossier, e.file_name().to_string_lossy().into_owned(), taille, date));
    }
    lignes.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.to_lowercase().cmp(&b.1.to_lowercase())));
    if lignes.is_empty() {
        return Ok(format!("{} est vide.", relatif(&p)));
    }
    Ok(lignes.iter().take(200).map(|(d, n, t, j)| if *d { format!("📁 {n}/  {j}") } else { format!("   {n}  {}  {j}", humain(*t)) }).collect::<Vec<_>>().join("\n"))
}

fn lire_texte(p: &Path) -> Result<String, String> {
    let octets = std::fs::read(p).map_err(|e| erreur(&e))?;
    if octets.iter().take(4096).any(|b| *b == 0) {
        return Err(format!("{} est un fichier binaire.", relatif(p)));
    }
    Ok(String::from_utf8_lossy(&octets).into_owned())
}

fn lire(chemin: &str, ligne: usize) -> Result<String, String> {
    let p = dans_projet(chemin)?;
    let t = lire_texte(&p)?;
    let total = t.lines().count();
    let debut = ligne.max(1);
    let mut sortie = String::new();
    let mut fin = debut - 1;
    for (i, l) in t.lines().enumerate().skip(debut - 1) {
        if sortie.len() + l.len() > LECTURE_MAX {
            break;
        }
        sortie.push_str(l);
        sortie.push('\n');
        fin = i + 1;
    }
    if fin < total {
        sortie.push_str(&format!("…(lignes {debut} à {fin} sur {total} ; lire_fichier avec ligne={} pour la suite)", fin + 1));
    }
    Ok(sortie)
}

/// Parcourt le projet (sans les dossiers lourds ni cachés), au plus 8 s et 5 000 entrées.
fn parcourir(mut f: impl FnMut(&Path, bool) -> bool) -> Result<(), String> {
    let racine = racine()?;
    let t0 = Instant::now();
    let mut pile = vec![racine];
    let mut vus = 0;
    while let Some(d) = pile.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            vus += 1;
            if vus > 5000 || t0.elapsed() > Duration::from_secs(8) || lkatta_coeur::demandes::arrete() {
                return Ok(());
            }
            let n = e.file_name().to_string_lossy().into_owned();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() && (SAUTES.contains(&n.as_str()) || n.starts_with('.')) {
                continue;
            }
            if !f(&e.path(), ft.is_dir()) {
                return Ok(());
            }
            if ft.is_dir() {
                pile.push(e.path());
            }
        }
    }
    Ok(())
}

fn joker(motif: &str, nom: &str) -> bool {
    let (m, n) = (motif.to_lowercase(), nom.to_lowercase());
    if !m.contains('*') {
        return n.contains(&m);
    }
    let parts: Vec<&str> = m.split('*').collect();
    let mut pos = 0;
    for (i, p) in parts.iter().enumerate() {
        if p.is_empty() {
            continue;
        }
        if i == 0 {
            if !n.starts_with(p) {
                return false;
            }
            pos = p.len();
        } else if let Some(j) = n[pos..].find(p) {
            pos += j + p.len();
        } else {
            return false;
        }
    }
    parts.last().is_none_or(|l| l.is_empty() || n.ends_with(l))
}

fn chercher_noms(motif: &str) -> Result<String, String> {
    if motif.trim().is_empty() {
        return Err("motif vide".into());
    }
    let mut trouves = vec![];
    parcourir(|p, dossier| {
        if p.file_name().is_some_and(|n| joker(motif, &n.to_string_lossy())) {
            trouves.push(format!("{}{}", if dossier { "📁 " } else { "" }, relatif(p)));
        }
        trouves.len() < 60
    })?;
    Ok(if trouves.is_empty() { format!("Rien trouvé pour « {motif} » dans le projet.") } else { trouves.join("\n") })
}

fn chercher_texte(texte: &str) -> Result<String, String> {
    if texte.trim().is_empty() {
        return Err("texte vide".into());
    }
    let cherche = texte.to_lowercase();
    let mut trouves = vec![];
    parcourir(|p, dossier| {
        if dossier || std::fs::metadata(p).map_or(true, |m| m.len() > 2_000_000) {
            return true;
        }
        if let Ok(t) = lire_texte(p) {
            for (i, l) in t.lines().enumerate() {
                if l.to_lowercase().contains(&cherche) {
                    trouves.push(format!("{}:{}: {}", relatif(p), i + 1, l.trim().chars().take(160).collect::<String>()));
                    if trouves.len() >= 60 {
                        return false;
                    }
                }
            }
        }
        true
    })?;
    Ok(if trouves.is_empty() { format!("Aucune ligne ne contient « {texte} ».") } else { trouves.join("\n") })
}

/// Montre un texte long en abrégé dans une demande d'accord.
fn apercu(t: &str, max: usize) -> String {
    if t.chars().count() <= max { t.to_string() } else { format!("{}\n…", t.chars().take(max).collect::<String>()) }
}

/// Garde l'ancienne version d'un fichier dans le dossier privé de l'app ; rend son nom.
fn garder(p: &Path) -> Option<String> {
    let d = paths::data_dir().join("anciennes");
    std::fs::create_dir_all(&d).ok()?;
    let nom = format!("{}-{}", chrono::Local::now().format("%Y%m%d-%H%M%S"), p.file_name()?.to_string_lossy());
    std::fs::copy(p, d.join(&nom)).ok()?;
    Some(nom)
}

fn creer(chemin: &str, contenu: &str, ecraser: bool, host: &mut dyn Host) -> Result<String, String> {
    if contenu.len() > ECRITURE_MAX {
        return Err("contenu trop long (1 Mo au plus)".into());
    }
    let p = dans_projet(chemin)?;
    let existe = p.exists();
    if existe && p.is_dir() {
        return Err(format!("{} est un dossier.", relatif(&p)));
    }
    if existe && !ecraser {
        return Err(format!("{} existe déjà (ecraser=true pour le remplacer).", relatif(&p)));
    }
    let (r, n) = (relatif(&p), contenu.lines().count());
    let q = if existe { t!("Remplacer le fichier {} ({} lignes) ?", r, n) } else { t!("Créer le fichier {} ({} lignes) ?", r, n) };
    if !host.confirm(&format!("{q}\n\n{}", apercu(contenu, 2500))) {
        return Ok("Refusé par la personne.".into());
    }
    let garde = if existe { garder(&p) } else { None };
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| erreur(&e))?;
    }
    std::fs::write(&p, contenu).map_err(|e| erreur(&e))?;
    Ok(match garde {
        Some(g) => format!("Fichier écrit : {r} (ancienne version gardée : {g})"),
        None => format!("Fichier écrit : {r}"),
    })
}

fn modifier(chemin: &str, ancien: &str, nouveau: &str, host: &mut dyn Host) -> Result<String, String> {
    if ancien.is_empty() {
        return Err("passage « ancien » vide".into());
    }
    let p = dans_projet(chemin)?;
    let t = lire_texte(&p)?;
    match t.matches(ancien).count() {
        0 => return Err(format!("passage introuvable dans {} (relis le fichier).", relatif(&p))),
        1 => {}
        n => return Err(format!("passage présent {n} fois dans {} : donne un passage plus long.", relatif(&p))),
    }
    let r = relatif(&p);
    let q = t!("Modifier le fichier {} ?", r);
    if !host.confirm(&format!("{q}\n\n− {}\n\n+ {}", apercu(ancien, 1200), apercu(nouveau, 1200))) {
        return Ok("Refusé par la personne.".into());
    }
    let garde = garder(&p);
    std::fs::write(&p, t.replacen(ancien, nouveau, 1)).map_err(|e| erreur(&e))?;
    Ok(match garde {
        Some(g) => format!("Fichier modifié : {r} (ancienne version gardée : {g})"),
        None => format!("Fichier modifié : {r}"),
    })
}

fn deplacer(de: &str, vers: &str, host: &mut dyn Host) -> Result<String, String> {
    let (a, b) = (dans_projet(de)?, dans_projet(vers)?);
    if !a.exists() {
        return Err(format!("{} n'existe pas.", relatif(&a)));
    }
    if a == racine()? {
        return Err("REFUSÉ : le dossier du projet lui-même ne se déplace pas.".into());
    }
    if b.exists() {
        return Err(format!("{} existe déjà : rien n'est remplacé.", relatif(&b)));
    }
    let (ra, rb) = (relatif(&a), relatif(&b));
    if !host.confirm(&t!("Déplacer {} vers {} ?", ra, rb)) {
        return Ok("Refusé par la personne.".into());
    }
    if let Some(d) = b.parent() {
        std::fs::create_dir_all(d).map_err(|e| erreur(&e))?;
    }
    std::fs::rename(&a, &b).map_err(|e| erreur(&e))?;
    Ok(format!("Déplacé : {ra} → {rb}"))
}

fn supprimer(chemin: &str, host: &mut dyn Host) -> Result<String, String> {
    let p = dans_projet(chemin)?;
    let md = std::fs::symlink_metadata(&p).map_err(|e| erreur(&e))?;
    if md.is_dir() {
        return Err("REFUSÉ : je ne supprime pas de dossier ; supprime ses fichiers un par un, ou fais-le toi-même.".into());
    }
    let r = relatif(&p);
    if !host.confirm(&t!("Supprimer le fichier {} ({}) ?", r, humain(md.len()))) {
        return Ok("Refusé par la personne.".into());
    }
    let garde = garder(&p);
    std::fs::remove_file(&p).map_err(|e| erreur(&e))?;
    Ok(match garde {
        Some(g) => format!("Supprimé : {r} (copie gardée : {g})"),
        None => format!("Supprimé : {r}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rep(bool, Vec<String>);
    impl Host for Rep {
        fn confirm(&mut self, q: &str) -> bool {
            self.1.push(q.to_string());
            self.0
        }
        fn event(&mut self, _: Event) {}
    }

    fn projet() -> (PathBuf, PathBuf) {
        crate::essai::hote();
        let base = std::env::temp_dir().join(format!("lkatta-fichiers-{}-{}", std::process::id(), fastrand::u32(..)));
        let p = base.join("projet");
        std::fs::create_dir_all(p.join("src")).unwrap();
        std::fs::write(p.join("src/a.txt"), "un\ndeux\ntrois\n").unwrap();
        std::fs::write(base.join("dehors.txt"), "secret").unwrap();
        paths::set_travail(Some(p.clone()));
        (base, p)
    }

    #[test]
    fn local_ou_ordinateur() {
        assert!(est_local("/storage/emulated/0/Documents/x"));
        assert!(est_local("/sdcard/Documents"));
        assert!(!est_local("~/GitHub/x"));
        assert!(!est_local("/home/a/x"));
        assert!(projet_valide("/storage/emulated/0/Documents/notes/").is_ok_and(|d| d == "/storage/emulated/0/Documents/notes"));
        assert!(projet_valide("/storage/emulated/0").is_err());
        assert!(projet_valide("/storage/1234-ABCD").is_err());
        assert!(projet_valide("/storage/1234-ABCD/cours").is_ok());
        assert!(projet_valide("/sdcard").is_err());
        assert!(projet_valide("/storage/emulated/0/Android/data/x").is_err());
        assert!(projet_valide("/storage/emulated/0/a/../..").is_err());
        assert!(projet_valide("~/projet").is_err());
    }

    #[test]
    fn reste_dans_le_projet() {
        let (base, p) = projet();
        let mut h = Rep(true, vec![]);
        let e = |n: &str, a: Value, h: &mut Rep| executer(n, &a, h).unwrap();
        assert!(e("lire_fichier", json!({"chemin": "src/a.txt"}), &mut h).starts_with("un\ndeux"));
        assert!(e("lire_fichier", json!({"chemin": "src/a.txt", "ligne": 3}), &mut h).starts_with("trois"));
        for c in ["../dehors.txt", "src/../../dehors.txt", base.join("dehors.txt").to_str().unwrap(), "~/x"] {
            assert!(e("lire_fichier", json!({"chemin": c}), &mut h).contains("REFUSÉ"), "{c}");
        }
        assert!(e("creer_fichier", json!({"chemin": "../neuf.txt", "contenu": "x"}), &mut h).contains("REFUSÉ"));
        assert!(!base.join("neuf.txt").exists());
        // Un lien qui mène dehors est refusé aussi.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(base.join("dehors.txt"), p.join("lien")).unwrap();
            assert!(e("lire_fichier", json!({"chemin": "lien"}), &mut h).contains("REFUSÉ"));
            std::os::unix::fs::symlink(&base, p.join("haut")).unwrap();
            assert!(e("creer_fichier", json!({"chemin": "haut/x.txt", "contenu": "x"}), &mut h).contains("REFUSÉ"));
            assert!(!base.join("x.txt").exists());
        }
        assert!(h.1.is_empty(), "rien de refusé ne doit être demandé : {:?}", h.1);
        assert!(e("lister_dossier", json!({}), &mut h).contains("📁 src/"));
        assert!(e("chercher_fichiers", json!({"motif": "*.TXT"}), &mut h).contains("src/a.txt"));
        assert!(e("chercher_texte", json!({"texte": "DEUX"}), &mut h).contains("src/a.txt:2: deux"));
        assert!(executer("commande", &json!({}), &mut h).is_none());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn chaque_changement_est_demande() {
        let (base, p) = projet();
        let e = |n: &str, a: Value, h: &mut Rep| executer(n, &a, h).unwrap();
        let mut non = Rep(false, vec![]);
        assert!(e("creer_fichier", json!({"chemin": "b.md", "contenu": "# B"}), &mut non).contains("Refusé"));
        assert!(e("modifier_fichier", json!({"chemin": "src/a.txt", "ancien": "deux", "nouveau": "2"}), &mut non).contains("Refusé"));
        assert!(e("supprimer", json!({"chemin": "src/a.txt"}), &mut non).contains("Refusé"));
        assert!(e("deplacer", json!({"de": "src/a.txt", "vers": "c.txt"}), &mut non).contains("Refusé"));
        assert_eq!(non.1.len(), 4);
        assert!(!p.join("b.md").exists() && std::fs::read_to_string(p.join("src/a.txt")).unwrap() == "un\ndeux\ntrois\n");

        let mut oui = Rep(true, vec![]);
        assert!(e("creer_fichier", json!({"chemin": "b.md", "contenu": "# B"}), &mut oui).contains("Fichier écrit : b.md"));
        assert!(e("creer_fichier", json!({"chemin": "b.md", "contenu": "# C"}), &mut oui).contains("existe déjà"));
        assert!(e("modifier_fichier", json!({"chemin": "src/a.txt", "ancien": "deux", "nouveau": "2"}), &mut oui).contains("ancienne version gardée"));
        assert_eq!(std::fs::read_to_string(p.join("src/a.txt")).unwrap(), "un\n2\ntrois\n");
        assert!(e("modifier_fichier", json!({"chemin": "src/a.txt", "ancien": "zzz", "nouveau": "2"}), &mut oui).contains("introuvable"));
        assert!(e("deplacer", json!({"de": "b.md", "vers": "src/a.txt"}), &mut oui).contains("existe déjà"));
        assert!(e("deplacer", json!({"de": "b.md", "vers": "docs/b.md"}), &mut oui).contains("Déplacé"));
        assert!(p.join("docs/b.md").exists());
        assert!(e("supprimer", json!({"chemin": "src"}), &mut oui).contains("REFUSÉ"));
        assert!(e("supprimer", json!({"chemin": "docs/b.md"}), &mut oui).contains("copie gardée"));
        assert!(!p.join("docs/b.md").exists());
        assert!(e("creer_dossier", json!({"chemin": "notes/2026"}), &mut oui).contains("Dossier créé"));
        assert!(p.join("notes/2026").is_dir());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn jokers() {
        assert!(joker("*.md", "LISEZMOI.md"));
        assert!(joker("note", "mes-notes.txt"));
        assert!(joker("a*b*c", "axxbyyc"));
        assert!(!joker("*.md", "a.mdx"));
    }
}

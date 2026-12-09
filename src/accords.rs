//! Commandes sans risque, accordées une fois pour toutes.
//!
//! Une commande qui ne supprime ni ne remplace rien (lire, extraire une archive dans un dossier
//! neuf, convertir un PDF en texte, créer un dossier) n'est demandée qu'une fois par programme :
//! après un « oui », `pdftotext` ou `unzip` ne sont plus demandés. Les commandes qui ne font que
//! lire ne sont jamais demandées. Tout le reste suit le chemin ordinaire (accord à chaque fois).
//!
//! L'analyse refuse tout ce qu'elle ne comprend pas : variable, substitution, redirection vers
//! un fichier, programme inconnu, option qui écrase. Accords dans `accords.json` du dossier de
//! données ; `lkatta accords` les montre, `lkatta accords oublier` les retire.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::paths;
use crate::regles::Regles;

/// Programmes qui créent sans rien remplacer (avec les options vérifiées plus bas).
const SANS_RISQUE: &[&str] = &["pdftotext", "pdfinfo", "unzip", "zipinfo", "tar", "mkdir"];

/// Un mot de la commande : texte, et s'il contient un joker (`*`, `?`, `[`).
#[derive(Debug, Clone, PartialEq)]
struct Mot {
    texte: String,
    joker: bool,
}

/// Découpe en segments (séparés par `|`, `&&`, `||`, `;`). `None` si la commande contient ce
/// que nous ne savons pas suivre : `$`, `` ` ``, `\`, sous-shell, redirection vers un fichier
/// (seules `2>&1`, `>&2`, `>/dev/null` et `2>/dev/null` passent)…
fn segments(cmd: &str) -> Option<Vec<Vec<Mot>>> {
    let c: Vec<char> = cmd.chars().collect();
    let mut segs: Vec<Vec<Mot>> = vec![vec![]];
    let mut cur = String::new();
    let mut joker = false;
    let mut ouvert = false;
    let mut i = 0;
    let pousser = |segs: &mut Vec<Vec<Mot>>, cur: &mut String, joker: &mut bool, ouvert: &mut bool| {
        if *ouvert || !cur.is_empty() {
            segs.last_mut().unwrap().push(Mot { texte: std::mem::take(cur), joker: *joker });
        }
        *joker = false;
        *ouvert = false;
    };
    while i < c.len() {
        let ch = c[i];
        match ch {
            '\'' | '"' => {
                let fin = c[i + 1..].iter().position(|x| *x == ch)? + i + 1;
                let dedans: String = c[i + 1..fin].iter().collect();
                if ch == '"' && dedans.contains(['$', '`', '\\']) {
                    return None;
                }
                cur.push_str(&dedans);
                ouvert = true;
                i = fin + 1;
                continue;
            }
            '*' | '?' | '[' | ']' => {
                cur.push(ch);
                joker = true;
            }
            '>' => {
                // Seulement vers la sortie d'erreur ou /dev/null (le chiffre éventuel est dans `cur`).
                if !(cur.is_empty() || cur == "1" || cur == "2") || ouvert && cur.is_empty() {
                    return None;
                }
                let reste: String = c[i + 1..].iter().collect();
                let r = reste.trim_start();
                let fin_mot = |n: usize| r[n..].chars().next().is_none_or(|x| x.is_whitespace() || matches!(x, '|' | ';' | '&'));
                let saut = if (r.starts_with("&1") || r.starts_with("&2")) && fin_mot(2) {
                    2
                } else if r.starts_with("/dev/null") && fin_mot("/dev/null".len()) {
                    "/dev/null".len()
                } else {
                    return None;
                };
                cur.clear();
                ouvert = false;
                i += 1 + (reste.len() - r.len()) + saut;
                continue;
            }
            '|' | ';' | '&' => {
                let double = c.get(i + 1) == Some(&ch);
                if ch == '&' && !double {
                    return None;
                }
                pousser(&mut segs, &mut cur, &mut joker, &mut ouvert);
                segs.push(vec![]);
                i += if double { 2 } else { 1 };
                continue;
            }
            c2 if c2.is_whitespace() => {
                if c2 == '\n' || c2 == '\r' {
                    return None;
                }
                pousser(&mut segs, &mut cur, &mut joker, &mut ouvert);
            }
            '$' | '`' | '\\' | '(' | ')' | '{' | '}' | '<' | '!' | '#' => return None,
            _ => {
                cur.push(ch);
                ouvert = true;
            }
        }
        i += 1;
    }
    pousser(&mut segs, &mut cur, &mut joker, &mut ouvert);
    if segs.iter().any(|s| s.is_empty()) {
        return None;
    }
    Some(segs)
}

/// Chemin tel que le programme le verra, depuis le dossier courant de la commande.
fn resoudre(cwd: &Path, s: &str) -> PathBuf {
    if s == "~" || s.starts_with("~/") || s.starts_with('/') {
        paths::expand(s)
    } else {
        cwd.join(s)
    }
}

/// Valeur de l'option `-d` (ou `-C`) : `-d x`, `-dx` ou `--directory=x`.
fn valeur(args: &[&Mot], courte: &str, longue: &str) -> Option<String> {
    for (i, a) in args.iter().enumerate() {
        let t = a.texte.as_str();
        if t == courte {
            return args.get(i + 1).map(|m| m.texte.clone());
        }
        if let Some(v) = t.strip_prefix(&format!("{longue}=")) {
            return Some(v.to_string());
        }
        if t.len() > 2 && t.starts_with(courte) && !t.starts_with("--") {
            return Some(t[2..].to_string());
        }
    }
    None
}

/// Une option courte, seule ou groupée (`-o`, `-qo`).
fn drapeau(args: &[&Mot], lettre: char) -> bool {
    args.iter().any(|a| a.texte.starts_with('-') && !a.texte.starts_with("--") && a.texte[1..].contains(lettre))
}

/// Le dossier de destination n'existe pas encore : rien ne peut y être remplacé.
fn dossier_neuf(cwd: &Path, d: Option<String>) -> bool {
    d.is_some_and(|d| !d.contains(['*', '?', '[']) && !resoudre(cwd, &d).exists())
}

/// Ce programme ne supprime ni ne remplace rien ?
fn sans_risque(prog: &str, args: &[&Mot], cwd: &Path) -> bool {
    let positionnels: Vec<&&Mot> = args.iter().filter(|a| !a.texte.starts_with('-')).collect();
    match prog {
        "pdfinfo" | "zipinfo" => true,
        "mkdir" => args.iter().all(|a| !a.joker),
        "pdftotext" => {
            // Options suivies d'une valeur, puis l'entrée et la sortie (« - » : à l'écran).
            const AVEC_VALEUR: &[&str] = &["-f", "-l", "-r", "-x", "-y", "-W", "-H", "-enc", "-eol", "-opw", "-upw"];
            let mut pos = vec![];
            let mut i = 0;
            while i < args.len() {
                let t = args[i].texte.as_str();
                if AVEC_VALEUR.contains(&t) {
                    i += 2;
                    continue;
                }
                if !t.starts_with('-') || t == "-" {
                    pos.push(args[i]);
                }
                i += 1;
            }
            match pos.as_slice() {
                [entree] => !entree.joker && !resoudre(cwd, &entree.texte).with_extension("txt").exists(),
                [_, sortie] => sortie.texte == "-" || !sortie.joker && !resoudre(cwd, &sortie.texte).exists(),
                _ => false,
            }
        }
        // « -: » et « -^ » : chemins avec « ../ » ou caractères de contrôle gardés tels quels.
        "unzip" if drapeau(args, ':') || drapeau(args, '^') => false,
        "unzip" => {
            // Lister, tester, écrire à l'écran ; sinon extraire sans écraser (-n), ou dans un
            // dossier neuf. Sans -o, unzip ne remplace rien sans demander (et rien ne lui répond).
            if drapeau(args, 'l') || drapeau(args, 't') || drapeau(args, 'v') || drapeau(args, 'Z') || drapeau(args, 'p') || drapeau(args, 'n') {
                true
            } else if drapeau(args, 'o') {
                dossier_neuf(cwd, valeur(args, "-d", "--directory"))
            } else {
                !positionnels.is_empty()
            }
        }
        "tar" => {
            let mode = args.first().map(|a| a.texte.trim_start_matches('-').to_string()).unwrap_or_default();
            let longues = |n: &str| args.iter().any(|a| a.texte == n);
            // Options qui écrasent, écrivent hors du dossier (-P) ou lancent un autre programme.
            let lance = args.iter().any(|a| {
                ["--to-command", "--use-compress-program", "--checkpoint-action", "--info-script", "--new-volume-script", "--rsh-command", "--absolute-names"]
                    .iter()
                    .any(|o| a.texte.starts_with(o))
                    || a.texte.starts_with("-I")
                    || a.texte.starts_with("-F")
                    || a.texte == "-P"
            });
            if lance || longues("--overwrite") || longues("--unlink-first") || longues("--recursive-unlink") || mode.contains(['U', 'I', 'F', 'P']) {
                false
            } else if mode.contains('t') || longues("--list") {
                true
            } else if mode.contains('x') || longues("--extract") || longues("--get") {
                mode.contains('k') || longues("--keep-old-files") || longues("--skip-old-files") || dossier_neuf(cwd, valeur(args, "-C", "--directory"))
            } else {
                false
            }
        }
        _ => false,
    }
}

/// Programmes à accorder si la commande ne supprime ni ne remplace rien (vide : elle ne fait
/// que lire), `None` sinon. Un chemin interdit par les règles la rend `None`.
pub fn analyser(cmd: &str, regles: &Regles) -> Option<Vec<String>> {
    if regles.confirmer_tout {
        return None;
    }
    let segs = segments(cmd.trim())?;
    let mut cwd = paths::travail();
    let mut progs = vec![];
    for seg in &segs {
        let prog = &seg[0];
        // Un programme désigné par un chemin, un joker ou une variable d'environnement : non.
        if prog.joker || prog.texte.contains(['/', '=']) || prog.texte.is_empty() {
            return None;
        }
        let args: Vec<&Mot> = seg[1..].iter().collect();
        for a in &args {
            let t = a.texte.split_once('=').map(|(_, v)| v).unwrap_or(&a.texte);
            if !t.starts_with('-') && !t.is_empty() && regles.path_forbidden(&resoudre(&cwd, t)) {
                return None;
            }
        }
        let p = prog.texte.as_str();
        if p == "cd" {
            match args.as_slice() {
                [] => cwd = paths::home_dir(),
                [d] if !d.joker => cwd = resoudre(&cwd, &d.texte),
                _ => return None,
            }
            continue;
        }
        let textes: Vec<&str> = args.iter().map(|a| a.texte.as_str()).collect();
        // Lecture seule : sans joker pour les programmes dont certaines options écrivent.
        let joker_risque = matches!(p, "find" | "sort" | "rg" | "tree" | "date" | "git") && args.iter().any(|a| a.joker);
        if crate::tools::lecture_seule(p, &textes) && !joker_risque {
            continue;
        }
        if SANS_RISQUE.contains(&p) && sans_risque(p, &args, &cwd) {
            if !progs.iter().any(|x| x == p) {
                progs.push(p.to_string());
            }
            continue;
        }
        return None;
    }
    Some(progs)
}

fn fichier() -> PathBuf {
    paths::data_dir().join("accords.json")
}

/// Programmes déjà accordés.
pub fn accordes() -> BTreeSet<String> {
    std::fs::read_to_string(fichier()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn accorder(progs: &[String]) {
    let mut a = accordes();
    a.extend(progs.iter().cloned());
    let _ = std::fs::create_dir_all(paths::data_dir());
    if let Ok(s) = serde_json::to_string_pretty(&a) {
        let _ = std::fs::write(fichier(), s);
    }
}

pub fn oublier() -> usize {
    let n = accordes().len();
    let _ = std::fs::remove_file(fichier());
    n
}

/// `lkatta accords [oublier]`.
pub fn cli(args: &[String]) -> Result<(), String> {
    if args.first().map(String::as_str) == Some("oublier") {
        println!("{}", t!("{} accord(s) retiré(s) : chaque commande sera de nouveau demandée.", oublier()));
        return Ok(());
    }
    let a = accordes();
    if a.is_empty() {
        println!("{}", t!("Aucun programme accordé une fois pour toutes."));
    } else {
        println!("{}", t!("Accordés une fois pour toutes (ils ne suppriment ni ne remplacent rien) : {}", a.into_iter().collect::<Vec<_>>().join(", ")));
        println!("{}", t!("Pour les retirer : lkatta accords oublier"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r() -> Regles {
        Regles::default()
    }

    #[test]
    fn lecture_et_creation_sans_rien_remplacer() {
        let d = std::env::temp_dir().join(format!("lkatta-accords-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("cours.pdf"), b"%PDF").unwrap();
        std::fs::write(d.join("deja.txt"), b"x").unwrap();
        let dd = d.display();
        // La commande de la capture : cd, joker entre guillemets, 2>&1, tube.
        let c = format!("cd \"{dd}\" && unzip -o \"Temps 1 Introduction de l'\"*\".zip\" -d \"Temps1_extraits\" 2>&1 | head -80");
        assert_eq!(analyser(&c, &r()), Some(vec!["unzip".to_string()]));
        // Dossier de destination déjà là : -o pourrait remplacer des fichiers.
        assert_eq!(analyser(&format!("cd {dd} && unzip -o a.zip -d ."), &r()), None);
        assert_eq!(analyser(&format!("cd {dd} && unzip -n a.zip -d ."), &r()), Some(vec!["unzip".into()]));
        // pdftotext : vers l'écran, ou vers un fichier neuf ; jamais par-dessus un fichier.
        assert_eq!(analyser(&format!("pdftotext -layout {dd}/cours.pdf - | head -50"), &r()), Some(vec!["pdftotext".into()]));
        assert_eq!(analyser(&format!("pdftotext {dd}/cours.pdf {dd}/neuf.txt"), &r()), Some(vec!["pdftotext".into()]));
        assert_eq!(analyser(&format!("pdftotext {dd}/cours.pdf {dd}/deja.txt"), &r()), None);
        // Lecture seule enchaînée : rien à accorder.
        assert_eq!(analyser(&format!("cd {dd} && ls -la 2>/dev/null; wc -l *.txt"), &r()), Some(vec![]));
        assert_eq!(analyser("mkdir -p ~/essai-neuf && cd ~/essai-neuf && pdfinfo x.pdf", &r()), Some(vec!["mkdir".into(), "pdfinfo".into()]));
        // tar : lister ; extraire sans écraser ou dans un dossier neuf.
        assert_eq!(analyser("tar tzf a.tgz", &r()), Some(vec!["tar".into()]));
        assert_eq!(analyser(&format!("tar xzf a.tgz -C {dd}"), &r()), None);
        assert_eq!(analyser(&format!("tar xzf a.tgz -C {dd}/neuf"), &r()), Some(vec!["tar".into()]));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn ce_qui_reste_demande_a_chaque_fois() {
        for c in [
            "rm -rf x",
            "unzip a.zip && rm a.zip",
            "pdftotext a.pdf > b.txt",
            "cat a | tee b",
            "echo $(rm x)",
            "cd x && ./script.sh",
            "X=1 ls",
            "find . -delete",
            "find . -name '*' -exec rm {} +",
            "tar xf a.tar --overwrite -C neuf",
            "tar xf a.tar --to-command=sh -C neuf",
            "tar xPf a.tar -C neuf",
            "unzip -: a.zip",
            "ls >/dev/nullx",
            "ls & rm x",
            "sed -i s/a/b/ f",
        ] {
            assert_eq!(analyser(c, &r()), None, "{c}");
        }
        let strict = Regles { confirmer_tout: true, ..Regles::default() };
        assert_eq!(analyser("pdfinfo a.pdf", &strict), None);
    }
}

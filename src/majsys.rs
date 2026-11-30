//! Mises à jour du système pilotées : L Katta compte les mises à jour en attente, lance la
//! commande de la distribution dans un terminal visible (l'utilisateur y valide et y tape son
//! mot de passe), suit la fin, puis fait le bilan : réussite, coupure de téléchargement (miroir
//! lent, réseau) avec reprise d'un clic, nouveau noyau (redémarrer), fichiers de configuration à
//! fusionner (.pacnew), services en échec.
//!
//! Tout passe par des fichiers dans ~/.local/share/lkatta/majsys/ : le journal du terminal
//! (`script`, sinon `tee`), le code de sortie, l'heure du début. Le maki peut être relancé
//! pendant la mise à jour (elle vit dans son propre terminal) : le suivi reprend.

use std::path::{Path, PathBuf};

use crate::config::which;

/// Gestionnaire de paquets de la machine et la commande qui met tout à jour.
#[derive(Debug, Clone, PartialEq)]
pub struct Gestionnaire {
    pub nom: &'static str,
    pub commande: &'static str,
    /// Famille Arch (pacman.log lisible pour le bilan).
    pub arch: bool,
}

/// Le gestionnaire de cette machine (aide AUR d'abord sur Arch), ou `None`.
pub fn gestionnaire() -> Option<Gestionnaire> {
    choisir(&|p| which(p))
}

fn choisir(present: &dyn Fn(&str) -> bool) -> Option<Gestionnaire> {
    let g = |nom, commande, arch| Some(Gestionnaire { nom, commande, arch });
    if present("pacman") {
        return if present("paru") {
            g("paru", "paru -Syu", true)
        } else if present("yay") {
            g("yay", "yay -Syu", true)
        } else {
            g("pacman", "sudo pacman -Syu", true)
        };
    }
    if present("apt") {
        return g("apt", "sudo apt update && sudo apt upgrade", false);
    }
    if present("dnf") {
        return g("dnf", "sudo dnf upgrade", false);
    }
    if present("zypper") {
        return g("zypper", "sudo zypper update", false);
    }
    None
}

/// Une commande tapée par le modèle est-elle une mise à jour complète du système ? Elle passe
/// alors par ce module (suivi et bilan) plutôt que par un terminal ordinaire.
pub fn est_mise_a_jour(cmd: &str) -> bool {
    let c = cmd.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    c.split(['&', ';', '|']).map(|p| p.trim().trim_start_matches("sudo ").trim()).any(|p| {
        let mots: Vec<&str> = p.split(' ').collect();
        let suite_options = |n: usize| mots[n..].iter().all(|m| m.starts_with('-'));
        match mots.as_slice() {
            ["paru"] | ["yay"] => true,
            [g, o, ..] if ["paru", "yay", "pacman"].contains(g) => o.starts_with("-sy") && o.contains('u') && suite_options(2),
            [g, o, ..] if ["apt", "apt-get"].contains(g) => ["upgrade", "full-upgrade", "dist-upgrade"].contains(o) && suite_options(2),
            [g, o, ..] if ["dnf", "yum"].contains(g) => ["upgrade", "update"].contains(o) && suite_options(2),
            ["zypper", o, ..] => ["update", "up", "dup", "dist-upgrade"].contains(o) && suite_options(2),
            _ => false,
        }
    })
}

fn dossier() -> PathBuf {
    crate::paths::data_dir().join("majsys")
}

fn maintenant() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Nombre de mises à jour en attente (réseau : quelques secondes). Gardé 25 minutes.
pub fn en_attente() -> Option<usize> {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    static C: Mutex<Option<(Instant, Option<usize>)>> = Mutex::new(None);
    if let Some((t, n)) = *C.lock().unwrap_or_else(|e| e.into_inner()) {
        if t.elapsed() < Duration::from_secs(25 * 60) {
            return n;
        }
    }
    let n = compter();
    *C.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), n));
    n
}

fn sortie(cmd: &str, args: &[&str]) -> Option<String> {
    let o = crate::hote::commande(cmd).args(args).stderr(std::process::Stdio::null()).output().ok()?;
    Some(String::from_utf8_lossy(&o.stdout).into_owned())
}

fn compter() -> Option<usize> {
    let lignes = |s: String, garder: &dyn Fn(&str) -> bool| s.lines().filter(|l| garder(l)).count();
    if which("checkupdates") {
        // Dépôts officiels, sans toucher à la base de pacman (copie temporaire).
        let mut n = lignes(sortie("checkupdates", &[])?, &|l| !l.trim().is_empty());
        if which("paru") {
            n += sortie("paru", &["-Qua"]).map(|s| lignes(s, &|l| !l.trim().is_empty())).unwrap_or(0);
        } else if which("yay") {
            n += sortie("yay", &["-Qua"]).map(|s| lignes(s, &|l| !l.trim().is_empty())).unwrap_or(0);
        }
        return Some(n);
    }
    if which("apt") {
        return Some(lignes(sortie("apt", &["list", "--upgradable"])?, &|l| l.contains('/')));
    }
    if which("dnf") {
        // `dnf check-update` sort avec le code 100 quand il y a des mises à jour.
        return Some(lignes(sortie("dnf", &["-q", "check-update"])?, &|l| l.chars().next().is_some_and(|c| c.is_alphanumeric())));
    }
    if which("zypper") {
        return Some(lignes(sortie("zypper", &["-q", "list-updates"])?, &|l| l.starts_with("v ")));
    }
    None
}

fn guillemets(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Script lancé dans le terminal : la commande (journal par `script`, qui garde un vrai
/// terminal pour les questions de pacman), puis Flatpak s'il y en a, puis le code de sortie.
fn script(g: &Gestionnaire, d: &Path, script_dispo: bool, flatpak: bool) -> String {
    let journal = d.join("journal.txt");
    let code = d.join("code");
    let mut cmd = g.commande.to_string();
    if flatpak {
        cmd = format!("{cmd} && flatpak update");
    }
    let suivi = if script_dispo {
        format!("script -qec {} {}; echo $? > {}", guillemets(&cmd), guillemets(&journal.to_string_lossy()), guillemets(&code.to_string_lossy()))
    } else {
        format!("( {cmd} ) 2>&1 | tee {}; echo ${{PIPESTATUS[0]}} > {}", guillemets(&journal.to_string_lossy()), guillemets(&code.to_string_lossy()))
    };
    // Numéro du processus : un terminal fermé en route se voit tout de suite (pas de code de
    // sortie, processus disparu). bash explicite : le shell de l'utilisateur peut être fish ou
    // zsh ($$, $? et PIPESTATUS).
    let pid = d.join("pid");
    format!("bash -c {}", guillemets(&format!("echo $$ > {}; {suivi}", guillemets(&pid.to_string_lossy()))))
}

/// Une mise à jour lancée par L Katta est-elle en cours (terminal ouvert, pas encore finie) ?
pub fn en_cours() -> bool {
    let d = dossier();
    let debut = std::fs::read_to_string(d.join("debut")).ok().and_then(|s| s.trim().parse::<i64>().ok());
    // Terminal fermé en route : le processus a disparu (sous Flatpak, /proc ne montre pas
    // l'hôte : on s'en tient à la limite de 6 h).
    let vivant = std::fs::read_to_string(d.join("pid")).ok().and_then(|s| s.trim().parse::<u32>().ok()).is_none_or(|p| crate::hote::flatpak() || Path::new(&format!("/proc/{p}")).exists());
    // Au-delà de 6 h sans code de sortie : oublié aussi.
    vivant && debut.is_some_and(|t| maintenant() - t < 6 * 3600) && !d.join("code").exists()
}

/// Lance la mise à jour dans un terminal visible. Renvoie le texte à afficher.
pub fn lancer() -> Result<String, String> {
    let g = gestionnaire().ok_or_else(|| t!("je ne connais pas le gestionnaire de paquets de cette machine").to_string())?;
    if en_cours() {
        return Ok(t!("Une mise à jour est déjà en cours dans le terminal « L Katta » : valide-la là-bas, je te dirai quand elle est finie.").into());
    }
    let d = dossier();
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    std::fs::write(d.join("debut"), maintenant().to_string()).map_err(|e| e.to_string())?;
    let flatpak = which("flatpak") && !crate::hote::flatpak();
    if crate::console::disponible() {
        // Dans la bulle : détachée du maki, suivie par les mêmes fichiers (pid, journal, code).
        let cmd = if flatpak { format!("{} && flatpak update", g.commande) } else { g.commande.to_string() };
        crate::console::lancer(&d, t!("Mise à jour du système"), &cmd)?;
        return Ok(t!("C'est lancé dans le terminal de la bulle ({}) : réponds à ses questions et tape ton mot de passe directement dedans. Je te dirai quand c'est fini, avec le bilan.", g.commande));
    }
    crate::terminal::run_visible(&script(&g, &d, which("script"), flatpak))?;
    Ok(t!("C'est lancé dans le terminal « L Katta » ({}) : valide là-bas (et tape ton mot de passe s'il le demande). Je te dirai quand c'est fini, avec le bilan.", g.commande).into())
}

/// Bilan d'une mise à jour terminée.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Bilan {
    pub reussie: bool,
    /// Coupée par le réseau ou un miroir lent : la relancer suffit en général.
    pub coupure: bool,
    /// Paquets mis à jour (Arch : d'après pacman.log), si on le sait.
    pub paquets: Option<usize>,
    /// Le noyau en marche n'est plus installé : redémarrer pour l'utiliser.
    pub redemarrer: bool,
    /// Fichiers de configuration à fusionner (.pacnew).
    pub pacnew: Vec<String>,
    /// Fin du journal (erreurs), pour l'expliquer.
    pub fin_journal: String,
}

const COUPURES: &[&str] = &[
    "failed retrieving file",
    "operation too slow",
    "could not resolve host",
    "connection timed out",
    "connection reset",
    "failed to fetch",
    "temporary failure resolving",
    "curl error",
    "cannot download",
    "download failed",
    "échec de récupération",
    "opération trop lente",
];

/// Lit le résultat (code de sortie, journal du terminal, pacman.log depuis le début).
fn analyser(code: i32, journal: &str, pacman_log: &str, debut_iso: &str, redemarrer: bool) -> Bilan {
    let bas = journal.to_lowercase();
    let coupure = code != 0 && COUPURES.iter().any(|m| bas.contains(m));
    // pacman.log : « [2026-11-29T09:14:34+0300] [ALPM] upgraded linux (…) ».
    let recents: Vec<&str> = pacman_log.lines().filter(|l| l.get(1..20).is_some_and(|t| t >= debut_iso)).collect();
    let paquets = recents.iter().filter(|l| l.contains("[ALPM] upgraded ") || l.contains("[ALPM] installed ")).count();
    let pacnew = recents
        .iter()
        .filter_map(|l| l.split(" installed as ").nth(1))
        .map(|f| f.trim().to_string())
        .filter(|f| f.ends_with(".pacnew"))
        .collect::<Vec<_>>();
    let fin: Vec<&str> = journal.lines().filter(|l| !l.trim().is_empty()).collect();
    let fin_journal = fin[fin.len().saturating_sub(15)..].join("\n");
    Bilan { reussie: code == 0, coupure, paquets: (!pacman_log.is_empty()).then_some(paquets), redemarrer, pacnew, fin_journal }
}

/// Le noyau en marche a-t-il été remplacé (ses modules ne sont plus installés) ?
fn noyau_remplace() -> bool {
    // Debian, Ubuntu : le paquet du noyau le signale lui-même.
    if Path::new("/run/reboot-required").exists() || Path::new("/var/run/reboot-required").exists() {
        return true;
    }
    let Some(r) = sortie("uname", &["-r"]) else { return false };
    let r = r.trim();
    let racines = ["/usr/lib/modules", "/lib/modules"];
    !r.is_empty() && racines.iter().any(|d| Path::new(d).is_dir()) && !racines.iter().any(|d| Path::new(d).join(r).exists())
}

/// Une mise à jour lancée par L Katta vient-elle de finir ? Renvoie son bilan une seule fois.
pub fn suivre() -> Option<Bilan> {
    let d = dossier();
    let code: i32 = std::fs::read_to_string(d.join("code")).ok()?.trim().parse().unwrap_or(1);
    let debut = std::fs::read_to_string(d.join("debut")).ok().and_then(|s| s.trim().parse::<i64>().ok()).unwrap_or(0);
    // Une seule fois : le dossier est vidé.
    let journal = std::fs::read(d.join("journal.txt")).map(|b| nettoyer(&String::from_utf8_lossy(&b))).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&d);
    let arch = gestionnaire().is_some_and(|g| g.arch);
    let pacman_log = if arch { std::fs::read_to_string("/var/log/pacman.log").unwrap_or_default() } else { String::new() };
    let debut_iso = chrono::DateTime::from_timestamp(debut, 0).map(|t| t.with_timezone(&chrono::Local).format("%Y-%m-%dT%H:%M:%S").to_string()).unwrap_or_default();
    let b = analyser(code, &journal, &pacman_log, &debut_iso, noyau_remplace());
    // Pour « Qu'en faire ? » : la fin du journal et les .pacnew, lus par la bulle.
    let _ = std::fs::write(fichier_explication(), explication(&b));
    Some(b)
}

fn fichier_explication() -> PathBuf {
    crate::paths::data_dir().join("majsys-bilan.txt")
}

fn explication(b: &Bilan) -> String {
    let mut s = String::new();
    if !b.pacnew.is_empty() {
        s.push_str(&format!("Fichiers .pacnew : {}\n", b.pacnew.join(", ")));
    }
    if !b.fin_journal.is_empty() {
        s.push_str(&format!("Fin du journal de la mise à jour :\n{}\n", b.fin_journal));
    }
    s
}

/// La question posée au modèle par le bouton « Qu'en faire ? » d'un bilan.
pub fn question_bilan() -> String {
    let e = std::fs::read_to_string(fichier_explication()).unwrap_or_default();
    t!("La mise à jour du système que tu as lancée vient de finir. Explique-moi simplement ce qui s'est passé et ce que je dois faire (rien, relancer, fusionner les .pacnew avec pacdiff…).\n\n{}", e).to_string()
}

/// Journal d'un terminal sans les codes de couleur ni les retours chariot des barres de progression.
fn nettoyer(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\u{1b}' {
            if it.peek() == Some(&'[') {
                it.next();
                while let Some(&n) = it.peek() {
                    it.next();
                    if n.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out.lines().map(|l| l.rsplit('\r').next().unwrap_or(l)).collect::<Vec<_>>().join("\n")
}

/// Bulle du bilan : titre, texte, et faut-il proposer de relancer ?
pub fn message(b: &Bilan) -> (String, String) {
    if b.reussie {
        let mut t = match b.paquets {
            Some(n) if n > 0 => t!("{} paquet(s) mis à jour.", n).to_string(),
            _ => t!("Tout est à jour.").to_string(),
        };
        if b.redemarrer {
            t.push(' ');
            t.push_str(&t!("Nouveau noyau : redémarre quand tu peux pour l'utiliser."));
        }
        if !b.pacnew.is_empty() {
            t.push(' ');
            t.push_str(&t!("{} fichier(s) de configuration à fusionner (.pacnew) : demande-moi de t'aider.", b.pacnew.len()));
        }
        (t!("Mise à jour terminée").into(), t)
    } else if b.coupure {
        (t!("Mise à jour coupée").into(), t!("Le téléchargement s'est interrompu (miroir lent ou réseau). Rien n'est cassé : la relancer suffit en général.").into())
    } else {
        (t!("Mise à jour pas terminée").into(), t!("Elle s'est arrêtée avant la fin (refusée, mot de passe, conflit de paquets…). Je peux regarder ce qui s'est passé.").into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_package_manager_of_any_distribution() {
        let avec = |l: &'static [&'static str]| move |p: &str| l.contains(&p);
        assert_eq!(choisir(&avec(&["pacman", "paru", "yay"])).unwrap().commande, "paru -Syu");
        assert_eq!(choisir(&avec(&["pacman", "yay"])).unwrap().commande, "yay -Syu");
        assert_eq!(choisir(&avec(&["pacman"])).unwrap().commande, "sudo pacman -Syu");
        assert!(!choisir(&avec(&["apt"])).unwrap().arch);
        assert_eq!(choisir(&avec(&["dnf"])).unwrap().nom, "dnf");
        assert_eq!(choisir(&avec(&["zypper"])).unwrap().nom, "zypper");
        assert!(choisir(&avec(&[])).is_none());
    }

    #[test]
    fn recognises_update_commands() {
        for c in ["paru -Syu", "paru", "sudo pacman -Syu", "yay -Syu --noconfirm", "sudo apt update && sudo apt upgrade", "sudo dnf upgrade", "sudo zypper dup"] {
            assert!(est_mise_a_jour(c), "{c}");
        }
        for c in ["paru -S vlc", "pacman -Qi linux", "sudo apt install vlc", "ls", "paru -Rns vlc"] {
            assert!(!est_mise_a_jour(c), "{c}");
        }
    }

    #[test]
    fn script_keeps_the_exit_code_whatever_the_shell() {
        let g = choisir(&|p| ["pacman", "paru"].contains(&p)).unwrap();
        let d = Path::new("/tmp/lk/majsys");
        let s = script(&g, d, true, true);
        assert!(s.starts_with("bash -c '") && s.contains("echo $$ >"));
        assert!(s.contains("script -qec") && s.contains("paru -Syu && flatpak update") && s.contains("/tmp/lk/majsys/code"));
        let s = script(&g, d, false, false);
        assert!(s.contains("PIPESTATUS") && !s.contains("flatpak"));
    }

    #[test]
    fn reads_the_outcome() {
        let log = "[2026-11-29T09:10:00+0300] [ALPM] upgraded vieux (1-1 -> 1-2)\n\
                   [2026-11-29T09:14:34+0300] [PACMAN] starting full system upgrade\n\
                   [2026-11-29T09:15:01+0300] [ALPM] upgraded linux (7.3.5 -> 7.3.6)\n\
                   [2026-11-29T09:15:02+0300] [ALPM] upgraded mesa (1 -> 2)\n\
                   [2026-11-29T09:15:03+0300] [ALPM] warning: /etc/pacman.conf installed as /etc/pacman.conf.pacnew\n";
        let b = analyser(0, "fini", log, "2026-11-29T09:14:00", true);
        assert!(b.reussie && !b.coupure && b.redemarrer);
        assert_eq!(b.paquets, Some(2));
        assert_eq!(b.pacnew, vec!["/etc/pacman.conf.pacnew".to_string()]);
        let (titre, texte) = message(&b);
        assert!(titre.contains("terminée") && texte.contains('2') && texte.contains("redémarre") && texte.contains(".pacnew"));

        let b = analyser(1, "error: failed retrieving file 'linux.pkg.tar.zst' from mirror : Operation too slow", "", "", false);
        assert!(!b.reussie && b.coupure && b.paquets.is_none());
        assert!(message(&b).0.contains("coupée"));

        let b = analyser(1, ":: Procéder à l'installation ? [O/n] n", "", "", false);
        assert!(!b.coupure && message(&b).0.contains("pas terminée"));
    }

    #[test]
    fn terminal_log_is_cleaned() {
        assert_eq!(nettoyer("\u{1b}[1;32m::\u{1b}[0m fini\n 10%\r 50%\r100%"), ":: fini\n100%");
    }
}

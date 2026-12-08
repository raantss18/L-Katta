//! Administration de CET ordinateur : état, services, alimentation, journal, processus.
//! Conception et formes JSON : docs/ADMIN.md.
//!
//! Deux portes, pensées pour passer telles quelles par la liaison entre appareils :
//! - `voir(demande)` : lecture seule, jamais d'accord, jamais de droits d'administrateur ;
//!   rend du JSON simple (`Vue`), que `texte` écrit en phrases courtes pour la bulle ;
//! - `Action` : ce qui change la machine. `valide` (contrôle strict), `decrire` (la question
//!   Oui/Non), `commande` (ce qui sera lancé, avec ou sans sudo), `executer`.
//!
//! Droits d'administrateur : rien d'installé (ni règle polkit ni sudoers). Une action système
//! devient une ligne `sudo …` lancée dans le terminal de la bulle, où la personne tape son mot
//! de passe elle-même ; ce module ne voit jamais de mot de passe.
//!
//! Tout est facultatif : un fichier ou un programme absent laisse simplement le champ vide.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::config::AdminCfg;

// --- petits outils ----------------------------------------------------------------

fn lire(p: impl AsRef<Path>) -> Option<String> {
    std::fs::read_to_string(p).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Lance une commande déjà préparée, bornée dans le temps. Code `None` : délai dépassé.
fn borne(mut c: Command, max: Duration) -> Option<(Option<i32>, String, String)> {
    let mut enfant = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().ok()?;
    let lecteur = |mut f: Box<dyn std::io::Read + Send>| {
        std::thread::spawn(move || {
            let mut v = vec![];
            let _ = f.read_to_end(&mut v);
            String::from_utf8_lossy(&v).into_owned()
        })
    };
    let out = lecteur(Box::new(enfant.stdout.take()?));
    let err = lecteur(Box::new(enfant.stderr.take()?));
    let debut = Instant::now();
    let code = loop {
        match enfant.try_wait() {
            Ok(Some(st)) => break Some(st.code().unwrap_or(-1)),
            Ok(None) if debut.elapsed() > max => {
                let _ = enfant.kill();
                let _ = enfant.wait();
                break None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(30)),
            Err(_) => return None,
        }
    };
    if code.is_none() {
        // Les tubes peuvent rester ouverts chez un petit-fils : on n'attend pas leur fin.
        return Some((None, String::new(), String::new()));
    }
    Some((code, out.join().unwrap_or_default(), err.join().unwrap_or_default()))
}

/// Sortie d'un programme de la machine s'il existe et réussit (8 s au plus).
fn sortie(prog: &str, args: &[&str]) -> Option<String> {
    if !crate::hote::existe(prog) {
        return None;
    }
    let mut c = crate::hote::commande(prog);
    c.args(args);
    match borne(c, Duration::from_secs(8))? {
        (Some(0), o, _) => Some(o),
        _ => None,
    }
}

/// `df -P -k`, même s'il finit en erreur : un seul montage mort (AppImage disparue, partage
/// réseau coupé) lui fait rendre le code 1 alors que toutes les autres lignes sont bonnes.
fn sortie_df() -> Option<String> {
    if !crate::hote::existe("df") {
        return None;
    }
    let mut c = crate::hote::commande("df");
    c.args(["-P", "-k"]);
    borne(c, Duration::from_secs(8)).map(|(_, o, _)| o).filter(|o| o.lines().count() > 1)
}

fn nombre(v: f64, decimales: usize) -> String {
    let s = format!("{v:.decimales$}");
    if crate::lang::en() { s } else { s.replace('.', ",") }
}

/// « 512 Mo », « 1,2 Go ».
fn taille_mo(mo: u64) -> String {
    let s = if mo >= 1024 { format!("{} Go", nombre(mo as f64 / 1024.0, 1)) } else { format!("{mo} Mo") };
    if crate::lang::en() { s.replace("Go", "GB").replace("Mo", "MB") } else { s }
}

fn duree(s: u64) -> String {
    let (j, h, m) = (s / 86400, s % 86400 / 3600, s % 3600 / 60);
    if j > 0 {
        t!("{} j {} h", j, h)
    } else if h > 0 {
        t!("{} h {} min", h, m)
    } else {
        t!("{} min", m)
    }
}

fn court(s: &str, max: usize) -> String {
    if s.chars().count() <= max { s.to_string() } else { format!("{}…", s.chars().take(max).collect::<String>()) }
}

// --- vues ---------------------------------------------------------------------------

/// Réponse de `voir` : `{"quoi": "etat", …}`, `{"quoi": "erreur", "erreur": "…"}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "quoi", rename_all = "snake_case")]
pub enum Vue {
    Etat(Etat),
    Services(Services),
    Journal(Journal),
    Processus(Processus),
    Erreur { erreur: String },
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Memoire {
    pub total_mo: u64,
    pub utilise_mo: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Disque {
    pub montage: String,
    pub total_go: f64,
    pub libre_go: f64,
    /// Pourcentage utilisé.
    pub pc: u8,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Temperature {
    pub nom: String,
    pub c: f32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Batterie {
    pub pc: u8,
    /// Tel que le noyau le dit : « Charging », « Discharging », « Full », « Not charging ».
    pub etat: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secteur: Option<bool>,
}

/// État de la machine. Chaque champ manque si l'information n'existe pas ici.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Etat {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hote: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub systeme: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub noyau: Option<String>,
    /// Secondes depuis l'allumage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allume_s: Option<u64>,
    /// Charge moyenne sur 1, 5 et 15 minutes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub charge: Option<[f32; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coeurs: Option<u32>,
    /// Occupation du processeur (deux relevés de /proc/stat).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_pc: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memoire: Option<Memoire>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub echange: Option<Memoire>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub disques: Vec<Disque>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub temperatures: Vec<Temperature>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub batterie: Option<Batterie>,
    /// Mises à jour du système en attente (seulement si demandé : le compte passe par le réseau).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maj: Option<usize>,
    /// Le noyau en marche a été remplacé : redémarrer pour utiliser le nouveau.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub redemarrer: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Service {
    pub nom: String,
    /// « failed », « active », « inactive », « activating »… (colonne ACTIVE de systemd).
    pub etat: String,
    /// « running », « exited », « dead »… (colonne SUB).
    pub sous: String,
    pub description: String,
}

/// Services d'une portée (système ou session) : les plus utiles d'abord, liste bornée.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Groupe {
    pub services: Vec<Service>,
    pub en_panne: usize,
    pub en_marche: usize,
    pub total: usize,
}

/// Service web sondé : « up » (il répond, code < 500), « degraded » (code ≥ 500), « down ».
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Web {
    pub nom: String,
    pub etat: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub erreur: Option<String>,
    pub ms: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Services {
    /// La machine utilise-t-elle systemd ?
    pub systemd: bool,
    /// Le filtre demandé (les listes ne contiennent alors que ce qui lui correspond).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub filtre: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub systeme: Option<Groupe>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub utilisateur: Option<Groupe>,
    /// Services web déclarés dans `[[admin.services]]`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub web: Vec<Web>,
    /// Services suivis par un tableau de bord Sampana, s'il répond sur cette machine.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sampana: Vec<Web>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LigneJournal {
    /// Heure ISO de la dernière fois.
    pub quand: String,
    pub source: String,
    /// Message, secrets masqués.
    pub message: String,
    /// Nombre de fois où ce message est revenu.
    pub fois: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Journal {
    pub disponible: bool,
    pub lignes: Vec<LigneJournal>,
    /// Lignes d'erreur lues (avant regroupement).
    pub total: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Proc {
    pub pid: u32,
    pub nom: String,
    pub utilisateur: String,
    /// Pourcentage d'un cœur.
    pub cpu: f32,
    pub memoire_mo: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Processus {
    pub par_cpu: Vec<Proc>,
    pub par_memoire: Vec<Proc>,
    pub total: usize,
}

/// Lecture seule : `{"quoi": "etat" | "services" | "journal" | "processus", …}` → JSON simple.
/// Jamais d'accord demandé, jamais de droits d'administrateur. Options : docs/ADMIN.md.
pub fn voir(demande: &Value) -> Value {
    // Pas de config.toml créé pour une simple lecture.
    let cfg = if crate::paths::config_file().exists() { crate::config::Config::load().admin } else { AdminCfg::default() };
    voir_avec(demande, &cfg)
}

/// Comme `voir`, avec les réglages `[admin]` déjà lus.
pub fn voir_avec(demande: &Value, cfg: &AdminCfg) -> Value {
    let entier = |k: &str, defaut: usize, max: usize| demande.get(k).and_then(Value::as_u64).map(|n| n as usize).unwrap_or(defaut).clamp(1, max);
    let mot = |k: &str| demande.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let vue = match mot("quoi").as_str() {
        "etat" => Vue::Etat(etat(demande.get("maj").and_then(Value::as_bool).unwrap_or(false))),
        "services" => Vue::Services(services(&mot("portee"), &mot("filtre"), entier("max", 30, 100), cfg)),
        "journal" => Vue::Journal(journal(entier("lignes", 15, 60))),
        "processus" => Vue::Processus(processus(entier("max", 6, 20))),
        autre => Vue::Erreur { erreur: t!("vue inconnue : « {} » (etat, services, journal ou processus)", court(autre, 40)) },
    };
    serde_json::to_value(vue).unwrap_or_else(|e| json!({"quoi": "erreur", "erreur": e.to_string()}))
}

// --- état ---------------------------------------------------------------------------

/// (temps occupé, temps total) de la première ligne de /proc/stat.
fn temps_cpu(stat: &str) -> Option<(u64, u64)> {
    let l = stat.lines().find(|l| l.starts_with("cpu "))?;
    let v: Vec<u64> = l.split_whitespace().skip(1).filter_map(|x| x.parse().ok()).collect();
    if v.len() < 4 {
        return None;
    }
    // user nice system idle iowait irq softirq steal : les invités (guest) sont déjà dans user.
    let total: u64 = v.iter().take(8).sum();
    let repos = v[3] + v.get(4).copied().unwrap_or(0);
    Some((total.saturating_sub(repos), total))
}

fn occupation(a: (u64, u64), b: (u64, u64)) -> Option<f32> {
    let total = b.1.checked_sub(a.1).filter(|t| *t > 0)?;
    Some((b.0.saturating_sub(a.0) as f32 / total as f32 * 100.0).clamp(0.0, 100.0))
}

fn memoire(meminfo: &str) -> (Option<Memoire>, Option<Memoire>) {
    let ko = |k: &str| meminfo.lines().find_map(|l| l.strip_prefix(k)).and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok());
    let paire = |total: Option<u64>, libre: Option<u64>| match (total, libre) {
        (Some(t), Some(l)) if t > 0 => Some(Memoire { total_mo: t / 1024, utilise_mo: t.saturating_sub(l) / 1024 }),
        _ => None,
    };
    (paire(ko("MemTotal:"), ko("MemAvailable:")), paire(ko("SwapTotal:"), ko("SwapFree:")))
}

/// Disques réels d'après `df -P -k` (comme src/sante.rs) : un par périphérique, sans les
/// montages d'AppImage, de Snap ni les systèmes de fichiers en mémoire.
fn disques(df: &str) -> Vec<Disque> {
    let mut vus = std::collections::HashSet::new();
    let mut v = vec![];
    // L'en-tête (et toute ligne qui n'est pas un montage) tombe d'elle-même : pas de nombres.
    for l in df.lines() {
        let f: Vec<&str> = l.split_whitespace().collect();
        if f.len() < 6 {
            continue;
        }
        let (source, montage) = (f[0], f[5..].join(" "));
        let reel = source.starts_with("/dev/") || source.starts_with("//") || source.contains(":/");
        let bruit = montage.starts_with("/snap/") || montage.starts_with("/tmp/.mount_") || montage.starts_with("/var/lib/docker") || (montage.starts_with("/run/") && !montage.starts_with("/run/media/"));
        let (Ok(total), Ok(libre), Ok(pc)) = (f[1].parse::<f64>(), f[3].parse::<f64>(), f[4].trim_end_matches('%').parse::<u8>()) else { continue };
        if !reel || bruit || total <= 0.0 || !vus.insert(source.to_string()) {
            continue;
        }
        let go = |ko: f64| (ko / 1024.0 / 1024.0 * 10.0).round() / 10.0;
        v.push(Disque { montage, total_go: go(total), libre_go: go(libre), pc });
        if v.len() >= 12 {
            break;
        }
    }
    v
}

/// Températures : la plus haute de chaque capteur hwmon ; sinon les zones thermiques.
/// `classe` : /sys/class (un dossier d'essai dans les tests).
fn temperatures(classe: &Path) -> Vec<Temperature> {
    let plausible = |milli: i64| (1_000..150_000).contains(&milli);
    let mut v: Vec<Temperature> = vec![];
    let mut dossiers: Vec<PathBuf> = std::fs::read_dir(classe.join("hwmon")).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    dossiers.sort();
    for d in dossiers {
        let Some(nom) = lire(d.join("name")) else { continue };
        let max = std::fs::read_dir(&d)
            .map(|rd| {
                rd.flatten()
                    .filter(|e| {
                        let n = e.file_name().to_string_lossy().into_owned();
                        n.starts_with("temp") && n.ends_with("_input")
                    })
                    .filter_map(|e| lire(e.path())?.parse::<i64>().ok())
                    .filter(|m| plausible(*m))
                    .max()
            })
            .unwrap_or(None);
        if let Some(m) = max {
            let c = m as f32 / 1000.0;
            // Deux capteurs du même nom (deux disques NVMe) : le plus chaud.
            match v.iter_mut().find(|t| t.nom == nom) {
                Some(t) => t.c = t.c.max(c),
                None => v.push(Temperature { nom: court(&nom, 24), c }),
            }
        }
    }
    if v.is_empty() {
        let mut zones: Vec<PathBuf> = std::fs::read_dir(classe.join("thermal")).map(|d| d.flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("thermal_zone"))).collect()).unwrap_or_default();
        zones.sort();
        for z in zones {
            if let (Some(nom), Some(m)) = (lire(z.join("type")), lire(z.join("temp")).and_then(|t| t.parse::<i64>().ok()).filter(|m| plausible(*m))) {
                v.push(Temperature { nom: court(&nom, 24), c: m as f32 / 1000.0 });
            }
        }
    }
    v.truncate(8);
    v
}

/// Batterie de l'ordinateur (pas celle d'une souris) et présence du secteur.
fn batterie(alim: &Path) -> Option<Batterie> {
    let mut dossiers: Vec<PathBuf> = std::fs::read_dir(alim).ok()?.flatten().map(|e| e.path()).collect();
    dossiers.sort();
    let secteur = dossiers.iter().filter(|d| lire(d.join("type")).as_deref() == Some("Mains")).find_map(|d| lire(d.join("online"))).map(|o| o == "1");
    dossiers.iter().filter(|d| lire(d.join("type")).as_deref() == Some("Battery") && lire(d.join("scope")).as_deref() != Some("Device")).find_map(|d| {
        let pc = lire(d.join("capacity"))?.parse::<u8>().ok()?.min(100);
        Some(Batterie { pc, etat: lire(d.join("status")).unwrap_or_default(), secteur })
    })
}

/// Le noyau en marche a-t-il été remplacé (ses modules ne sont plus là) ? `None` : inconnu.
fn redemarrage(noyau: Option<&str>) -> Option<bool> {
    let flatpak = crate::hote::flatpak();
    if !flatpak && (Path::new("/run/reboot-required").exists() || Path::new("/var/run/reboot-required").exists()) {
        return Some(true);
    }
    let racines: &[&str] = if flatpak { &["/run/host/usr/lib/modules"] } else { &["/usr/lib/modules", "/lib/modules"] };
    let noyau = noyau.filter(|n| !n.is_empty())?;
    racines.iter().any(|d| Path::new(d).is_dir()).then(|| !racines.iter().any(|d| Path::new(d).join(noyau).exists()))
}

fn etat(avec_maj: bool) -> Etat {
    let premier = lire("/proc/stat").and_then(|s| temps_cpu(&s));
    let debut = Instant::now();
    let noyau = lire("/proc/sys/kernel/osrelease");
    let (memoire, echange) = memoire(&lire("/proc/meminfo").unwrap_or_default());
    let charge = lire("/proc/loadavg").and_then(|l| {
        let v: Vec<f32> = l.split_whitespace().take(3).filter_map(|x| x.parse().ok()).collect();
        (v.len() == 3).then(|| [v[0], v[1], v[2]])
    });
    let mut e = Etat {
        hote: lire(crate::hote::etc("/etc/hostname")).or_else(|| lire("/proc/sys/kernel/hostname")),
        systeme: lire(crate::hote::etc("/etc/os-release")).and_then(|t| {
            let champ = |k: &str| t.lines().find_map(|l| l.strip_prefix(k)).map(|v| v.trim_matches('"').to_string());
            champ("PRETTY_NAME=").or_else(|| champ("NAME="))
        }),
        allume_s: lire("/proc/uptime").and_then(|u| u.split_whitespace().next()?.parse::<f64>().ok()).map(|s| s as u64),
        charge,
        coeurs: std::thread::available_parallelism().ok().map(|n| n.get() as u32),
        memoire,
        echange: echange.filter(|m| m.total_mo > 0),
        disques: sortie_df().map(|d| disques(&d)).unwrap_or_default(),
        temperatures: temperatures(Path::new("/sys/class")),
        batterie: batterie(Path::new("/sys/class/power_supply")),
        redemarrer: redemarrage(noyau.as_deref()),
        noyau,
        ..Default::default()
    };
    if avec_maj && crate::majsys::gestionnaire().is_some() {
        e.maj = crate::majsys::en_attente();
    }
    // Deux relevés du processeur à 200 ms au moins.
    if let Some(reste) = Duration::from_millis(200).checked_sub(debut.elapsed()) {
        std::thread::sleep(reste);
    }
    e.cpu_pc = premier.zip(lire("/proc/stat").and_then(|s| temps_cpu(&s))).and_then(|(a, b)| occupation(a, b));
    e
}

fn texte_etat(e: &Etat) -> String {
    let mut titre = match &e.hote {
        Some(h) => t!("Ordinateur « {} »", h),
        None => t!("Cet ordinateur").to_string(),
    };
    if let Some(s) = &e.systeme {
        titre.push_str(&format!(" — {s}"));
    }
    if let Some(n) = &e.noyau {
        titre.push_str(&t!(" (noyau {})", n));
    }
    let mut l = vec![titre];
    let mut marche = vec![];
    if let Some(s) = e.allume_s {
        marche.push(t!("Allumé depuis {}", duree(s)));
    }
    if let Some(c) = e.charge {
        marche.push(t!("charge {}", c.iter().map(|x| nombre(*x as f64, 2)).collect::<Vec<_>>().join(" ")));
    }
    if !marche.is_empty() {
        l.push(format!("• {}", marche.join(" · ")));
    }
    if let Some(p) = e.cpu_pc {
        let coeurs = e.coeurs.map(|c| t!(" ({} cœurs)", c)).unwrap_or_default();
        l.push(format!("• {}{coeurs}", t!("Processeur : {} %", nombre(p as f64, 0))));
    }
    let go = |mo: u64| nombre(mo as f64 / 1024.0, 1);
    if let Some(m) = &e.memoire {
        l.push(format!("• {}", t!("Mémoire : {} Go utilisés sur {} Go ({} %)", go(m.utilise_mo), go(m.total_mo), m.utilise_mo * 100 / m.total_mo.max(1))));
    }
    if let Some(m) = e.echange.as_ref().filter(|m| m.utilise_mo > 0) {
        l.push(format!("• {}", t!("Échange : {} Go utilisés sur {} Go", go(m.utilise_mo), go(m.total_mo))));
    }
    for d in &e.disques {
        l.push(format!("• {}", t!("Disque {} : {} Go libres sur {} Go ({} % utilisé)", d.montage, nombre(d.libre_go, if d.libre_go < 10.0 { 1 } else { 0 }), nombre(d.total_go, 0), d.pc)));
    }
    if !e.temperatures.is_empty() {
        l.push(format!("• {}", t!("Températures : {}", e.temperatures.iter().map(|x| format!("{} {} °C", x.nom, nombre(x.c as f64, 0))).collect::<Vec<_>>().join(" · "))));
    }
    if let Some(b) = &e.batterie {
        let etat = match b.etat.as_str() {
            "Charging" => t!("en charge").to_string(),
            "Discharging" => t!("sur batterie").to_string(),
            "Full" => t!("pleine").to_string(),
            "Not charging" => t!("branchée, ne charge pas").to_string(),
            autre => autre.to_string(),
        };
        l.push(format!("• {}", if etat.is_empty() { t!("Batterie : {} %", b.pc) } else { t!("Batterie : {} % ({})", b.pc, etat) }));
    }
    if let Some(n) = e.maj {
        l.push(format!("• {}", t!("Mises à jour en attente : {}", n)));
    }
    if e.redemarrer == Some(true) {
        l.push(format!("• {}", t!("Redémarrage conseillé : le noyau en marche a été remplacé.")));
    }
    l.join("\n")
}

// --- services -----------------------------------------------------------------------

/// systemd fait-il tourner cette machine ?
fn systemd() -> bool {
    crate::hote::existe("systemctl") && (crate::hote::flatpak() || Path::new("/run/systemd/system").exists())
}

fn unites_json(s: &str) -> Option<Vec<Service>> {
    let v: Value = serde_json::from_str(s.trim()).ok()?;
    let champ = |u: &Value, k: &str| u.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    Some(
        v.as_array()?
            .iter()
            .filter(|u| champ(u, "load") != "not-found" && !champ(u, "unit").is_empty())
            .map(|u| Service { nom: champ(u, "unit"), etat: champ(u, "active"), sous: champ(u, "sub"), description: court(&champ(u, "description"), 80) })
            .collect(),
    )
}

/// Sortie `--plain --no-legend` : « unité load active sub description… ».
fn unites_texte(s: &str) -> Vec<Service> {
    s.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            // Une puce (●) peut précéder l'unité sur les vieilles versions.
            let f = if f.first().is_some_and(|x| !x.contains('.')) { &f[1..] } else { &f[..] };
            (f.len() >= 4 && f[0].ends_with(".service") && f[1] != "not-found").then(|| Service { nom: f[0].to_string(), etat: f[2].to_string(), sous: f[3].to_string(), description: court(&f[4..].join(" "), 80) })
        })
        .collect()
}

fn unites(utilisateur: bool) -> Option<Vec<Service>> {
    let lancer = |fin: &[&str]| {
        let mut c = crate::hote::commande("systemctl");
        if utilisateur {
            c.arg("--user");
        }
        c.args(["list-units", "--type=service", "--all", "--no-pager"]).args(fin);
        borne(c, Duration::from_secs(8)).filter(|(code, _, _)| *code == Some(0)).map(|(_, o, _)| o)
    };
    // JSON d'abord (systemd ≥ 246), texte simple sinon.
    lancer(&["--output=json"]).and_then(|o| unites_json(&o)).or_else(|| lancer(&["--plain", "--no-legend"]).map(|o| unites_texte(&o)))
}

/// En panne d'abord, puis en marche, puis en transition ; avec un filtre, tout ce qui lui
/// correspond (services arrêtés compris). Liste bornée, comptes sur l'ensemble.
fn grouper(mut v: Vec<Service>, filtre: &str, max: usize) -> Groupe {
    let rang = |s: &Service| match (s.etat.as_str(), s.sous.as_str()) {
        ("failed", _) => 0,
        (_, "running") => 1,
        ("activating" | "deactivating" | "reloading", _) => 2,
        _ => 3,
    };
    // Unités passagères (une par application ouverte, par nom de bus) : après les vrais services.
    let passagere = |s: &Service| (s.nom.starts_with("app-") && s.nom.contains('@')) || s.nom.starts_with("dbus-:") || s.nom.starts_with("run-");
    let (total, en_panne, en_marche) = (v.len(), v.iter().filter(|s| rang(s) == 0).count(), v.iter().filter(|s| rang(s) == 1).count());
    let f = filtre.to_lowercase();
    v.retain(|s| if f.is_empty() { rang(s) < 3 } else { s.nom.to_lowercase().contains(&f) || s.description.to_lowercase().contains(&f) });
    v.sort_by(|a, b| rang(a).cmp(&rang(b)).then(passagere(a).cmp(&passagere(b))).then_with(|| a.nom.cmp(&b.nom)));
    v.truncate(max);
    Groupe { services: v, en_panne, en_marche, total }
}

const DELAI_SONDE: Duration = Duration::from_millis(2500);
const GARDE_SONDES: Duration = Duration::from_secs(10);

/// Adresse d'un service de cette machine ou du réseau privé : `http(s)://IP[:port]/…` avec
/// une adresse de bouclage, privée, de lien local ou Tailscale (100.64/10), ou `localhost`.
/// Jamais de nom à résoudre ni d'identifiants : la sonde ne doit frapper que du local.
pub fn url_locale(url: &str) -> Result<(), String> {
    let refus = || Err(t!("adresse de service refusée (seules les adresses http locales ou privées sont sondées) : {}", court(url, 80)));
    let Some(reste) = url.strip_prefix("http://").or_else(|| url.strip_prefix("https://")) else { return refus() };
    if url.len() > 300 || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return refus();
    }
    let autorite = reste.split(['/', '?', '#']).next().unwrap_or("");
    if autorite.contains('@') {
        return refus();
    }
    let (hote, port) = if let Some(v6) = autorite.strip_prefix('[') {
        let Some((h, suite)) = v6.split_once(']') else { return refus() };
        (h, suite.strip_prefix(':'))
    } else {
        match autorite.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (autorite, None),
        }
    };
    if port.is_some_and(|p| p.parse::<u16>().map(|n| n == 0).unwrap_or(true)) {
        return refus();
    }
    let locale = hote.eq_ignore_ascii_case("localhost")
        || match hote.parse::<std::net::IpAddr>() {
            Ok(std::net::IpAddr::V4(v)) => v.is_loopback() || v.is_private() || v.is_link_local() || (v.octets()[0] == 100 && (v.octets()[1] & 0xC0) == 64),
            Ok(std::net::IpAddr::V6(v)) => v.is_loopback() || (v.segments()[0] & 0xfe00) == 0xfc00 || (v.segments()[0] & 0xffc0) == 0xfe80,
            Err(_) => false,
        };
    if locale { Ok(()) } else { refus() }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(DELAI_SONDE))
        .max_redirects(0)
        .max_redirects_will_error(false)
        // 401 d'un service protégé, 302 vers une page de connexion : il répond, donc il vit.
        .http_status_as_error(false)
        // Services locaux : certificats souvent auto-signés (adresses privées seulement).
        .tls_config(ureq::tls::TlsConfig::builder().disable_verification(true).build())
        .build()
        .into()
}

/// Sonde HTTP d'un service local, comme le tableau de bord Sampana (services/health.py) :
/// 2,5 s au plus, « up » si le code est < 500, « degraded » sinon, « down » sans réponse.
fn sonder(nom: &str, url: &str) -> Web {
    let debut = Instant::now();
    let mut w = Web { nom: court(nom, 60), etat: "down".into(), ..Default::default() };
    match url_locale(url) {
        Err(e) => w.erreur = Some(e),
        Ok(()) => match agent().get(url).call() {
            Ok(r) => {
                let code = r.status().as_u16();
                w.etat = if code < 500 { "up" } else { "degraded" }.into();
                w.code = Some(code);
            }
            Err(e) => w.erreur = Some(court(&e.to_string(), 80)),
        },
    }
    w.ms = debut.elapsed().as_millis() as u64;
    w
}

/// État lu d'un tableau de bord Sampana (`{"services": [{"id", "label", "status", …}]}`).
fn sampana_json(corps: &str) -> Vec<Web> {
    let Ok(v) = serde_json::from_str::<Value>(corps) else { return vec![] };
    let Some(l) = v.get("services").and_then(Value::as_array) else { return vec![] };
    l.iter()
        .take(200)
        .filter_map(|s| {
            let nom = s.get("label").or_else(|| s.get("id")).and_then(Value::as_str)?;
            let etat = s.get("status").and_then(Value::as_str).filter(|e| ["up", "degraded", "down"].contains(e))?;
            Some(Web {
                nom: court(nom, 60),
                etat: etat.to_string(),
                code: s.get("code").and_then(Value::as_u64).and_then(|c| u16::try_from(c).ok()),
                erreur: s.get("error").and_then(Value::as_str).map(|e| court(e, 80)),
                ms: s.get("ms").and_then(Value::as_u64).unwrap_or(0),
            })
        })
        .collect()
}

/// Sonde de Sampana : adresse réglée (`[admin] sampana`), « non », ou vide = son port habituel
/// (8089 en bouclage), essayé seulement si quelque chose y écoute déjà (150 ms au plus).
fn sampana(reglage: &str) -> Vec<Web> {
    let url = match reglage.trim() {
        "non" | "no" | "off" => return vec![],
        "" => {
            let adresse = std::net::SocketAddr::from(([127, 0, 0, 1], 8089));
            if std::net::TcpStream::connect_timeout(&adresse, Duration::from_millis(150)).is_err() {
                return vec![];
            }
            "http://127.0.0.1:8089/".to_string()
        }
        u => u.to_string(),
    };
    if url_locale(&url).is_err() {
        return vec![];
    }
    let Ok(mut r) = agent().get(&url).call() else { return vec![] };
    if r.status().as_u16() != 200 {
        return vec![];
    }
    r.body_mut().with_config().limit(512 * 1024).read_to_string().map(|c| sampana_json(&c)).unwrap_or_default()
}

/// Sondes web (déclarées, puis Sampana), en parallèle ; résultat gardé 10 secondes.
fn sondes(cfg: &AdminCfg) -> (Vec<Web>, Vec<Web>) {
    type Garde = Option<(Instant, String, (Vec<Web>, Vec<Web>))>;
    static G: std::sync::Mutex<Garde> = std::sync::Mutex::new(None);
    let cle = format!("{}|{}", cfg.sampana, cfg.services.iter().map(|s| format!("{}={}", s.nom, s.url)).collect::<Vec<_>>().join("|"));
    if let Some((quand, c, r)) = G.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        if *c == cle && quand.elapsed() < GARDE_SONDES {
            return r.clone();
        }
    }
    let r = std::thread::scope(|s| {
        let fils: Vec<_> = cfg.services.iter().take(40).map(|d| s.spawn(move || sonder(&d.nom, &d.url))).collect();
        let samp = s.spawn(|| sampana(&cfg.sampana));
        (fils.into_iter().filter_map(|f| f.join().ok()).collect::<Vec<_>>(), samp.join().unwrap_or_default())
    });
    *G.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), cle, r.clone()));
    r
}

fn services(portee: &str, filtre: &str, max: usize, cfg: &AdminCfg) -> Services {
    let mut s = Services { systemd: systemd(), filtre: court(filtre, 60), ..Default::default() };
    if s.systemd {
        if portee != "utilisateur" {
            s.systeme = unites(false).map(|v| grouper(v, filtre, max));
        }
        if portee != "systeme" {
            s.utilisateur = unites(true).map(|v| grouper(v, filtre, max));
        }
    }
    let (web, samp) = sondes(cfg);
    let f = filtre.to_lowercase();
    let garde = |l: Vec<Web>| l.into_iter().filter(|w| f.is_empty() || w.nom.to_lowercase().contains(&f)).collect::<Vec<_>>();
    s.web = garde(web);
    s.sampana = garde(samp);
    s
}

fn sans_suffixe(nom: &str) -> &str {
    nom.strip_suffix(".service").unwrap_or(nom)
}

/// Noms montrés par ligne dans la bulle (le JSON, lui, garde toute la liste bornée).
const NOMS_MONTRES: usize = 18;

fn texte_groupe(l: &mut Vec<String>, titre: String, g: &Groupe, filtre: bool) {
    l.push(titre);
    for s in g.services.iter().filter(|s| s.etat == "failed") {
        l.push(if s.description.is_empty() { format!("✗ {}", sans_suffixe(&s.nom)) } else { format!("✗ {} — {}", sans_suffixe(&s.nom), s.description) });
    }
    let noms = |garder: &dyn Fn(&Service) -> bool| g.services.iter().filter(|s| s.etat != "failed" && garder(s)).map(|s| sans_suffixe(&s.nom).to_string()).collect::<Vec<_>>();
    let marche = noms(&|s| s.sous == "running");
    if !marche.is_empty() {
        let montres = marche.len().min(NOMS_MONTRES);
        let reste = if filtre { marche.len() - montres } else { g.en_marche.saturating_sub(montres) };
        let suite = if reste > 0 { format!(" … (+{reste})") } else { String::new() };
        l.push(format!("{}{suite}", t!("En marche : {}", marche[..montres].join(", "))));
    }
    let autres = noms(&|s| s.sous != "running");
    if !autres.is_empty() {
        let montres = autres.len().min(NOMS_MONTRES);
        let suite = if autres.len() > montres { format!(" … (+{})", autres.len() - montres) } else { String::new() };
        l.push(format!("{}{suite}", t!("Arrêtés ou en attente : {}", autres[..montres].join(", "))));
    }
}

fn texte_web(l: &mut Vec<String>, titre: &str, v: &[Web]) {
    if v.is_empty() {
        return;
    }
    l.push(titre.to_string());
    for w in v {
        let detail = match (&w.code, &w.erreur) {
            (Some(c), _) => format!(" ({c}, {} ms)", w.ms),
            (None, Some(e)) => format!(" ({e})"),
            _ => String::new(),
        };
        l.push(match w.etat.as_str() {
            "up" => format!("● {} : {}{detail}", w.nom, t!("en ligne")),
            "degraded" => format!("◐ {} : {}{detail}", w.nom, t!("en difficulté")),
            _ => format!("✗ {} : {}{detail}", w.nom, t!("injoignable")),
        });
    }
}

fn texte_services(s: &Services) -> String {
    let mut l = vec![];
    if !s.systemd {
        l.push(t!("Cette machine n'utilise pas systemd : je ne sais pas lister ses services.").to_string());
    }
    if let Some(g) = &s.systeme {
        texte_groupe(&mut l, t!("Services du système : {} en panne, {} en marche", g.en_panne, g.en_marche), g, !s.filtre.is_empty());
    }
    if let Some(g) = &s.utilisateur {
        texte_groupe(&mut l, t!("Services de ta session : {} en panne, {} en marche", g.en_panne, g.en_marche), g, !s.filtre.is_empty());
    }
    texte_web(&mut l, t!("Services web :"), &s.web);
    texte_web(&mut l, t!("Suivis par Sampana :"), &s.sampana);
    l.join("\n")
}

// --- journal ------------------------------------------------------------------------

/// Lignes `journalctl -o short-iso` : regroupées (même source, même message), secrets
/// masqués comme dans le journal des échanges, les `max` dernières gardées.
fn lire_journal(sortie: &str, max: usize) -> Journal {
    let mut lignes: Vec<LigneJournal> = vec![];
    let mut total = 0;
    for l in sortie.lines() {
        let Some((quand, reste)) = l.split_once(' ') else { continue };
        if !(quand.len() >= 19 && quand.as_bytes()[0].is_ascii_digit() && quand.contains('T')) {
            continue;
        }
        // « hôte source[pid]: message ».
        let reste = reste.split_once(' ').map(|(_, r)| r).unwrap_or(reste);
        let (source, message) = match reste.split_once(": ") {
            Some((s, m)) if !s.contains(' ') => (s.split('[').next().unwrap_or(s).to_string(), m),
            _ => (String::new(), reste),
        };
        let message = court(&crate::souvenirs::masquer(message.trim()), 300);
        if message.is_empty() {
            continue;
        }
        total += 1;
        // Même message à un nombre près (secteur de disque, numéro de processus) : une seule ligne,
        // qui garde le dernier texte.
        if let Some(i) = lignes.iter().position(|x| x.source == source && sans_nombres(&x.message) == sans_nombres(&message)) {
            let mut x = lignes.remove(i);
            x.fois += 1;
            x.quand = quand.to_string();
            x.message = message;
            lignes.push(x);
        } else {
            lignes.push(LigneJournal { quand: quand.to_string(), source: court(&source, 40), message, fois: 1 });
        }
    }
    let debut = lignes.len().saturating_sub(max);
    Journal { disponible: true, lignes: lignes.split_off(debut), total }
}

fn sans_nombres(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if !c.is_ascii_digit() {
            out.push(c);
        } else if !out.ends_with('#') {
            out.push('#');
        }
    }
    out
}

fn journal(max: usize) -> Journal {
    // Erreurs (priorité 3 et plus graves) de ce démarrage, système et session.
    match sortie("journalctl", &["-p", "3", "-b", "-n", "200", "--no-pager", "-q", "-o", "short-iso"]) {
        Some(o) => lire_journal(&o, max),
        None => Journal::default(),
    }
}

fn texte_journal(j: &Journal) -> String {
    if !j.disponible {
        return t!("Le journal du système (journalctl) n'est pas lisible sur cette machine.").into();
    }
    if j.lignes.is_empty() {
        return t!("Aucune erreur dans le journal depuis le démarrage.").into();
    }
    let mut l = vec![t!("Dernières erreurs du journal ({} depuis le démarrage, les mêmes regroupées) :", j.total)];
    for x in &j.lignes {
        let heure = x.quand.get(11..16).unwrap_or("");
        let fois = if x.fois > 1 { format!(" (×{})", x.fois) } else { String::new() };
        let source = if x.source.is_empty() { String::new() } else { format!("{} : ", x.source) };
        l.push(format!("• {heure} {source}{}{fois}", x.message));
    }
    l.join("\n")
}

// --- processus ----------------------------------------------------------------------

/// Un processus tel que lu de /proc (ou de `ps` dans le Flatpak, qui ne voit pas /proc de la machine).
#[derive(Debug, Clone, PartialEq, Default)]
struct Brut {
    pid: u32,
    ppid: u32,
    uid: u32,
    /// Session (le meneur a `pid == sid`).
    sid: u32,
    tty: i64,
    nom: String,
    /// Temps de processeur consommé, en tics d'horloge.
    tics: u64,
    rss_ko: u64,
    cpu: f32,
}

fn tics_par_seconde() -> f64 {
    // SAFETY : simple lecture d'une constante du système.
    let t = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    if t > 0 { t as f64 } else { 100.0 }
}

fn page_ko() -> u64 {
    // SAFETY : simple lecture d'une constante du système.
    let p = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    if p > 0 { p as u64 / 1024 } else { 4 }
}

/// /proc/PID/stat : « pid (nom) état ppid pgrp session tty … utime stime … rss ». Le nom peut
/// contenir des espaces et des parenthèses : on coupe à la dernière « ) ».
fn lire_stat(stat: &str, uid: u32, page_ko: u64) -> Option<Brut> {
    let (ouvre, ferme) = (stat.find('(')?, stat.rfind(')')?);
    let pid = stat[..ouvre].trim().parse().ok()?;
    let f: Vec<&str> = stat.get(ferme + 1..)?.split_whitespace().collect();
    let n = |i: usize| f.get(i).and_then(|x| x.parse::<i64>().ok());
    Some(Brut {
        pid,
        ppid: n(1)? as u32,
        uid,
        sid: n(3)?.max(0) as u32,
        tty: n(4)?,
        nom: stat[ouvre + 1..ferme].to_string(),
        tics: (n(11)? + n(12)?) as u64,
        rss_ko: n(21)?.max(0) as u64 * page_ko,
        cpu: 0.0,
    })
}

fn un_proc(pid: u32) -> Option<Brut> {
    use std::os::unix::fs::MetadataExt;
    let d = PathBuf::from(format!("/proc/{pid}"));
    let uid = std::fs::metadata(&d).ok()?.uid();
    let mut b = lire_stat(&std::fs::read_to_string(d.join("stat")).ok()?, uid, page_ko())?;
    // Le noyau coupe le nom à 15 caractères : le nom du programme lancé le complète (jamais
    // ses arguments, qui peuvent contenir des secrets).
    if b.nom.len() >= 15 {
        if let Some(complet) = std::fs::read(d.join("cmdline")).ok().and_then(|c| {
            let premier = String::from_utf8_lossy(c.split(|o| *o == 0).next()?).into_owned();
            Path::new(&premier).file_name().map(|n| n.to_string_lossy().into_owned())
        }) {
            if complet.starts_with(&b.nom) && complet.len() <= 48 {
                b.nom = complet;
            }
        }
    }
    Some(b)
}

fn releve_proc() -> HashMap<u32, Brut> {
    let Ok(rd) = std::fs::read_dir("/proc") else { return HashMap::new() };
    rd.flatten().filter_map(|e| e.file_name().to_string_lossy().parse::<u32>().ok()).filter_map(un_proc).map(|b| (b.pid, b)).collect()
}

/// `ps -eo pid=,ppid=,uid=,sid=,pcpu=,rss=,comm=` (une ligne par processus).
fn lire_ps(s: &str) -> Vec<Brut> {
    s.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            if f.len() < 7 {
                return None;
            }
            Some(Brut {
                pid: f[0].parse().ok()?,
                ppid: f[1].parse().ok()?,
                uid: f[2].parse().ok()?,
                sid: f[3].parse().unwrap_or(0),
                tty: 0,
                nom: f[6..].join(" "),
                tics: 0,
                rss_ko: f[5].parse().ok()?,
                cpu: f[4].replace(',', ".").parse().unwrap_or(0.0),
            })
        })
        .collect()
}

const COLONNES_PS: &str = "pid=,ppid=,uid=,sid=,pcpu=,rss=,comm=";

/// Tous les processus, avec leur part de processeur (deux relevés à 300 ms).
fn tous() -> Vec<Brut> {
    let avant = if crate::hote::flatpak() { HashMap::new() } else { releve_proc() };
    if avant.is_empty() {
        return sortie("ps", &["-eo", COLONNES_PS]).map(|s| lire_ps(&s)).unwrap_or_default();
    }
    let debut = Instant::now();
    std::thread::sleep(Duration::from_millis(300));
    let secondes = debut.elapsed().as_secs_f64().max(0.05);
    let tics = tics_par_seconde();
    releve_proc()
        .into_values()
        .map(|mut b| {
            if let Some(a) = avant.get(&b.pid).filter(|a| a.nom == b.nom || a.tics <= b.tics) {
                b.cpu = (b.tics.saturating_sub(a.tics) as f64 / tics / secondes * 100.0) as f32;
            }
            b
        })
        .collect()
}

/// Un processus de la machine, relu à l'instant.
fn un(pid: u32) -> Option<Brut> {
    if crate::hote::flatpak() {
        return sortie("ps", &["-o", COLONNES_PS, "-p", &pid.to_string()]).and_then(|s| lire_ps(&s).into_iter().next());
    }
    un_proc(pid)
}

fn noms_utilisateurs(passwd: &str) -> HashMap<u32, String> {
    passwd
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            Some((f.get(2)?.parse().ok()?, f.first()?.to_string()))
        })
        .collect()
}

fn utilisateurs() -> HashMap<u32, String> {
    noms_utilisateurs(&std::fs::read_to_string(crate::hote::etc("/etc/passwd")).unwrap_or_default())
}

fn classer(tous: Vec<Brut>, noms: &HashMap<u32, String>, max: usize) -> Processus {
    let total = tous.len();
    let mut v: Vec<Proc> = tous
        .into_iter()
        .map(|b| Proc { pid: b.pid, nom: court(&b.nom, 48), utilisateur: noms.get(&b.uid).cloned().unwrap_or_else(|| b.uid.to_string()), cpu: (b.cpu * 10.0).round() / 10.0, memoire_mo: b.rss_ko / 1024 })
        .collect();
    v.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then(b.memoire_mo.cmp(&a.memoire_mo)));
    let par_cpu: Vec<Proc> = v.iter().take(max).filter(|p| p.cpu > 0.0).cloned().collect();
    v.sort_by(|a, b| b.memoire_mo.cmp(&a.memoire_mo).then(a.pid.cmp(&b.pid)));
    v.truncate(max);
    Processus { par_cpu, par_memoire: v, total }
}

fn processus(max: usize) -> Processus {
    classer(tous(), &utilisateurs(), max)
}

fn texte_processus(p: &Processus) -> String {
    if p.par_memoire.is_empty() {
        return t!("Je n'arrive pas à lire les processus de cette machine.").into();
    }
    let ligne = |x: &Proc| format!("• {}", t!("{} (n° {}, {}) — {} % · {}", x.nom, x.pid, x.utilisateur, nombre(x.cpu as f64, 1), taille_mo(x.memoire_mo)));
    let mut l = vec![];
    if !p.par_cpu.is_empty() {
        l.push(t!("Les plus gourmands en processeur (sur {} processus) :", p.total));
        l.extend(p.par_cpu.iter().map(&ligne));
    }
    l.push(t!("Les plus gourmands en mémoire :").to_string());
    l.extend(p.par_memoire.iter().map(&ligne));
    l.join("\n")
}

// --- texte ---------------------------------------------------------------------------

/// Une vue (le JSON rendu par `voir`, d'ici ou d'un autre appareil) en phrases courtes,
/// lisibles dans la bulle.
pub fn texte(vue: &Value) -> String {
    match serde_json::from_value::<Vue>(vue.clone()) {
        Ok(Vue::Etat(e)) => texte_etat(&e),
        Ok(Vue::Services(s)) => texte_services(&s),
        Ok(Vue::Journal(j)) => texte_journal(&j),
        Ok(Vue::Processus(p)) => texte_processus(&p),
        Ok(Vue::Erreur { erreur }) => erreur,
        Err(e) => t!("réponse illisible : {}", e),
    }
}

/// `/etat` : l'état chiffré, les services en panne, et où trouver le détail.
pub fn resume() -> String {
    let mut l = vec![texte(&voir(&json!({"quoi": "etat", "maj": true})))];
    if let Ok(Vue::Services(s)) = serde_json::from_value::<Vue>(voir(&json!({"quoi": "services"}))) {
        let pannes: Vec<String> = [&s.systeme, &s.utilisateur].into_iter().flatten().flat_map(|g| g.services.iter().filter(|x| x.etat == "failed").map(|x| sans_suffixe(&x.nom).to_string())).collect();
        if !pannes.is_empty() {
            l.push(format!("• {}", t!("Services en panne : {}", pannes.join(", "))));
        }
        let muets: Vec<String> = s.web.iter().chain(&s.sampana).filter(|w| w.etat != "up").map(|w| w.nom.clone()).collect();
        if !muets.is_empty() {
            l.push(format!("• {}", t!("Services web qui ne répondent pas bien : {}", muets.join(", "))));
        }
    }
    l.push(t!("Détail : /services · /journal · /processus · /sante").to_string());
    l.join("\n")
}

// --- actions ------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Portee {
    /// Service de la session (`systemctl --user`), sans droits particuliers.
    Utilisateur,
    /// Service du système : `sudo systemctl …` dans le terminal de la bulle.
    Systeme,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerbeService {
    Demarrer,
    Arreter,
    Relancer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerbeAlim {
    Verrouiller,
    Veille,
    Redemarrer,
    Eteindre,
}

/// Ce qui change la machine : toujours validé (`valide`) puis confirmé (`decrire`) avant
/// `executer`. Forme JSON : `{"action": "service", "nom": "x.service", "portee": "systeme",
/// "verbe": "relancer"}`, `{"action": "alimentation", "verbe": "veille"}`,
/// `{"action": "arreter", "pid": 1234, "nom": "firefox"}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Service { nom: String, portee: Portee, verbe: VerbeService },
    Alimentation { verbe: VerbeAlim },
    /// Demande polie de s'arrêter (SIGTERM, jamais SIGKILL). `nom` : celui que la personne a
    /// vu ; si le numéro a été repris par un autre programme entre-temps, rien n'est arrêté.
    Arreter {
        pid: u32,
        #[serde(default)]
        nom: String,
    },
}

/// Ce qu'une action lance. `racine` : il faut les droits d'administrateur, donc `sudo` dans
/// le terminal de la bulle (jamais lancé directement, jamais de mot de passe ici).
#[derive(Debug, Clone, PartialEq)]
pub struct Commande {
    pub programme: String,
    pub args: Vec<String>,
    pub racine: bool,
}

impl Commande {
    fn nouvelle(programme: &str, args: &[&str], racine: bool) -> Self {
        Self { programme: programme.into(), args: args.iter().map(|a| a.to_string()).collect(), racine }
    }

    /// La ligne de shell, telle qu'elle est montrée et (pour `racine`) passée au terminal.
    pub fn ligne(&self) -> String {
        let mot = |m: &str| {
            let simple = !m.is_empty() && m.chars().all(|c| c.is_ascii_alphanumeric() || "@_.:-=/".contains(c));
            if simple { m.to_string() } else { format!("'{}'", m.replace('\'', "'\\''")) }
        };
        let mut l = if self.racine { vec!["sudo".to_string()] } else { vec![] };
        l.push(mot(&self.programme));
        l.extend(self.args.iter().map(|a| mot(a)));
        l.join(" ")
    }
}

/// Suite d'une action exécutée.
#[derive(Debug, Clone, PartialEq)]
pub enum Suite {
    /// Faite, avec ce qu'il y a à en dire.
    Fait(String),
    /// Lancée dans le terminal de la bulle (dossier à suivre) : le mot de passe s'y tape.
    Terminal(PathBuf),
    /// Lancée dans un terminal à part (pas de terminal dans la bulle) ; le texte dit où.
    Fenetre(String),
}

/// Nom d'unité strict : lettres, chiffres, `@ _ . : -`, fini par `.service`, jamais de tiret
/// en tête (ce serait une option de systemctl).
pub fn nom_unite_valide(nom: &str) -> bool {
    nom.len() > ".service".len()
        && nom.len() <= 255
        && nom.ends_with(".service")
        && !nom.starts_with('-')
        && !nom.starts_with('.')
        && nom.chars().all(|c| c.is_ascii_alphanumeric() || "@_.:-".contains(c))
}

/// Services dont l'arrêt ou la relance ferme la session ou coupe la machine de tout.
const UNITES_GARDEES: &[&str] = &[
    "dbus.service", "dbus-broker.service", "systemd-logind.service", "display-manager.service", "sddm.service", "gdm.service",
    "gdm3.service", "lightdm.service", "greetd.service", "ly.service",
];
const PREFIXES_GARDES: &[&str] = &["user@", "getty@", "plasma-kwin", "org.gnome.Shell", "gnome-shell", "gnome-session"];

/// L'unité systemd de ce processus, d'après /proc/self/cgroup (« …/app.slice/lkatta.service »).
fn unite_de(cgroup: &str) -> Option<String> {
    cgroup.lines().filter_map(|l| l.rsplit(':').next()).filter_map(|chemin| chemin.rsplit('/').next()).find(|u| u.ends_with(".service")).map(str::to_string)
}

/// Programmes qui font tourner la session ou le système : jamais arrêtés.
const PROCESSUS_GARDES: &[&str] = &[
    "lkatta", "systemd", "(sd-pam)", "init", "plasmashell", "gnome-shell", "Xorg", "X", "Xwayland", "dbus-daemon", "dbus-broker", "dbus-broker-launch",
    "login", "sddm", "sddm-helper", "lightdm", "greetd", "ksmserver", "sway", "Hyprland", "wayfire", "labwc", "river", "niri", "cinnamon", "xfce4-session",
    "xfwm4", "mate-session", "lxqt-session", "sshd", "bwrap", "flatpak-session-helper",
];
const PREFIXES_PROCESSUS: &[&str] = &["kwin_", "systemd-", "gnome-session", "gdm", "startplasma", "sddm-", "Xorg."];

/// Ce qui est protégé d'un arrêt, sur cette machine, à cet instant.
#[derive(Debug, Clone, Default)]
struct Contexte {
    uid: u32,
    /// L Katta et tout ce qui le fait tourner (ses parents, jusqu'au gestionnaire de session).
    proteges: Vec<u32>,
    /// Meneurs de la session de connexion.
    meneurs: Vec<u32>,
}

impl Contexte {
    fn reel() -> Self {
        // SAFETY : appels sans effet de bord.
        let (uid, sid) = unsafe { (libc::getuid(), libc::getsid(0)) };
        let mut c = Contexte { uid, proteges: vec![std::process::id()], meneurs: vec![] };
        if crate::hote::flatpak() {
            // Les numéros du bac à sable ne sont pas ceux de la machine : seuls les noms protègent.
            return c;
        }
        if sid > 1 {
            c.meneurs.push(sid as u32);
        }
        let mut pid = std::process::id();
        for _ in 0..64 {
            let Some(b) = un_proc(pid) else { break };
            if b.sid > 1 && !c.meneurs.contains(&b.sid) {
                c.meneurs.push(b.sid);
            }
            if b.ppid <= 1 {
                break;
            }
            c.proteges.push(b.ppid);
            pid = b.ppid;
        }
        // logind : le meneur de la session graphique ou de la console.
        if let Some(id) = std::env::var("XDG_SESSION_ID").ok().filter(|i| !i.is_empty() && i.chars().all(|c| c.is_ascii_alphanumeric())) {
            if let Some(m) = lire(format!("/run/systemd/sessions/{id}")).and_then(|t| t.lines().find_map(|l| l.strip_prefix("LEADER=")?.trim().parse::<u32>().ok())) {
                c.meneurs.push(m);
            }
        }
        c
    }
}

/// Pourquoi ce processus ne sera pas arrêté (`None` : rien ne s'y oppose).
fn refus_arret(p: &Brut, c: &Contexte) -> Option<String> {
    if p.pid <= 1 || p.pid == 2 || p.ppid == 2 {
        return Some(t!("le processus n° {} fait partie du système : je n'y touche pas", p.pid));
    }
    if c.proteges.contains(&p.pid) || p.nom == "lkatta" {
        return Some(t!("c'est L Katta lui-même, ou ce qui le fait tourner : je ne l'arrête pas").into());
    }
    if p.uid != c.uid {
        return Some(t!("le processus n° {} appartient à un autre utilisateur : je n'y touche pas", p.pid));
    }
    // Meneur d'une session ouverte sur une console (tty1…tty63) : c'est la connexion elle-même.
    let (majeur, mineur) = ((p.tty >> 8) & 0xfff, (p.tty & 0xff) | ((p.tty >> 12) & 0xfff00));
    let console = p.pid == p.sid && majeur == 4 && (1..64).contains(&mineur);
    if PROCESSUS_GARDES.contains(&p.nom.as_str()) || PREFIXES_PROCESSUS.iter().any(|x| p.nom.starts_with(x)) || c.meneurs.contains(&p.pid) || console {
        return Some(t!("« {} » fait tourner ta session : l'arrêter fermerait tout", court(&p.nom, 48)));
    }
    None
}

/// Session à verrouiller : celle du maki, sinon la session graphique de l'utilisateur.
fn session_logind() -> Option<String> {
    let propre = |s: String| Some(s.trim().to_string()).filter(|s| !s.is_empty() && s.len() <= 32 && s.chars().all(|c| c.is_ascii_alphanumeric()));
    std::env::var("XDG_SESSION_ID").ok().and_then(propre).or_else(|| {
        // SAFETY : appel sans effet de bord.
        let uid = unsafe { libc::getuid() }.to_string();
        sortie("loginctl", &["show-user", &uid, "-p", "Display", "--value"]).and_then(propre)
    })
}

impl Action {
    /// Lit une action du JSON et la valide (porte d'entrée de la liaison et des outils).
    pub fn depuis(v: &Value) -> Result<Action, String> {
        let a: Action = serde_json::from_value(v.clone()).map_err(|e| t!("action incomprise : {}", e))?;
        a.valide()?;
        Ok(a)
    }

    /// Contrôle strict, refait juste avant d'exécuter : forme du nom d'unité, services et
    /// processus protégés, processus d'un autre utilisateur, numéro repris par un autre programme.
    pub fn valide(&self) -> Result<(), String> {
        match self {
            Action::Service { nom, portee, verbe } => {
                if !nom_unite_valide(nom) {
                    return Err(t!("nom de service refusé : « {} » (lettres, chiffres, @ _ . : - et « .service » à la fin)", court(nom, 60)));
                }
                if *verbe == VerbeService::Demarrer {
                    return Ok(());
                }
                let moi = lire("/proc/self/cgroup").and_then(|c| unite_de(&c));
                if *portee == Portee::Utilisateur && moi.as_deref() == Some(nom.as_str()) {
                    return Err(t!("« {} » est le service de L Katta lui-même : je ne l'arrête pas d'ici", nom));
                }
                if UNITES_GARDEES.contains(&nom.as_str()) || PREFIXES_GARDES.iter().any(|p| nom.starts_with(p)) {
                    return Err(t!("« {} » fait tourner ta session : l'arrêter ou le relancer fermerait tout", nom));
                }
                Ok(())
            }
            Action::Alimentation { .. } => Ok(()),
            Action::Arreter { pid, nom } => {
                if *pid <= 1 {
                    return Err(t!("le processus n° {} fait partie du système : je n'y touche pas", pid));
                }
                let Some(p) = un(*pid) else { return Err(t!("aucun processus n° {}", pid)) };
                if !nom.is_empty() && *nom != p.nom {
                    return Err(t!("le n° {} n'est plus « {} » mais « {} » : je n'arrête rien", pid, court(nom, 48), court(&p.nom, 48)));
                }
                refus_arret(&p, &Contexte::reel()).map_or(Ok(()), Err)
            }
        }
    }

    /// La question posée avant d'agir (bouton Oui / Non).
    pub fn decrire(&self) -> String {
        match self {
            Action::Service { nom, portee, verbe } => {
                let q = match (verbe, portee) {
                    (VerbeService::Demarrer, Portee::Utilisateur) => t!("Démarrer le service {} de ta session ?", nom),
                    (VerbeService::Arreter, Portee::Utilisateur) => t!("Arrêter le service {} de ta session ?", nom),
                    (VerbeService::Relancer, Portee::Utilisateur) => t!("Relancer le service {} de ta session ?", nom),
                    (VerbeService::Demarrer, Portee::Systeme) => t!("Démarrer le service système {} ?", nom),
                    (VerbeService::Arreter, Portee::Systeme) => t!("Arrêter le service système {} ?", nom),
                    (VerbeService::Relancer, Portee::Systeme) => t!("Relancer le service système {} ?", nom),
                };
                if *portee == Portee::Systeme { format!("{q} {}", t!("Tu taperas ton mot de passe toi-même dans le terminal.")) } else { q }
            }
            Action::Alimentation { verbe } => match verbe {
                VerbeAlim::Verrouiller => t!("Verrouiller la session ?").into(),
                VerbeAlim::Veille => t!("Mettre l'ordinateur en veille ?").into(),
                VerbeAlim::Redemarrer => t!("Redémarrer l'ordinateur ? Ce qui n'est pas enregistré sera perdu.").into(),
                VerbeAlim::Eteindre => t!("Éteindre l'ordinateur ? Ce qui n'est pas enregistré sera perdu.").into(),
            },
            Action::Arreter { pid, nom } => {
                let nom = if nom.is_empty() { un(*pid).map(|p| p.nom).unwrap_or_default() } else { nom.clone() };
                t!("Arrêter « {} » (processus n° {}) ? Ce qu'il n'a pas enregistré sera perdu.", court(&nom, 48), pid)
            }
        }
    }

    /// Ce qui sera lancé : directement avec les droits de l'utilisateur, ou (`racine`) par
    /// `sudo` dans le terminal.
    pub fn commande(&self) -> Commande {
        self.commande_avec(match self {
            Action::Alimentation { verbe: VerbeAlim::Verrouiller } => session_logind(),
            _ => None,
        })
    }

    fn commande_avec(&self, session: Option<String>) -> Commande {
        match self {
            Action::Service { nom, portee, verbe } => {
                let v = match verbe {
                    VerbeService::Demarrer => "start",
                    VerbeService::Arreter => "stop",
                    VerbeService::Relancer => "restart",
                };
                match portee {
                    Portee::Utilisateur => Commande::nouvelle("systemctl", &["--user", v, nom], false),
                    Portee::Systeme => Commande::nouvelle("systemctl", &[v, nom], true),
                }
            }
            Action::Alimentation { verbe } => match verbe {
                VerbeAlim::Verrouiller => match session {
                    Some(s) => Commande::nouvelle("loginctl", &["lock-session", &s], false),
                    None => Commande::nouvelle("loginctl", &["lock-session"], false),
                },
                VerbeAlim::Veille => Commande::nouvelle("systemctl", &["suspend"], false),
                VerbeAlim::Redemarrer => Commande::nouvelle("systemctl", &["reboot"], false),
                VerbeAlim::Eteindre => Commande::nouvelle("systemctl", &["poweroff"], false),
            },
            Action::Arreter { pid, .. } => Commande::nouvelle("kill", &["-TERM", &pid.to_string()], false),
        }
    }
}

/// Passe une ligne `sudo …` au terminal : celui de la bulle (la personne y tape son mot de
/// passe, écho coupé), sinon une fenêtre de terminal à part.
fn au_terminal(ligne: &str) -> Result<Suite, String> {
    if !crate::hote::existe("sudo") {
        return Err(t!("il faut les droits d'administrateur et « sudo » n'est pas installé ; à lancer toi-même en root : {}", ligne.trim_start_matches("sudo ")));
    }
    if crate::console::disponible() {
        return crate::console::lancer_commande(ligne).map(Suite::Terminal);
    }
    crate::terminal::run_visible(ligne).map(Suite::Fenetre)
}

/// Exécute une action déjà acceptée par la personne. Revalidée ici ; une action `racine`
/// part dans le terminal, les autres sont lancées avec les droits de l'utilisateur.
pub fn executer(a: &Action) -> Result<Suite, String> {
    a.valide()?;
    let c = a.commande();
    let ligne = c.ligne();
    if c.racine {
        return au_terminal(&ligne);
    }
    if let Action::Arreter { pid, .. } = a {
        if !crate::hote::flatpak() {
            // SAFETY : signal de fin poli à un processus de l'utilisateur, validé juste au-dessus.
            return if unsafe { libc::kill(*pid as libc::pid_t, libc::SIGTERM) } == 0 {
                Ok(Suite::Fait(t!("Demande d'arrêt envoyée au processus n° {}.", pid)))
            } else {
                Err(std::io::Error::last_os_error().to_string())
            };
        }
    }
    if !crate::hote::existe(&c.programme) {
        return Err(t!("« {} » n'est pas installé sur cette machine", c.programme));
    }
    let mut cmd = crate::hote::commande(&c.programme);
    // Jamais de fenêtre de mot de passe surgie d'ailleurs : si des droits manquent, on le voit.
    if c.programme == "systemctl" {
        cmd.arg("--no-ask-password");
    }
    cmd.args(&c.args);
    let alimentation = matches!(a, Action::Alimentation { .. });
    match borne(cmd, Duration::from_secs(if alimentation { 8 } else { 30 })) {
        None => Err(t!("impossible de lancer : {}", ligne)),
        // Veille, redémarrage : la commande peut ne rendre la main qu'après coup.
        Some((None, _, _)) if alimentation => Ok(Suite::Fait(t!("C'est demandé ({}).", ligne))),
        Some((None, _, _)) => Err(t!("pas de réponse après 30 secondes : {}", ligne)),
        Some((Some(0), _, _)) => Ok(Suite::Fait(match a {
            Action::Service { nom, .. } => {
                let actif = sortie_etat(nom);
                if actif.is_empty() { t!("C'est fait ({}).", ligne) } else { t!("C'est fait : {} est maintenant « {} ».", nom, actif) }
            }
            Action::Arreter { pid, .. } => t!("Demande d'arrêt envoyée au processus n° {}.", pid),
            Action::Alimentation { .. } => t!("C'est demandé ({}).", ligne),
        })),
        Some((_, _, err)) => {
            let bas = err.to_lowercase();
            let droits = ["authentication", "access denied", "not authorized", "permission denied", "authentification", "accès refusé"].iter().any(|m| bas.contains(m));
            // Veille, redémarrage ou extinction refusés sans mot de passe (autre session ouverte) :
            // la même commande, avec sudo, dans le terminal.
            if droits && matches!(a, Action::Alimentation { verbe } if *verbe != VerbeAlim::Verrouiller) {
                return au_terminal(&Commande { racine: true, ..c }.ligne());
            }
            Err(if err.trim().is_empty() { t!("la commande a échoué : {}", ligne) } else { court(err.trim(), 400) })
        }
    }
}

/// État d'un service de la session après une action (« active », « inactive », « failed »).
fn sortie_etat(nom: &str) -> String {
    let mut c = crate::hote::commande("systemctl");
    c.args(["--user", "is-active", nom]);
    borne(c, Duration::from_secs(5)).map(|(_, o, _)| o.trim().to_string()).unwrap_or_default()
}

/// Le nom du processus `pid`, tel qu'il sera montré dans la demande d'accord.
pub fn nom_processus(pid: u32) -> Option<String> {
    un(pid).map(|p| p.nom)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn essai(nom: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("lkatta-admin-{nom}-{}-{}", std::process::id(), fastrand::u32(..)));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn ecrire(d: &Path, fichier: &str, contenu: &str) {
        let p = d.join(fichier);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, contenu).unwrap();
    }

    #[test]
    fn processeur_et_memoire() {
        let a = temps_cpu("cpu  100 0 100 700 100 0 0 0 0 0\ncpu0 1 2 3 4\n").unwrap();
        let b = temps_cpu("cpu  150 0 150 750 150 0 0 0 0 0\n").unwrap();
        assert_eq!(a, (200, 1000));
        // 100 tics occupés sur 200 écoulés.
        assert_eq!(occupation(a, b), Some(50.0));
        assert_eq!(occupation(a, a), None);
        assert!(temps_cpu("intr 1 2 3").is_none());
        let (m, e) = memoire("MemTotal:       16384000 kB\nMemFree: 100 kB\nMemAvailable:    8192000 kB\nSwapTotal:       4096000 kB\nSwapFree:        4096000 kB\n");
        assert_eq!(m, Some(Memoire { total_mo: 16000, utilise_mo: 8000 }));
        assert_eq!(e, Some(Memoire { total_mo: 4000, utilise_mo: 0 }));
        assert_eq!(memoire("rien"), (None, None));
    }

    #[test]
    fn disques_reels_seulement() {
        let df = "Filesystem     1024-blocks      Used Available Capacity Mounted on\n\
                  /dev/nvme0n1p2   499000000 374000000 125000000      75% /\n\
                  tmpfs              8000000      1000   7999000       1% /tmp\n\
                  /dev/nvme0n1p2   499000000 374000000 125000000      75% /home\n\
                  /dev/nvme0n1p1     1046508     90000    956508       9% /boot\n\
                  /dev/loop3           65536     65536         0     100% /snap/core/1\n\
                  nas:/volume1    1900000000 950000000 950000000      50% /mnt/nas partage\n";
        // Les lignes d'erreur d'un montage mort n'empêchent rien (df rend alors le code 1).
        assert_eq!(disques(&format!("df: /tmp/.mount_essai: Transport endpoint is not connected\n{df}")), disques(df));
        let d = disques(df);
        assert_eq!(d.iter().map(|x| x.montage.as_str()).collect::<Vec<_>>(), vec!["/", "/boot", "/mnt/nas partage"]);
        assert_eq!((d[0].pc, d[0].total_go, d[0].libre_go), (75, 475.9, 119.2));
    }

    #[test]
    fn temperatures_et_batterie() {
        let d = essai("sys");
        ecrire(&d, "hwmon/hwmon0/name", "k10temp\n");
        ecrire(&d, "hwmon/hwmon0/temp1_input", "54250\n");
        ecrire(&d, "hwmon/hwmon0/temp2_input", "61000\n");
        ecrire(&d, "hwmon/hwmon1/name", "nvme\n");
        ecrire(&d, "hwmon/hwmon1/temp1_input", "41850\n");
        // Capteur débranché (valeur absurde) et capteur sans température : ignorés.
        ecrire(&d, "hwmon/hwmon2/name", "acpitz\n");
        ecrire(&d, "hwmon/hwmon2/temp1_input", "-273000\n");
        ecrire(&d, "hwmon/hwmon3/name", "BAT1\n");
        let t = temperatures(&d);
        assert_eq!(t, vec![Temperature { nom: "k10temp".into(), c: 61.0 }, Temperature { nom: "nvme".into(), c: 41.85 }]);

        // Sans hwmon : les zones thermiques.
        let z = essai("zones");
        ecrire(&z, "thermal/thermal_zone0/type", "x86_pkg_temp\n");
        ecrire(&z, "thermal/thermal_zone0/temp", "47000\n");
        ecrire(&z, "thermal/cooling_device0/type", "Fan\n");
        assert_eq!(temperatures(&z), vec![Temperature { nom: "x86_pkg_temp".into(), c: 47.0 }]);
        assert!(temperatures(&d.join("absent")).is_empty());

        let a = essai("alim");
        ecrire(&a, "ACAD/type", "Mains\n");
        ecrire(&a, "ACAD/online", "1\n");
        ecrire(&a, "hidpp_battery_0/type", "Battery\n");
        ecrire(&a, "hidpp_battery_0/scope", "Device\n");
        ecrire(&a, "hidpp_battery_0/capacity", "12\n");
        ecrire(&a, "BAT1/type", "Battery\n");
        ecrire(&a, "BAT1/capacity", "87\n");
        ecrire(&a, "BAT1/status", "Charging\n");
        assert_eq!(batterie(&a), Some(Batterie { pc: 87, etat: "Charging".into(), secteur: Some(true) }));
        // Ordinateur de bureau : pas de batterie, le champ manque.
        assert_eq!(batterie(&z), None);
        for x in [d, z, a] {
            let _ = std::fs::remove_dir_all(x);
        }
    }

    #[test]
    fn etat_en_json_et_en_phrases() {
        let e = Etat {
            hote: Some("essai".into()),
            systeme: Some("Linux d'essai".into()),
            noyau: Some("7.0.1".into()),
            allume_s: Some(3 * 86400 + 4 * 3600),
            charge: Some([0.5, 0.25, 0.1]),
            coeurs: Some(8),
            cpu_pc: Some(12.4),
            memoire: Some(Memoire { total_mo: 16384, utilise_mo: 8192 }),
            disques: vec![Disque { montage: "/".into(), total_go: 476.0, libre_go: 119.2, pc: 75 }],
            temperatures: vec![Temperature { nom: "k10temp".into(), c: 61.0 }],
            batterie: Some(Batterie { pc: 87, etat: "Charging".into(), secteur: Some(true) }),
            maj: Some(12),
            redemarrer: Some(true),
            ..Default::default()
        };
        let v = serde_json::to_value(Vue::Etat(e.clone())).unwrap();
        assert_eq!(v["quoi"], "etat");
        assert_eq!(v["memoire"]["total_mo"], 16384);
        // Ce qui manque ne figure pas.
        assert!(v.get("echange").is_none());
        assert_eq!(serde_json::from_value::<Vue>(v.clone()).unwrap(), Vue::Etat(e));
        let t = texte(&v);
        for morceau in ["« essai »", "Linux d'essai", "7.0.1", "3 j 4 h", "12 %", "8 cœurs", "8,0 Go utilisés sur 16,0 Go (50 %)", "Disque / : 119 Go libres sur 476 Go", "k10temp 61 °C", "87 % (en charge)", "attente : 12", "Redémarrage conseillé"] {
            assert!(t.contains(morceau), "{morceau} absent de :\n{t}");
        }
        assert!(t.lines().all(|l| l.chars().count() < 110), "{t}");
        // Machine minimale : rien d'obligatoire.
        assert_eq!(texte(&json!({"quoi": "etat"})), "Cet ordinateur");
        assert_eq!(texte(&json!({"quoi": "erreur", "erreur": "non"})), "non");
    }

    #[test]
    fn vraie_machine_en_lecture_seule() {
        let cfg = AdminCfg { sampana: "non".into(), ..Default::default() };
        let v = voir_avec(&json!({"quoi": "etat"}), &cfg);
        assert_eq!(v["quoi"], "etat");
        assert!(v.get("maj").is_none(), "le compte des mises à jour ne part que sur demande");
        assert!(!texte(&v).is_empty());
        let p = voir_avec(&json!({"quoi": "processus", "max": 3}), &cfg);
        assert_eq!(p["quoi"], "processus");
        assert!(p["par_memoire"].as_array().is_some_and(|l| l.len() <= 3));
        assert_eq!(voir_avec(&json!({"quoi": "tout casser"}), &cfg)["quoi"], "erreur");
        assert_eq!(voir_avec(&json!({}), &cfg)["quoi"], "erreur");
    }

    #[test]
    fn services_systemd() {
        let json = r#"[{"unit":"sshd.service","load":"loaded","active":"active","sub":"running","description":"OpenSSH Daemon"},
            {"unit":"essai-sauvegarde.service","load":"loaded","active":"failed","sub":"failed","description":"Sauvegarde d'essai"},
            {"unit":"fantome.service","load":"not-found","active":"inactive","sub":"dead","description":"fantome.service"},
            {"unit":"systemd-fsck-root.service","load":"loaded","active":"inactive","sub":"dead","description":"File System Check on Root Device"},
            {"unit":"cronie.service","load":"loaded","active":"active","sub":"running","description":"Command Scheduler"},
            {"unit":"essai-demarre.service","load":"loaded","active":"activating","sub":"start","description":"En train de démarrer"}]"#;
        let v = unites_json(json).unwrap();
        assert_eq!(v.len(), 5);
        let g = grouper(v.clone(), "", 30);
        assert_eq!((g.en_panne, g.en_marche, g.total), (1, 2, 5));
        assert_eq!(g.services.iter().map(|s| s.nom.as_str()).collect::<Vec<_>>(), vec!["essai-sauvegarde.service", "cronie.service", "sshd.service", "essai-demarre.service"]);
        // Liste bornée : la panne reste en tête.
        assert_eq!(grouper(v.clone(), "", 1).services[0].etat, "failed");
        // Avec un filtre, un service arrêté se retrouve.
        assert_eq!(grouper(v.clone(), "FSCK", 30).services.iter().map(|s| s.sous.as_str()).collect::<Vec<_>>(), vec!["dead"]);
        assert!(unites_json("Failed to connect to bus").is_none());

        let texte_simple = "sshd.service loaded active running OpenSSH Daemon\n\
                            ● essai-sauvegarde.service loaded failed failed Sauvegarde d'essai\n\
                            fantome.service not-found inactive dead fantome.service\n\
                            session-2.scope loaded active running Session 2\n";
        let t = unites_texte(texte_simple);
        assert_eq!(t.len(), 2);
        assert_eq!(t[1], Service { nom: "essai-sauvegarde.service".into(), etat: "failed".into(), sous: "failed".into(), description: "Sauvegarde d'essai".into() });

        // Les unités passagères passent après les vrais services (elles tombent d'abord de la liste bornée).
        let mut avec_app = v.clone();
        avec_app.push(Service { nom: "app-essai@0123abcd.service".into(), etat: "active".into(), sous: "running".into(), description: String::new() });
        assert_eq!(grouper(avec_app, "", 3).services.iter().map(|s| s.nom.as_str()).collect::<Vec<_>>(), vec!["essai-sauvegarde.service", "cronie.service", "sshd.service"]);

        let s = Services {
            systemd: true,
            filtre: String::new(),
            systeme: Some(g),
            utilisateur: Some(Groupe::default()),
            web: vec![
                Web { nom: "Tableau".into(), etat: "up".into(), code: Some(401), erreur: None, ms: 12 },
                Web { nom: "Wiki".into(), etat: "down".into(), code: None, erreur: Some("connexion refusée".into()), ms: 1 },
            ],
            sampana: vec![Web { nom: "Notes".into(), etat: "degraded".into(), code: Some(503), erreur: None, ms: 40 }],
        };
        let t = texte(&serde_json::to_value(Vue::Services(s)).unwrap());
        for morceau in ["Services du système : 1 en panne, 2 en marche", "✗ essai-sauvegarde — Sauvegarde d'essai", "En marche : cronie, sshd", "en attente : essai-demarre", "● Tableau : en ligne (401, 12 ms)", "✗ Wiki : injoignable (connexion refusée)", "◐ Notes : en difficulté (503"] {
            assert!(t.contains(morceau), "{morceau} absent de :\n{t}");
        }
        assert!(texte(&json!({"quoi": "services", "systemd": false})).contains("systemd"));
    }

    #[test]
    fn adresses_locales_seulement() {
        for ok in ["http://127.0.0.1:8080/", "http://localhost:3000/api/health", "https://192.168.1.20/", "http://10.0.0.5:9000/x?y=1", "http://100.100.20.3:8420/", "http://[::1]:8080/", "http://127.0.0.1"] {
            assert!(url_locale(ok).is_ok(), "{ok}");
        }
        for non in ["http://example.org/", "https://8.8.8.8/", "ftp://127.0.0.1/", "http://utilisateur@127.0.0.1/", "http://127.0.0.1:0/", "http://127.0.0.1:99999/", "http://127.0.0.1.example.org/", "http://localhost.example.org/", "http://127.0.0.1/ x", "file:///etc/passwd", "http://100.200.1.1/", ""] {
            assert!(url_locale(non).is_err(), "{non}");
        }
    }

    /// Petit serveur d'essai : répond `code` à chaque connexion, `n` fois.
    fn serveur(code: u16, corps: &'static str, n: usize) -> u16 {
        use std::io::{Read, Write};
        let ecoute = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = ecoute.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut c in ecoute.incoming().take(n).flatten() {
                let mut tampon = [0u8; 2048];
                let _ = c.read(&mut tampon);
                let _ = write!(c, "HTTP/1.1 {code} Essai\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{corps}", corps.len());
            }
        });
        port
    }

    #[test]
    fn sonde_http_locale() {
        let w = sonder("Ouvert", &format!("http://127.0.0.1:{}/sante", serveur(200, "ok", 1)));
        assert_eq!((w.etat.as_str(), w.code), ("up", Some(200)));
        // Protégé par mot de passe : il répond, donc il vit (comme Sampana).
        let w = sonder("Protégé", &format!("http://127.0.0.1:{}/", serveur(401, "", 1)));
        assert_eq!((w.etat.as_str(), w.code), ("up", Some(401)));
        let w = sonder("Cassé", &format!("http://127.0.0.1:{}/", serveur(503, "", 1)));
        assert_eq!((w.etat.as_str(), w.code), ("degraded", Some(503)));
        // Port fermé : on en ouvre un, on le referme, on le sonde.
        let ferme = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let w = sonder("Éteint", &format!("http://127.0.0.1:{ferme}/"));
        assert!(w.etat == "down" && w.code.is_none() && w.erreur.is_some());
        // Adresse publique : jamais contactée.
        let w = sonder("Dehors", "http://example.org/");
        assert!(w.etat == "down" && w.erreur.is_some_and(|e| e.contains("refusée")));
    }

    #[test]
    fn etat_lu_de_sampana() {
        let corps = r#"{"generated_at": 1, "up": 1, "total": 3, "services": [
            {"id": "notes", "label": "Notes", "status": "up", "code": 200, "ms": 8},
            {"id": "wiki", "label": "Wiki", "status": "down", "error": "connexion refusee", "ms": 1},
            {"id": "bizarre", "label": "Bizarre", "status": "explose"},
            "pas un objet"]}"#;
        let l = sampana_json(corps);
        assert_eq!(l.len(), 2);
        assert_eq!(l[0], Web { nom: "Notes".into(), etat: "up".into(), code: Some(200), erreur: None, ms: 8 });
        assert_eq!(l[1].erreur.as_deref(), Some("connexion refusee"));
        assert!(sampana_json("<html>").is_empty() && sampana_json(r#"{"services": 3}"#).is_empty());
        // Par une vraie adresse locale, puis coupé par le réglage.
        let port = serveur(200, r#"{"services": [{"id": "a", "label": "Atelier", "status": "up", "code": 200, "ms": 3}]}"#, 1);
        assert_eq!(sampana(&format!("http://127.0.0.1:{port}/"))[0].nom, "Atelier");
        assert!(sampana("non").is_empty() && sampana("http://example.org/").is_empty());
    }

    #[test]
    fn journal_regroupe_et_masque() {
        let cle = concat!("sk-", "essai0123456789abcdef");
        let sortie = format!(
            "-- Boot 0123 --\n\
             2026-12-08T09:14:02+0300 essai kernel: usb 1-2: device descriptor read/64, error -71\n\
             2026-12-08T09:15:10+0300 essai essai-sauvegarde[4242]: connexion refusée, password=Tr0ub4dor&3 jeton {cle}\n\
             2026-12-08T09:16:00+0300 essai kernel: usb 1-2: device descriptor read/64, error -110\n\
             2026-12-08T09:17:30+0300 essai systemd[1]: Failed to start Sauvegarde d'essai.\n\
             ligne sans date\n"
        );
        let j = lire_journal(&sortie, 15);
        assert!(j.disponible);
        assert_eq!(j.total, 4);
        assert_eq!(j.lignes.len(), 3);
        // Le message revenu deux fois est compté, à l'heure de la dernière fois.
        let usb = j.lignes.iter().find(|l| l.source == "kernel").unwrap();
        assert_eq!((usb.fois, usb.quand.as_str()), (2, "2026-12-08T09:16:00+0300"));
        // À un nombre près, c'est le même message : le dernier texte est gardé.
        assert!(usb.message.ends_with("error -110"));
        assert_eq!(sans_nombres("secteur 23283080 (253:0)"), "secteur # (#:#)");
        let sauvegarde = j.lignes.iter().find(|l| l.source == "essai-sauvegarde").unwrap();
        assert!(!sauvegarde.message.contains("Tr0ub4dor") && !sauvegarde.message.contains(cle), "{}", sauvegarde.message);
        assert!(sauvegarde.message.contains(crate::souvenirs::MASQUE));
        let t = texte(&serde_json::to_value(Vue::Journal(j)).unwrap());
        assert!(t.contains("• 09:16 kernel : usb 1-2") && t.contains("(×2)") && t.contains("09:17 systemd : Failed to start"), "{t}");
        assert!(!t.contains("Tr0ub4dor") && !t.contains(cle));
        // Borne : seules les dernières restent.
        assert_eq!(lire_journal(&sortie, 1).lignes[0].source, "systemd");
        assert!(texte(&json!({"quoi": "journal", "disponible": true})).contains("Aucune erreur"));
        assert!(texte(&json!({"quoi": "journal"})).contains("journalctl"));
    }

    #[test]
    fn processus_lus_et_classes() {
        // Nom avec espaces et parenthèses ; session 4100, tty pts/3 (majeur 136).
        let b = lire_stat("4242 (Web Content (x)) S 4100 4100 4100 34819 4242 4194560 1 2 3 4 150 50 0 0 20 0 12 0 99999 123456789 25600 18446744073709551615 1 1 0 0 0 0 0", 1000, 4).unwrap();
        assert_eq!(b, Brut { pid: 4242, ppid: 4100, uid: 1000, sid: 4100, tty: 34819, nom: "Web Content (x)".into(), tics: 200, rss_ko: 102400, cpu: 0.0 });
        assert!(lire_stat("pas un stat", 0, 4).is_none());

        let ps = "    1     0     0     1  0.0 14000 systemd\n 4242  4100  1000  4100 12.5 512000 firefox\n 5000  4100  1000  4100  1,5 2048000 Web Content\n";
        let l = lire_ps(ps);
        assert_eq!(l.len(), 3);
        assert_eq!((l[2].nom.as_str(), l[2].cpu, l[2].rss_ko), ("Web Content", 1.5, 2048000));

        let noms = noms_utilisateurs("root:x:0:0::/root:/bin/bash\nmialy:x:1000:1000:Mialy:/home/mialy:/bin/bash\n");
        let p = classer(l, &noms, 2);
        assert_eq!(p.total, 3);
        assert_eq!(p.par_cpu.iter().map(|x| x.pid).collect::<Vec<_>>(), vec![4242, 5000]);
        assert_eq!(p.par_memoire.iter().map(|x| x.pid).collect::<Vec<_>>(), vec![5000, 4242]);
        assert_eq!(p.par_memoire[0].utilisateur, "mialy");
        let t = texte(&serde_json::to_value(Vue::Processus(p)).unwrap());
        assert!(t.contains("• firefox (n° 4242, mialy) — 12,5 % · 500 Mo") && t.contains("Web Content (n° 5000, mialy) — 1,5 % · 2,0 Go"), "{t}");
    }

    #[test]
    fn refus_d_arreter() {
        let c = Contexte { uid: 1000, proteges: vec![4000, 3900], meneurs: vec![3000] };
        let p = |pid: u32, uid: u32, nom: &str| Brut { pid, ppid: 3900, uid, sid: 3000, tty: 0, nom: nom.into(), ..Default::default() };
        // Un programme ordinaire de l'utilisateur : rien ne s'y oppose.
        assert_eq!(refus_arret(&p(5000, 1000, "firefox"), &c), None);
        // Le système, le maki et ce qui le porte, les autres utilisateurs.
        assert!(refus_arret(&p(1, 0, "systemd"), &c).is_some());
        assert!(refus_arret(&Brut { ppid: 2, ..p(77, 0, "kworker/0:1") }, &c).is_some());
        assert!(refus_arret(&p(4000, 1000, "essai"), &c).unwrap().contains("L Katta"));
        assert!(refus_arret(&p(3900, 1000, "bash"), &c).unwrap().contains("L Katta"));
        assert!(refus_arret(&p(6000, 1000, "lkatta"), &c).is_some());
        assert!(refus_arret(&p(6001, 1001, "firefox"), &c).unwrap().contains("autre utilisateur"));
        assert!(refus_arret(&p(6002, 0, "cupsd"), &c).is_some());
        // La session : compositeur, bureau, serveur X, bus, systemd de l'utilisateur, meneur.
        for nom in ["kwin_wayland", "kwin_x11", "plasmashell", "gnome-shell", "Xorg", "Xwayland", "systemd", "dbus-daemon", "dbus-broker", "gnome-session-binary", "sway", "Hyprland"] {
            assert!(refus_arret(&p(7000, 1000, nom), &c).is_some_and(|r| r.contains("session")), "{nom}");
        }
        assert!(refus_arret(&p(3000, 1000, "startplasma-wayland"), &c).is_some());
        assert!(refus_arret(&p(3000, 1000, "zsh"), &c).is_some(), "meneur de la session");
        // Shell de connexion sur tty2 (majeur 4, mineur 2), meneur de sa session.
        assert!(refus_arret(&Brut { sid: 8000, tty: 4 << 8 | 2, ..p(8000, 1000, "bash") }, &c).is_some());
        // Un shell dans un terminal graphique (pts) s'arrête comme un autre programme.
        assert_eq!(refus_arret(&Brut { sid: 8100, tty: 136 << 8 | 3, ..p(8100, 1000, "bash") }, &c), None);

        // Sur la vraie machine, sans rien arrêter : validation seule.
        let moi = std::process::id();
        assert!(Action::Arreter { pid: 1, nom: String::new() }.valide().is_err());
        assert!(Action::Arreter { pid: 0, nom: String::new() }.valide().is_err());
        assert!(Action::Arreter { pid: moi, nom: String::new() }.valide().is_err());
        if let Some(parent) = un(moi).map(|b| b.ppid).filter(|p| *p > 1) {
            assert!(Action::Arreter { pid: parent, nom: String::new() }.valide().is_err(), "le parent du maki est protégé");
        }
        // Le numéro ne désigne plus le programme que la personne a vu.
        let enfant = crate::hote::commande("sleep").arg("30").spawn();
        if let Ok(mut enfant) = enfant {
            // Juste après le lancement, le processus porte encore le nom de son parent : on
            // attend qu'il soit devenu « sleep » (au plus 2 s).
            for _ in 0..200 {
                if nom_processus(enfant.id()).as_deref() == Some("sleep") {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let a = Action::Arreter { pid: enfant.id(), nom: "pas-ce-nom".into() };
            assert!(a.valide().unwrap_err().contains("pas-ce-nom"));
            // Notre propre enfant, sous son vrai nom : accepté (et arrêté ici par le test lui-même).
            if !crate::hote::flatpak() {
                assert_eq!(Action::Arreter { pid: enfant.id(), nom: "sleep".into() }.valide(), Ok(()));
                assert_eq!(nom_processus(enfant.id()).as_deref(), Some("sleep"));
            }
            let _ = enfant.kill();
            let _ = enfant.wait();
        }
    }

    #[test]
    fn noms_de_service_stricts() {
        for ok in ["nginx.service", "getty@tty1.service", "dbus-org.bluez.service", "app-org.kde.konsole@1234.service", "a_b.c:d.service"] {
            assert!(nom_unite_valide(ok), "{ok}");
        }
        for non in ["nginx", ".service", "-nginx.service", "--now.service", "nginx.service; rm -rf ~", "a b.service", "nginx.socket", "$(id).service", "a/b.service", "é.service", "x.service\n", "..service", ""] {
            assert!(!nom_unite_valide(non), "{non:?}");
        }
        assert!(!nom_unite_valide(&format!("{}.service", "a".repeat(300))));
        let service = |nom: &str, portee, verbe| Action::Service { nom: nom.into(), portee, verbe };
        assert!(service("essai.service", Portee::Systeme, VerbeService::Relancer).valide().is_ok());
        assert!(service("essai; reboot", Portee::Systeme, VerbeService::Relancer).valide().is_err());
        // Ce qui porte la session ne s'arrête ni ne se relance ; le démarrer ne risque rien.
        for garde in ["dbus.service", "dbus-broker.service", "sddm.service", "user@1000.service", "plasma-kwin_wayland.service", "systemd-logind.service", "getty@tty1.service"] {
            assert!(service(garde, Portee::Systeme, VerbeService::Arreter).valide().is_err(), "{garde}");
            assert!(service(garde, Portee::Utilisateur, VerbeService::Relancer).valide().is_err(), "{garde}");
            assert!(service(garde, Portee::Systeme, VerbeService::Demarrer).valide().is_ok(), "{garde}");
        }
        assert_eq!(unite_de("0::/user.slice/user-1000.slice/user@1000.service/app.slice/lkatta.service\n").as_deref(), Some("lkatta.service"));
        assert_eq!(unite_de("0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-konsole-12.scope\n"), None);
    }

    #[test]
    fn actions_en_json_et_commandes() {
        let a = Action::depuis(&json!({"action": "service", "nom": "essai.service", "portee": "systeme", "verbe": "relancer"})).unwrap();
        assert_eq!(a, Action::Service { nom: "essai.service".into(), portee: Portee::Systeme, verbe: VerbeService::Relancer });
        let c = a.commande();
        assert!(c.racine);
        assert_eq!(c.ligne(), "sudo systemctl restart essai.service");
        assert!(a.decrire().contains("essai.service") && a.decrire().contains("mot de passe"));
        assert_eq!(serde_json::to_value(&a).unwrap(), json!({"action": "service", "nom": "essai.service", "portee": "systeme", "verbe": "relancer"}));

        let u = Action::depuis(&json!({"action": "service", "nom": "essai.service", "portee": "utilisateur", "verbe": "arreter"})).unwrap();
        assert_eq!((u.commande().racine, u.commande().ligne().as_str()), (false, "systemctl --user stop essai.service"));
        assert!(!u.decrire().contains("mot de passe"));

        for (verbe, ligne) in [("veille", "systemctl suspend"), ("redemarrer", "systemctl reboot"), ("eteindre", "systemctl poweroff")] {
            let a = Action::depuis(&json!({"action": "alimentation", "verbe": verbe})).unwrap();
            assert_eq!((a.commande().racine, a.commande().ligne().as_str()), (false, ligne));
            assert!(a.decrire().ends_with('?') || a.decrire().contains("perdu"));
        }
        let verrou = Action::Alimentation { verbe: VerbeAlim::Verrouiller };
        assert_eq!(verrou.commande_avec(Some("3".into())).ligne(), "loginctl lock-session 3");
        assert_eq!(verrou.commande_avec(None).ligne(), "loginctl lock-session");
        assert_eq!(Action::Arreter { pid: 4242, nom: "essai".into() }.commande_avec(None).ligne(), "kill -TERM 4242");
        assert!(Action::Arreter { pid: 4242, nom: "essai".into() }.decrire().contains("« essai » (processus n° 4242)"));

        // Tout ce qui n'a pas exactement la bonne forme est refusé.
        for non in [
            json!({"action": "service", "nom": "essai.service; id", "portee": "systeme", "verbe": "relancer"}),
            json!({"action": "service", "nom": "essai.service", "portee": "root", "verbe": "relancer"}),
            json!({"action": "service", "nom": "essai.service", "portee": "systeme", "verbe": "enable"}),
            json!({"action": "service", "nom": "essai.service", "portee": "systeme", "verbe": "relancer", "option": "--now"}),
            json!({"action": "alimentation", "verbe": "hiberner"}),
            json!({"action": "commande", "ligne": "id"}),
            json!({"action": "arreter", "pid": -4}),
            json!({"action": "arreter", "pid": 1}),
            json!({"verbe": "eteindre"}),
            json!("eteindre"),
        ] {
            assert!(Action::depuis(&non).is_err(), "{non}");
        }
        // Un mot inattendu est mis entre guillemets, jamais interprété.
        assert_eq!(Commande::nouvelle("echo", &["a b", "c'd", "$(id)"], false).ligne(), "echo 'a b' 'c'\\''d' '$(id)'");
    }

    #[test]
    fn nombres_et_durees() {
        assert_eq!(duree(59), "0 min");
        assert_eq!(duree(4 * 3600 + 12 * 60), "4 h 12 min");
        assert_eq!(duree(3 * 86400 + 4 * 3600 + 5), "3 j 4 h");
        assert_eq!(taille_mo(512), "512 Mo");
        assert_eq!(taille_mo(2048), "2,0 Go");
        assert_eq!(court("abcdef", 3), "abc…");
    }

    #[test]
    fn commande_bornee() {
        let mut c = crate::hote::commande("sh");
        c.args(["-c", "echo bonjour; echo souci >&2; exit 3"]);
        assert_eq!(borne(c, Duration::from_secs(5)), Some((Some(3), "bonjour\n".into(), "souci\n".into())));
        let mut c = crate::hote::commande("sleep");
        c.arg("5");
        let debut = Instant::now();
        assert_eq!(borne(c, Duration::from_millis(100)).map(|r| r.0), Some(None));
        assert!(debut.elapsed() < Duration::from_secs(3));
        assert!(sortie("lkatta-programme-absent", &[]).is_none());
    }
}

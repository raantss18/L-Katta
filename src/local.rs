//! Modèle local de secours (Ollama) : choisi d'après la machine (mémoire, carte graphique),
//! téléchargé sur demande, essayé en dernier quand les modèles en ligne ne répondent pas
//! (ou sans réseau). Rien n'est installé sans un clic de l'utilisateur.

use std::time::Duration;

const OLLAMA: &str = "http://127.0.0.1:11434";

/// Ce que la machine offre à un modèle.
#[derive(Debug, Clone, PartialEq)]
pub struct Machine {
    pub ram_go: f32,
    /// Carte graphique dédiée : (nom, mémoire en Go).
    pub gpu: Option<(String, f32)>,
}

/// Un modèle local possible (famille Qwen3 : sait appeler des outils).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Candidat {
    pub tag: &'static str,
    /// Taille du téléchargement (Go).
    pub poids_go: f32,
    /// Mémoire qu'il lui faut pour tourner à l'aise (Go).
    pub besoin_go: f32,
}

pub const CANDIDATS: [Candidat; 5] = [
    Candidat { tag: "qwen3:14b", poids_go: 9.3, besoin_go: 12.0 },
    Candidat { tag: "qwen3:8b", poids_go: 5.2, besoin_go: 7.0 },
    Candidat { tag: "qwen3:4b", poids_go: 2.5, besoin_go: 3.5 },
    Candidat { tag: "qwen3:1.7b", poids_go: 1.4, besoin_go: 2.0 },
    Candidat { tag: "qwen3:0.6b", poids_go: 0.5, besoin_go: 1.0 },
];

pub fn machine() -> Machine {
    let ram_go = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|s| s.lines().find_map(|l| l.strip_prefix("MemTotal:")).and_then(|v| v.trim().trim_end_matches("kB").trim().parse::<f32>().ok()))
        .map(|kb| kb / 1024.0 / 1024.0)
        .unwrap_or(4.0);
    Machine { ram_go, gpu: nvidia().or_else(amd) }
}

fn nvidia() -> Option<(String, f32)> {
    let o = crate::hote::commande("nvidia-smi").args(["--query-gpu=name,memory.total", "--format=csv,noheader,nounits"]).stderr(std::process::Stdio::null()).output().ok()?;
    let l = String::from_utf8_lossy(&o.stdout);
    let (nom, mo) = l.lines().next()?.rsplit_once(',')?;
    Some((nom.trim().to_string(), mo.trim().parse::<f32>().ok()? / 1024.0))
}

fn amd() -> Option<(String, f32)> {
    let mut best: Option<f32> = None;
    for e in std::fs::read_dir("/sys/class/drm").ok()?.flatten() {
        let p = e.path().join("device/mem_info_vram_total");
        if let Some(go) = std::fs::read_to_string(p).ok().and_then(|s| s.trim().parse::<f64>().ok()).map(|b| (b / 1024f64.powi(3)) as f32) {
            best = Some(best.map_or(go, |b| b.max(go)));
        }
    }
    // Un processeur graphique intégré n'annonce que quelques centaines de Mo : ignoré.
    best.filter(|g| *g >= 3.0).map(|g| ("AMD".to_string(), g))
}

/// Le meilleur modèle pour cette machine. Sur carte graphique, il tient dans sa mémoire ;
/// sans elle, il tourne sur le processeur : on reste petit (lent sinon).
pub fn conseil(m: &Machine) -> Candidat {
    let budget = match &m.gpu {
        Some((_, v)) if *v >= 3.5 => v + 0.5,
        // Petite carte (2 à 3 Go) : un modèle qui y tient entier va bien plus vite qu'un plus
        // gros coupé entre carte et processeur, et laisse la mémoire au reste de la machine.
        Some((_, v)) if *v >= 1.5 && m.ram_go < 30.0 => v.max(2.0),
        _ if m.ram_go >= 30.0 => 7.0,
        // Processeur seul : 40 % de la mémoire au plus (8 Go → 1.7b, 16 Go → 4b) ; la moitié
        // sur une toute petite machine, pour garder un modèle qui sache répondre.
        _ => (m.ram_go * if m.ram_go >= 6.0 { 0.4 } else { 0.5 }).min(3.6),
    };
    CANDIDATS.iter().copied().find(|c| c.besoin_go <= budget).unwrap_or(CANDIDATS[CANDIDATS.len() - 1])
}

/// Description lisible de la machine.
pub fn resume(m: &Machine) -> String {
    match &m.gpu {
        Some((nom, v)) => t!("{} Go de mémoire, carte graphique {} ({} Go)", format!("{:.0}", m.ram_go), nom, format!("{:.0}", v)),
        None => t!("{} Go de mémoire, sans carte graphique dédiée", format!("{:.0}", m.ram_go)),
    }
}

/// Ollama est-il installé (dans le PATH) ?
pub fn ollama_installe() -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("ollama").is_file()))
}

fn agent(secs: u64) -> ureq::Agent {
    ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(2))).timeout_global(Some(Duration::from_secs(secs))).build().into()
}

/// Modèles installés dans Ollama (`None` : Ollama ne tourne pas).
pub fn installes() -> Option<Vec<String>> {
    let v: serde_json::Value = agent(3).get(format!("{OLLAMA}/api/tags")).call().ok()?.body_mut().read_json().ok()?;
    Some(v["models"].as_array().into_iter().flatten().filter_map(|m| m["name"].as_str().map(String::from)).collect())
}

/// Démarre le service Ollama s'il est installé mais arrêté.
fn demarrer() -> Result<(), String> {
    if installes().is_some() {
        return Ok(());
    }
    if !ollama_installe() {
        return Err(t!("Ollama n'est pas installé.").into());
    }
    crate::hote::commande("ollama")
        .arg("serve")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(300));
        if installes().is_some() {
            return Ok(());
        }
    }
    Err(t!("Ollama ne démarre pas.").into())
}

/// Télécharge un modèle de discussion (long : à lancer dans un fil), puis rafraîchit le catalogue.
pub fn telecharger(tag: &str) -> Result<String, String> {
    tirer(tag)?;
    let _ = crate::moteur::refresh();
    // Essai juste après l'installation : un modèle qui ne répond pas est dit tout de suite,
    // pas le jour où le réseau tombe.
    match essayer(tag) {
        Ok(s) => Ok(t!("{} est installé et répond ({} s pour un premier essai) : je m'en servirai quand les modèles en ligne ne répondent pas.", tag, format!("{s:.0}"))),
        Err(e) => Err(t!("{} est installé, mais l'essai a échoué : {}", tag, e)),
    }
}

/// Une question courte au modèle installé : rend la durée (secondes) ou l'erreur. Le modèle
/// est rendu à la machine aussitôt après (`keep_alive` 0).
pub fn essayer(tag: &str) -> Result<f64, String> {
    // Déjà chargé (par quelqu'un d'autre) : on ne le rend pas après l'essai.
    let charge = agent(3)
        .get(format!("{OLLAMA}/api/ps"))
        .call()
        .ok()
        .and_then(|mut r| r.body_mut().read_json::<serde_json::Value>().ok())
        .is_some_and(|v| v["models"].as_array().into_iter().flatten().any(|m| m["name"] == tag));
    let mut corps = serde_json::json!({
        "model": tag,
        "stream": false,
        "messages": [{"role": "user", "content": "Réponds seulement : ok"}],
    });
    if !charge {
        corps["keep_alive"] = serde_json::json!(0);
    }
    let debut = std::time::Instant::now();
    let mut r = agent(300)
        .post(format!("{OLLAMA}/api/chat"))
        .send_json(corps)
        .map_err(|e| e.to_string())?;
    let v: serde_json::Value = r.body_mut().read_json().map_err(|e| e.to_string())?;
    reponse_essai(&v).map(|_| debut.elapsed().as_secs_f64())
}

/// La réponse d'essai est-elle bonne ? (texte non vide ; la réflexion seule ne compte pas)
fn reponse_essai(v: &serde_json::Value) -> Result<(), String> {
    if let Some(e) = v["error"].as_str() {
        return Err(e.to_string());
    }
    let texte = crate::brain::clean(v["message"]["content"].as_str().unwrap_or(""));
    if texte.trim().is_empty() { Err(t!("réponse vide").into()) } else { Ok(()) }
}

/// Télécharge un modèle dans Ollama (démarré au besoin). Long : à lancer dans un fil. Une
/// coupure reprend là où elle s'était arrêtée (Ollama garde les morceaux déjà reçus) : trois
/// reprises au plus, 15 s d'écart.
pub fn tirer(tag: &str) -> Result<(), String> {
    demarrer()?;
    let mut derniere = String::new();
    for essai in 0..4 {
        if essai > 0 {
            std::thread::sleep(Duration::from_secs(15));
            let _ = demarrer();
        }
        let r = agent(3 * 3600).post(format!("{OLLAMA}/api/pull")).send_json(serde_json::json!({"model": tag, "stream": false}));
        let erreur = match r {
            Ok(mut r) => {
                let v: serde_json::Value = r.body_mut().read_json().unwrap_or_default();
                match v["error"].as_str() {
                    None => return Ok(()),
                    Some(e) => e.to_string(),
                }
            }
            Err(e) => e.to_string(),
        };
        // Un nom inconnu ne se répare pas en réessayant.
        if !reprendre_apres(&erreur) {
            return Err(erreur);
        }
        derniere = erreur;
    }
    Err(derniere)
}

/// Erreur passagère (réseau, coupure) : on reprend ; modèle introuvable ou disque plein : non.
fn reprendre_apres(erreur: &str) -> bool {
    let e = erreur.to_lowercase();
    !["not found", "file does not exist", "no space", "invalid model", "pull model manifest: file"].iter().any(|k| e.contains(k))
}

// --- Colibrì (F8c) -----------------------------------------------------------------------

/// Dépôt de Colibrì (licence Apache-2.0).
pub const COLIBRI_DEPOT: &str = "https://github.com/JustVugg/colibri";

/// Ce qui manque sur la machine pour construire Colibrì (git, Python 3.10+, compilateur C,
/// make). Vide : tout y est.
pub fn colibri_manque() -> Vec<&'static str> {
    let mut m = vec![];
    for p in ["git", "make"] {
        if !crate::config::which(p) {
            m.push(p);
        }
    }
    if !crate::config::which("cc") && !crate::config::which("gcc") {
        m.push("gcc");
    }
    let python = crate::hote::commande("python3")
        .args(["-c", "import sys; sys.exit(0 if sys.version_info >= (3, 10) else 1)"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !python {
        m.push("python3 (3.10+)");
    }
    m
}

/// Le compilateur CUDA, s'il est là : le Makefile de Colibrì ne le cherche pas dans le PATH
/// (il veut `NVCC` ou `CUDA_HOME`).
fn nvcc() -> Option<std::path::PathBuf> {
    let o = crate::hote::commande("sh").args(["-c", "command -v nvcc || ls /opt/cuda/bin/nvcc /usr/local/cuda/bin/nvcc 2>/dev/null"]).output().ok()?;
    let l = String::from_utf8_lossy(&o.stdout).lines().next()?.trim().to_string();
    (!l.is_empty()).then(|| std::path::PathBuf::from(l))
}

/// Un port libre pour son serveur (8011 à 8099 ; le 8000 de Colibrì est souvent pris).
fn port_libre() -> Option<u16> {
    (8011..8100).find(|p| std::net::TcpListener::bind(("127.0.0.1", *p)).is_ok())
}

/// Installe Colibrì et son modèle `id` (long : à lancer dans un fil) : dépôt cloné (ou mis à
/// jour), moteur construit pour la machine, modèle téléchargé (reprise comprise), puis essai.
/// Tout va dans le dossier de données de L Katta ; jamais `coli web` (navigateur).
pub fn installer_colibri(id: &str) -> Result<String, String> {
    use std::ffi::OsString;
    let manque = colibri_manque();
    if !manque.is_empty() {
        return Err(t!("il manque sur la machine : {} (à installer avec le gestionnaire de paquets, puis recommence).", manque.join(", ")));
    }
    let racine = crate::colibri::racine();
    let src = crate::colibri::source();
    std::fs::create_dir_all(crate::colibri::maison()).map_err(|e| e.to_string())?;
    let journal = || -> std::process::Stdio {
        std::fs::OpenOptions::new().create(true).append(true).open(racine.join("installation.log")).map(std::process::Stdio::from).unwrap_or_else(|_| std::process::Stdio::null())
    };
    let ok = if src.join(".git").is_dir() {
        crate::hote::commande("git").arg("-C").arg(&src).args(["pull", "--ff-only", "-q"]).stdin(std::process::Stdio::null()).stdout(journal()).stderr(journal()).status()
    } else {
        crate::hote::commande("git").args(["clone", "-q", "--depth", "1", COLIBRI_DEPOT]).arg(&src).stdin(std::process::Stdio::null()).stdout(journal()).stderr(journal()).status()
    };
    if !ok.is_ok_and(|s| s.success()) {
        return Err(t!("le dépôt de Colibrì n'a pas pu être récupéré (réseau ?).").into());
    }
    let port = crate::colibri::installe().map(|i| i.port).or_else(port_libre).ok_or_else(|| t!("aucun port libre entre 8011 et 8099.").to_string())?;
    let modeles = racine.join("modeles");
    let mut env: Vec<OsString> = crate::colibri::env_maison();
    if let Some(n) = nvcc() {
        let mut a = OsString::from("NVCC=");
        a.push(&n);
        env.push(a);
        if let Some(base) = n.parent().and_then(|b| b.parent()) {
            let mut c = OsString::from("CUDA_HOME=");
            c.push(base);
            env.push(c);
        }
    }
    let port_s = port.to_string();
    let fait = crate::hote::commande("env")
        .args(&env)
        .arg("python3")
        .arg(src.join("c/coli"))
        .args(["setup", "--model", id, "--yes", "--no-start", "--no-browser", "--host", "127.0.0.1", "--port", &port_s, "--dir"])
        .arg(&modeles)
        .stdin(std::process::Stdio::null())
        .stdout(journal())
        .stderr(journal())
        .status()
        .map_err(|e| e.to_string())?;
    if !fait.success() {
        return Err(t!("l'installation de Colibrì a échoué (détails : {}).", racine.join("installation.log").display()));
    }
    let reglage: serde_json::Value = std::fs::read_to_string(crate::colibri::maison().join(".local/share/colibri/setup.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let modele_dir = reglage["model_dir"].as_str().map(std::path::PathBuf::from).unwrap_or_else(|| modeles.join(id));
    let taille = std::fs::read_dir(&modele_dir).map(|d| d.flatten().filter_map(|e| e.metadata().ok()).filter(|m| m.is_file()).map(|m| m.len()).sum()).unwrap_or(0);
    let mut i = crate::colibri::Installe { catalogue: id.to_string(), modele_dir, port, modele_id: String::new(), taille };
    crate::colibri::enregistrer(&i)?;
    // Essai : lancé, nom du modèle lu, une question courte.
    if !crate::colibri::demarrer(&i) {
        return Err(t!("Colibrì est installé mais ne démarre pas (détails : {}).", racine.join("serve.log").display()));
    }
    i.modele_id = crate::colibri::modeles(&i).and_then(|l| l.into_iter().next()).unwrap_or_default();
    crate::colibri::enregistrer(&i)?;
    let _ = crate::moteur::refresh();
    let debut = std::time::Instant::now();
    let r = agent(300)
        .post(format!("{}/chat/completions", i.url()))
        .send_json(serde_json::json!({"model": i.modele_id, "messages": [{"role": "user", "content": "Réponds seulement : ok"}], "max_tokens": 20}))
        .map_err(|e| e.to_string())
        .and_then(|mut r| r.body_mut().read_json::<serde_json::Value>().map_err(|e| e.to_string()));
    let duree = debut.elapsed().as_secs_f64();
    match r {
        Ok(v) if !crate::brain::clean(v["choices"][0]["message"]["content"].as_str().unwrap_or("")).trim().is_empty() => {
            Ok(t!("Colibrì est installé et répond ({} s pour un premier essai) : je le lance quand il sert, et je l'arrête après un long repos.", format!("{duree:.1}")))
        }
        Ok(v) => Err(t!("Colibrì est installé, mais l'essai a échoué : {}", v["error"]["message"].as_str().map(String::from).unwrap_or_else(|| t!("réponse vide").to_string()))),
        Err(e) => Err(t!("Colibrì est installé, mais l'essai a échoué : {}", e)),
    }
}

/// Ce que le panneau de réglages montre (lu en arrière-plan, jamais pendant le dessin).
#[derive(Debug, Clone)]
pub struct Etat {
    pub machine: Machine,
    pub conseil: Candidat,
    pub ollama: bool,
    /// Modèles installés (`None` : Ollama arrêté).
    pub installes: Option<Vec<String>>,
    /// Colibrì installé par L Katta, et s'il tourne en ce moment.
    pub colibri: Option<(crate::colibri::Installe, bool)>,
}

impl Etat {
    /// Le modèle conseillé est-il déjà là ?
    pub fn pret(&self) -> bool {
        self.installes.as_ref().is_some_and(|l| l.iter().any(|x| x == self.conseil.tag))
    }
    /// Un modèle local quelconque est-il installé ?
    pub fn un_modele(&self) -> Option<String> {
        self.installes.as_ref().and_then(|l| l.first().cloned())
    }
}

/// Dernier état connu ; relu en arrière-plan s'il a plus de 10 s.
pub fn etat() -> Option<Etat> {
    use std::sync::{Mutex, OnceLock};
    use std::time::Instant;
    static C: OnceLock<Mutex<(Option<Instant>, Option<Etat>)>> = OnceLock::new();
    let c = C.get_or_init(|| Mutex::new((None, None)));
    let mut g = c.lock().ok()?;
    if g.0.is_none_or(|t| t.elapsed() > Duration::from_secs(10)) {
        g.0 = Some(Instant::now());
        std::thread::spawn(|| {
            let machine = machine();
            let colibri = crate::colibri::installe().map(|i| {
                let tourne = crate::colibri::repond(&i);
                (i, tourne)
            });
            let e = Etat { conseil: conseil(&machine), machine, ollama: ollama_installe(), installes: installes(), colibri };
            if let Some(c) = C.get() {
                if let Ok(mut g) = c.lock() {
                    g.1 = Some(e);
                }
            }
        });
    }
    g.1.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn telechargement_et_essai() {
        assert!(reprendre_apres("Post \"https://registry.ollama.ai/...\": read: connection reset by peer"));
        assert!(reprendre_apres("unexpected EOF"));
        assert!(!reprendre_apres("pull model manifest: file does not exist"));
        assert!(!reprendre_apres("write /x: no space left on device"));
        assert!(reponse_essai(&serde_json::json!({"message": {"content": "ok"}})).is_ok());
        assert!(reponse_essai(&serde_json::json!({"message": {"content": "<think>hm</think>"}})).is_err());
        assert!(reponse_essai(&serde_json::json!({"error": "model requires more system memory"})).is_err());
    }

    #[test]
    fn advice_fits_the_machine() {
        let m = |ram: f32, gpu: Option<f32>| Machine { ram_go: ram, gpu: gpu.map(|g| ("GPU".to_string(), g)) };
        assert_eq!(conseil(&m(8.0, Some(2.0))).tag, "qwen3:1.7b"); // petite carte de 2 Go : il tient dedans
        assert_eq!(conseil(&m(8.0, None)).tag, "qwen3:1.7b");
        assert_eq!(conseil(&m(16.0, None)).tag, "qwen3:4b");
        assert_eq!(conseil(&m(4.0, None)).tag, "qwen3:1.7b");
        assert_eq!(conseil(&m(2.0, None)).tag, "qwen3:0.6b");
        assert_eq!(conseil(&m(16.0, Some(8.0))).tag, "qwen3:8b");
        assert_eq!(conseil(&m(32.0, Some(16.0))).tag, "qwen3:14b");
        assert_eq!(conseil(&m(64.0, None)).tag, "qwen3:8b");
        let r = resume(&m(16.0, None));
        assert!(r.contains("16"));
    }
}


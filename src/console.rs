//! Terminal de la bulle : les commandes du maki (mise à jour du système, commandes acceptées)
//! s'affichent et se pilotent dans la bulle, sans fenêtre à part.
//!
//! La commande ne vit PAS dans le maki : elle tourne sous `script` (qui lui donne un vrai
//! terminal), dans sa propre session et son propre scope systemd, avec un journal et un tube
//! nommé pour les touches. Le maki ne fait que lire le journal (émulateur `alacritty_terminal`)
//! et écrire dans le tube : relancé ou mis à jour pendant une mise à jour du système, il ne
//! la coupe jamais ; il s'y raccroche au redémarrage.
//!
//! Dossier d'une commande : `titre`, `cmd`, `debut`, `pid`, `tty` (terminal de la commande),
//! `journal.txt`, `entree` (tube), `code` (à la fin).
//!
//! Mot de passe (sudo) : tapé dans la bulle, envoyé touche par touche au tube ; il n'est
//! jamais gardé, jamais journalisé (le terminal coupe l'écho : `script` ne l'écrit pas),
//! jamais montré au modèle.

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use alacritty_terminal::Term;
use alacritty_terminal::event::VoidListener;
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::term::Config as TermConfig;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::test::TermSize;
use alacritty_terminal::vte::ansi::{Color, NamedColor, Processor};

use crate::paths;

/// La bulle est là pour afficher un terminal (surcouche lancée dans ce processus).
static BULLE: AtomicBool = AtomicBool::new(false);
/// Commande lancée par un outil ou une bulle, à ouvrir par la bulle à son prochain tour.
static NOUVELLE: Mutex<Option<PathBuf>> = Mutex::new(None);

pub const COLS: usize = 80;
pub const LIGNES: usize = 14;

/// La surcouche s'annonce : les commandes du maki passeront par la bulle.
pub fn activer_bulle() {
    BULLE.store(true, Ordering::Relaxed);
}

/// Les commandes du maki peuvent-elles s'afficher dans la bulle ? Sinon : Konsole.
pub fn disponible() -> bool {
    static OUTILS: OnceLock<bool> = OnceLock::new();
    BULLE.load(Ordering::Relaxed) && *OUTILS.get_or_init(|| crate::config::which("script") && crate::config::which("setsid"))
}

pub fn racine() -> PathBuf {
    paths::data_dir().join("console")
}

fn courante_file() -> PathBuf {
    racine().join("courante")
}

fn q(s: impl AsRef<std::ffi::OsStr>) -> String {
    format!("'{}'", s.as_ref().to_string_lossy().replace('\'', "'\\''"))
}

/// Script du terminal détaché (testable) : numéro de processus, terminal de la commande et
/// sa taille, journal par `script -f` (écrit au fil de l'eau), touches par le tube ouvert en
/// lecture-écriture (jamais bloquant, jamais de fin de fichier si le maki s'en va), code.
pub fn script(d: &Path, cmd: &str, cols: usize, lignes: usize) -> String {
    let interne = format!("tty > {} 2>/dev/null; stty cols {cols} rows {lignes} 2>/dev/null; {cmd}", q(d.join("tty")));
    format!(
        "echo $$ > {pid}; script -qfec {int} {jr} 0<>{fifo} >/dev/null 2>&1; echo $? > {code}",
        pid = q(d.join("pid")),
        int = q(interne),
        jr = q(d.join("journal.txt")),
        fifo = q(d.join("entree")),
        code = q(d.join("code")),
    )
}

/// Lance `cmd` dans un terminal détaché dont la bulle suit le dossier `d`.
pub fn lancer(d: &Path, titre: &str, cmd: &str) -> Result<(), String> {
    std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    for f in ["pid", "tty", "journal.txt", "code", "entree"] {
        let _ = std::fs::remove_file(d.join(f));
    }
    let fifo = std::ffi::CString::new(d.join("entree").to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
    // SAFETY : chemin C valide, terminé par un zéro.
    if unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) } != 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    std::fs::write(d.join("titre"), titre).map_err(|e| e.to_string())?;
    std::fs::write(d.join("cmd"), cmd).map_err(|e| e.to_string())?;
    std::fs::write(d.join("debut"), chrono::Local::now().timestamp().to_string()).map_err(|e| e.to_string())?;
    let s = script(d, cmd, COLS, LIGNES);
    // Scope systemd à part : arrêter ou relancer le service du maki ne touche pas la commande.
    let mut c = if std::env::var_os("LKATTA_CONSOLE_SANS_SCOPE").is_none() && crate::config::which("systemd-run") {
        let mut c = crate::hote::commande("systemd-run");
        c.args(["--user", "--scope", "--quiet", "--collect", "--unit", &format!("lkatta-console-{}-{}", std::process::id(), fastrand::u32(..))]);
        c.arg("setsid");
        c
    } else {
        crate::hote::commande("setsid")
    };
    c.args(["-f", "bash", "-c", &s])
        .env("TERM", "xterm-256color")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let st = c.status().map_err(|e| e.to_string())?;
    if !st.success() {
        return Err(t!("le terminal n'a pas pu démarrer").into());
    }
    if d.starts_with(racine()) || d.starts_with(paths::data_dir()) {
        let _ = paths::write_private(&courante_file(), d.to_string_lossy().as_bytes());
    }
    *NOUVELLE.lock().unwrap_or_else(|e| e.into_inner()) = Some(d.to_path_buf());
    Ok(())
}

/// Commande quelconque acceptée par l'utilisateur : un dossier neuf sous `console/`.
pub fn lancer_commande(cmd: &str) -> Result<PathBuf, String> {
    let d = racine().join(chrono::Local::now().format("%Y%m%d-%H%M%S-%3f").to_string());
    lancer(&d, cmd, cmd)?;
    // Les vieux dossiers (plus de 7 jours) partent.
    if let Ok(rd) = std::fs::read_dir(racine()) {
        for e in rd.flatten() {
            let vieux = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a.as_secs() > 7 * 86400);
            if vieux && e.path().is_dir() {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
    Ok(d)
}

/// Commande à ouvrir dans la bulle : une nouvelle, sinon celle d'avant un redémarrage du maki.
pub fn a_ouvrir(deja: bool) -> Option<PathBuf> {
    if let Some(d) = NOUVELLE.lock().unwrap_or_else(|e| e.into_inner()).take() {
        return Some(d);
    }
    if deja {
        return None;
    }
    let d = PathBuf::from(std::fs::read_to_string(courante_file()).ok()?.trim());
    vivante(&d).then_some(d)
}

/// Terminal d'un appareil lié, recopié ici par la liaison (fichier `distant`) : le journal
/// arrive par le canal chiffré, les touches tapées dans `entree` y repartent ; `mdp` dit que
/// l'autre terminal attend un mot de passe ; `vu` est touché à chaque nouvelle.
pub fn distant(d: &Path) -> bool {
    d.join("distant").exists()
}

/// Dossier neuf pour recopier le terminal de l'appareil `nom`.
pub fn miroir(base: &Path, nom: &str, titre: &str) -> Result<PathBuf, String> {
    let propre: String = nom.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).take(40).collect();
    let d = base.join(format!("distant-{propre}-{}", chrono::Local::now().format("%Y%m%d-%H%M%S-%3f")));
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    let fifo = std::ffi::CString::new(d.join("entree").to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
    // SAFETY : chemin C valide, terminé par un zéro.
    if unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) } != 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    std::fs::write(d.join("titre"), format!("{nom} · {titre}")).map_err(|e| e.to_string())?;
    std::fs::write(d.join("debut"), chrono::Local::now().timestamp().to_string()).map_err(|e| e.to_string())?;
    std::fs::write(d.join("journal.txt"), b"").map_err(|e| e.to_string())?;
    std::fs::write(d.join("vu"), b"").map_err(|e| e.to_string())?;
    std::fs::write(d.join("distant"), nom).map_err(|e| e.to_string())?;
    Ok(d)
}

/// La bulle ouvre ce terminal à son prochain tour (sans en faire la commande « courante » d'ici :
/// les outils du modèle d'ici ne la lisent ni n'y écrivent).
pub fn montrer(d: &Path) {
    *NOUVELLE.lock().unwrap_or_else(|e| e.into_inner()) = Some(d.to_path_buf());
}

/// La commande de ce dossier tourne-t-elle encore ?
pub fn vivante(d: &Path) -> bool {
    if distant(d) {
        let recent = std::fs::metadata(d.join("vu")).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a.as_secs() < 20);
        return !d.join("code").exists() && recent;
    }
    if d.join("code").exists() || !d.join("entree").exists() {
        return false;
    }
    let pid = std::fs::read_to_string(d.join("pid")).ok().and_then(|s| s.trim().parse::<u32>().ok());
    let debut = std::fs::read_to_string(d.join("debut")).ok().and_then(|s| s.trim().parse::<i64>().ok());
    let jeune = debut.is_some_and(|t| chrono::Local::now().timestamp() - t < 6 * 3600);
    jeune && pid.is_none_or(|p| crate::hote::flatpak() || Path::new(&format!("/proc/{p}")).exists())
}

/// Code de sortie, une fois finie.
pub fn code(d: &Path) -> Option<i32> {
    std::fs::read_to_string(d.join("code")).ok()?.trim().parse().ok()
}

/// Dossier de la dernière commande de la bulle.
pub fn derniere() -> Option<PathBuf> {
    let d = PathBuf::from(std::fs::read_to_string(courante_file()).ok()?.trim());
    d.join("journal.txt").exists().then_some(d)
}

/// Fin lisible du journal (au plus `n` lignes) : ce que le modèle lit.
pub fn fin_du_journal(d: &Path, n: usize) -> String {
    let t = std::fs::read(d.join("journal.txt")).map(|b| texte_journal(&b)).unwrap_or_default();
    let l: Vec<&str> = t.lines().collect();
    l[l.len().saturating_sub(n)..].join("\n")
}

/// Écrit dans la commande en cours (outil du modèle, après accord). Jamais dans une invite de
/// mot de passe : le modèle ne tape pas de secret.
pub fn ecrire(texte: &str, entree: bool) -> Result<String, String> {
    let d = derniere().filter(|d| vivante(d)).ok_or_else(|| t!("aucune commande n'attend dans le terminal de la bulle").to_string())?;
    let ligne = std::fs::read(d.join("journal.txt")).map(|b| texte_journal(&b)).unwrap_or_default();
    if echo_coupe(&d).unwrap_or_else(|| invite_mot_de_passe(ligne.lines().last().unwrap_or(""))) {
        return Err(t!("le terminal attend un mot de passe : c'est à toi de le taper, dans la bulle").into());
    }
    use std::os::unix::fs::OpenOptionsExt as _;
    let mut f = std::fs::OpenOptions::new().write(true).custom_flags(libc::O_NONBLOCK).open(d.join("entree")).map_err(|e| e.to_string())?;
    f.write_all(texte.as_bytes()).map_err(|e| e.to_string())?;
    if entree {
        f.write_all(b"\r").map_err(|e| e.to_string())?;
    }
    Ok(t!("Écrit dans le terminal de la bulle.").into())
}

/// Attend la fin d'une commande lancée par le modèle (ou l'arrêt demandé) ; rend son texte.
pub fn attendre(d: &Path, max: std::time::Duration) -> String {
    let debut = std::time::Instant::now();
    while vivante(d) && debut.elapsed() < max && !crate::controle::arrete() {
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    let sortie = fin_du_journal(d, 150);
    let sortie: String = if sortie.chars().count() > 8000 { sortie.chars().skip(sortie.chars().count() - 8000).collect() } else { sortie };
    match code(d) {
        Some(c) => format!("{}\n[code de sortie {c}]", sortie),
        None => format!("{}\n[{}]", sortie, t!("toujours en cours dans le terminal de la bulle")),
    }
}

/// Texte lisible d'un journal (séquences de contrôle retirées, retours chariot appliqués) :
/// ce que le modèle lit d'une commande finie.
pub fn texte_journal(brut: &[u8]) -> String {
    let t = String::from_utf8_lossy(&sans_entete(brut)).into_owned();
    static RE: OnceLock<regex_lite::Regex> = OnceLock::new();
    let re = RE.get_or_init(|| regex_lite::Regex::new(r"\x1b\[[0-9;?<=>!]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b[()][0-9A-Za-z]|\x1b[=>78DEHMNOZc]").expect("regex"));
    let t = re.replace_all(&t, "");
    let mut out = vec![];
    for ligne in t.split('\n') {
        let l = ligne.strip_suffix('\r').unwrap_or(ligne);
        // Une barre de progression réécrite par « \r » : seul le dernier état compte.
        let l = l.rsplit('\r').find(|p| !p.is_empty()).unwrap_or("");
        out.push(l.trim_end().to_string());
    }
    while out.last().is_some_and(String::is_empty) {
        out.pop();
    }
    out.join("\n")
}

/// Retire les lignes « Script started… » et « Script done… » que `script` ajoute au journal.
fn sans_entete(brut: &[u8]) -> Vec<u8> {
    let mut b = brut;
    if b.starts_with(b"Script started") {
        b = b.iter().position(|&c| c == b'\n').map_or(&[][..], |i| &b[i + 1..]);
    }
    let fin = b.windows(15).rposition(|w| w == b"\nScript done on").map_or(b.len(), |i| i + 1);
    b[..fin].to_vec()
}

/// Un bouton de la carte du terminal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Act {
    Copier,
    Reduire,
    Afficher,
    Fermer,
    /// Ctrl+C.
    Interrompre,
    /// Réponse à la question fermée (true = oui).
    Repondre(bool),
    /// Clic dans le terminal : le clavier y va.
    Focus,
    /// Texte plus grand ou plus petit.
    Plus,
    Moins,
}

static ZOOM: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn zoom_file() -> PathBuf {
    racine().join("taille")
}

/// Facteur de taille du texte du terminal (0,8 à 1,8), gardé d'une fois sur l'autre.
pub fn facteur() -> f32 {
    let z = ZOOM.load(Ordering::Relaxed);
    if z != 0 {
        return f32::from_bits(z);
    }
    let f = std::fs::read_to_string(zoom_file()).ok().and_then(|s| s.trim().parse::<f32>().ok()).unwrap_or(1.0).clamp(0.8, 1.8);
    ZOOM.store(f.to_bits(), Ordering::Relaxed);
    f
}

pub fn zoom(d: f32) {
    let f = ((facteur() + d) * 10.0).round() / 10.0;
    let f = f.clamp(0.8, 1.8);
    ZOOM.store(f.to_bits(), Ordering::Relaxed);
    let _ = std::fs::create_dir_all(racine());
    let _ = std::fs::write(zoom_file(), f.to_string());
}

/// Le terminal de la commande attend un mot de passe : écho coupé, mode ligne (sudo).
/// `None` quand on ne peut pas le savoir (Flatpak, terminal pas encore noté).
pub(crate) fn echo_coupe(d: &Path) -> Option<bool> {
    if distant(d) {
        return Some(d.join("mdp").exists());
    }
    if crate::hote::flatpak() {
        return None;
    }
    let tty = std::fs::read_to_string(d.join("tty")).ok()?;
        let tty = tty.trim();
        if !tty.starts_with("/dev/pts/") {
            return None;
        }
        let f = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOCTTY | libc::O_NONBLOCK).open(tty).ok()?;
        use std::os::unix::fs::OpenOptionsExt as _;
        use std::os::unix::io::AsRawFd;
        // SAFETY : descripteur ouvert ci-dessus, structure initialisée par tcgetattr.
        let mut t: libc::termios = unsafe { std::mem::zeroed() };
        if unsafe { libc::tcgetattr(f.as_raw_fd(), &mut t) } != 0 {
            return None;
        }
        Some(t.c_lflag & libc::ECHO == 0 && t.c_lflag & libc::ICANON != 0)
    }

/// Couleur d'une case, à accorder au thème par le dessin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Teinte {
    Defaut,
    /// Couleur ANSI 0..15.
    Ansi(u8),
    Rgb(u8, u8, u8),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Case {
    pub c: char,
    pub fg: Teinte,
    pub bg: Teinte,
    pub gras: bool,
    pub large: bool,
}

/// Question fermée vue à la dernière ligne (« [O/n] », « (y/N) ») : ce que chaque bouton tape.
#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    pub oui: String,
    pub non: String,
    /// Réponse par défaut (la lettre en majuscule) : true = oui.
    pub defaut_oui: Option<bool>,
}

/// Lit la question fermée d'une ligne (testable).
pub fn question(ligne: &str) -> Option<Question> {
    static RE: OnceLock<regex_lite::Regex> = OnceLock::new();
    let re = RE.get_or_init(|| regex_lite::Regex::new(r"[\[(]\s*([A-Za-zÀ-ÿ])\s*/\s*([A-Za-zÀ-ÿ])\s*[\])]\s*[:?]?\s*$").expect("regex"));
    let c = re.captures(ligne.trim_end())?;
    let (a, b) = (c[1].to_string(), c[2].to_string());
    let defaut_oui = match (a.chars().all(char::is_uppercase), b.chars().all(char::is_uppercase)) {
        (true, false) => Some(true),
        (false, true) => Some(false),
        _ => None,
    };
    Some(Question { oui: a.to_lowercase(), non: b.to_lowercase(), defaut_oui })
}

/// Une invite de mot de passe à la dernière ligne (repli quand le terminal ne se laisse pas lire).
pub fn invite_mot_de_passe(ligne: &str) -> bool {
    let l = ligne.trim_end().to_lowercase();
    let mots = ["password", "mot de passe", "passwort", "contraseña", "senha", "passphrase", "teny miafina"];
    (l.ends_with(':') || l.ends_with(": ")) && mots.iter().any(|m| l.contains(m))
}

/// Terminal affiché dans la bulle.
pub struct Console {
    pub dossier: PathBuf,
    pub titre: String,
    term: Term<VoidListener>,
    parser: Processor,
    lu: u64,
    /// Début du journal pas encore vu (l'en-tête de `script` y est retiré).
    debut_vu: bool,
    pub code: Option<i32>,
    pub cols: usize,
    pub lignes: usize,
    /// Le clavier va au terminal (sinon à la saisie de la discussion).
    pub focus: bool,
    /// Carte repliée en une ligne : la discussion reprend la place.
    pub reduite: bool,
    /// Touches tapées pendant que le mot de passe est demandé (des points, jamais le texte).
    pub points: usize,
    mdp: bool,
    tube: Option<std::fs::File>,
    /// Instant de la dernière sortie (annonces pour le lecteur d'écran).
    pub change: u64,
}

impl Console {
    pub fn ouvrir(d: &Path, cols: usize) -> Console {
        let cols = cols.clamp(20, 200);
        let taille = TermSize::new(cols, LIGNES);
        let cfg = TermConfig { scrolling_history: 3000, ..Default::default() };
        let mut c = Console {
            dossier: d.to_path_buf(),
            titre: std::fs::read_to_string(d.join("titre")).unwrap_or_default().trim().to_string(),
            term: Term::new(cfg, &taille, VoidListener),
            parser: Processor::new(),
            lu: 0,
            debut_vu: false,
            code: None,
            cols,
            lignes: LIGNES,
            focus: true,
            reduite: false,
            points: 0,
            mdp: false,
            tube: None,
            change: 0,
        };
        c.taille_tty();
        c.lire();
        c
    }

    pub fn en_cours(&self) -> bool {
        self.code.is_none()
    }

    /// Lit la suite du journal ; vrai si l'écran a changé.
    pub fn lire(&mut self) -> bool {
        let mut change = false;
        if let Ok(mut f) = std::fs::File::open(self.dossier.join("journal.txt")) {
            let taille = f.metadata().map(|m| m.len()).unwrap_or(0);
            if taille > self.lu && f.seek(SeekFrom::Start(self.lu)).is_ok() {
                let mut buf = Vec::with_capacity((taille - self.lu).min(1 << 20) as usize);
                let _ = Read::take(&mut f, 1 << 20).read_to_end(&mut buf);
                self.lu += buf.len() as u64;
                let mut b: &[u8] = &buf;
                if !self.debut_vu {
                    if b.starts_with(b"Script started") {
                        match b.iter().position(|&c| c == b'\n') {
                            Some(i) => b = &b[i + 1..],
                            None => {
                                // En-tête pas encore complet : relu au prochain tour.
                                self.lu -= buf.len() as u64;
                                return false;
                            }
                        }
                    }
                    self.debut_vu = true;
                }
                // La ligne de fin ajoutée par `script` n'est pas montrée.
                let fin = b.windows(15).position(|w| w == b"\nScript done on").map_or(b.len(), |i| i + 1);
                self.parser.advance(&mut self.term, &b[..fin]);
                change = !buf.is_empty();
            }
        }
        if self.code.is_none() {
            self.code = code(&self.dossier);
            if self.code.is_none() && !vivante(&self.dossier) {
                // Terminal disparu sans code (machine redémarrée, processus tué).
                self.code = Some(-1);
            }
            change |= self.code.is_some();
        }
        let mdp = self.code.is_none() && self.echo_coupe().unwrap_or_else(|| invite_mot_de_passe(&self.ligne_curseur()));
        if mdp != self.mdp {
            self.mdp = mdp;
            self.points = 0;
            change = true;
        }
        if change {
            self.change = self.change.wrapping_add(1);
        }
        change
    }

    /// Le terminal de la commande attend un mot de passe : écho coupé, mode ligne (sudo).
    /// `None` quand on ne peut pas le savoir (Flatpak, terminal pas encore noté).
    fn echo_coupe(&self) -> Option<bool> {
        echo_coupe(&self.dossier)
    }

    /// Le mot de passe est demandé : la bulle montre un champ à points.
    pub fn mot_de_passe(&self) -> bool {
        self.mdp
    }

    fn taille_tty(&self) {
        // Sous Flatpak, /dev/pts n'est pas celui de l'hôte : ne jamais toucher un autre terminal.
        if crate::hote::flatpak() {
            return;
        }
        let Ok(tty) = std::fs::read_to_string(self.dossier.join("tty")) else { return };
        use std::os::unix::fs::OpenOptionsExt as _;
        use std::os::unix::io::AsRawFd;
        let Ok(f) = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOCTTY | libc::O_NONBLOCK).open(tty.trim()) else { return };
        let ws = libc::winsize { ws_row: self.lignes as u16, ws_col: self.cols as u16, ws_xpixel: 0, ws_ypixel: 0 };
        // SAFETY : descripteur valide, structure complète.
        unsafe { libc::ioctl(f.as_raw_fd(), libc::TIOCSWINSZ, &ws) };
    }

    /// Nouvelle largeur (taille du texte changée) : l'émulateur et le terminal de la commande suivent.
    pub fn redimensionner(&mut self, cols: usize, lignes: usize) {
        let (cols, lignes) = (cols.clamp(20, 200), lignes.clamp(4, 80));
        if cols == self.cols && lignes == self.lignes {
            return;
        }
        self.cols = cols;
        self.lignes = lignes;
        self.term.resize(TermSize::new(cols, self.lignes));
        self.taille_tty();
        self.change = self.change.wrapping_add(1);
    }

    /// Envoie des touches à la commande (jamais gardées).
    pub fn envoyer(&mut self, octets: &[u8]) {
        if self.code.is_some() {
            return;
        }
        if self.tube.is_none() {
            use std::os::unix::fs::OpenOptionsExt as _;
            self.tube = std::fs::OpenOptions::new().write(true).custom_flags(libc::O_NONBLOCK).open(self.dossier.join("entree")).ok();
        }
        if let Some(t) = &mut self.tube
            && t.write_all(octets).is_err()
        {
            self.tube = None;
        }
        if self.mdp {
            for &b in octets {
                match b {
                    b'\r' | b'\n' | 3 | 21 => self.points = 0,
                    127 | 8 => self.points = self.points.saturating_sub(1),
                    // Octets de suite UTF-8 : un seul point par caractère.
                    0x80..=0xBF => {}
                    _ => self.points += 1,
                }
            }
        }
        // On revient en bas pour voir la suite.
        self.term.scroll_display(Scroll::Bottom);
        self.change = self.change.wrapping_add(1);
    }

    pub fn defiler(&mut self, lignes: i32) {
        self.term.scroll_display(Scroll::Delta(lignes));
        self.change = self.change.wrapping_add(1);
    }

    /// Cases visibles, ligne par ligne, et position du curseur (ligne, colonne) s'il se voit.
    pub fn ecran(&self) -> (Vec<Vec<Case>>, Option<(usize, usize)>) {
        let g = self.term.grid();
        let off = g.display_offset();
        let mut l = vec![vec![Case { c: ' ', fg: Teinte::Defaut, bg: Teinte::Defaut, gras: false, large: false }; self.cols]; self.lignes];
        for ind in g.display_iter() {
            let y = (ind.point.line.0 + off as i32) as usize;
            let x = ind.point.column.0;
            if y >= self.lignes || x >= self.cols {
                continue;
            }
            let cell = ind.cell;
            if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                l[y][x].c = '\0';
                continue;
            }
            let (mut fg, mut bg) = (teinte(cell.fg), teinte(cell.bg));
            if cell.flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
                if fg == Teinte::Defaut {
                    fg = Teinte::Ansi(0);
                }
                if bg == Teinte::Defaut {
                    bg = Teinte::Ansi(7);
                }
            }
            l[y][x] = Case { c: if cell.c == '\t' { ' ' } else { cell.c }, fg, bg, gras: cell.flags.contains(Flags::BOLD), large: cell.flags.contains(Flags::WIDE_CHAR) };
        }
        let cur = self.term.grid().cursor.point;
        let y = cur.line.0 + off as i32;
        let curseur = (self.code.is_none() && off == 0 && (0..self.lignes as i32).contains(&y)).then_some((y as usize, cur.column.0.min(self.cols - 1)));
        (l, curseur)
    }

    /// Texte visible (lecteur d'écran, outil de lecture).
    pub fn texte_visible(&self) -> String {
        let (l, _) = self.ecran();
        let mut v: Vec<String> = l.iter().map(|r| r.iter().filter(|c| c.c != '\0').map(|c| c.c).collect::<String>().trim_end().to_string()).collect();
        while v.last().is_some_and(String::is_empty) {
            v.pop();
        }
        v.join("\n")
    }

    /// Ligne où se trouve le curseur (question en cours, invite de mot de passe).
    pub fn ligne_curseur(&self) -> String {
        let g = self.term.grid();
        let p = g.cursor.point;
        let row = &g[p.line];
        (0..g.columns()).map(|x| row[alacritty_terminal::index::Column(x)].c).collect::<String>().trim_end().to_string()
    }

    /// Question fermée posée par la commande, s'il y en a une en attente.
    pub fn question(&self) -> Option<Question> {
        if self.code.is_some() || self.mdp {
            return None;
        }
        question(&self.ligne_curseur())
    }

    /// Tout ce que la commande a écrit, lisible (copier, lire pour le modèle).
    pub fn texte_complet(&self) -> String {
        std::fs::read(self.dossier.join("journal.txt")).map(|b| texte_journal(&b)).unwrap_or_default()
    }

    pub fn defilee(&self) -> bool {
        self.term.grid().display_offset() > 0
    }
}

fn teinte(c: Color) -> Teinte {
    match c {
        Color::Named(n) => match n as usize {
            i @ 0..=15 => Teinte::Ansi(i as u8),
            _ => match n {
                NamedColor::DimBlack => Teinte::Ansi(8),
                NamedColor::DimRed => Teinte::Ansi(1),
                NamedColor::DimGreen => Teinte::Ansi(2),
                NamedColor::DimYellow => Teinte::Ansi(3),
                NamedColor::DimBlue => Teinte::Ansi(4),
                NamedColor::DimMagenta => Teinte::Ansi(5),
                NamedColor::DimCyan => Teinte::Ansi(6),
                NamedColor::DimWhite => Teinte::Ansi(7),
                _ => Teinte::Defaut,
            },
        },
        Color::Spec(r) => Teinte::Rgb(r.r, r.g, r.b),
        Color::Indexed(i) if i < 16 => Teinte::Ansi(i),
        Color::Indexed(i) if i >= 232 => {
            let v = 8 + (i - 232) * 10;
            Teinte::Rgb(v, v, v)
        }
        Color::Indexed(i) => {
            let i = i - 16;
            let k = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            Teinte::Rgb(k(i / 36), k((i / 6) % 6), k(i % 6))
        }
    }
}

/// Touche → octets pour le terminal (testable). `None` : touche gardée par la bulle.
pub fn touche(nom: &str, texte: Option<&str>, ctrl: bool) -> Option<Vec<u8>> {
    let seq: &[u8] = match nom {
        "Return" | "KP_Enter" => b"\r",
        "BackSpace" => b"\x7f",
        "Tab" => b"\t",
        "Up" => b"\x1b[A",
        "Down" => b"\x1b[B",
        "Right" => b"\x1b[C",
        "Left" => b"\x1b[D",
        "Home" => b"\x1b[H",
        "End" => b"\x1b[F",
        "Delete" => b"\x1b[3~",
        _ => b"",
    };
    if !seq.is_empty() {
        return Some(seq.to_vec());
    }
    let t = texte?;
    if ctrl {
        // Ctrl+lettre → code de contrôle (Ctrl+C = 3, Ctrl+D = 4…).
        let c = t.chars().next()?.to_ascii_lowercase();
        return c.is_ascii_lowercase().then(|| vec![c as u8 - b'a' + 1]);
    }
    (!t.is_empty() && t.chars().all(|c| !c.is_control())).then(|| t.as_bytes().to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lit_les_questions_et_les_invites() {
        let q = question(":: Procéder à l'installation ? [O/n] ").unwrap();
        assert_eq!((q.oui.as_str(), q.non.as_str(), q.defaut_oui), ("o", "n", Some(true)));
        let q = question("Do you want to continue? [y/N]").unwrap();
        assert_eq!(q.defaut_oui, Some(false));
        assert!(question("Is this ok [y/N]: ").is_some());
        assert!(question("Téléchargement des paquets…").is_none());
        assert!(invite_mot_de_passe("[sudo] Mot de passe de camille : "));
        assert!(invite_mot_de_passe("[sudo] password for antsa:"));
        assert!(!invite_mot_de_passe("Changer le mot de passe du wifi ? [o/N]"));
    }

    #[test]
    fn traduit_les_touches() {
        assert_eq!(touche("Return", None, false), Some(b"\r".to_vec()));
        assert_eq!(touche("c", Some("c"), true), Some(vec![3]));
        assert_eq!(touche("eacute", Some("é"), false), Some("é".as_bytes().to_vec()));
        assert_eq!(touche("Escape", Some("\x1b"), false), None);
    }

    #[test]
    fn nettoie_le_journal() {
        let brut = b"Script started on 2026-11-29 [COMMAND=\"x\"]\n\x1b[1m:: Synchro\x1b[0m\r\nbase  10%\rbase 100%\r\nfini\r\n\nScript done on 2026-11-29 [COMMAND_EXIT_CODE=\"0\"]\n";
        assert_eq!(texte_journal(brut), ":: Synchro\nbase 100%\nfini");
    }

    #[test]
    fn script_detache() {
        let s = script(Path::new("/tmp/lk/c 1"), "paru -Syu", 72, 14);
        assert!(s.starts_with("echo $$ > '/tmp/lk/c 1/pid'"));
        assert!(s.contains("script -qfec") && s.contains("stty cols 72 rows 14") && s.contains("0<>'/tmp/lk/c 1/entree'"));
        assert!(s.ends_with("echo $? > '/tmp/lk/c 1/code'"));
    }

    /// Vraie commande détachée (script, setsid, tube) :
    /// `LKATTA_CONSOLE_SANS_SCOPE=1 cargo test console_reelle -- --ignored` (dans un bac à sable,
    /// le scope systemd sort du bac et ne voit pas les mêmes /dev/pts).
    #[test]
    #[ignore]
    fn console_reelle() {
        let d = std::env::temp_dir().join(format!("lkatta-console-reelle-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        lancer(&d, "essai", "read -s -p 'Mot de passe : ' p; echo; echo long=${#p}; read -p 'Continuer ? [O/n] ' r; echo reponse=$r; exit 3").unwrap();
        let mut c = Console::ouvrir(&d, 60);
        let attendre = |c: &mut Console, f: &dyn Fn(&Console) -> bool| {
            for _ in 0..100 {
                c.lire();
                if f(c) {
                    return true;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            false
        };
        assert!(attendre(&mut c, &|c| c.mot_de_passe()), "invite : {:?}", c.texte_visible());
        // Un humain tape après avoir vu l'invite (sudo vide ce qui a été tapé avant).
        std::thread::sleep(std::time::Duration::from_millis(400));
        c.envoyer(b"Factice1");
        assert_eq!(c.points, 8);
        c.envoyer(b"\r");
        assert!(attendre(&mut c, &|c| c.question().is_some()), "question : {:?}", c.texte_visible());
        assert!(!c.mot_de_passe());
        c.envoyer(b"o\r");
        assert!(attendre(&mut c, &|c| c.code.is_some()));
        assert_eq!(c.code, Some(3));
        let t = c.texte_complet();
        assert!(t.contains("long=8") && t.contains("reponse=o") && !t.contains("Factice1"), "{t}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn emule_le_journal_et_les_mots_de_passe() {
        let d = std::env::temp_dir().join(format!("lkatta-console-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("titre"), "paru -Syu").unwrap();
        std::fs::write(d.join("debut"), chrono::Local::now().timestamp().to_string()).unwrap();
        std::fs::write(d.join("entree"), "").unwrap();
        std::fs::write(d.join("journal.txt"), "Script started on x\n\x1b[32mok\x1b[0m\r\n:: Continuer ? [O/n] ").unwrap();
        let mut c = Console::ouvrir(&d, 40);
        let (l, cur) = c.ecran();
        assert_eq!(l[0][0].c, 'o');
        assert_eq!(l[0][0].fg, Teinte::Ansi(2));
        assert_eq!(cur.map(|p| p.0), Some(1));
        assert_eq!(c.question().map(|q| q.oui), Some("o".into()));
        assert!(c.en_cours());
        std::fs::write(d.join("code"), "0\n").unwrap();
        assert!(c.lire());
        assert_eq!(c.code, Some(0));
        assert!(c.question().is_none());
        let _ = std::fs::remove_dir_all(&d);
    }
}

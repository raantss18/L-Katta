//! La discussion de l'app Android : ce que la bulle affiche (trait `Vue`) et ce qu'elle fait.
//! Même cerveau, mêmes fils et même moteur gratuit que le bureau (lkatta-coeur) ; la logique
//! est un sous-ensemble de celle du bureau (src/chat.rs) : questions, accord Oui / Non,
//! arrêt, choix du modèle, historique des fils. Réglages : étape 6b-2.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Instant;

use serde_json::{Value, json};

use lkatta_bulle::draw::Ui;
use lkatta_bulle::etat::{Histo, HistoAct, HistoSaisie, Panneau, Pick, Picker};
use lkatta_bulle::saisie::Saisie;
use lkatta_bulle::terminal::Terminal;
use lkatta_bulle::vue::Vue;
use lkatta_coeur::brain::{self, Brain, Cote, Event, Host, Mode};
use lkatta_coeur::config::Config;
use lkatta_coeur::fils::{self, Entry, Fil, Resume};
use lkatta_coeur::{demandes, memoire};

enum Work {
    Ev(Event),
    Confirm(String, Sender<bool>),
    Done(Result<String, String>, Vec<Value>),
}

struct WorkHost(Sender<Work>);

impl Host for WorkHost {
    fn confirm(&mut self, q: &str) -> bool {
        let (tx, rx) = mpsc::channel();
        let _ = self.0.send(Work::Confirm(q.to_string(), tx));
        rx.recv().unwrap_or(false)
    }
    fn event(&mut self, e: Event) {
        let _ = self.0.send(Work::Ev(e));
    }
}

/// Messages gardés dans la bulle (les plus anciens restent dans le fil enregistré).
const ENTREES_MAX: usize = 60;
/// Messages envoyés au modèle : les plus récents (pas encore de fiche résumée sur Android).
const HISTOIRE_MAX: usize = 24;

pub struct Discussion {
    cfg: Config,
    pub input: Saisie,
    pub entries: Vec<Entry>,
    pub scroll: usize,
    pub busy: bool,
    pub confirm: Option<String>,
    confirm_tx: Option<Sender<bool>>,
    pub engine: String,
    history: Vec<Value>,
    rx: Option<Receiver<Work>>,
    pub picker: Option<Picker>,
    pub flux: String,
    pub mode: Mode,
    pub fil: Fil,
    titre_rx: Option<Receiver<(String, String)>>,
    pub debut: Option<Instant>,
    question_saisie: Option<String>,
    en_file: VecDeque<String>,
    pub histo: Option<Histo>,
    etapes: Vec<String>,
}

impl Discussion {
    pub fn new(cfg: Config) -> Self {
        fils::migrer();
        // Sur Android, seulement le côté Discussion (le côté Code travaille sur un ordinateur).
        let mut fil = fils::actif(Cote::Discussion).and_then(|id| fils::charger(&id)).unwrap_or_else(|| fils::nouveau(Cote::Discussion, None));
        let entries = std::mem::take(&mut fil.entries);
        let history = std::mem::take(&mut fil.history);
        let mut d = Self {
            cfg,
            input: Saisie::default(),
            entries,
            scroll: 0,
            busy: false,
            confirm: None,
            confirm_tx: None,
            engine: String::new(),
            history,
            rx: None,
            picker: None,
            flux: String::new(),
            mode: Mode::Discussion,
            fil,
            titre_rx: None,
            debut: None,
            question_saisie: None,
            en_file: VecDeque::new(),
            histo: None,
            etapes: vec![],
        };
        d.accueillir();
        d
    }

    /// Premier message d'un fil vide.
    fn accueillir(&mut self) {
        if self.entries.is_empty() {
            let prenom = if self.cfg.prenom.trim().is_empty() { "!".to_string() } else { format!("{} !", self.cfg.prenom) };
            self.entries.push(Entry::Maki(t!("Salut {} Pose-moi une question : je réponds avec un modèle d'IA gratuit, sans compte.", prenom)));
        }
    }

    /// Enregistre le fil ouvert (s'il a au moins une question).
    pub fn sauver(&mut self) {
        let mut f = self.fil.clone();
        f.entries = self.entries.clone();
        f.history = self.history.clone();
        fils::enregistrer(&mut f);
        self.fil.titre = f.titre;
        self.fil.maj = f.maj;
    }

    fn charger_fil(&mut self, mut f: Fil) {
        if self.busy {
            self.arreter();
        }
        self.sauver();
        self.entries = std::mem::take(&mut f.entries);
        self.history = std::mem::take(&mut f.history);
        self.fil = f;
        self.titre_rx = None;
        self.en_file.clear();
        self.mode = Mode::Discussion;
        self.scroll = 0;
        fils::retenir_cote(Cote::Discussion);
    }

    pub fn nouveau_fil(&mut self) {
        self.charger_fil(fils::nouveau(Cote::Discussion, None));
        self.accueillir();
    }

    /// Le côté Code n'existe pas sur Android : on le dit une fois.
    pub fn basculer_cote(&mut self, cote: Cote) {
        if cote == Cote::Code {
            self.entries.push(Entry::Info(t!("Le côté Code travaille sur les fichiers d'un ordinateur : il viendra avec la liaison.").into()));
            self.scroll = 0;
        }
    }

    // --- historique -------------------------------------------------------------------

    pub fn basculer_histo(&mut self) {
        if self.histo.take().is_none() {
            self.sauver();
            self.picker = None;
            self.histo = Some(Histo::default());
        }
    }

    fn histo_cache(&self) -> Vec<Resume> {
        let Some(h) = &self.histo else { return vec![] };
        let mut c = h.cache.borrow_mut();
        if c.as_ref().is_none_or(|(q, _, _)| *q != h.requete) {
            *c = Some((h.requete.clone(), fils::chercher(Cote::Discussion, &h.requete), vec![]));
        }
        c.as_ref().map(|(_, f, _)| f.clone()).unwrap_or_default()
    }

    pub fn histo_act(&mut self, a: HistoAct) {
        match a {
            HistoAct::Ouvrir(id) => {
                if id == self.fil.id {
                    self.histo = None;
                    return;
                }
                match fils::charger(&id) {
                    Some(f) => {
                        self.charger_fil(f);
                        self.histo = None;
                    }
                    None => {
                        if let Some(h) = &mut self.histo {
                            h.message = Some((false, t!("Fil introuvable.").into()));
                        }
                    }
                }
            }
            HistoAct::Nouveau | HistoAct::Projet(_) => {
                self.nouveau_fil();
                self.histo = None;
            }
            HistoAct::SaisirRecherche | HistoAct::SaisirChemin | HistoAct::ValiderChemin => {
                if let Some(h) = &mut self.histo {
                    h.saisie = HistoSaisie::Recherche;
                }
            }
            HistoAct::Supprimer(id) => {
                if let Some(h) = &mut self.histo {
                    h.supprimer = Some(id);
                }
            }
            HistoAct::Confirmer(oui) => {
                let id = self.histo.as_mut().and_then(|h| h.supprimer.take());
                if let (true, Some(id)) = (oui, id) {
                    fils::supprimer(&id);
                    if let Some(h) = &self.histo {
                        *h.cache.borrow_mut() = None;
                    }
                    if id == self.fil.id {
                        self.fil = fils::nouveau(Cote::Discussion, None);
                        self.entries.clear();
                        self.history.clear();
                    }
                    if let Some(h) = &mut self.histo {
                        h.message = Some((true, t!("Fil mis à la corbeille.").into()));
                    }
                }
            }
        }
    }

    // --- saisie -----------------------------------------------------------------------

    /// Texte tapé : à la recherche de l'historique s'il est ouvert, sinon à la saisie.
    pub fn taper(&mut self, t: &str) {
        if let Some(h) = &mut self.histo {
            h.requete.push_str(t);
            h.scroll = 0;
        } else {
            self.input.inserer(t);
        }
    }

    pub fn effacer(&mut self) {
        if let Some(h) = &mut self.histo {
            h.requete.pop();
        } else {
            self.input.retour_arriere(false);
        }
    }

    /// Entrée : envoie la question (ou ouvre le premier fil trouvé dans l'historique).
    pub fn entree(&mut self) {
        if self.histo.is_some() {
            if let Some(r) = self.histo_cache().into_iter().next() {
                self.histo_act(HistoAct::Ouvrir(r.id));
            }
            return;
        }
        self.submit();
    }

    pub fn submit(&mut self) {
        let text = self.input.prendre().trim().to_string();
        self.scroll = 0;
        if text.is_empty() {
            return;
        }
        if self.busy {
            if self.en_file.len() < 5 {
                self.en_file.push_back(text.clone());
                self.entries.push(Entry::User(text));
                self.entries.push(Entry::Info(t!("Je m'en occupe juste après.").into()));
            }
            return;
        }
        self.traiter(text);
    }

    fn traiter(&mut self, text: String) {
        let (cmd, rest) = text.split_once(' ').map(|(c, r)| (c, r.trim())).unwrap_or((text.as_str(), ""));
        match cmd {
            "/nouveau" | "/new" => {
                self.nouveau_fil();
                return;
            }
            "/aide" | "/help" => {
                self.entries.push(Entry::User(text.clone()));
                self.entries.push(Entry::Info(t!("Sur Android : /nouveau (nouveau fil), /cherche question (recherche approfondie). Le reste arrive avec les prochaines versions.").into()));
                return;
            }
            "/cherche" | "/recherche" | "/research" if !rest.is_empty() => {
                self.entries.push(Entry::User(text.clone()));
                self.question_saisie = Some(text.clone());
                self.envoyer(rest.to_string(), Mode::Recherche);
                return;
            }
            _ => {}
        }
        self.entries.push(Entry::User(text.clone()));
        self.question_saisie = Some(text.clone());
        self.envoyer(text, self.mode);
    }

    /// Puce « Recherche » : recherche approfondie oui / non.
    pub fn mode_suivant(&mut self) {
        self.mode = if self.mode == Mode::Recherche { Mode::Discussion } else { Mode::Recherche };
        let aide = if self.mode == Mode::Recherche {
            t!("Mode recherche approfondie : je cherche sur plusieurs sources, je les lis et je réponds en les citant. (Encore /cherche pour revenir à la discussion.)")
        } else {
            t!("Mode discussion : je réponds simplement, avec un outil au besoin.")
        };
        self.entries.push(Entry::Info(aide.into()));
        self.scroll = 0;
    }

    fn envoyer(&mut self, text: String, mode: Mode) {
        let n = demandes::nouvelle_demande();
        self.debut = Some(Instant::now());
        self.history.push(json!({"role": "user", "content": text}));
        if self.history.len() > HISTOIRE_MAX {
            // La coupe tombe sur une question, pour que le modèle ne lise pas une réponse orpheline.
            let mut cut = self.history.len() - HISTOIRE_MAX;
            while cut < self.history.len() - 1 && self.history[cut]["role"] != "user" {
                cut += 1;
            }
            self.history.drain(..cut);
        }
        memoire::en_cours_debut(&text);
        self.etapes.clear();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.busy = true;
        let mut hist = self.history.clone();
        let cfg = self.cfg.clone();
        std::thread::spawn(move || {
            demandes::adopter(n);
            let mut host = WorkHost(tx.clone());
            let r = Brain::new(cfg).with_mode(mode).with_cote(Cote::Discussion, None).reply(&mut hist, &mut host);
            let _ = tx.send(Work::Done(r, hist));
        });
    }

    pub fn answer(&mut self, yes: bool) {
        if let Some(tx) = self.confirm_tx.take() {
            let _ = tx.send(yes);
            let q = self.confirm.take().unwrap_or_default();
            self.entries.push(Entry::Info(format!("{} : {}", if yes { t!("Accepté") } else { t!("Refusé") }, q.lines().next().unwrap_or(""))));
        }
    }

    /// Bouton « Arrêter » : la question revient dans la saisie, ce qui était écrit reste.
    pub fn arreter(&mut self) {
        demandes::arreter();
        if let Some(tx) = self.confirm_tx.take() {
            let _ = tx.send(false);
            self.confirm = None;
        }
        if !self.busy {
            return;
        }
        self.rx = None;
        self.busy = false;
        self.debut = None;
        let deja = lkatta_coeur::flux::visible(&self.flux).trim().to_string();
        self.flux.clear();
        if !deja.is_empty() {
            self.entries.push(Entry::Maki(format!("{deja} …")));
        }
        if self.history.last().is_some_and(|m| m["role"] == "user") {
            self.history.pop();
        }
        let rendue = self.question_saisie.take().filter(|_| self.input.is_empty());
        if let Some(q) = &rendue {
            self.input.set(q);
        }
        self.en_file.clear();
        let mut msg = t!("⏹ Arrêté.").to_string();
        if rendue.is_some() {
            msg.push(' ');
            msg.push_str(t!("Ta demande est revenue dans la saisie : corrige-la et renvoie-la (Entrée)."));
        }
        self.entries.push(Entry::Info(msg));
        memoire::en_cours_fin();
        self.scroll = 0;
        self.sauver();
    }

    // --- choix du modèle ----------------------------------------------------------------

    pub fn open_picker(&mut self, moteur: usize) {
        let moteur = moteur.min(self.cfg.moteur.len().saturating_sub(1));
        let cat = self.picker.as_ref().map(|p| p.cat).unwrap_or(0);
        let (tx, rx) = mpsc::channel();
        if let Some(m) = self.cfg.moteur.get(moteur).cloned() {
            std::thread::spawn(move || {
                let _ = tx.send(brain::catalog(&m));
            });
        }
        self.histo = None;
        self.picker = Some(Picker { moteur, cat, scroll: 0, models: None, rx: Some(rx) });
    }

    pub fn pick(&mut self, action: Pick) {
        match action {
            Pick::Open => {
                let first = self.engines().first().map(|(i, _)| *i).unwrap_or(0);
                self.open_picker(first)
            }
            Pick::Close => self.picker = None,
            Pick::Engine(n) => self.open_picker(n),
            Pick::Cat(c) => {
                if let Some(p) = &mut self.picker {
                    p.cat = c;
                    p.scroll = 0;
                }
            }
            Pick::Model(key) => {
                let Some(n) = self.picker.as_ref().map(|p| p.moteur) else { return };
                let value = key.clone().unwrap_or_else(|| "auto".into());
                let mut cfg = Config::load();
                match cfg.set_path(&format!("moteur.{}.modele", n + 1), &value) {
                    Ok(_) => {
                        let nom = self.engines().into_iter().find(|(i, _)| *i == n).map(|(_, s)| s).unwrap_or_default();
                        self.cfg = cfg;
                        self.picker = None;
                        let what = if key.is_none() { t!("{} choisit lui-même le meilleur modèle", nom) } else { t!("{} utilisera {}", nom, value) };
                        self.entries.push(Entry::Info(t!("C'est noté : {}.", what)));
                    }
                    Err(e) => self.entries.push(Entry::Error(e)),
                }
            }
        }
    }

    /// Relève le travail du cerveau ; rend `true` si quelque chose a changé.
    pub fn poll(&mut self) -> bool {
        let mut change = false;
        if let Some(p) = &mut self.picker {
            if let Some(rx) = &p.rx {
                if let Ok(r) = rx.try_recv() {
                    p.models = Some(r);
                    p.rx = None;
                    change = true;
                }
            }
        }
        if let Some(rx) = &self.titre_rx {
            match rx.try_recv() {
                Ok((id, titre)) => {
                    self.titre_rx = None;
                    if id == self.fil.id {
                        self.fil.titre = titre.clone();
                    }
                    fils::renommer(&id, &titre);
                    change = true;
                }
                Err(mpsc::TryRecvError::Disconnected) => self.titre_rx = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        let Some(rx) = &self.rx else { return change };
        let mut done = None;
        while let Ok(w) = rx.try_recv() {
            change = true;
            match w {
                Work::Ev(Event::Engine(e)) => self.engine = e,
                Work::Ev(Event::Delta(d)) => {
                    if d.is_empty() {
                        self.flux.clear();
                    } else {
                        self.flux.push_str(&d);
                        self.scroll = 0;
                    }
                }
                Work::Ev(Event::Tool(_, s)) => {
                    self.flux.clear();
                    let s = format!("› {s}");
                    memoire::en_cours_etape(&s);
                    self.etapes.push(s.clone());
                    self.entries.push(Entry::Info(s));
                }
                Work::Ev(Event::ToolDone(_, apercu)) => {
                    if !apercu.is_empty() {
                        let s = format!("  ↳ {apercu}");
                        self.etapes.push(s.clone());
                        self.entries.push(Entry::Info(s));
                    }
                }
                Work::Confirm(q, tx) => {
                    self.confirm = Some(q);
                    self.confirm_tx = Some(tx);
                }
                Work::Done(r, h) => done = Some((r, h)),
            }
        }
        if let Some((r, hist)) = done {
            self.flux.clear();
            self.rx = None;
            self.busy = false;
            self.debut = None;
            self.question_saisie = None;
            self.scroll = 0;
            match r {
                Ok(t) => {
                    let question = self.history.last().and_then(|m| m["content"].as_str()).unwrap_or("").to_string();
                    let t = if t.is_empty() { t!("(réponse vide)").to_string() } else { t };
                    memoire::journaliser_etapes(&question, &t, &self.etapes);
                    self.history = hist;
                    self.entries.push(Entry::Maki(t));
                    // Premier échange du fil : un petit modèle lui trouve un titre.
                    if fils::questions_dans(&self.entries) == 1 && self.titre_rx.is_none() {
                        let (tx, rx) = mpsc::channel();
                        self.titre_rx = Some(rx);
                        let (id, h) = (self.fil.id.clone(), self.history.clone());
                        std::thread::spawn(move || {
                            if let Ok(t) = fils::titrer(&h) {
                                let _ = tx.send((id, t));
                            }
                        });
                    }
                }
                Err(e) if demandes::est_arret(&e) => {}
                Err(e) => self.entries.push(Entry::Error(e)),
            }
            memoire::en_cours_fin();
            if let Some(suivant) = self.en_file.pop_front() {
                let avant = self.entries.len();
                self.traiter(suivant);
                if let Some(i) = (avant..self.entries.len()).find(|&i| matches!(self.entries[i], Entry::User(_))) {
                    self.entries.remove(i);
                }
            }
            if self.entries.len() > ENTREES_MAX {
                let cut = self.entries.len() - ENTREES_MAX;
                self.entries.drain(..cut);
            }
            self.sauver();
        }
        change
    }
}

impl Vue for Discussion {
    fn cfg(&self) -> &Config {
        &self.cfg
    }
    fn entries(&self) -> &[Entry] {
        &self.entries
    }
    fn scroll(&self) -> usize {
        self.scroll
    }
    fn busy(&self) -> bool {
        self.busy
    }
    fn confirm(&self) -> Option<&str> {
        self.confirm.as_deref()
    }
    fn pieces(&self) -> &[PathBuf] {
        &[]
    }
    fn depot_survol(&self) -> bool {
        false
    }
    fn engine(&self) -> &str {
        &self.engine
    }
    fn picker(&self) -> Option<&Picker> {
        self.picker.as_ref()
    }
    fn panneau(&self) -> Option<&Panneau> {
        None
    }
    fn flux(&self) -> &str {
        &self.flux
    }
    fn mode(&self) -> Mode {
        self.mode
    }
    fn cote(&self) -> Cote {
        Cote::Discussion
    }
    fn distant(&self) -> Option<&str> {
        None
    }
    fn fil(&self) -> &Fil {
        &self.fil
    }
    fn debut(&self) -> Option<Instant> {
        self.debut
    }
    fn histo(&self) -> Option<&Histo> {
        self.histo.as_ref()
    }
    fn input(&self) -> &Saisie {
        &self.input
    }
    fn console(&self) -> Option<&dyn Terminal> {
        None
    }
    fn choix_en_cours(&self) -> bool {
        false
    }
    fn presse_propose(&self) -> Option<String> {
        None
    }
    fn histo_fils(&self) -> Vec<Resume> {
        self.histo_cache()
    }
    fn projets(&self) -> Vec<String> {
        vec![]
    }
    fn appareils_lies(&self) -> bool {
        false
    }
    fn onglet(&self, ui: &mut Ui, _n: usize) {
        ui.note(t!("Les réglages arrivent sur Android dans la prochaine version."));
    }
    fn etape_accueil(&self, _ui: &mut Ui, _e: usize) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Une discussion neuve accueille, la saisie part dans la question, /nouveau ouvre un fil vide.
    #[test]
    fn saisie_et_commandes() {
        crate::essai::hote();
        let mut d = Discussion::new(Config::default());
        assert!(matches!(d.entries.first(), Some(Entry::Maki(_))));
        d.taper("/aide");
        d.entree();
        assert!(d.input.is_empty());
        assert!(matches!(d.entries.last(), Some(Entry::Info(_))));
        let id = d.fil.id.clone();
        d.taper("/nouveau");
        d.entree();
        assert_ne!(d.fil.id, id);
        assert_eq!(d.entries.len(), 1);
        // Le côté Code est refusé avec une explication.
        d.basculer_cote(Cote::Code);
        assert_eq!(d.cote(), Cote::Discussion);
        // L'historique prend la saisie tant qu'il est ouvert.
        d.basculer_histo();
        d.taper("abc");
        assert_eq!(d.histo.as_ref().unwrap().requete, "abc");
        d.effacer();
        assert_eq!(d.histo.as_ref().unwrap().requete, "ab");
        d.basculer_histo();
        assert!(d.histo.is_none() && d.input.is_empty());
    }
}

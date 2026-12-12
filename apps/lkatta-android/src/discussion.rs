//! La discussion de l'app Android : ce que la bulle affiche (trait `Vue`) et ce qu'elle fait.
//! Même cerveau, mêmes fils et même moteur gratuit que le bureau (lkatta-coeur) ; la logique
//! est un sous-ensemble de celle du bureau (src/chat.rs) : questions, accord Oui / Non,
//! arrêt, choix du modèle, historique des fils, fichiers joints, réglages d'Android.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use lkatta_bulle::draw::Ui;
use lkatta_bulle::etat::{Act, Champ, Histo, HistoAct, HistoSaisie, Panneau, Pick, Picker};
use lkatta_bulle::reglages;
use lkatta_coeur::distant::Etat;
use lkatta_bulle::saisie::Saisie;
use lkatta_bulle::terminal::Terminal;
use lkatta_bulle::vue::Vue;
use lkatta_coeur::brain::{self, Brain, Cote, Event, Host, Mode};
use lkatta_coeur::config::Config;
use lkatta_coeur::fils::{self, Entry, Fil, Resume};
use lkatta_coeur::{demandes, memoire, pieces};

use crate::sorties::{self, Sortie};

/// Onglets des réglages d'Android (traduits à l'affichage).
pub const ONGLETS: [&str; 4] = ["Toi", "Apparence", "Appareils", "À propos"];

/// Adresse spéciale du bouton « Autoriser… » : la page d'Android de la superposition.
const PAGE_SUPERPOSITION: &str = "android:superposition";
const PAGE_NOTIFS: &str = "android:notifications";
/// Choisir le dossier d'un projet de cette tablette (bloc A5).
const PAGE_DOSSIER: &str = "android:dossier";

enum Work {
    Ev(Event),
    Confirm(String, Sender<bool>),
    Done(Result<String, String>, Vec<Value>),
}

/// Une réponse qui continue dans un autre fil : on en a ouvert un autre pendant qu'elle
/// s'écrivait. Ses étapes s'ajoutent au fil, qui reçoit la réponse sur le disque ; on la
/// retrouve en rouvrant le fil (et un accord demandé entre-temps attend là).
struct EnFond {
    fil: String,
    cote: Cote,
    rx: Receiver<Work>,
    /// Numéro de la demande (« Arrêter » n'arrête qu'elle).
    n: u64,
    debut: Option<Instant>,
    question: String,
    etapes: Vec<String>,
    /// Étapes arrivées depuis (pas encore dans le fil enregistré).
    nouvelles: Vec<Entry>,
    confirm: Option<(String, Sender<bool>)>,
}

/// Temps pendant lequel la ligne d'état reste affichée.
const STATUT_DUREE: Duration = Duration::from_secs(12);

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
    pub panneau: Option<Panneau>,
    /// Fichiers joints au prochain message (copiés par Java dans `dossier_pieces`).
    pub pieces: Vec<PathBuf>,
    /// Le sélecteur de fichiers d'Android est ouvert.
    pub choix: bool,
    /// Android permet d'afficher le maki par-dessus les autres applis.
    pub superposition: bool,
    /// Une réponse vient d'arriver (le maki du bord le montre si la bulle est fermée).
    pub fini: bool,
    /// Rafraîchissement du catalogue des modèles en cours.
    catalogue_rx: Option<Receiver<(bool, String)>>,
    /// Dernier état de la mise à jour dessiné (`maj::tour`).
    maj_tour: u64,
    /// Ordinateur lié qui répond à la place du moteur gratuit (« sur : … »).
    pub distant: Option<String>,
    /// Section ouverte : Discussion, ou Code (le maki d'un ordinateur lié travaille sur ses
    /// fichiers ; chaque section a ses fils).
    cote: Cote,
    /// Section Code : l'ordinateur qui travaille.
    cible_code: Option<String>,
    /// Section Code : le maki de cette tablette travaille sur ses fichiers (bloc A5) plutôt
    /// qu'un ordinateur lié. Toujours vrai sans ordinateur lié.
    code_ici: bool,
    /// Ordinateurs liés (relus après chaque appairage ou retrait).
    lies: Vec<String>,
    /// Dernier état de l'appairage montré (pour redessiner quand il change).
    etat_vu: String,
    /// Test d'un ordinateur lié en cours.
    test_rx: Option<Receiver<(bool, String)>>,
    /// Fichiers choisis à envoyer à cet ordinateur lié (le sélecteur est ouvert pour lui).
    envoi_vers: Option<String>,
    /// Texte copié demandé à Java, pour cet ordinateur lié.
    presse_vers: Option<String>,
    /// Résultats des envois en cours (un message par fichier ou texte).
    envoi_tx: Sender<(bool, String)>,
    envoi_rx: Receiver<(bool, String)>,
    /// Réponses des ordinateurs liés demandées en arrière-plan (état, services, journal…).
    fond_tx: Sender<Entry>,
    fond_rx: Receiver<Entry>,
    /// Terminal de la bulle d'un ordinateur lié, suivi ici.
    pub terminal: Option<crate::terminal::Distant>,
    /// Colonnes et lignes du terminal qui tiennent dans la bulle (mesurées au dessin).
    pub term_taille: (usize, usize),
    /// Section « Notifications » ouverte (à la place de la discussion) ; ses lignes, relues du
    /// journal (`avis`) quand il a changé (`avis_tour`).
    avis_ouverts: bool,
    avis_lignes: Vec<Entry>,
    avis_tour: u64,
    /// État en bref des ordinateurs liés, en tête de la section : demandé à son ouverture puis
    /// chaque minute tant qu'elle est ouverte (`etats_rx` : la réponse qui arrive).
    avis_etats: Vec<Entry>,
    etats_rx: Option<Receiver<Vec<(bool, String)>>>,
    etats_vus: Option<Instant>,
    /// Texte ou fichier d'un ordinateur lié proposé en ce moment (Oui / Non dans la bulle).
    colis: Option<(Receiver<bool>, crate::liaison::Arrivee)>,
    /// Numéro de la demande en cours (« Arrêter » n'arrête qu'elle, pas celles des autres fils).
    demande_n: u64,
    /// Réponses qui continuent dans d'autres fils.
    en_fond: Vec<EnFond>,
    /// Fils où une réponse est arrivée pendant qu'on était ailleurs, et leur section.
    non_lus: std::collections::BTreeMap<String, Cote>,
    /// Ligne d'état (hors du fil) et son heure.
    statut: Option<(String, Instant)>,
    /// Fils de la colonne, relus quand un fil change (`None` : à relire).
    colonne: std::cell::RefCell<Option<(Cote, Vec<Resume>)>>,
    /// Titres trouvés pour les fils finis en arrière-plan.
    titres_tx: Sender<(String, String)>,
    titres_rx: Receiver<(String, String)>,
}

impl Discussion {
    pub fn new(cfg: Config) -> Self {
        fils::migrer();
        // Sur Android, seulement le côté Discussion (le côté Code travaille sur un ordinateur).
        let mut fil = fils::actif(Cote::Discussion).and_then(|id| fils::charger(&id)).unwrap_or_else(|| fils::nouveau(Cote::Discussion, None));
        let entries = std::mem::take(&mut fil.entries);
        let history = std::mem::take(&mut fil.history);
        let (envoi_tx, envoi_rx) = mpsc::channel();
        let (fond_tx, fond_rx) = mpsc::channel();
        let (titres_tx, titres_rx) = mpsc::channel();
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
            panneau: None,
            pieces: vec![],
            choix: false,
            superposition: false,
            fini: false,
            catalogue_rx: None,
            maj_tour: 0,
            distant: None,
            cote: Cote::Discussion,
            cible_code: None,
            code_ici: false,
            lies: crate::liaison::appareils().into_iter().map(|a| a.nom).collect(),
            etat_vu: String::new(),
            test_rx: None,
            envoi_vers: None,
            presse_vers: None,
            envoi_tx,
            envoi_rx,
            avis_ouverts: false,
            avis_lignes: vec![],
            avis_tour: u64::MAX,
            avis_etats: vec![],
            etats_rx: None,
            etats_vus: None,
            fond_tx,
            fond_rx,
            terminal: None,
            term_taille: (60, 14),
            colis: None,
            demande_n: 0,
            en_fond: vec![],
            non_lus: Default::default(),
            statut: None,
            colonne: Default::default(),
            titres_tx,
            titres_rx,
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
        self.colonne.replace(None);
    }

    /// Ligne d'état : ce qui ne mérite pas de rester dans le fil (aide, accord donné, envoi…).
    pub fn bref(&mut self, t: impl Into<String>) {
        self.statut = Some((t.into(), Instant::now()));
    }

    /// Une ligne d'information va à la ligne d'état ; le reste (réponse, erreur) dans le fil.
    fn info(&mut self, e: Entry) {
        match e {
            Entry::Info(t) => self.bref(t),
            e => {
                self.entries.push(e);
                self.scroll = 0;
            }
        }
    }

    /// La réponse en cours continue en arrière-plan : on change de fil.
    fn detacher(&mut self) {
        let Some(rx) = self.rx.take() else { return };
        let question = self.history.iter().rev().find(|m| m["role"] == "user").and_then(|m| m["content"].as_str()).unwrap_or("").to_string();
        self.en_fond.push(EnFond {
            fil: self.fil.id.clone(),
            cote: self.fil.cote,
            rx,
            n: self.demande_n,
            debut: self.debut.take(),
            question,
            etapes: std::mem::take(&mut self.etapes),
            nouvelles: vec![],
            confirm: self.confirm.take().zip(self.confirm_tx.take()),
        });
        // Plus de demande en cours ici : « Arrêter » ne doit pas viser celle qui part.
        self.demande_n = 0;
        self.busy = false;
        self.flux.clear();
        self.question_saisie = None;
        self.en_file.clear();
        memoire::en_cours_fin();
    }

    /// Le fil ouvert avait une réponse en arrière-plan : elle revient ici.
    fn rattacher(&mut self) {
        let Some(i) = self.en_fond.iter().position(|t| t.fil == self.fil.id) else { return };
        let t = self.en_fond.remove(i);
        self.entries.extend(t.nouvelles);
        self.rx = Some(t.rx);
        self.busy = true;
        self.debut = t.debut;
        self.etapes = t.etapes;
        self.demande_n = t.n;
        if let Some((q, tx)) = t.confirm {
            self.confirm = Some(q);
            self.confirm_tx = Some(tx);
        }
    }

    /// Suit les réponses des autres fils ; rend vrai si quelque chose a changé.
    fn suivre_fond(&mut self) -> bool {
        let mut change = false;
        let mut finis = vec![];
        for (i, t) in self.en_fond.iter_mut().enumerate() {
            loop {
                match t.rx.try_recv() {
                    Ok(Work::Ev(Event::Tool(_, s))) => {
                        let s = format!("› {s}");
                        t.etapes.push(s.clone());
                        t.nouvelles.push(Entry::Info(s));
                    }
                    Ok(Work::Ev(Event::ToolDone(_, a))) if !a.is_empty() => {
                        let s = format!("  ↳ {a}");
                        t.etapes.push(s.clone());
                        t.nouvelles.push(Entry::Info(s));
                    }
                    Ok(Work::Ev(_)) => {}
                    Ok(Work::Confirm(q, tx)) => {
                        t.confirm = Some((q, tx));
                        change = true;
                    }
                    Ok(Work::Done(r, h)) => {
                        finis.push((i, r, h));
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        finis.push((i, Err(t!("La réponse s'est interrompue.").to_string()), vec![]));
                        break;
                    }
                }
            }
        }
        for (i, r, h) in finis.into_iter().rev() {
            let t = self.en_fond.remove(i);
            self.finir_en_fond(t, r, h);
            change = true;
        }
        while let Ok((id, titre)) = self.titres_rx.try_recv() {
            fils::renommer(&id, &titre);
            if id == self.fil.id {
                self.fil.titre = titre;
            }
            self.colonne.replace(None);
            change = true;
        }
        change
    }

    /// Une réponse d'un autre fil est arrivée : elle va dans ce fil, marqué non lu.
    fn finir_en_fond(&mut self, t: EnFond, r: Result<String, String>, hist: Vec<Value>) {
        let Some(mut f) = fils::charger(&t.fil) else { return };
        f.entries.extend(t.nouvelles);
        match r {
            Ok(rep) => {
                let rep = if rep.is_empty() { t!("(réponse vide)").to_string() } else { rep };
                memoire::journaliser_etapes(&t.question, &rep, &t.etapes);
                if !hist.is_empty() {
                    f.history = hist;
                }
                f.entries.push(Entry::Maki(rep));
            }
            Err(e) if demandes::est_arret(&e) => {}
            Err(e) => f.entries.push(Entry::Error(e)),
        }
        if f.entries.len() > ENTREES_MAX {
            let cut = f.entries.len() - ENTREES_MAX;
            f.entries.drain(..cut);
        }
        let titrer = fils::questions_dans(&f.entries) == 1 && f.titre.trim().is_empty();
        fils::enregistrer(&mut f);
        if titrer {
            let (tx, id, h) = (self.titres_tx.clone(), f.id.clone(), f.history.clone());
            std::thread::spawn(move || {
                if let Ok(t) = fils::titrer(&h) {
                    let _ = tx.send((id, t));
                }
            });
        }
        self.non_lus.insert(t.fil, t.cote);
        self.colonne.replace(None);
        self.fini = true;
    }

    fn charger_fil(&mut self, mut f: Fil) {
        // Une réponse en cours continue dans son fil, en arrière-plan.
        if self.busy {
            self.detacher();
        }
        self.sauver();
        self.entries = std::mem::take(&mut f.entries);
        self.history = std::mem::take(&mut f.history);
        self.fil = f;
        self.titre_rx = None;
        self.en_file.clear();
        self.mode = Mode::Discussion;
        self.scroll = 0;
        self.cote = self.fil.cote;
        // Un projet de cette tablette se travaille ici ; un projet d'ordinateur, là-bas.
        if let Some(d) = self.fil.dossier.as_deref().filter(|_| self.cote == Cote::Code) {
            self.code_ici = crate::fichiers::est_local(d);
        }
        fils::retenir_cote(self.cote);
        self.non_lus.remove(&self.fil.id);
        self.colonne.replace(None);
        self.rattacher();
    }

    pub fn nouveau_fil(&mut self) {
        let dossier = self.fil.dossier.clone().filter(|_| self.cote == Cote::Code);
        self.nouveau_fil_dans(dossier);
    }

    /// Nouveau fil de la section ouverte ; section Code : dans le projet `dossier` de l'ordinateur.
    fn nouveau_fil_dans(&mut self, dossier: Option<String>) {
        self.charger_fil(fils::nouveau(self.cote, dossier));
        // Section Code : l'aide reste dans la ligne d'état tant que le fil est vide.
        if self.cote == Cote::Discussion {
            self.accueillir();
        }
    }

    /// Section Code : l'ordinateur qui travaille (celui choisi, sinon le premier lié).
    fn ordinateur_code(&mut self) -> Option<String> {
        self.relire_lies();
        if self.cible_code.as_ref().is_none_or(|c| !self.lies.contains(c)) {
            self.cible_code = self.distant.clone().filter(|d| self.lies.contains(d)).or_else(|| self.lies.first().cloned());
        }
        self.cible_code.clone()
    }

    /// Section Code : le maki de cette tablette travaille (sans ordinateur lié, toujours).
    fn ici_code(&self) -> bool {
        self.code_ici || self.lies.is_empty()
    }

    /// Ce que fait la section Code, et sur quel appareil.
    fn aide_code(&self) -> String {
        if self.ici_code() {
            let acces = if crate::fichiers::acces() { String::new() } else { format!(" {}", t!("Android te demandera d'abord « l'accès à tous les fichiers » : le maki s'en sert seulement pour le dossier choisi.")) };
            return match self.fil.dossier.as_deref().filter(|d| crate::fichiers::est_local(d)) {
                Some(d) => t!("Section Code sur cette tablette, projet {} : le maki lit et modifie les fichiers de ce dossier, rien en dehors. Chaque changement te sera demandé ici.", fils::nom_projet(d)),
                None => format!("{}{acces}", t!("Section Code sur cette tablette : choisis le dossier du projet par /dossier (sans rien après) ou Réglages › Toi. Le maki n'y lira et n'y changera rien d'autre, et chaque changement te sera demandé.")),
            };
        }
        let cible = self.cible_code.clone().filter(|c| self.lies.contains(c)).or_else(|| self.distant.clone().filter(|d| self.lies.contains(d))).or_else(|| self.lies.first().cloned());
        match (cible, self.fil.dossier.clone()) {
            (None, _) => t!("La section Code fait travailler le maki d'un ordinateur lié sur ses fichiers. Lie d'abord un ordinateur : Réglages › Appareils.").into(),
            (Some(n), Some(d)) => t!("Section Code, projet {} sur « {} » : son maki manipule les fichiers de ce dossier, avec un plan puis un compte rendu. Chaque changement te sera demandé ici.", d, n),
            (Some(n), None) => t!("Section Code sur « {} » : son maki manipule ses fichiers, et chaque changement te sera demandé ici. Choisis un projet par le bouton Historique ou /dossier ~/chemin ; sans projet, il travaille depuis son dossier personnel.", n)
        }
    }

    /// Chemin d'un projet sur l'ordinateur (il n'existe pas ici : c'est lui qui le vérifie).
    fn chemin_projet(chemin: &str) -> Result<String, String> {
        if crate::fichiers::est_local(chemin.trim()) {
            return crate::fichiers::projet_valide(chemin);
        }
        let c = chemin.trim().trim_end_matches('/');
        let c = if c.is_empty() && chemin.trim().starts_with('/') { "/" } else { c };
        if !(c == "~" || c.starts_with("~/") || c.starts_with('/')) || c == "/" || c.chars().count() > 300 || c.split('/').any(|x| x == "..") {
            return Err(t!("Donne le chemin d'un dossier de l'ordinateur (ex. ~/GitHub/mon-projet).").into());
        }
        Ok(c.to_string())
    }

    /// Le côté Code n'existe pas sur Android : on le dit une fois.
    /// Ouvre la section « Notifications » : ce qui est arrivé des ordinateurs liés.
    pub fn ouvrir_avis(&mut self) {
        self.avis_ouverts = true;
        self.panneau = None;
        self.picker = None;
        self.histo = None;
        self.avis_relire();
        crate::avis::lues();
        self.scroll = 0;
        self.demander_etats();
    }

    /// Lignes de la section : l'état des ordinateurs d'abord, puis le journal.
    fn avis_relire(&mut self) {
        self.avis_tour = crate::avis::tour();
        self.avis_lignes = self.avis_etats.clone();
        self.avis_lignes.extend(crate::avis::entrees());
    }

    /// Interroge les ordinateurs liés en arrière-plan (rien si aucun n'est lié).
    fn demander_etats(&mut self) {
        self.etats_vus = Some(Instant::now());
        if self.etats_rx.is_some() || self.lies.is_empty() {
            return;
        }
        if self.avis_etats.is_empty() {
            self.avis_etats = vec![Entry::Info(t!("État de tes ordinateurs : je regarde…").into())];
            self.avis_relire();
        }
        let (tx, rx) = mpsc::channel();
        self.etats_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(crate::liaison::etats());
        });
    }

    /// « Tout effacer » : le journal est vidé (l'état des ordinateurs reste).
    pub fn effacer_avis(&mut self) {
        crate::avis::vider();
        self.avis_relire();
        self.scroll = 0;
    }

    pub fn avis_ouverts(&self) -> bool {
        self.avis_ouverts
    }

    /// Range dans la section « Notifications » (jamais dans la discussion).
    fn noter_avis(&mut self, ok: bool, m: &str) {
        crate::avis::deposer(ok, m);
    }

    pub fn basculer_cote(&mut self, cote: Cote) {
        self.avis_ouverts = false;
        self.scroll = 0;
        if cote == self.cote {
            return;
        }
        // Chaque section rouvre son dernier fil ; une réponse en cours continue dans le sien.
        self.histo = None;
        self.picker = None;
        if self.busy {
            self.detacher();
        }
        self.sauver();
        self.cote = cote;
        match fils::actif(cote).and_then(|id| fils::charger(&id)).filter(|f| f.cote == cote) {
            Some(f) => self.charger_fil(f),
            None => self.nouveau_fil_dans(None),
        }
        self.accueillir_si_vide();
    }

    fn accueillir_si_vide(&mut self) {
        if self.cote == Cote::Discussion {
            self.accueillir();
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
            // Section Code : les projets déjà ouverts, du plus récent au plus ancien.
            let mut projets: Vec<String> = vec![];
            if self.cote == Cote::Code {
                for d in fils::chercher(Cote::Code, "").into_iter().filter_map(|r| r.dossier) {
                    if !projets.contains(&d) {
                        projets.push(d);
                    }
                }
            }
            *c = Some((h.requete.clone(), fils::chercher(self.cote, &h.requete), projets));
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
            HistoAct::Nouveau => {
                self.nouveau_fil_dans(None);
                self.histo = None;
            }
            HistoAct::Projet(d) => {
                self.nouveau_fil_dans(Some(d));
                self.histo = None;
            }
            HistoAct::SaisirChemin => {
                if let Some(h) = &mut self.histo {
                    h.saisie = HistoSaisie::Chemin;
                    if h.chemin.is_empty() {
                        h.chemin = "~/".into();
                    }
                }
            }
            HistoAct::SaisirRecherche => {
                if let Some(h) = &mut self.histo {
                    h.saisie = HistoSaisie::Recherche;
                }
            }
            HistoAct::ValiderChemin => {
                let chemin = self.histo.as_ref().map(|h| h.chemin.clone()).unwrap_or_default();
                match Self::chemin_projet(&chemin) {
                    Ok(d) => {
                        self.nouveau_fil_dans(Some(d));
                        self.histo = None;
                    }
                    Err(e) => {
                        if let Some(h) = &mut self.histo {
                            h.message = Some((false, e));
                        }
                    }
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
                        self.fil = fils::nouveau(self.cote, None);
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

    /// Texte tapé : au champ des réglages qui a le focus, à la recherche de l'historique s'il
    /// est ouvert, sinon à la saisie.
    pub fn taper(&mut self, t: &str) {
        if let Some(v) = self.champ_actif() {
            if v.chars().count() < 200 {
                v.push_str(&t.replace(['\n', '\r'], ""));
            }
        } else if let Some(h) = &mut self.histo {
            if h.saisie == HistoSaisie::Chemin {
                h.chemin.push_str(&t.replace(['\n', '\r'], ""));
            } else {
                h.requete.push_str(t);
            }
            h.scroll = 0;
        } else {
            self.input.inserer(t);
        }
    }

    pub fn effacer(&mut self) {
        if let Some(v) = self.champ_actif() {
            v.pop();
        } else if let Some(h) = &mut self.histo {
            if h.saisie == HistoSaisie::Chemin {
                h.chemin.pop();
            } else {
                h.requete.pop();
            }
        } else {
            self.input.retour_arriere(false);
        }
    }

    /// Entrée : envoie la question (ou ouvre le premier fil trouvé dans l'historique).
    pub fn entree(&mut self) {
        if let Some(c) = self.panneau.as_ref().and_then(|p| p.focus.clone()) {
            self.reglage(Act::Enregistrer(c));
            return;
        }
        if self.histo.is_some() {
            if let Some(r) = self.histo_cache().into_iter().next() {
                self.histo_act(HistoAct::Ouvrir(r.id));
            }
            return;
        }
        self.submit();
    }

    /// Champ des réglages qui reçoit la saisie, s'il y en a un.
    fn champ_actif(&mut self) -> Option<&mut String> {
        let p = self.panneau.as_mut()?;
        let c = p.focus.clone()?;
        Some(p.champs.entry(c).or_default())
    }

    pub fn submit(&mut self) {
        // Une question part toujours de la discussion.
        self.avis_ouverts = false;
        let mut text = self.input.prendre().trim().to_string();
        self.scroll = 0;
        if text.is_empty() && !self.pieces.is_empty() && !self.busy {
            text = t!("Regarde ces fichiers et dis-moi ce qu'ils contiennent.").to_string();
        }
        if text.is_empty() {
            return;
        }
        if self.busy {
            if self.en_file.len() < 5 {
                self.en_file.push_back(text.clone());
                self.entries.push(Entry::User(text));
                self.bref(t!("Je m'en occupe juste après."));
            }
            return;
        }
        self.traiter(text);
    }

    fn traiter(&mut self, text: String) {
        let (cmd, rest) = text.split_once(' ').map(|(c, r)| (c, r.trim())).unwrap_or((text.as_str(), ""));
        match cmd {
            "/ici" | "/here" => {
                let e = self.parler_ici();
                self.info(e);
                return;
            }
            "/parler" | "/talk" if !rest.is_empty() => {
                let e = self.parler_a(rest);
                self.info(e);
                return;
            }
            "/nouveau" | "/new" => {
                self.nouveau_fil();
                return;
            }
            "/code" => {
                self.basculer_cote(Cote::Code);
                return;
            }
            "/discussion" | "/chat" => {
                self.basculer_cote(Cote::Discussion);
                return;
            }
            "/dossier" | "/projet" | "/folder" | "/project" if rest.is_empty() => {
                // Sans chemin : un dossier de cette tablette, par le sélecteur d'Android.
                self.choisir_dossier();
                return;
            }
            "/dossier" | "/projet" | "/folder" | "/project" => {
                match Self::chemin_projet(rest) {
                    Ok(d) => {
                        if self.cote != Cote::Code {
                            self.basculer_cote(Cote::Code);
                        }
                        self.code_ici = crate::fichiers::est_local(&d);
                        self.nouveau_fil_dans(Some(d));
                    }
                    Err(e) => self.bref(e),
                }
                return;
            }
            // Administration d'un ordinateur lié, en lecture seule (docs/ADMIN.md).
            "/etat" | "/status" | "/services" | "/journal" | "/logs" | "/processus" | "/processes" => {
                self.entries.push(Entry::User(text.clone()));
                let quoi = match cmd {
                    "/etat" | "/status" => "etat",
                    "/services" => "services",
                    "/journal" | "/logs" => "journal",
                    _ => "processus",
                };
                let e = self.voir(rest, quoi);
                self.info(e);
                self.scroll = 0;
                return;
            }
            "/terminal" => {
                self.entries.push(Entry::User(text.clone()));
                match self.ordinateur(rest) {
                    Ok(n) => self.terminal_de(&n, false),
                    Err(e) => self.bref(e),
                }
                self.scroll = 0;
                return;
            }
            "/appareils" | "/devices" => {
                self.entries.push(Entry::User(text.clone()));
                self.bref(t!("J'interroge les ordinateurs liés…"));
                let tx = self.fond_tx.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(Entry::Maki(crate::liaison::tableau()));
                });
                self.scroll = 0;
                return;
            }
            // Fichiers joints, sinon le texte donné, sinon le texte copié, vers un ordinateur lié.
            "/envoie" | "/envoyer" | "/send" => {
                self.entries.push(Entry::User(text.clone()));
                let (nom, texte) = rest.split_once(' ').map(|(n, t)| (n, t.trim())).unwrap_or((rest, ""));
                let e = self.envoie(nom, texte);
                self.info(e);
                self.scroll = 0;
                return;
            }
            "/aide" | "/help" => {
                self.entries.push(Entry::User(text.clone()));
                self.entries.push(Entry::Info(t!("Sur Android : /nouveau (nouveau fil), /code et /discussion (sections), /dossier ~/chemin (projet de l'ordinateur, section Code), /dossier seul (dossier de cette tablette), /cherche question (recherche approfondie), /parler ordinateur et /ici (qui répond), /envoie ordinateur (les fichiers joints, sinon le texte qui suit, sinon le texte copié), /appareils (tableau de bord), /etat /services /journal /processus /terminal [ordinateur]. Le reste arrive avec les prochaines versions.").into()));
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
        // Fichiers joints : leurs noms dans la bulle, leur début dans le message au modèle.
        let affiche = if self.pieces.is_empty() {
            text.clone()
        } else {
            let noms: Vec<String> = self.pieces.iter().map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).collect();
            format!("{text}\n📎 {}", noms.join(", "))
        };
        let message = pieces::message(&text, &std::mem::take(&mut self.pieces));
        self.entries.push(Entry::User(affiche));
        self.question_saisie = Some(text);
        self.envoyer(message, self.mode);
    }

    // --- fichiers joints ----------------------------------------------------------------

    /// Trombone : Java ouvre le sélecteur d'Android et rend les copies par `ajouter_pieces`.
    pub fn joindre(&mut self) {
        if !self.choix {
            self.choix = true;
            sorties::pousser(Sortie::Choisir(false));
        }
    }

    /// Fichiers copiés par Java (séparés par \u{1}) ; « !nom » : trop gros, pas copié.
    pub fn ajouter_pieces(&mut self, liste: &str) {
        self.choix = false;
        // Fichiers choisis pour un ordinateur lié : envoyés, pas joints.
        if let Some(vers) = self.envoi_vers.take() {
            let mut fichiers = vec![];
            for e in liste.split('\u{1}').filter(|e| !e.is_empty()) {
                match e.strip_prefix('!') {
                    Some(nom) => self.signaler(false, t!("{} est trop gros, ou la place manque ici pour le préparer (2 Go au plus) : pas envoyé.", nom)),
                    None => fichiers.push(PathBuf::from(e)),
                }
            }
            if !fichiers.is_empty() {
                self.envoyer_fichiers(&vers, fichiers);
            }
            return;
        }
        for e in liste.split('\u{1}').filter(|e| !e.is_empty()) {
            if let Some(nom) = e.strip_prefix('!') {
                self.bref(t!("📎 {} est trop gros (16 Mo au plus).", nom));
                continue;
            }
            let p = PathBuf::from(e);
            if self.pieces.len() >= pieces::MAX_PIECES {
                self.bref(t!("{} fichiers au plus par question.", pieces::MAX_PIECES));
                break;
            }
            if p.is_file() && !self.pieces.contains(&p) {
                self.pieces.push(p);
            }
        }
        self.scroll = 0;
    }

    pub fn retirer_piece(&mut self, i: usize) {
        if i < self.pieces.len() {
            self.pieces.remove(i);
        }
    }

    // --- administration d'un ordinateur lié ------------------------------------------------

    /// L'ordinateur visé : celui nommé, sinon celui à qui l'on parle, sinon le seul lié.
    fn ordinateur(&mut self, nom: &str) -> Result<String, String> {
        self.relire_lies();
        if !nom.is_empty() {
            return self.lies.iter().find(|n| n.eq_ignore_ascii_case(nom)).cloned().ok_or_else(|| t!("Aucun appareil lié ne s'appelle « {} ».", nom));
        }
        if let Some(d) = &self.distant {
            return Ok(d.clone());
        }
        match self.lies.as_slice() {
            [] => Err(t!("Aucun ordinateur lié : Réglages › Appareils pour en lier un.").into()),
            [seul] => Ok(seul.clone()),
            v => Err(t!("Lequel ? {}", v.join(", "))),
        }
    }

    /// État, services, journal ou processus d'un ordinateur lié, dans la discussion.
    fn voir(&mut self, nom: &str, quoi: &'static str) -> Entry {
        let nom = match self.ordinateur(nom) {
            Ok(n) => n,
            Err(e) => return Entry::Info(e),
        };
        let tx = self.fond_tx.clone();
        let n = nom.clone();
        std::thread::spawn(move || {
            let _ = tx.send(match crate::liaison::voir(&n, quoi) {
                Ok(t) => Entry::Maki(t),
                Err(e) => Entry::Error(e),
            });
        });
        Entry::Info(t!("Je demande à « {} »…", nom))
    }

    // --- terminal d'un ordinateur lié -------------------------------------------------------

    /// Affiche ici le terminal de la bulle de l'ordinateur lié `nom` (`attendre` : une commande
    /// va y être lancée, à notre demande).
    pub fn terminal_de(&mut self, nom: &str, attendre: bool) {
        if self.terminal.as_ref().is_some_and(|t| t.nom == nom && t.en_cours()) {
            return;
        }
        self.terminal = Some(crate::terminal::Distant::suivre(nom, attendre, self.term_taille.0, self.term_taille.1));
        self.bref(t!("Je cherche le terminal de « {} »…", nom));
        self.scroll = 0;
    }

    /// Un bouton de la carte du terminal.
    pub fn console_act(&mut self, a: lkatta_bulle::terminal::Act) {
        use lkatta_bulle::terminal::Act as T;
        let Some(c) = &mut self.terminal else { return };
        match a {
            T::Copier => {
                sorties::pousser(Sortie::Copier(c.texte()));
                self.bref(t!("Terminal copié dans le presse-papiers."));
            }
            T::Reduire => {
                c.reduite = true;
                c.focus = false;
            }
            T::Afficher => {
                c.reduite = false;
                c.focus = c.en_cours();
            }
            T::Fermer => self.terminal = None,
            T::Interrompre => c.envoyer(&[3]),
            T::Repondre(oui) => {
                if let Some(q) = Terminal::question(c) {
                    let r = format!("{}\r", if oui { q.oui } else { q.non });
                    c.envoyer(r.as_bytes());
                }
            }
            T::Focus => c.focus = c.en_cours(),
            T::Plus => lkatta_bulle::terminal::zoom(0.1),
            T::Moins => lkatta_bulle::terminal::zoom(-0.1),
        }
    }

    // --- envoi vers un ordinateur lié --------------------------------------------------------

    /// `/envoie <ordinateur> [texte]` : les fichiers joints, sinon le texte donné, sinon le
    /// texte copié (lu par Java à ce moment-là seulement).
    fn envoie(&mut self, nom: &str, texte: &str) -> Entry {
        self.relire_lies();
        if nom.is_empty() {
            return Entry::Info(if self.lies.is_empty() { t!("Aucun ordinateur lié : Réglages › Appareils pour en lier un.").into() } else { t!("/envoie <ordinateur> : les fichiers joints (trombone), sinon le texte qui suit, sinon le texte copié. Ordinateurs : {}.", self.lies.join(", ")) });
        }
        let Some(vrai) = self.lies.iter().find(|n| n.eq_ignore_ascii_case(nom)).cloned() else {
            return Entry::Info(t!("Aucun appareil lié ne s'appelle « {} ».", nom));
        };
        if !self.pieces.is_empty() {
            let p = std::mem::take(&mut self.pieces);
            let noms: Vec<String> = p.iter().map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).collect();
            self.envoyer_fichiers(&vrai, p);
            return Entry::Info(t!("J'envoie {} à « {} » : accepte là-bas (2 minutes par fichier)…", noms.join(", "), vrai));
        }
        if !texte.is_empty() {
            self.envoyer_texte(&vrai, texte.to_string());
            return Entry::Info(t!("J'envoie ce texte à « {} »…", vrai));
        }
        self.presse_vers = Some(vrai.clone());
        sorties::pousser(Sortie::LirePresse);
        Entry::Info(t!("J'envoie le texte copié à « {} »…", vrai))
    }

    fn envoyer_fichiers(&mut self, vers: &str, fichiers: Vec<PathBuf>) {
        let (tx, vers) = (self.envoi_tx.clone(), vers.to_string());
        std::thread::spawn(move || {
            // Un envoi n'appartient à aucune question au modèle : un « Arrêter » passé (ou celui
            // d'une réponse en cours) ne le coupe pas.
            lkatta_coeur::demandes::adopter(u64::MAX);
            for p in fichiers {
                let nom = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let _ = tx.send(match crate::liaison::envoyer_fichier(&vers, &p) {
                    Ok(m) => (true, m),
                    Err(e) => (false, t!("{} : pas envoyé. {}", nom, e)),
                });
            }
        });
    }

    fn envoyer_texte(&mut self, vers: &str, texte: String) {
        let (tx, vers) = (self.envoi_tx.clone(), vers.to_string());
        std::thread::spawn(move || {
            let texte = zeroize::Zeroizing::new(texte);
            let _ = tx.send(match crate::liaison::envoyer_texte(&vers, &texte) {
                Ok(m) => (true, m),
                Err(e) => (false, e),
            });
        });
    }

    /// Texte copié rendu par Java (vide : rien de copié, ou Android ne l'a pas permis).
    pub fn presse_lue(&mut self, texte: &str) {
        let Some(vers) = self.presse_vers.take() else { return };
        if texte.trim().is_empty() {
            self.signaler(false, t!("Rien à envoyer : le presse-papiers ne contient pas de texte.").into());
            return;
        }
        self.envoyer_texte(&vers, texte.to_string());
    }

    /// Code QR lu par l'appareil photo (`Scan.java`, déjà reconnu par `qr::lire`) : la tablette
    /// rejoint l'ordinateur ; la clé de l'ordinateur est vérifiée en plus des 6 chiffres.
    /// Ouvre le sélecteur de dossier d'Android (après l'accès aux fichiers, s'il manque).
    pub fn choisir_dossier(&mut self) {
        self.panneau = None;
        self.picker = None;
        self.histo = None;
        sorties::pousser(Sortie::Dossier);
    }

    /// Java rend le dossier choisi (`Dossier.java`) : un fil neuf de la section Code, sur ce
    /// dossier de la tablette. Vide : rien de choisi ; « ! » : pas d'accès aux fichiers.
    pub fn dossier_choisi(&mut self, chemin: &str) {
        match chemin {
            "" => self.bref(t!("Aucun dossier choisi.")),
            "!" => self.bref(t!("Sans « l'accès à tous les fichiers », le maki ne peut pas travailler sur les fichiers de cette tablette.")),
            "?" => self.bref(t!("Ce dossier n'est pas sur cette tablette : choisis un dossier de son stockage ou de sa carte SD.")),
            c => match crate::fichiers::projet_valide(c) {
                Ok(d) => {
                    if self.cote != Cote::Code {
                        self.basculer_cote(Cote::Code);
                    }
                    self.avis_ouverts = false;
                    self.code_ici = true;
                    self.nouveau_fil_dans(Some(d));
                }
                Err(e) => self.bref(e),
            },
        }
    }

    pub fn qr_lu(&mut self, texte: &str) {
        if lkatta_liaison::lire_qr(texte).is_none() {
            return;
        }
        if let Some(p) = &mut self.panneau {
            p.champs.insert(Champ::LierAdresse, String::new());
            p.champs.insert(Champ::LierCode, String::new());
            p.message = None;
        }
        if let Err(e) = crate::liaison::rejoindre(texte, "") {
            self.dire(false, e);
        }
    }

    // --- reçu d'un ordinateur lié -----------------------------------------------------------

    /// Ce qu'un ordinateur lié a envoyé ici (relevé par `Releve.java`) : proposé une chose à la
    /// fois, quand la bulle n'attend pas déjà une réponse. Un texte : le copier ? Un fichier :
    /// l'accepter ? Rien n'est copié ni reçu sans « Oui ».
    fn colis_arrives(&mut self) -> bool {
        let mut change = false;
        for (ok, m) in crate::liaison::ranges() {
            self.noter_avis(ok, &m);
            change = true;
        }
        // Le journal a changé (relevé, réception) : la section se relit ; ouverte, tout est lu.
        if let Some(Ok(v)) = self.etats_rx.as_ref().map(|rx| rx.try_recv()) {
            self.etats_rx = None;
            self.avis_etats = v.into_iter().map(|(ok, t)| if ok { Entry::Maki(t) } else { Entry::Error(t) }).collect();
            self.avis_relire();
            change = true;
        } else if self.etats_rx.as_ref().is_some_and(|rx| matches!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected))) {
            self.etats_rx = None;
        }
        // Section ouverte : l'état des ordinateurs est redemandé chaque minute.
        if self.avis_ouverts && self.etats_vus.is_none_or(|t| t.elapsed() > Duration::from_secs(60)) {
            self.demander_etats();
        }
        if crate::avis::tour() != self.avis_tour {
            self.avis_relire();
            if self.avis_ouverts {
                crate::avis::lues();
                self.scroll = 0;
            }
            change = true;
        }
        if let Some((rx, _)) = &self.colis {
            match rx.try_recv() {
                Ok(oui) => {
                    if let Some((_, a)) = self.colis.take() {
                        self.colis_decide(a, oui);
                    }
                    change = true;
                }
                // La question a été remplacée (une autre demande d'accord) : reposée plus tard.
                Err(mpsc::TryRecvError::Disconnected) => {
                    if let Some((_, a)) = self.colis.take() {
                        crate::liaison::remettre(a);
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.colis.is_none() && !self.busy && self.confirm.is_none() {
            // Le maki est déjà au bord : rien à proposer.
            let a = crate::liaison::arrivee().filter(|a| !(matches!(a, crate::liaison::Arrivee::Bord { .. }) && self.cfg.android.flottant));
            if let Some(a) = a {
                let (tx, rx) = mpsc::channel();
                self.confirm = Some(a.question());
                self.confirm_tx = Some(tx);
                self.colis = Some((rx, a));
                self.scroll = 0;
                change = true;
            }
        }
        change
    }

    fn colis_decide(&mut self, a: crate::liaison::Arrivee, oui: bool) {
        use crate::liaison::Arrivee;
        match a {
            Arrivee::Texte { texte, .. } if oui => {
                sorties::pousser(Sortie::Copier(texte));
                self.noter_avis(true, t!("Copié : tu peux le coller."));
            }
            Arrivee::Texte { .. } => {}
            Arrivee::Bord { .. } if oui => self.appliquer("android.flottant", "true"),
            Arrivee::Bord { .. } => self.noter_avis(true, t!("D'accord. Tu pourras le faire plus tard : Réglages › Apparence › Par-dessus les autres applis.")),
            Arrivee::Fichier { de, id, nom, .. } => {
                if oui {
                    self.noter_avis(true, &t!("Je reçois {} de « {} »…", nom, de));
                }
                std::thread::spawn(move || {
                    if !oui {
                        crate::liaison::laisser(&de, &id);
                        return;
                    }
                    // Une réception n'appartient à aucune question au modèle.
                    lkatta_coeur::demandes::adopter(u64::MAX);
                    match crate::liaison::prendre(&de, &id) {
                        Ok(m) => crate::avis::deposer(true, &m),
                        Err(e) => crate::avis::deposer(false, &t!("{} : pas reçu. {}", nom, e)),
                    }
                });
            }
        }
    }

    /// Un résultat d'envoi : dans le panneau s'il est ouvert, sinon dans la discussion.
    fn signaler(&mut self, ok: bool, m: String) {
        if self.panneau.is_some() {
            self.dire(ok, m);
        } else {
            self.info(if ok { Entry::Info(m) } else { Entry::Error(m) });
        }
    }

    // --- réglages -------------------------------------------------------------------------

    /// Android vient de dire si la superposition est permise ; une fois accordée, la consigne
    /// « Autorise… » n'a plus lieu d'être.
    pub fn regler_superposition(&mut self, oui: bool) {
        if oui && !self.superposition {
            if let Some(p) = &mut self.panneau {
                p.message = None;
            }
        }
        self.superposition = oui;
    }

    fn relire_lies(&mut self) {
        self.lies = crate::liaison::appareils().into_iter().map(|a| a.nom).collect();
    }

    /// Les questions iront au maki de l'ordinateur lié `nom`.
    pub fn parler_a(&mut self, nom: &str) -> Entry {
        self.relire_lies();
        let Some(n) = self.lies.iter().find(|n| n.eq_ignore_ascii_case(nom)).cloned() else {
            return Entry::Info(t!("Aucun appareil lié ne s'appelle « {} ».", nom));
        };
        self.distant = Some(n.clone());
        self.scroll = 0;
        Entry::Info(t!("Tes questions vont maintenant au maki de « {} » : il répond avec ses modèles et ses fichiers. Chaque action qu'il veut faire là-bas te sera demandée ici. /ici (ou la pastille en haut) pour revenir.", n))
    }

    pub fn parler_ici(&mut self) -> Entry {
        self.scroll = 0;
        match self.distant.take() {
            Some(n) => Entry::Info(t!("Retour au maki d'ici (plus de questions à « {} »).", n)),
            None => Entry::Info(t!("C'est déjà le maki d'ici qui répond.").into()),
        }
    }

    /// Pastille « sur : … » : ordinateur lié suivant, puis retour ici.
    pub fn appareil_suivant(&mut self) {
        self.relire_lies();
        if self.cote == Cote::Code {
            // Section Code : les ordinateurs liés l'un après l'autre, puis cette tablette.
            if self.ici_code() {
                self.code_ici = false;
                self.cible_code = self.lies.first().cloned();
            } else {
                let i = self.cible_code.as_ref().and_then(|c| self.lies.iter().position(|n| n == c)).map_or(0, |i| i + 1);
                match self.lies.get(i) {
                    Some(n) => self.cible_code = Some(n.clone()),
                    None => self.code_ici = true,
                }
            }
            // Un projet de l'autre appareil ne suit pas : fil neuf, sans projet.
            let local = self.fil.dossier.as_deref().map(crate::fichiers::est_local);
            let ici = self.ici_code();
            if local.is_some_and(|l| l != ici) {
                let mut f = fils::nouveau(Cote::Code, None);
                if f.dossier.as_deref().map(crate::fichiers::est_local).is_some_and(|l| l != ici) {
                    f.dossier = None;
                }
                self.charger_fil(f);
            }
            let a = self.aide_code();
            self.bref(a);
            return;
        }
        let suivant = match &self.distant {
            None => self.lies.first().cloned(),
            Some(d) => self.lies.iter().position(|n| n == d).and_then(|i| self.lies.get(i + 1)).cloned(),
        };
        let e = match suivant {
            Some(n) => self.parler_a(&n),
            None => self.parler_ici(),
        };
        self.info(e);
    }

    /// Un appairage attend le réseau ou l'autre appareil : la bulle se redessine plus souvent.
    pub fn attend_liaison(&self) -> bool {
        matches!(crate::liaison::etat(), Etat::Connexion | Etat::AttenteAutre { .. } | Etat::Verifier { .. })
    }

    pub fn ouvrir_reglages(&mut self) {
        self.picker = None;
        self.histo = None;
        let mut champs = std::collections::HashMap::new();
        champs.insert(Champ::Prenom, self.cfg.prenom.clone());
        champs.insert(Champ::LierAdresse, String::new());
        champs.insert(Champ::LierCode, String::new());
        self.panneau = Some(Panneau { onglet: 0, scroll: 0.0, champs, focus: None, message: None, rx: None, contenu: std::cell::Cell::new(0.0), accueil: None });
    }

    fn dire(&mut self, ok: bool, t: impl Into<String>) {
        if let Some(p) = &mut self.panneau {
            p.message = Some((ok, t.into()));
        }
    }

    /// Enregistre un réglage et dit ce qu'il en est (comme le bureau).
    fn appliquer(&mut self, path: &str, value: &str) {
        let mut cfg = Config::load();
        match cfg.set_path(path, value) {
            Ok(_) => {
                let langue = lkatta_coeur::lang::code();
                crate::regler_langue(&cfg.langue);
                if lkatta_coeur::lang::code() != langue {
                    sorties::pousser(Sortie::Langue(lkatta_coeur::lang::code().to_string()));
                }
                let avant = self.cfg.android.flottant;
                self.cfg = cfg;
                if path == "android.flottant" && self.cfg.android.flottant != avant {
                    sorties::pousser(Sortie::Flottant(self.cfg.android.flottant));
                }
                let msg = if path == "android.flottant" && self.cfg.android.flottant && !self.superposition {
                    t!("Autorise « Afficher par-dessus les autres applis » pour L Katta dans la page qui s'ouvre, puis reviens.").to_string()
                } else {
                    t!("Enregistré.").to_string()
                };
                self.dire(true, msg);
            }
            Err(e) => self.dire(false, e),
        }
    }

    /// Un appui dans les réglages.
    pub fn reglage(&mut self, act: Act) {
        match act {
            Act::Onglet(i) => {
                if let Some(p) = &mut self.panneau {
                    reglages::onglet(p, i, ONGLETS.len());
                }
            }
            Act::Fermer => self.panneau = None,
            Act::Focus(c) => {
                if let Some(p) = &mut self.panneau {
                    p.focus = Some(c);
                }
            }
            Act::Bascule(path) => self.appliquer(path, reglages::bascule(&self.cfg, path)),
            Act::Pas(path, step, min, max) => {
                let v = reglages::pas(&self.cfg, path, step, min, max);
                self.appliquer(path, &v);
            }
            Act::Choix(path, v) => self.appliquer(path, &v),
            Act::Enregistrer(Champ::Prenom) => {
                let v = self.panneau.as_ref().and_then(|p| p.champs.get(&Champ::Prenom).cloned()).unwrap_or_default();
                if let Some(p) = &mut self.panneau {
                    p.focus = None;
                }
                sorties::pousser(Sortie::Clavier(false));
                self.appliquer("prenom", v.trim());
            }
            Act::ChoisirModele => {
                self.panneau = None;
                self.pick(Pick::Open);
            }
            Act::RafraichirCatalogue => {
                let (tx, rx) = mpsc::channel();
                self.catalogue_rx = Some(rx);
                self.dire(true, t!("Je rafraîchis la liste des modèles gratuits…"));
                std::thread::spawn(move || {
                    let r = lkatta_coeur::moteur::refresh();
                    let _ = tx.send(match r {
                        Ok(_) => (true, t!("Liste des modèles à jour.").to_string()),
                        Err(e) => (false, e.to_string()),
                    });
                });
            }
            Act::Enregistrer(Champ::LierAdresse | Champ::LierCode) => {
                let champ = |c: &Champ| self.panneau.as_ref().and_then(|p| p.champs.get(c).cloned()).unwrap_or_default();
                let (adr, code) = (champ(&Champ::LierAdresse), champ(&Champ::LierCode));
                if adr.trim().is_empty() || (code.trim().is_empty() && lkatta_liaison::lire_qr(&adr).is_none()) {
                    self.dire(false, t!("Il faut l'adresse de l'autre appareil et le code qu'il affiche."));
                    return;
                }
                if let Some(p) = &mut self.panneau {
                    p.focus = None;
                    p.message = None;
                }
                sorties::pousser(Sortie::Clavier(false));
                if let Err(e) = crate::liaison::rejoindre(&adr, &code) {
                    self.dire(false, e);
                }
            }
            Act::VerifierMaj => crate::maj::verifier(),
            Act::InstallerMaj => crate::maj::installer(),
            Act::LireQr => {
                if let Some(p) = &mut self.panneau {
                    p.focus = None;
                    p.message = None;
                }
                sorties::pousser(Sortie::Clavier(false));
                sorties::pousser(Sortie::Scanner);
            }
            Act::LierAdresse(ip) => {
                if let Some(p) = &mut self.panneau {
                    p.champs.insert(Champ::LierAdresse, ip);
                    p.focus = Some(Champ::LierCode);
                }
            }
            Act::LierDecider(oui) => {
                if let Some(l) = crate::liaison::deja() {
                    l.decider(oui);
                }
            }
            Act::LierAnnuler => {
                if let Some(l) = crate::liaison::deja() {
                    l.annuler();
                }
            }
            Act::ParlerA(nom) => {
                self.panneau = None;
                let e = self.parler_a(&nom);
                self.entries.push(e);
            }
            Act::TesterAppareil(nom) => {
                let (tx, rx) = mpsc::channel();
                self.test_rx = Some(rx);
                self.dire(true, t!("Je teste « {} »…", nom));
                std::thread::spawn(move || {
                    let _ = tx.send(match crate::liaison::tester(&nom) {
                        Ok(m) => (true, m),
                        Err(e) => (false, e),
                    });
                });
            }
            Act::TerminalDe(nom) => {
                self.panneau = None;
                self.terminal_de(&nom, false);
            }
            Act::EtatDe(nom) => {
                self.panneau = None;
                let e = self.voir(&nom, "etat");
                self.entries.push(e);
                self.scroll = 0;
            }
            Act::EnvoyerFichiers(nom) => {
                self.envoi_vers = Some(nom.clone());
                self.dire(true, t!("Choisis les fichiers à envoyer à « {} » (2 Go au plus chacun) ; il faudra accepter là-bas.", nom));
                self.choix = true;
                sorties::pousser(Sortie::Choisir(true));
            }
            Act::EnvoyerPresse(nom) => {
                self.presse_vers = Some(nom.clone());
                self.dire(true, t!("J'envoie le texte copié à « {} »…", nom));
                sorties::pousser(Sortie::LirePresse);
            }
            Act::RetirerAppareil(nom) => {
                match crate::liaison::retirer(&nom) {
                    Ok(()) => self.dire(true, t!("« {} » est retiré : il ne peut plus se connecter.", nom)),
                    Err(e) => self.dire(false, e),
                }
                if self.distant.as_deref() == Some(nom.as_str()) {
                    self.distant = None;
                }
                self.relire_lies();
            }
            Act::Ouvrir(PAGE_SUPERPOSITION) => sorties::pousser(Sortie::Superposition),
            Act::Ouvrir(PAGE_NOTIFS) => sorties::pousser(Sortie::PageNotifs),
            Act::Ouvrir(PAGE_DOSSIER) => self.choisir_dossier(),
            Act::Ouvrir(u) | Act::OuvrirLien(u) => sorties::pousser(Sortie::Ouvrir(u.to_string())),
            _ => {}
        }
    }

    /// Puce « Recherche » : recherche approfondie oui / non.
    pub fn mode_suivant(&mut self) {
        self.mode = if self.mode == Mode::Recherche { Mode::Discussion } else { Mode::Recherche };
        let aide = if self.mode == Mode::Recherche {
            t!("Mode recherche approfondie : je cherche sur plusieurs sources, je les lis et je réponds en les citant. (Encore /cherche pour revenir à la discussion.)")
        } else {
            t!("Mode discussion : je réponds simplement, avec un outil au besoin.")
        };
        self.bref(aide);
    }

    fn envoyer(&mut self, text: String, mode: Mode) {
        let n = demandes::nouvelle_demande();
        self.demande_n = n;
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
        if self.cote == Cote::Code {
            self.relire_lies();
        }
        if self.cote == Cote::Code && self.ici_code() {
            // Section Code sur cette tablette : ses fichiers, dans le dossier du projet seulement.
            let projet = self.fil.dossier.clone().filter(|d| crate::fichiers::est_local(d));
            let erreur = match &projet {
                None => Some(t!("Choisis d'abord le dossier du projet sur cette tablette : /dossier (sans rien après) ouvre le sélecteur.").to_string()),
                Some(_) if !crate::fichiers::acces() => Some(t!("Android refuse l'accès aux fichiers : accorde « l'accès à tous les fichiers » à L Katta (Réglages › Toi).").to_string()),
                Some(d) if !std::path::Path::new(d).is_dir() => Some(t!("Le dossier {} n'est plus là.", d)),
                Some(_) => None,
            };
            if let Some(e) = erreur {
                let _ = tx.send(Work::Done(Err(e), hist));
                return;
            }
            std::thread::spawn(move || {
                demandes::adopter(n);
                let mut host = WorkHost(tx.clone());
                let r = Brain::new(cfg).with_mode(mode).with_cote(Cote::Code, projet).reply(&mut hist, &mut host);
                let _ = tx.send(Work::Done(r, hist));
            });
            return;
        }
        let cible = if self.cote == Cote::Code { self.ordinateur_code() } else { self.distant.clone() };
        if let Some(nom) = cible {
            // Le maki d'un ordinateur lié répond : ses étapes et ses demandes d'accord arrivent ici.
            let mut q = lkatta_coeur::distant::demande(&hist, self.cote, mode);
            if let (Cote::Code, Some(d)) = (self.cote, &self.fil.dossier) {
                q["dossier"] = json!(d);
            }
            std::thread::spawn(move || {
                demandes::adopter(n);
                let mut host = WorkHost(tx.clone());
                let r = crate::liaison::demander(&nom, &q, &mut host);
                if let Ok(t) = &r {
                    hist.push(json!({"role": "assistant", "content": t}));
                }
                let _ = tx.send(Work::Done(r, hist));
            });
            return;
        }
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
            let ligne = format!("{} : {}", if yes { t!("Accepté") } else { t!("Refusé") }, q.lines().next().unwrap_or(""));
            // Réponse à ce qu'un ordinateur lié envoie : dans les notifications, pas la discussion.
            if self.colis.is_some() {
                self.noter_avis(true, &ligne);
            } else {
                self.bref(ligne);
            }
        }
    }

    /// Bouton « Arrêter » : la question revient dans la saisie, ce qui était écrit reste.
    pub fn arreter(&mut self) {
        // Seulement la demande de ce fil : celles des autres fils continuent.
        if self.demande_n > 0 {
            demandes::arreter_numero(self.demande_n);
        }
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
        self.bref(msg);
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
                        self.bref(t!("C'est noté : {}.", what));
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
        if let Some(rx) = &self.catalogue_rx {
            if let Ok((ok, m)) = rx.try_recv() {
                self.catalogue_rx = None;
                self.dire(ok, m);
                change = true;
            }
        }
        if let Some(rx) = &self.test_rx {
            if let Ok((ok, m)) = rx.try_recv() {
                self.test_rx = None;
                self.dire(ok, m);
                change = true;
            }
        }
        let tour = crate::maj::tour();
        if tour != self.maj_tour {
            self.maj_tour = tour;
            change = true;
        }
        // Le maki d'un ordinateur lié vient d'ouvrir une commande dans son terminal.
        if let Some(n) = crate::liaison::terminal_annonce() {
            self.terminal_de(&n, true);
            change = true;
        }
        if let Some(t) = &mut self.terminal {
            t.redimensionner(self.term_taille.0, self.term_taille.1);
            match t.lire() {
                Ok(c) => change |= c,
                Err(e) => {
                    self.terminal = None;
                    self.entries.push(Entry::Error(e));
                    self.scroll = 0;
                    change = true;
                }
            }
        }
        while let Ok(e) = self.fond_rx.try_recv() {
            self.entries.push(e);
            self.scroll = 0;
            change = true;
        }
        while let Ok((ok, m)) = self.envoi_rx.try_recv() {
            self.signaler(ok, m);
            change = true;
        }
        change |= self.colis_arrives();
        change |= self.suivre_fond();
        if self.statut.as_ref().is_some_and(|(_, t)| t.elapsed() > STATUT_DUREE) {
            self.statut = None;
            change = true;
        }
        let etat = format!("{:?}", crate::liaison::etat());
        if etat != self.etat_vu {
            if etat.starts_with("Lie") {
                self.relire_lies();
                if let Some(p) = &mut self.panneau {
                    p.champs.insert(Champ::LierAdresse, String::new());
                    p.champs.insert(Champ::LierCode, String::new());
                }
            }
            self.etat_vu = etat;
            change = true;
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
            self.fini = true;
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

impl Discussion {
    /// Onglet « Appareils » : rejoindre un ordinateur qui montre un code, puis les ordinateurs liés.
    fn onglet_appareils(&self, ui: &mut Ui) {
        ui.section(t!("Lier un ordinateur"));
        match crate::liaison::etat() {
            Etat::Connexion => ui.note(t!("Connexion chiffrée en cours…")),
            Etat::Verifier { nom, code } => {
                ui.note(&t!("Compare avec « {} » : le même code doit s'afficher sur les deux appareils.", nom));
                ui.grand(&code);
                ui.buttons(&[(t!("Identique : lier"), Act::LierDecider(true), true), (t!("Différent : annuler"), Act::LierDecider(false), false)]);
            }
            Etat::AttenteAutre { nom } => ui.note(&t!("Confirme aussi sur « {} »…", nom)),
            e => {
                match e {
                    Etat::Lie { nom } => ui.note(&t!("« {} » est lié.", nom)),
                    Etat::Echec(m) => ui.note(&t!("Pas lié : {}", m)),
                    _ => {}
                }
                ui.note(t!("Sur l'ordinateur : bulle du maki › Réglages › Appareils › « Montrer un code ici ». Puis lis son code QR avec l'appareil photo, ou tape ici son adresse et le code. Tout passe chiffré de bout en bout, par Tailscale s'il est là, sinon par ton réseau local ; jamais par un serveur."));
                ui.buttons(&[(t!("Lire le code QR"), Act::LireQr, true)]);
                ui.field(self, Champ::LierAdresse, t!("Adresse de l'autre appareil (ex. 100.64.0.11)"), None);
                ui.field(self, Champ::LierCode, t!("Code affiché sur l'autre appareil (ex. K7QM-2XRA)"), Some(t!("Rejoindre")));
            }
        }
        ui.section(t!("Ordinateurs liés"));
        let appareils = crate::liaison::appareils();
        if appareils.is_empty() {
            ui.note(t!("Aucun pour l'instant."));
        }
        for a in &appareils {
            let vu = lkatta_coeur::distant::vu_le(&a.vu);
            match vu {
                Some(vu) => ui.note(&t!("{} · vu le {} · {}", a.nom, vu, a.adresse)),
                None => ui.note(&t!("{} · pas encore joint · {}", a.nom, a.adresse)),
            }
            if a.a_relier() {
                ui.note(t!("À relier : lié avec une version plus ancienne. Retire-le puis relie-le, sur les deux appareils."));
            }
            ui.buttons(&[(t!("Lui parler"), Act::ParlerA(a.nom.clone()), true), (t!("Tester"), Act::TesterAppareil(a.nom.clone()), false), (t!("Retirer"), Act::RetirerAppareil(a.nom.clone()), false)]);
            ui.buttons(&[(t!("Son état"), Act::EtatDe(a.nom.clone()), false), (t!("Son terminal"), Act::TerminalDe(a.nom.clone()), false), (t!("Envoyer des fichiers"), Act::EnvoyerFichiers(a.nom.clone()), false), (t!("Envoyer le texte copié"), Act::EnvoyerPresse(a.nom.clone()), false)]);
        }
        ui.note(t!("La tablette ne reçoit jamais de clé ni de mot de passe : le maki de l'ordinateur garde les siens. Chaque action qu'il veut faire là-bas te sera demandée ici."));
    }
}

impl Vue for Discussion {
    fn cfg(&self) -> &Config {
        &self.cfg
    }
    fn entries(&self) -> &[Entry] {
        if self.avis_ouverts { &self.avis_lignes } else { &self.entries }
    }
    fn avis(&self) -> Option<(bool, usize)> {
        Some((self.avis_ouverts, if self.avis_ouverts { 0 } else { crate::avis::non_lues() }))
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
        &self.pieces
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
        self.panneau.as_ref()
    }
    fn flux(&self) -> &str {
        &self.flux
    }
    fn mode(&self) -> Mode {
        self.mode
    }
    fn cote(&self) -> Cote {
        self.cote
    }
    fn distant(&self) -> Option<&str> {
        if self.cote == Cote::Code {
            if self.ici_code() {
                return None;
            }
            // L'ordinateur choisi, sinon celui qui travaillera (le premier lié).
            return self.cible_code.as_deref().filter(|c| self.lies.iter().any(|n| n == c)).or(self.lies.first().map(String::as_str));
        }
        self.distant.as_deref()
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
        self.terminal.as_ref().map(|t| t as &dyn Terminal)
    }
    fn choix_en_cours(&self) -> bool {
        self.choix
    }
    fn presse_propose(&self) -> Option<String> {
        None
    }
    fn histo_fils(&self) -> Vec<Resume> {
        self.histo_cache()
    }
    fn projets(&self) -> Vec<String> {
        let _ = self.histo_cache();
        self.histo.as_ref().and_then(|h| h.cache.borrow().as_ref().map(|(_, _, p)| p.clone())).unwrap_or_default()
    }
    fn appareils_lies(&self) -> bool {
        !self.lies.is_empty()
    }
    fn onglets(&self) -> &'static [&'static str] {
        &ONGLETS
    }
    fn tactile(&self) -> bool {
        true
    }
    fn colonne_fils(&self) -> bool {
        true
    }
    fn fils_colonne(&self) -> Vec<Resume> {
        let mut c = self.colonne.borrow_mut();
        if c.as_ref().is_none_or(|(cote, _)| *cote != self.cote) {
            *c = Some((self.cote, fils::liste(self.cote)));
        }
        c.as_ref().map(|(_, v)| v.clone()).unwrap_or_default()
    }
    fn marque_fil(&self, id: &str) -> Option<lkatta_bulle::etat::Marque> {
        use lkatta_bulle::etat::Marque;
        match self.en_fond.iter().find(|t| t.fil == id) {
            Some(t) if t.confirm.is_some() => Some(Marque::Accord),
            Some(_) => Some(Marque::EnCours),
            None if self.non_lus.contains_key(id) => Some(Marque::NonLu),
            None => None,
        }
    }
    fn non_lus(&self, cote: Cote) -> usize {
        let attente = self.en_fond.iter().filter(|t| t.cote == cote && t.confirm.is_some() && !self.non_lus.contains_key(&t.fil)).count();
        self.non_lus.values().filter(|c| **c == cote).count() + attente
    }
    fn statut(&self) -> Option<String> {
        if let Some((t, _)) = self.statut.as_ref().filter(|(_, t)| t.elapsed() <= STATUT_DUREE) {
            return Some(t.clone());
        }
        // Section Code, fil sans question : ce qu'elle fait et sur quel ordinateur.
        if self.cote == Cote::Code && !self.avis_ouverts && !self.entries.iter().any(|e| matches!(e, Entry::User(_))) {
            return Some(self.aide_code());
        }
        None
    }
    fn onglet(&self, ui: &mut Ui, n: usize) {
        let cfg = &self.cfg;
        match n {
            0 => {
                reglages::toi(ui, self);
                reglages::cerveau(ui, self, Some(t!("Des modèles d'IA gratuits, sans compte ni clé. Les clés d'API et les modèles de tes ordinateurs viendront avec la liaison.")));
                ui.section(t!("Notifications de cet appareil"));
                if crate::ecoute::acces() {
                    ui.note(&t!("Je lis tes notifications et je les trie : l'urgent (rendez-vous, mail, appel, alarme, panne) arrive tout de suite dans la section Notifications, le reste en un résumé toutes les {} minutes. Elles restent sur cet appareil : aucun modèle d'IA ni aucun ordinateur ne les lit, et les codes de connexion sont masqués.", cfg.notifs.minutes));
                    ui.buttons(&[(t!("Arrêter…"), Act::Ouvrir(PAGE_NOTIFS), false)]);
                } else {
                    ui.note(t!("Je peux lire tes notifications et les trier : l'urgent tout de suite dans la section Notifications, le reste en un résumé régulier. Elles resteraient sur cet appareil : aucun modèle d'IA ni aucun ordinateur ne les lirait. Android doit d'abord me donner « l'accès aux notifications »."));
                    ui.buttons(&[(t!("Autoriser…"), Act::Ouvrir(PAGE_NOTIFS), true)]);
                }
                ui.section(t!("Fichiers de cette tablette"));
                ui.note(t!("Dans la section Code, le maki peut travailler sur un dossier de cette tablette : lire, chercher, créer et modifier des fichiers, avec ton accord à chaque changement. Il ne touche à rien hors du dossier choisi."));
                if !crate::fichiers::acces() {
                    ui.note(t!("Android doit d'abord lui donner « l'accès à tous les fichiers » ; il s'en sert seulement pour le dossier choisi."));
                }
                ui.buttons(&[(t!("Choisir un dossier…"), Act::Ouvrir(PAGE_DOSSIER), true)]);
            }
            1 => {
                reglages::allure(ui, cfg, t!("Comme Android"));
                ui.section(t!("Au bord de l'écran"));
                ui.toggle(t!("Par-dessus les autres applis"), cfg.android.flottant, Act::Bascule("android.flottant"));
                ui.note(t!("Le maki reste assis au bord de l'écran ; touche-le pour ouvrir la bulle, touche ailleurs pour la fermer. Fais-le glisser pour le changer de place."));
                if cfg.android.flottant && !self.superposition {
                    ui.note(t!("Android doit d'abord l'autoriser : « Afficher par-dessus les autres applis »."));
                    ui.buttons(&[(t!("Autoriser…"), Act::Ouvrir(PAGE_SUPERPOSITION), true)]);
                }
            }
            2 => self.onglet_appareils(ui),
            _ => {
                use crate::maj::Etat as M;
                ui.section(t!("Mises à jour"));
                let verifier = (t!("Vérifier maintenant"), Act::VerifierMaj, false);
                match crate::maj::etat() {
                    M::Rien => ui.buttons(&[verifier]),
                    M::Recherche => ui.note(t!("Je regarde sur GitHub…")),
                    M::AJour => {
                        ui.note(&t!("Tu as la dernière version ({}).", crate::maj::version()));
                        ui.buttons(&[verifier]);
                    }
                    M::Disponible(p) => {
                        ui.note(&t!("Version {} disponible.", p.version));
                        ui.note(t!("Je la télécharge, je vérifie sa signature, puis Android te demande de l'installer. L'app se ferme pendant l'installation : rouvre-la ensuite."));
                        ui.buttons(&[(&t!("Installer la {}", p.version), Act::InstallerMaj, true), verifier]);
                    }
                    M::Telechargement(v) => ui.note(&t!("Je télécharge la version {}…", v)),
                    M::Remise(v) => ui.note(&t!("Version {} téléchargée et vérifiée : Android te demande de l'installer.", v)),
                    M::Echec(m) => {
                        ui.note(&t!("Mise à jour impossible : {}", m));
                        ui.buttons(&[verifier]);
                    }
                }
                reglages::apropos(ui, &t!("Version {} pour Android · licence Apache-2.0. Le petit lémurien assistant, dans ta poche.", env!("CARGO_PKG_VERSION")));
            }
        }
    }
    fn etape_accueil(&self, _ui: &mut Ui, _e: usize) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Changer de fil pendant une réponse : elle continue et arrive dans son fil, marqué non lu
    /// (dans la colonne et sur la section) ; le rouvrir le marque lu. « Arrêter » ailleurs ne
    /// l'arrête pas.
    #[test]
    fn reponse_en_arriere_plan() {
        // Les fils et leur index sont communs au processus d'essai.
        let _g = crate::essai::seul();
        use lkatta_bulle::etat::Marque;
        crate::essai::hote();
        let mut d = Discussion::new(Config::default());
        // Une question en cours dans un premier fil.
        let (tx, rx) = mpsc::channel();
        d.entries.push(Entry::User("première question".into()));
        d.history.push(json!({"role": "user", "content": "première question"}));
        d.rx = Some(rx);
        d.busy = true;
        d.demande_n = demandes::nouvelle_demande();
        let premier = d.fil.id.clone();
        d.nouveau_fil();
        assert!(!d.busy && d.fil.id != premier);
        assert_eq!(Vue::marque_fil(&d, &premier), Some(Marque::EnCours));
        // « Arrêter » dans le nouveau fil n'arrête pas la demande du premier.
        let n = d.en_fond[0].n;
        d.arreter();
        demandes::adopter(n);
        assert!(!demandes::arrete(), "la demande de l'autre fil continue");
        demandes::adopter(0);
        // Une étape, puis la réponse.
        tx.send(Work::Ev(Event::Tool("lire".into(), "je lis".into()))).unwrap();
        tx.send(Work::Done(Ok("la réponse".into()), vec![json!({"role": "user", "content": "première question"}), json!({"role": "assistant", "content": "la réponse"})])).unwrap();
        assert!(d.poll());
        assert!(d.en_fond.is_empty());
        assert_eq!(Vue::marque_fil(&d, &premier), Some(Marque::NonLu));
        assert_eq!(Vue::non_lus(&d, Cote::Discussion), 1);
        assert!(Vue::fils_colonne(&d).iter().any(|r| r.id == premier));
        let f = fils::charger(&premier).expect("fil enregistré");
        assert!(matches!(f.entries.last(), Some(Entry::Maki(t)) if t == "la réponse"));
        assert!(f.entries.iter().any(|e| matches!(e, Entry::Info(t) if t.contains("je lis"))));
        // Le rouvrir : lu.
        d.histo_act(HistoAct::Ouvrir(premier.clone()));
        assert_eq!(d.fil.id, premier);
        assert_eq!(Vue::non_lus(&d, Cote::Discussion), 0);
        assert!(matches!(d.entries.last(), Some(Entry::Maki(t)) if t == "la réponse"));
    }

    /// Un accord demandé pendant qu'on est ailleurs attend dans son fil et revient en le
    /// rouvrant.
    #[test]
    fn accord_attend_dans_son_fil() {
        // Les fils et leur index sont communs au processus d'essai.
        let _g = crate::essai::seul();
        use lkatta_bulle::etat::Marque;
        crate::essai::hote();
        let mut d = Discussion::new(Config::default());
        let (tx, rx) = mpsc::channel();
        d.entries.push(Entry::User("écris un fichier".into()));
        d.rx = Some(rx);
        d.busy = true;
        let premier = d.fil.id.clone();
        d.nouveau_fil();
        let (rtx, rrx) = mpsc::channel();
        tx.send(Work::Confirm("Créer notes.md ?".into(), rtx)).unwrap();
        d.poll();
        assert_eq!(Vue::marque_fil(&d, &premier), Some(Marque::Accord));
        assert_eq!(Vue::non_lus(&d, Cote::Discussion), 1);
        d.histo_act(HistoAct::Ouvrir(premier.clone()));
        assert!(d.busy && d.confirm.as_deref() == Some("Créer notes.md ?"));
        d.answer(true);
        assert_eq!(rrx.recv().ok(), Some(true));
        // L'accord donné va dans la ligne d'état, pas dans le fil.
        assert!(!d.entries.iter().any(|e| matches!(e, Entry::Info(t) if t.contains("Accepté"))));
        assert!(Vue::statut(&d).is_some_and(|t| t.contains("Accepté")));
    }

    /// Section Code sans ordinateur lié : elle travaille sur cette tablette. Sans dossier, elle
    /// le demande ; /dossier seul ouvre le sélecteur ; le dossier choisi ouvre un fil sur lui ;
    /// un chemin de l'ordinateur ne passe pas pour un dossier d'ici.
    #[test]
    fn code_sur_la_tablette() {
        let _g = crate::essai::seul();
        crate::essai::hote();
        let mut d = Discussion::new(Config::default());
        d.basculer_cote(Cote::Code);
        d.fil.dossier = None;
        assert!(d.ici_code() && Vue::distant(&d).is_none());
        assert!(d.aide_code().contains("cette tablette"), "{}", d.aide_code());
        d.taper("range mes notes");
        d.entree();
        for _ in 0..50 {
            d.poll();
            if !d.busy {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(d.entries.iter().any(|e| matches!(e, Entry::Error(t) if t.contains("/dossier"))), "{:?}", d.entries);
        let _ = sorties::prendre();
        d.taper("/dossier");
        d.entree();
        assert!(sorties::prendre().contains(&Sortie::Dossier));
        d.dossier_choisi("/storage/emulated/0/Documents/cours");
        assert_eq!(d.fil.dossier.as_deref(), Some("/storage/emulated/0/Documents/cours"));
        assert!(d.aide_code().contains("cours"), "{}", d.aide_code());
        d.dossier_choisi("/storage/emulated/0");
        assert_eq!(d.fil.dossier.as_deref(), Some("/storage/emulated/0/Documents/cours"));
        d.dossier_choisi("");
        assert!(Vue::statut(&d).is_some_and(|t| t.contains("Aucun dossier")));
        // Un projet de l'ordinateur, puis retour : l'appareil suit le dossier du fil.
        d.lies = vec!["pc".into()];
        d.taper("/dossier ~/GitHub/essai");
        d.entree();
        assert!(!d.ici_code() && Vue::distant(&d) == Some("pc"));
        d.appareil_suivant();
        assert!(d.ici_code() && d.fil.dossier.as_deref().is_none_or(crate::fichiers::est_local));
        // Les fils de cet essai ne restent pas pour les autres.
        drop(d);
        for r in fils::liste(Cote::Code) {
            fils::supprimer(&r.id);
        }
    }

    /// Une discussion neuve accueille, la saisie part dans la question, /nouveau ouvre un fil vide.
    #[test]
    fn saisie_et_commandes() {
        // Les fils et leur index sont communs au processus d'essai.
        let _g = crate::essai::seul();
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
        // La section Code s'ouvre sur son propre fil, vide ; ce qu'elle fait est dans la ligne
        // d'état, pas dans le fil.
        let disc = d.fil.id.clone();
        d.basculer_cote(Cote::Code);
        assert_eq!(d.cote(), Cote::Code);
        assert!(d.fil.id != disc && d.fil.cote == Cote::Code);
        assert!(d.entries.is_empty());
        assert!(Vue::statut(&d).is_some_and(|t| t.contains("Code")));
        // Sans ordinateur lié, une question ne part nulle part et le dit.
        d.taper("range ce dossier");
        d.entree();
        for _ in 0..50 {
            d.poll();
            if !d.busy {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(!d.busy && matches!(d.entries.last(), Some(Entry::Error(_))), "{:?}", d.entries.last());
        // Un projet de l'ordinateur : chemin de là-bas, jamais la racine ni un retour en arrière.
        assert!(Discussion::chemin_projet("/").is_err() && Discussion::chemin_projet("~/a/../..").is_err() && Discussion::chemin_projet("projet").is_err());
        d.taper("/dossier ~/GitHub/essai/");
        d.entree();
        assert_eq!(d.fil.dossier.as_deref(), Some("~/GitHub/essai"));
        assert_eq!(d.cote(), Cote::Code);
        // Retour à la discussion : son fil est rouvert.
        d.basculer_cote(Cote::Discussion);
        assert_eq!(d.cote(), Cote::Discussion);
        // (Le fil de départ, sans question, n'a pas été gardé : un fil neuf l'accueille.)
        assert!(d.fil.cote == Cote::Discussion && matches!(d.entries.first(), Some(Entry::Maki(_))));
        // Le fil de la section Code, lui, a une question : il est rouvert tel quel.
        d.basculer_cote(Cote::Code);
        assert_eq!(d.fil.dossier, None);
        assert!(d.entries.iter().any(|e| matches!(e, Entry::User(t) if t == "range ce dossier")), "{:?}", d.entries);
        d.basculer_cote(Cote::Discussion);
        // L'historique prend la saisie tant qu'il est ouvert.
        d.basculer_histo();
        d.taper("abc");
        assert_eq!(d.histo.as_ref().unwrap().requete, "abc");
        d.effacer();
        assert_eq!(d.histo.as_ref().unwrap().requete, "ab");
        d.basculer_histo();
        assert!(d.histo.is_none() && d.input.is_empty());
    }

    /// Ce qu'un ordinateur lié envoie se règle dans la section Notifications : la discussion
    /// ne reçoit aucune ligne ; la section compte ce qui n'a pas été vu, puis le montre.
    #[test]
    fn arrivees_dans_la_section_notifications() {
        crate::essai::hote();
        let _g = crate::essai::seul();
        crate::avis::vider();
        let mut d = Discussion::new(Config::default());
        let avant = d.entries.len();
        assert_eq!(d.avis(), Some((false, 0)));
        crate::liaison::remettre(crate::liaison::Arrivee::Texte { de: "pc".into(), texte: "Rendez-vous jeudi".into() });
        d.poll();
        assert!(d.confirm.is_some(), "la question « Le copier ? » est posée");
        d.answer(true);
        d.poll();
        assert_eq!(d.entries.len(), avant, "rien dans la discussion");
        assert_eq!(d.avis(), Some((false, 2)), "accord et copie comptés comme pas encore vus");
        assert!(crate::sorties::prendre().iter().any(|s| matches!(s, Sortie::Copier(t) if t == "Rendez-vous jeudi")));
        // La section s'ouvre : ses lignes remplacent la discussion à l'écran, tout est vu.
        d.ouvrir_avis();
        assert_eq!(d.avis(), Some((true, 0)));
        assert_eq!(Vue::entries(&d).len(), 2);
        assert!(matches!(Vue::entries(&d).last(), Some(Entry::Info(t)) if t.contains("Copié")) || Vue::statut(&d).is_some_and(|t| t.contains("Copié")));
        // Une ligne qui arrive pendant qu'elle est ouverte est vue tout de suite.
        crate::avis::deposer(true, "pc · Rappel");
        d.poll();
        assert_eq!(Vue::entries(&d).len(), 3);
        assert_eq!(d.avis(), Some((true, 0)));
        // Retour à la discussion : ses lignes sont intactes.
        d.basculer_cote(Cote::Discussion);
        assert_eq!(d.avis(), Some((false, 0)));
        assert_eq!(Vue::entries(&d).len(), avant);
        // Une question tapée depuis la section repart de la discussion.
        d.ouvrir_avis();
        d.taper("/aide");
        d.entree();
        assert!(!d.avis_ouverts());
        crate::avis::vider();
    }

    /// Juste après un appairage, le maki au bord est proposé (sinon Android endort l'app hors
    /// de l'écran) ; jamais s'il y est déjà. « Non » laisse une ligne qui dit où le trouver.
    #[test]
    fn maki_au_bord_propose_apres_appairage() {
        crate::essai::hote();
        let _g = crate::essai::seul();
        crate::avis::vider();
        let bord = || crate::liaison::Arrivee::Bord { de: "pc".into() };
        let mut cfg = Config::default();
        cfg.android.flottant = true;
        let mut d = Discussion::new(cfg);
        crate::liaison::remettre(bord());
        d.poll();
        assert!(d.confirm.is_none(), "déjà au bord : rien à proposer");
        assert!(crate::liaison::arrivee().is_none(), "et la proposition est oubliée");
        let mut d = Discussion::new(Config::default());
        crate::liaison::remettre(bord());
        d.poll();
        assert!(d.confirm.as_deref().is_some_and(|q| q.contains("au bord de l'écran")));
        d.answer(false);
        d.poll();
        assert!(!d.cfg.android.flottant);
        d.ouvrir_avis();
        assert!(matches!(Vue::entries(&d).last(), Some(Entry::Info(t)) if t.contains("plus tard")));
        crate::avis::vider();
    }
}

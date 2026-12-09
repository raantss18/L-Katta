//! Lecteur d'écran (Orca…) : la bulle, dessinée à la main, est décrite au bus d'accessibilité
//! par AccessKit (AT-SPI). Rien ne tourne tant qu'aucun lecteur d'écran n'est actif.
//!
//! Arbre : fenêtre « L Katta » → bulle → en-tête (boutons), messages, terminal (texte visible,
//! champ de mot de passe, boutons de la question), saisie. Une région « polie » annonce ce qui
//! arrive : réponse du maki, nouvelles lignes du terminal (quand il se pose), question posée,
//! mot de passe demandé. Le mot de passe n'est jamais décrit, seul le nombre de caractères.

use lkatta_bulle::vue::Vue;
use std::hash::{Hash, Hasher};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use accesskit::{Action, ActionRequest, Live, Node, NodeId, Rect, Role, TreeId, TreeInfo, TreeUpdate};

use crate::chat::{Chat, Entry};
use crate::console::Act as CAct;
use crate::mascot::draw::{ChatLayout, R};

const RACINE: NodeId = NodeId(1);
const BULLE: NodeId = NodeId(2);
const FERMER: NodeId = NodeId(3);
const SAISIE: NodeId = NodeId(4);
const TERMINAL: NodeId = NodeId(5);
const MOT_DE_PASSE: NodeId = NodeId(6);
const ANNONCE: NodeId = NodeId(7);
const DEMANDE: NodeId = NodeId(8);
const ACCORD_OUI: NodeId = NodeId(9);
const ACCORD_NON: NodeId = NodeId(10);
const ARRETER: NodeId = NodeId(11);
/// Boutons de la carte du terminal : 20 + rang.
const BOUTONS: u64 = 20;
/// Messages : 100 + rang.
const MESSAGES: u64 = 100;

/// Ce qu'une action du lecteur d'écran demande à la bulle.
#[derive(Debug, Clone, PartialEq)]
pub enum Demande {
    Fermer,
    Console(CAct),
    /// Le clavier revient à la saisie de la discussion.
    Saisie,
    Accord(bool),
    Arreter,
}

struct Activation(Arc<Mutex<Option<TreeUpdate>>>);
impl accesskit::ActivationHandler for Activation {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.0.lock().ok()?.clone()
    }
}
struct Actions(Sender<ActionRequest>);
impl accesskit::ActionHandler for Actions {
    fn do_action(&mut self, r: ActionRequest) {
        let _ = self.0.send(r);
    }
}
struct Desactivation;
impl accesskit::DeactivationHandler for Desactivation {
    fn deactivate_accessibility(&mut self) {}
}

pub struct Acces {
    adapter: accesskit_unix::Adapter,
    dernier: Arc<Mutex<Option<TreeUpdate>>>,
    rx: Receiver<ActionRequest>,
    cle: u64,
    focus_fenetre: bool,
    /// Boutons de la carte du terminal, dans l'ordre des nœuds.
    boutons: Vec<CAct>,
    annonce: String,
    /// Ce qui a déjà été annoncé (réponse, lignes du terminal, question).
    annonce_reponse: usize,
    lignes_annoncees: Vec<String>,
    console_change: (u64, Instant),
    question_vue: bool,
    mdp_vu: bool,
}

impl Acces {
    pub fn new() -> Acces {
        let dernier = Arc::new(Mutex::new(None));
        let (tx, rx) = channel();
        let adapter = accesskit_unix::Adapter::new(Activation(dernier.clone()), Actions(tx), Desactivation);
        Acces {
            adapter,
            dernier,
            rx,
            cle: 0,
            focus_fenetre: false,
            boutons: vec![],
            annonce: String::new(),
            annonce_reponse: usize::MAX,
            lignes_annoncees: vec![],
            console_change: (0, Instant::now()),
            question_vue: false,
            mdp_vu: false,
        }
    }

    /// Actions demandées par le lecteur d'écran depuis le dernier tour.
    pub fn demandes(&mut self) -> Vec<Demande> {
        let mut v = vec![];
        while let Ok(r) = self.rx.try_recv() {
            let n = r.target_node;
            let clic = matches!(r.action, Action::Click);
            let d = match (n, r.action) {
                (FERMER, _) if clic => Demande::Fermer,
                (SAISIE, Action::Focus | Action::Click) => Demande::Saisie,
                (TERMINAL | MOT_DE_PASSE, Action::Focus | Action::Click) => Demande::Console(CAct::Focus),
                (ACCORD_OUI, _) if clic => Demande::Accord(true),
                (ACCORD_NON, _) if clic => Demande::Accord(false),
                (ARRETER, _) if clic => Demande::Arreter,
                (NodeId(k), _) if clic && (BOUTONS..BOUTONS + 40).contains(&k) => match self.boutons.get((k - BOUTONS) as usize) {
                    Some(a) => Demande::Console(*a),
                    None => continue,
                },
                _ => continue,
            };
            v.push(d);
        }
        v
    }

    /// Décrit la bulle (après son dessin). Ne refait l'arbre que si quelque chose a changé.
    pub fn maj(&mut self, chat: &Chat, lay: Option<&ChatLayout>, taille: (f32, f32), clavier: bool) {
        let focus_fenetre = chat.open && clavier;
        if focus_fenetre != self.focus_fenetre {
            self.focus_fenetre = focus_fenetre;
            self.adapter.update_window_focus_state(focus_fenetre);
        }
        self.annonces(chat);
        let mut h = std::collections::hash_map::DefaultHasher::new();
        chat.open.hash(&mut h);
        clavier.hash(&mut h);
        chat.entries.len().hash(&mut h);
        if let Some(Entry::Maki(t) | Entry::User(t) | Entry::Info(t) | Entry::Error(t)) = chat.entries.last() {
            t.hash(&mut h);
        }
        chat.input.texte().hash(&mut h);
        chat.confirm.hash(&mut h);
        chat.busy.hash(&mut h);
        chat.console_focus().hash(&mut h);
        if let Some(c) = &chat.console {
            (c.change, c.reduite, c.points, c.code).hash(&mut h);
        }
        self.annonce.hash(&mut h);
        lay.map(|l| (l.rect.0 as i32, l.rect.1 as i32, l.rect.3 as i32)).hash(&mut h);
        let cle = h.finish();
        if cle == self.cle {
            return;
        }
        self.cle = cle;
        let (arbre, boutons) = arbre(chat, lay, taille, clavier, &self.annonce);
        self.boutons = boutons;
        if let Ok(mut d) = self.dernier.lock() {
            *d = Some(arbre.clone());
        }
        self.adapter.update_if_active(|| arbre);
    }

    /// Ce que la région d'annonce dit maintenant (sans submerger : une chose à la fois).
    fn annonces(&mut self, chat: &Chat) {
        // Réponse du maki finie.
        if !chat.busy {
            let n = chat.entries.len();
            if self.annonce_reponse == usize::MAX {
                self.annonce_reponse = n;
            } else if n != self.annonce_reponse {
                self.annonce_reponse = n;
                if let Some(Entry::Maki(t)) = chat.entries.last() {
                    self.annonce = court(&crate::markdown::brut(t), 400);
                }
            }
        }
        let Some(c) = &chat.console else {
            self.lignes_annoncees.clear();
            return;
        };
        if c.mot_de_passe() != self.mdp_vu {
            self.mdp_vu = c.mot_de_passe();
            if self.mdp_vu {
                self.annonce = t!("Mot de passe demandé. Tape-le puis Entrée ; il reste caché.").into();
                return;
            }
        }
        let q = c.question();
        if q.is_some() != self.question_vue {
            self.question_vue = q.is_some();
            if self.question_vue {
                self.annonce = t!("La commande demande : {}. Boutons Oui et Non, ou tape la lettre puis Entrée.", c.ligne_curseur().trim());
                self.lignes_annoncees = lignes(c);
                return;
            }
        }
        // Nouvelles lignes, annoncées quand la sortie se pose (pas chaque ligne d'une barre de progression).
        if c.change != self.console_change.0 {
            self.console_change = (c.change, Instant::now());
        } else if self.console_change.1.elapsed() > Duration::from_millis(1200) {
            let l = lignes(c);
            let nouvelles: Vec<&String> = l.iter().filter(|x| !x.trim().is_empty() && !self.lignes_annoncees.contains(x)).collect();
            if !nouvelles.is_empty() {
                let dernieres: Vec<String> = nouvelles.iter().rev().take(3).rev().map(|s| s.trim().to_string()).collect();
                self.annonce = dernieres.join(". ");
                if let Some(code) = c.code {
                    self.annonce.push_str(&format!(". {}", if code == 0 { t!("Commande terminée.").to_string() } else { t!("Commande en échec, code {}.", code) }));
                }
            }
            self.lignes_annoncees = l;
        }
    }
}

fn lignes(c: &crate::console::Console) -> Vec<String> {
    c.texte_visible().lines().map(String::from).collect()
}

fn court(t: &str, n: usize) -> String {
    if t.chars().count() <= n { t.to_string() } else { format!("{}…", t.chars().take(n).collect::<String>()) }
}

fn rect(r: R) -> Rect {
    Rect { x0: r.0 as f64, y0: r.1 as f64, x1: (r.0 + r.2) as f64, y1: (r.1 + r.3) as f64 }
}

fn bouton(label: &str, r: Option<R>) -> Node {
    let mut b = Node::new(Role::Button);
    b.set_label(label);
    b.add_action(Action::Click);
    if let Some(r) = r {
        b.set_bounds(rect(r));
    }
    b
}

/// Arbre complet de la bulle (testable) et l'ordre des boutons du terminal.
pub fn arbre(chat: &Chat, lay: Option<&ChatLayout>, taille: (f32, f32), clavier: bool, annonce: &str) -> (TreeUpdate, Vec<CAct>) {
    let mut nodes = vec![];
    let mut racine = Node::new(Role::Window);
    racine.set_label("L Katta");
    racine.set_bounds(rect((0.0, 0.0, taille.0, taille.1)));
    let mut annonce_n = Node::new(Role::Label);
    annonce_n.set_value(annonce);
    annonce_n.set_live(Live::Polite);
    let mut enfants = vec![ANNONCE];
    nodes.push((ANNONCE, annonce_n));
    let mut boutons_console = vec![];
    let mut focus = RACINE;
    if chat.open {
        let mut bulle = Node::new(Role::Dialog);
        bulle.set_label(t!("Discussion avec L Katta"));
        if let Some(l) = lay {
            bulle.set_bounds(rect(l.rect));
        }
        let mut b = vec![];
        nodes.push((FERMER, bouton(t!("Fermer la bulle"), lay.map(|l| l.close))));
        b.push(FERMER);
        // Messages (les derniers), lus dans l'ordre.
        if !chat.console.as_ref().is_some_and(|c| !c.reduite) {
            let debut = chat.entries.len().saturating_sub(20);
            for (i, e) in chat.entries[debut..].iter().enumerate() {
                let (qui, t) = match e {
                    Entry::User(t) => (t!("Toi"), t),
                    Entry::Maki(t) => ("L Katta", t),
                    Entry::Info(t) => (t!("Action"), t),
                    Entry::Error(t) => (t!("Erreur"), t),
                };
                let mut m = Node::new(Role::Paragraph);
                m.set_label(format!("{qui} : {}", crate::markdown::brut(t)));
                let id = NodeId(MESSAGES + i as u64);
                nodes.push((id, m));
                b.push(id);
            }
        }
        // Terminal.
        if let Some(c) = &chat.console {
            let zones: Vec<(R, CAct)> = lay.map(|l| l.console.clone()).unwrap_or_default();
            let zone = |a: CAct| zones.iter().find(|(_, x)| *x == a).map(|(r, _)| *r);
            let etat = match c.code {
                None => t!("en cours").to_string(),
                Some(0) => t!("terminé").to_string(),
                Some(-1) => t!("arrêté en route").to_string(),
                Some(n) => t!("échec (code {})", n),
            };
            let mut term = Node::new(Role::Terminal);
            term.set_label(format!("{} {} — {etat}", t!("Terminal :"), c.titre));
            if !c.reduite {
                term.set_value(c.texte_visible());
            }
            term.add_action(Action::Focus);
            if let Some(r) = zone(CAct::Focus) {
                term.set_bounds(rect(r));
            }
            nodes.push((TERMINAL, term));
            b.push(TERMINAL);
            if c.mot_de_passe() {
                let mut m = Node::new(Role::PasswordInput);
                m.set_label(t!("Mot de passe demandé (il reste caché) :"));
                // Jamais le mot de passe : des points, comme à l'écran.
                m.set_value("•".repeat(c.points));
                m.add_action(Action::Focus);
                nodes.push((MOT_DE_PASSE, m));
                b.push(MOT_DE_PASSE);
            }
            let mut actes: Vec<(CAct, String)> = vec![];
            if c.reduite {
                actes.push((CAct::Afficher, t!("Afficher le terminal").into()));
            } else {
                if let Some(q) = c.question() {
                    actes.push((CAct::Repondre(true), format!("{} ({})", t!("Oui"), q.oui)));
                    actes.push((CAct::Repondre(false), format!("{} ({})", t!("Non"), q.non)));
                }
                actes.push((CAct::Moins, t!("Texte du terminal plus petit").into()));
                actes.push((CAct::Plus, t!("Texte du terminal plus grand").into()));
                actes.push((CAct::Copier, t!("Copier tout le texte du terminal").into()));
                if c.en_cours() {
                    actes.push((CAct::Interrompre, t!("Interrompre la commande (Ctrl+C)").into()));
                    actes.push((CAct::Reduire, t!("Réduire le terminal").into()));
                } else {
                    actes.push((CAct::Fermer, t!("Fermer le terminal").into()));
                }
            }
            for (i, (a, label)) in actes.into_iter().enumerate() {
                let id = NodeId(BOUTONS + i as u64);
                nodes.push((id, bouton(&label, zone(a))));
                b.push(id);
                boutons_console.push(a);
            }
            if chat.console_focus() {
                focus = if c.mot_de_passe() { MOT_DE_PASSE } else { TERMINAL };
            }
        }
        // Demande d'accord du maki.
        if let Some(q) = &chat.confirm {
            let mut d = Node::new(Role::Label);
            d.set_value(q.as_str());
            nodes.push((DEMANDE, d));
            nodes.push((ACCORD_OUI, bouton(t!("Oui"), lay.and_then(|l| l.yes))));
            nodes.push((ACCORD_NON, bouton(t!("Non"), lay.and_then(|l| l.no))));
            b.extend([DEMANDE, ACCORD_OUI, ACCORD_NON]);
        }
        if chat.busy {
            nodes.push((ARRETER, bouton(t!("Arrêter"), lay.and_then(|l| l.stop))));
            b.push(ARRETER);
        }
        let mut s = Node::new(Role::TextInput);
        s.set_label(t!("Message à L Katta"));
        s.set_value(chat.input.texte());
        s.add_action(Action::Focus);
        if let Some(l) = lay {
            s.set_bounds(rect(l.input));
        }
        nodes.push((SAISIE, s));
        b.push(SAISIE);
        if focus == RACINE && clavier {
            focus = SAISIE;
        }
        bulle.set_children(b);
        nodes.push((BULLE, bulle));
        enfants.push(BULLE);
    }
    racine.set_children(enfants);
    nodes.push((RACINE, racine));
    let mut info = TreeInfo::new(RACINE);
    info.toolkit_name = Some("L Katta".into());
    info.toolkit_version = Some(env!("CARGO_PKG_VERSION").into());
    (TreeUpdate { nodes, tree: Some(info), tree_id: TreeId::ROOT, focus }, boutons_console)
}

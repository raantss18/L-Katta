//! L'écran de l'app : la bulle du bureau (lkatta-bulle) et ce que font les appuis, le glisser
//! et le clavier. Deux dispositions :
//! - **plein écran** (l'app ouverte, sans le maki flottant) : la bulle sur toute la largeur, le
//!   maki assis dessous ;
//! - **flottante** (par-dessus les autres applis) : fond transparent, la bulle près du maki du
//!   bord sur tablette, en feuille du bas sur téléphone ; un appui ailleurs la ferme.
//!
//! Tout est en pixels de l'appareil ; `k` est la densité d'Android (px par dp).

use std::time::Instant;

use tiny_skia::{Pixmap, Transform};

use lkatta_bulle::behavior::{Ctx, Exits, Maki, PoseKind, Toits};
use lkatta_bulle::draw::{self, ChatLayout, Text, hit};
use lkatta_bulle::etat::{Act, Pick};
use lkatta_bulle::terminal::{Act as TermAct, Terminal as _};
use lkatta_bulle::vue::Vue;
use lkatta_coeur::config::Config;
use lkatta_coeur::especes::Espece;

use crate::bord::{Bord, Humeur};
use crate::discussion::Discussion;
use crate::sorties::{self, Sortie};

/// Échelle du maki (par rapport au bureau) et du texte.
const MAKI: f32 = 0.7;
const TEXTE: f32 = 1.0;

/// Où se dessine la bulle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Disposition {
    /// L'app en plein écran, le maki sous la bulle.
    Plein,
    /// Par-dessus les autres applis : `telephone` = feuille du bas ; sinon bulle près du maki
    /// du bord (`droite`, hauteur `y` de son centre dans la vue, largeur `largeur` de sa fenêtre).
    Flottante { telephone: bool, droite: bool, y: f32, largeur: f32 },
}

pub struct Ecran {
    pub discussion: Discussion,
    pixmap: Pixmap,
    text: Option<Text>,
    maki: Maki,
    lay: Option<ChatLayout>,
    k: f32,
    temps: f32,
    dernier: Instant,
    /// Le clavier va à la saisie (curseur qui clignote).
    clavier: bool,
    /// Glisser en cours : reste de pixels pas encore convertis en lignes.
    glisse: f32,
    /// Thème d'Android (le réglage « Comme Android » le suit).
    sombre_systeme: bool,
    sombre: bool,
    espece: Espece,
    pub disposition: Disposition,
    /// Plus grande hauteur vue pour cette largeur : la feuille du bas garde sa taille quand le
    /// clavier s'ouvre (elle se resserre seulement s'il le faut).
    haut_max: (u32, f32),
    /// La bulle est à l'écran (sinon une réponse qui arrive se montre sur le maki du bord).
    pub visible: bool,
    nouvelle: bool,
    pub bord: Option<Bord>,
}

impl Ecran {
    pub fn new(cfg: Config, largeur: u32, hauteur: u32, densite: f32, sombre: bool) -> Self {
        let espece = Espece::parse(&cfg.maki.espece).unwrap_or_default();
        draw::set_species(espece);
        let k = densite.clamp(0.75, 6.0);
        let (w, h) = (largeur.max(1), hauteur.max(1));
        let mut maki = Maki::new(w as f32 - 60.0 * k, MAKI * k, fastrand::u64(..));
        maki.sp = espece;
        let mut e = Self {
            discussion: Discussion::new(cfg),
            pixmap: Pixmap::new(w, h).expect("taille de l'écran"),
            text: Text::load(),
            maki,
            lay: None,
            k,
            temps: 0.0,
            dernier: Instant::now(),
            clavier: false,
            glisse: 0.0,
            sombre_systeme: sombre,
            sombre,
            espece,
            disposition: Disposition::Plein,
            haut_max: (0, 0.0),
            visible: true,
            nouvelle: false,
            bord: None,
        };
        e.suivre_reglages();
        e.mise_en_page();
        e
    }

    /// Nouvelle taille (rotation, clavier qui s'ouvre, autre fenêtre).
    pub fn taille(&mut self, largeur: u32, hauteur: u32, densite: f32) {
        let (w, h) = (largeur.max(1), hauteur.max(1));
        if (w, h) != (self.pixmap.width(), self.pixmap.height()) {
            if let Some(p) = Pixmap::new(w, h) {
                self.pixmap = p;
            }
        }
        self.k = densite.clamp(0.75, 6.0);
        self.maki.pos.0 = self.maki.pos.0.min(w as f32 - 40.0 * self.k);
        self.mise_en_page();
    }

    pub fn disposer(&mut self, d: Disposition) {
        self.disposition = d;
        self.mise_en_page();
    }

    /// Thème d'Android (il compte quand le réglage est « Comme Android »).
    pub fn theme(&mut self, sombre: bool) {
        self.sombre_systeme = sombre;
        self.suivre_reglages();
    }

    /// Thème et personnage selon les réglages (ils changent depuis la bulle).
    fn suivre_reglages(&mut self) {
        let cfg = self.discussion.cfg();
        let sombre = match cfg.maki.theme.as_str() {
            "clair" => false,
            "sombre" => true,
            _ => self.sombre_systeme,
        };
        if sombre != self.sombre {
            self.sombre = sombre;
        }
        draw::set_theme(if self.sombre { "sombre" } else { "clair" });
        let espece = Espece::parse(&cfg.maki.espece).unwrap_or_default();
        if espece != self.espece {
            self.espece = espece;
            self.maki.sp = espece;
        }
        draw::set_species(self.espece);
    }

    fn wh(&self) -> (f32, f32) {
        (self.pixmap.width() as f32, self.pixmap.height() as f32)
    }

    /// Hauteur réservée au maki sous la bulle (px, plein écran seulement).
    fn bande_maki(&self) -> f32 {
        120.0 * MAKI * self.k
    }

    /// Hauteur de la feuille du bas (téléphone) : 62 % de l'écran, moins si le clavier l'exige.
    fn hauteur_feuille(&mut self) -> f32 {
        let (w, h) = self.wh();
        if self.haut_max.0 != w as u32 || h > self.haut_max.1 {
            self.haut_max = (w as u32, h);
        }
        (self.haut_max.1 * 0.62).max(300.0 * self.k).min(h - 24.0 * self.k)
    }

    /// Taille de la bulle selon la disposition (dans les bornes du dessin).
    fn mise_en_page(&mut self) {
        let (w, h) = self.wh();
        let u = TEXTE * self.k;
        match self.disposition {
            Disposition::Plein => {
                draw::regler_taille(10_000.0, 10_000.0);
                draw::regler_place((w - 16.0 * self.k) / u, (h - self.bande_maki() - 20.0 * self.k) / u);
            }
            Disposition::Flottante { telephone: true, .. } => {
                let fh = self.hauteur_feuille();
                draw::regler_taille(10_000.0, 10_000.0);
                draw::regler_place(w / u, fh / u);
            }
            Disposition::Flottante { largeur, .. } => {
                // La taille de la bulle du bureau ; jamais plus grande que la place libre.
                draw::regler_taille(draw::TAILLE_DEFAUT.0, draw::TAILLE_DEFAUT.1);
                draw::regler_place((w - largeur - 24.0 * self.k) / u, (h - 24.0 * self.k) / u);
            }
        }
    }

    fn ctx(&self) -> Ctx {
        let (w, h) = self.wh();
        Ctx {
            w,
            h,
            night: false,
            quiet: true,
            acrobatics: false,
            show_gap_min: 30.0,
            hovered: false,
            pointer: None,
            chatting: true,
            thinking: self.discussion.busy,
            bubble_hover: false,
            day: true,
            band: 0.0,
            avoid: None,
            toit: None,
            toits: Toits::default(),
            exits: Exits::default(),
        }
    }

    /// Relève le travail du cerveau ; une réponse arrivée bulle fermée se voit sur le maki.
    fn relever(&mut self) {
        self.discussion.poll();
        if std::mem::take(&mut self.discussion.fini) && !self.visible {
            self.nouvelle = true;
        }
    }

    /// La bulle flottante s'ouvre ou se ferme.
    pub fn montrer(&mut self, oui: bool) {
        self.visible = oui;
        if oui {
            self.nouvelle = false;
            self.dernier = Instant::now();
        } else {
            self.clavier = false;
            self.discussion.sauver();
        }
    }

    /// La bulle flottante peut-elle se fermer d'un appui ailleurs ? Pas pendant une question
    /// Oui / Non (l'accord attendrait sans qu'on le voie).
    pub fn fermable(&self) -> bool {
        self.discussion.confirm.is_none()
    }

    /// Dessine une image dans `out` (RGBA prémultiplié, comme `Bitmap.copyPixelsFromBuffer`).
    /// Rend le délai avant la prochaine image : 0 tout de suite, n millisecondes, −1 aucune.
    pub fn dessiner(&mut self, out: &mut [u8]) -> i32 {
        let dt = self.dernier.elapsed().as_secs_f32().min(0.1);
        self.dernier = Instant::now();
        self.temps += dt;
        self.relever();
        self.suivre_reglages();
        let (w, h) = self.wh();
        let k = self.k;
        let u = TEXTE * k;
        let plein = self.disposition == Disposition::Plein;

        if plein {
            self.maki.step(dt, self.ctx());
            // Il reste entier à l'écran (sur le bureau, il peut sortir par un bord ; pas ici).
            let marge = 70.0 * MAKI * k;
            self.maki.pos.0 = self.maki.pos.0.clamp(marge.min(w / 2.0), (w - marge).max(w / 2.0));
            let t = draw::th();
            let fond = draw::mix(t.bg, (0, 0, 0), if self.sombre { 0.35 } else { 0.10 });
            self.pixmap.fill(tiny_skia::Color::from_rgba8(fond.0, fond.1, fond.2, 255));
            let pose = self.maki.pose();
            let (mx, my) = self.maki.pos;
            let s = MAKI * k;
            let base = Transform::from_translate(mx, my).pre_scale(self.maki.dir * s, s);
            draw::maki(&mut self.pixmap, base, &pose);
            draw::puffs(&mut self.pixmap, (0.0, 0.0), 1.0, &self.maki.puffs);
        } else {
            self.pixmap.fill(tiny_skia::Color::TRANSPARENT);
            if matches!(self.disposition, Disposition::Flottante { telephone: true, .. }) {
                // La feuille du bas peut se resserrer quand le clavier s'ouvre.
                self.mise_en_page();
            }
        }

        self.lay = None;
        if let Some(text) = &self.text {
            // Le terminal d'un ordinateur lié prend la largeur qui tient dans la bulle.
            self.discussion.term_taille = (draw::console_cols(text, u), draw::console_lignes(text, u));
            let d = &self.discussion;
            let bw = draw::chat_width(d, u);
            let bh = draw::chat_height(text, d, u);
            let caret = self.clavier && (self.temps * 2.0) as i64 % 2 == 0;
            // (x de la bulle, bas de la bulle, pointe x, pointe y)
            let (bx, bas, ax, ay) = match self.disposition {
                Disposition::Plein => {
                    let pose = self.maki.pose();
                    let (mx, my) = self.maki.pos;
                    let s = MAKI * k;
                    let head = match pose.kind {
                        PoseKind::Sit => (mx + self.maki.dir * 14.0 * s, my - 88.0 * s),
                        PoseKind::Sleep => (mx + self.maki.dir * 24.0 * s, my - 30.0 * s),
                        _ => (mx + self.maki.dir * 30.0 * s, my - 72.0 * s),
                    };
                    let bx = ((w - bw) / 2.0).max(0.0);
                    let bas = h - self.bande_maki();
                    (bx, bas, head.0.clamp(bx + 30.0 * k, bx + bw - 30.0 * k), bas + 14.0 * k)
                }
                Disposition::Flottante { telephone: true, .. } => {
                    // Feuille du bas : toute la largeur, collée en bas ; pas de pointe.
                    let bx = ((w - bw) / 2.0).max(0.0);
                    (bx, h, bx + bw / 2.0, h)
                }
                Disposition::Flottante { droite, y, largeur, .. } => {
                    // À côté du maki, à sa hauteur autant que possible.
                    let marge = 12.0 * k;
                    let bx = if droite { w - largeur - marge - bw } else { largeur + marge };
                    let haut = (y - bh / 2.0).clamp(marge, (h - marge - bh).max(marge));
                    let bas = haut + bh;
                    (bx.max(0.0), bas, bx + bw / 2.0, bas)
                }
            };
            let lay = draw::chat_bubble(&mut self.pixmap, text, d, ax, ay, true, bx, bas, u, caret, self.clavier, self.temps);
            self.lay = Some(lay);
        }

        if out.len() == self.pixmap.data().len() {
            out.copy_from_slice(self.pixmap.data());
        }
        // Images à la suite tant qu'il bouge (ou n'est pas encore apparu) ; sinon au ralenti.
        let bouge = plein && (!self.maki.visible() || self.maki.pose().kind != PoseKind::Sit);
        if self.discussion.busy || bouge {
            0
        } else if (self.discussion.panneau.is_some() && self.discussion.attend_liaison()) || self.discussion.terminal.as_ref().is_some_and(|t| t.en_cours()) {
            300
        } else if self.clavier || self.discussion.choix || self.discussion.panneau.as_ref().is_some_and(|p| p.rx.is_some()) {
            500
        } else {
            1000
        }
    }

    /// Dessine le maki du bord (sa propre petite fenêtre).
    pub fn dessiner_bord(&mut self, out: &mut [u8], largeur: u32, hauteur: u32, droite: bool) -> i32 {
        self.relever();
        self.suivre_reglages();
        if self.bord.as_ref().is_none_or(|b| b.wh() != (largeur, hauteur)) {
            self.bord = Some(Bord::new(largeur, hauteur));
        }
        let humeur = if self.discussion.busy {
            Humeur::Pense
        } else if self.nouvelle {
            Humeur::Nouvelle
        } else {
            Humeur::Calme
        };
        self.bord.as_mut().map(|b| b.dessiner(out, droite, humeur)).unwrap_or(-1)
    }

    /// Appui bref à (x, y).
    pub fn toucher(&mut self, x: f32, y: f32) {
        let p = (x, y);
        let Some(lay) = self.lay.clone() else { return };
        let k = self.k;
        let d = &mut self.discussion;
        if !hit(lay.rect, p) {
            if self.disposition != Disposition::Plein {
                // Bulle flottante : un appui ailleurs la ferme.
                if self.fermable() {
                    sorties::pousser(Sortie::Fermer);
                }
            } else if (x - self.maki.pos.0).abs() < 60.0 * k && y > self.maki.pos.1 - 120.0 * k {
                // Appui sur le maki : il est fier qu'on le remarque.
                self.maki.set_attitude(lkatta_bulle::behavior::Attitude::Fier, 1.5);
            }
            return;
        }
        // Boutons de la carte du terminal d'abord (la zone « Focus » couvre toute la carte).
        let bouton_console = lay.console.iter().find(|(r, a)| *a != TermAct::Focus && hit(*r, p)).or_else(|| lay.console.iter().find(|(r, _)| hit(*r, p)));
        if let Some((_, a)) = bouton_console {
            let a = *a;
            d.console_act(a);
            if a == TermAct::Focus {
                self.clavier_ouvert(true);
            }
        } else if hit(lay.input, p) && d.console_focus() {
            // Appui dans la saisie : le clavier revient à la discussion.
            if let Some(t) = &mut d.terminal {
                t.focus = false;
            }
            self.clavier_ouvert(true);
        } else if let Some(_) = lay.stop.filter(|r| hit(*r, p)) {
            d.arreter();
        } else if lay.distant.is_some_and(|r| hit(r, p)) {
            // Avant le titre du fil, dont la ligne passe sous la pastille.
            d.appareil_suivant();
        } else if let Some((_, a)) = lay.histo.iter().rev().find(|(r, _)| hit(*r, p)) {
            d.histo_act(a.clone());
            if d.histo.is_some() {
                self.clavier_ouvert(true);
            }
        } else if lay.colonne_tout.is_some_and(|r| hit(r, p)) {
            d.panneau = None;
            d.basculer_histo();
            self.clavier_ouvert(true);
        } else if lay.avis.is_some_and(|r| hit(r, p)) {
            d.ouvrir_avis();
        } else if lay.avis_effacer.is_some_and(|r| hit(r, p)) {
            d.effacer_avis();
        } else if let Some((_, c)) = lay.cotes.iter().find(|(r, _)| hit(*r, p)) {
            d.basculer_cote(*c);
        } else if hit(lay.histo_btn, p) || (lay.fil.2 > 0.0 && hit(lay.fil, p)) {
            d.panneau = None;
            d.basculer_histo();
        } else if let Some((_, a)) = lay.picks_panel.iter().find(|(r, _)| hit(*r, p)) {
            let focus = matches!(a, Act::Focus(_));
            d.reglage(a.clone());
            self.clavier_ouvert(focus);
        } else if let Some((_, a)) = lay.picks.iter().find(|(r, _)| hit(*r, p)) {
            d.pick(a.clone());
        } else if let Some((_, i)) = lay.pieces.iter().find(|(r, _)| hit(*r, p)) {
            d.retirer_piece(*i);
        } else if lay.joindre.is_some_and(|r| hit(r, p)) {
            d.joindre();
        } else if lay.mode.2 > 0.0 && hit(lay.mode, p) {
            d.mode_suivant();
        } else if hit(lay.gear, p) {
            d.histo = None;
            if d.panneau.is_some() {
                d.panneau = None;
            } else {
                d.ouvrir_reglages();
            }
            self.clavier_ouvert(false);
        } else if hit(lay.chip, p) && d.histo.is_some() {
            d.histo = None;
        } else if hit(lay.chip, p) && d.panneau.is_some() {
            d.panneau = None;
        } else if hit(lay.chip, p) {
            d.pick(if d.picker.is_some() { Pick::Close } else { Pick::Open });
        } else if hit(lay.close, p) {
            d.sauver();
            sorties::pousser(Sortie::Fermer);
        } else if lay.yes.is_some_and(|r| hit(r, p)) {
            d.answer(true);
        } else if lay.no.is_some_and(|r| hit(r, p)) {
            d.answer(false);
        } else if let Some((_, u)) = lay.links.iter().find(|(r, _)| hit(*r, p)) {
            // Seulement les adresses web (une source locale n'a pas de sens ici).
            if u.starts_with("https://") || u.starts_with("http://") {
                sorties::pousser(Sortie::Ouvrir(u.clone()));
            }
        } else if let Some((_, t)) = lay.copy.iter().find(|(r, _)| hit(*r, p)) {
            sorties::pousser(Sortie::Copier(t.clone()));
            d.bref(t!("Réponse copiée dans le presse-papiers."));
        } else if hit(lay.input, p) || lay.histo_champ.is_some_and(|r| hit(r, p)) {
            if let Some(pn) = &mut d.panneau {
                pn.focus = None;
            }
            if hit(lay.input, p) {
                let i = lay.input_x.iter().enumerate().min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs())).map(|(i, _)| i);
                if let Some(i) = i {
                    d.input.placer(lay.input_off + i, false);
                }
            }
            self.clavier_ouvert(true);
        }
    }

    fn clavier_ouvert(&mut self, oui: bool) {
        if self.clavier != oui {
            self.clavier = oui;
            sorties::pousser(Sortie::Clavier(oui));
        }
    }

    /// Le clavier d'Android s'est fermé tout seul (bouton retour).
    pub fn clavier_ferme(&mut self) {
        self.clavier = false;
        if let Some(p) = &mut self.discussion.panneau {
            p.focus = None;
        }
    }

    /// Glisser vertical de `dy` px (positif : le doigt descend, on remonte dans la discussion).
    pub fn glisser(&mut self, x: f32, y: f32, dy: f32) {
        let u = TEXTE * self.k;
        let lay = self.lay.as_ref();
        let dans_liste = lay.and_then(|l| l.picker).is_some_and(|r| hit(r, (x, y)));
        let dans_terminal = lay.is_some_and(|l| l.console.iter().any(|(r, a)| *a == TermAct::Focus && hit(*r, (x, y))));
        // Réglages : défilement au pixel près (le doigt qui monte descend dans la page).
        if let Some(p) = &mut self.discussion.panneau {
            if dans_liste {
                let max = lay.map(|l| (l.panel_content - l.panel_view).max(0.0)).unwrap_or(0.0);
                p.scroll = (p.scroll - dy / u).clamp(0.0, max);
                return;
            }
        }
        let pas = 22.0 * u;
        self.glisse += dy;
        let n = (self.glisse / pas).trunc();
        if n == 0.0 {
            return;
        }
        self.glisse -= n * pas;
        let n = n as i64;
        let d = &mut self.discussion;
        let plus = |v: usize, n: i64| if n > 0 { v + n as usize } else { v.saturating_sub((-n) as usize) };
        if dans_liste {
            // Liste du sélecteur ou de l'historique : le doigt qui monte descend dans la liste.
            if let Some(p) = &mut d.picker {
                p.scroll = plus(p.scroll, -n);
            }
            if let Some(h) = &mut d.histo {
                h.scroll = plus(h.scroll, -n).min(500);
            }
        } else if dans_terminal && let Some(t) = &mut d.terminal {
            // Le doigt qui descend remonte dans l'historique du terminal.
            t.defiler(n as i32);
        } else {
            d.scroll = plus(d.scroll, n);
        }
    }

    pub fn texte(&mut self, t: &str) {
        if let Some(c) = self.terminal_au_clavier() {
            // Jamais gardé ici : part vers la commande avec la demande suivante.
            c.envoyer(t.replace('\n', "\r").as_bytes());
            return;
        }
        self.discussion.taper(t);
    }

    pub fn effacer(&mut self, n: usize) {
        if let Some(c) = self.terminal_au_clavier() {
            c.envoyer(&vec![127u8; n]);
            return;
        }
        for _ in 0..n {
            self.discussion.effacer();
        }
    }

    /// Le terminal d'un ordinateur lié a le clavier (commande en cours, carte dépliée).
    fn terminal_au_clavier(&mut self) -> Option<&mut crate::terminal::Distant> {
        if !self.discussion.console_focus() {
            return None;
        }
        self.discussion.terminal.as_mut()
    }

    /// Touches : 0 Entrée, 1 gauche, 2 droite, 3 début, 4 fin, 5 retour. Rend `false` si
    /// la touche n'a servi à rien (le retour quitte alors l'app ou ferme la bulle).
    pub fn touche(&mut self, code: i32) -> bool {
        if let Some(c) = self.terminal_au_clavier() {
            let seq: &[u8] = match code {
                0 => b"\r",
                1 => b"\x1b[D",
                2 => b"\x1b[C",
                3 => b"\x1b[H",
                4 => b"\x1b[F",
                // Retour : le clavier revient à la discussion.
                _ => {
                    c.focus = false;
                    return true;
                }
            };
            c.envoyer(seq);
            return true;
        }
        let d = &mut self.discussion;
        match code {
            0 => d.entree(),
            1 => d.input.gauche(false, false),
            2 => d.input.droite(false, false),
            3 => d.input.debut(false),
            4 => d.input.fin(false),
            5 => {
                if d.panneau.as_ref().is_some_and(|p| p.focus.is_some()) {
                    if let Some(p) = &mut d.panneau {
                        p.focus = None;
                    }
                } else if d.panneau.is_some() {
                    d.panneau = None;
                } else if d.histo.is_some() {
                    d.histo = None;
                } else if d.picker.is_some() {
                    d.picker = None;
                } else if d.confirm.is_some() {
                    d.answer(false);
                } else if d.busy {
                    d.arreter();
                } else {
                    return false;
                }
            }
            _ => return false,
        }
        true
    }

    pub fn sauver(&mut self) {
        self.discussion.sauver();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La taille de la bulle (lkatta-bulle) et la file des sorties sont communes au processus :
    /// ces essais passent l'un après l'autre.
    static UN_A_LA_FOIS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn seul() -> std::sync::MutexGuard<'static, ()> {
        UN_A_LA_FOIS.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Le segment « Notifications » montre ce qui n'a pas été vu, ouvre la section, et
    /// « Discussion » en revient.
    #[test]
    fn segment_notifications() {
        let _g = seul();
        let _h = crate::essai::seul();
        crate::essai::hote();
        crate::avis::vider();
        crate::avis::deposer(true, "pc · Rappel : réunion à 10 h\nSalle 3");
        crate::avis::deposer(false, "photo.jpg : pas reçu.");
        let (w, h) = (1080u32, 2200u32);
        let mut e = Ecran::new(Config::default(), w, h, 2.75, false);
        let mut out = vec![0u8; (w * h * 4) as usize];
        e.dessiner(&mut out);
        if let Some(p) = std::env::var_os("LKATTA_APERCU_AVIS_FERME") {
            e.pixmap.save_png(p).unwrap();
        }
        let lay = e.lay.clone().unwrap();
        let r = lay.avis.expect("segment dessiné");
        // Tout l'en-tête tient dans la bulle, même sur un téléphone.
        assert!(lay.close.0 + lay.close.2 <= lay.rect.0 + lay.rect.2 && r.0 + r.2 < lay.histo_btn.0, "{r:?} {:?}", lay.histo_btn);
        e.toucher(r.0 + r.2 / 2.0, r.1 + r.3 / 2.0);
        assert!(e.discussion.avis_ouverts());
        e.dessiner(&mut out);
        if let Some(p) = std::env::var_os("LKATTA_APERCU_AVIS") {
            e.pixmap.save_png(p).unwrap();
        }
        // « Tout effacer » vide le journal ; le titre du fil ne s'ouvre pas ici (pas d'historique).
        let lay = e.lay.clone().unwrap();
        assert_eq!(lay.fil.2, 0.0);
        let x = lay.avis_effacer.expect("bouton dessiné");
        assert!(x.0 + x.2 <= lay.rect.0 + lay.rect.2);
        e.toucher(x.0 + x.2 / 2.0, x.1 + x.3 / 2.0);
        assert!(e.discussion.avis_ouverts());
        assert_eq!(crate::avis::entrees().len(), 1, "il ne reste que la ligne d'accueil");
        e.dessiner(&mut out);
        let c = e.lay.as_ref().unwrap().cotes[0].0;
        e.toucher(c.0 + c.2 / 2.0, c.1 + c.3 / 2.0);
        assert!(!e.discussion.avis_ouverts());
        e.dessiner(&mut out);
        assert!(e.lay.as_ref().unwrap().avis_effacer.is_none());
        crate::avis::vider();
    }

    /// Une image se dessine à la taille d'un téléphone, et un appui dans la saisie demande le clavier.
    #[test]
    fn dessine_et_ouvre_le_clavier() {
        let _g = seul();
        crate::essai::hote();
        let (w, h) = (1080u32, 2200u32);
        let mut e = Ecran::new(Config::default(), w, h, 2.75, false);
        let mut out = vec![0u8; (w * h * 4) as usize];
        e.dessiner(&mut out);
        assert!(out.iter().any(|b| *b != 0));
        // Aperçu pour les yeux : LKATTA_APERCU=/chemin/image.png cargo test -p lkatta-android
        if let Some(p) = std::env::var_os("LKATTA_APERCU") {
            e.pixmap.save_png(p).unwrap();
        }
        let lay = e.lay.clone().expect("bulle dessinée");
        assert!(lay.rect.0 >= 0.0 && lay.rect.0 + lay.rect.2 <= w as f32 && lay.rect.1 >= 0.0, "{:?}", lay.rect);
        let _ = sorties::prendre();
        let c = (lay.input.0 + lay.input.2 / 2.0, lay.input.1 + lay.input.3 / 2.0);
        e.toucher(c.0, c.1);
        assert!(sorties::prendre().contains(&Sortie::Clavier(true)));
        e.texte("bonjour");
        assert_eq!(e.discussion.input.texte(), "bonjour");
        e.effacer(3);
        assert_eq!(e.discussion.input.texte(), "bonj");
        // Rotation : la bulle se refait à la nouvelle taille.
        e.taille(h, w, 2.75);
        let mut out = vec![0u8; (w * h * 4) as usize];
        e.dessiner(&mut out);
        let r = e.lay.as_ref().unwrap().rect;
        assert!(r.0 + r.2 <= h as f32 && r.1 >= 0.0, "{r:?}");
    }

    /// Bulle flottante : feuille du bas sur téléphone, à côté du maki sur tablette ; un appui
    /// ailleurs la ferme ; les réglages s'ouvrent, le prénom s'écrit dans son champ.
    #[test]
    fn bulle_flottante_et_reglages() {
        let _g = seul();
        crate::essai::hote();
        let (w, h) = (1080u32, 2200u32);
        let mut e = Ecran::new(Config::default(), w, h, 2.75, false);
        e.disposer(Disposition::Flottante { telephone: true, droite: true, y: 1500.0, largeur: 190.0 });
        let mut out = vec![0u8; (w * h * 4) as usize];
        e.dessiner(&mut out);
        let r = e.lay.as_ref().unwrap().rect;
        assert!((r.1 + r.3 - h as f32).abs() < 2.0 && r.2 > w as f32 * 0.9, "feuille du bas : {r:?}");
        if let Some(p) = std::env::var_os("LKATTA_APERCU_FEUILLE") {
            e.pixmap.save_png(p).unwrap();
        }
        // Le haut de l'écran reste transparent : l'appli du dessous se voit.
        assert_eq!(out[3], 0);
        let _ = sorties::prendre();
        e.toucher(10.0, 10.0);
        assert!(sorties::prendre().contains(&Sortie::Fermer));

        // Tablette : la bulle à côté du maki du bord droit.
        let (w, h) = (2560u32, 1600u32);
        e.taille(w, h, 2.0);
        e.disposer(Disposition::Flottante { telephone: false, droite: true, y: 900.0, largeur: 140.0 });
        let mut out = vec![0u8; (w * h * 4) as usize];
        e.dessiner(&mut out);
        let r = e.lay.as_ref().unwrap().rect;
        assert!(r.0 + r.2 <= w as f32 - 140.0 && r.0 > w as f32 / 2.0 && r.1 >= 0.0 && r.1 + r.3 <= h as f32, "{r:?}");
        if let Some(p) = std::env::var_os("LKATTA_APERCU_TABLETTE") {
            e.pixmap.save_png(p).unwrap();
        }

        // Réglages : la roue ouvre le panneau, le champ du prénom prend la saisie.
        let g = e.lay.as_ref().unwrap().gear;
        e.toucher(g.0 + g.2 / 2.0, g.1 + g.3 / 2.0);
        assert!(e.discussion.panneau.is_some());
        e.dessiner(&mut out);
        let lay = e.lay.clone().unwrap();
        let (r, _) = lay.picks_panel.iter().find(|(_, a)| *a == Act::Focus(lkatta_bulle::etat::Champ::Prenom)).expect("champ du prénom").clone();
        e.toucher(r.0 + 5.0, r.1 + 5.0);
        e.texte("Zo");
        assert!(e.discussion.panneau.as_ref().unwrap().champs[&lkatta_bulle::etat::Champ::Prenom].ends_with("Zo"));
        assert!(e.discussion.input.is_empty());
        // Onglets d'Android : quatre ; « Appareils » montre l'adresse et le code à taper.
        assert_eq!(lay.picks_panel.iter().filter(|(_, a)| matches!(a, Act::Onglet(_))).count(), 4);
        let (o, _) = lay.picks_panel.iter().find(|(_, a)| *a == Act::Onglet(2)).expect("onglet Appareils").clone();
        e.toucher(o.0 + 5.0, o.1 + 5.0);
        e.dessiner(&mut out);
        let lay2 = e.lay.clone().unwrap();
        assert!(lay2.picks_panel.iter().any(|(_, a)| *a == Act::Focus(lkatta_bulle::etat::Champ::LierAdresse)));
        assert!(lay2.picks_panel.iter().any(|(_, a)| *a == Act::Enregistrer(lkatta_bulle::etat::Champ::LierCode)));
        if let Some(p) = std::env::var_os("LKATTA_APERCU_APPAREILS") {
            e.pixmap.save_png(p).unwrap();
        }
        // Retour : changer d'onglet a quitté le champ ; le retour ferme les réglages.
        assert!(e.touche(5));
        assert!(e.discussion.panneau.is_none());
    }

    /// Le maki du bord se dessine contre le bord, sans rien ailleurs.
    #[test]
    fn maki_du_bord() {
        let _g = seul();
        crate::essai::hote();
        let mut e = Ecran::new(Config::default(), 100, 100, 2.0, false);
        let (w, h) = (136u32, 172u32);
        let mut out = vec![0u8; (w * h * 4) as usize];
        assert_eq!(e.dessiner_bord(&mut out, w, h, true), -1);
        assert!(out.chunks(4).any(|p| p[3] > 0));
        // Le coin du haut, côté écran, reste vide.
        assert_eq!(out[3], 0);
        if let Some(p) = std::env::var_os("LKATTA_APERCU_BORD") {
            e.bord.as_ref().unwrap().image().save_png(p).unwrap();
        }
    }
}

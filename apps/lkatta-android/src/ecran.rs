//! L'écran de l'app : la bulle du bureau (lkatta-bulle) dessinée sur toute la largeur, le
//! maki en bas, et ce que font les appuis, le glisser et le clavier. Tout est en pixels de
//! l'appareil ; `k` est la densité d'Android (px par dp).

use std::time::Instant;

use tiny_skia::{Pixmap, Transform};

use lkatta_bulle::behavior::{Ctx, Exits, Maki, PoseKind, Toits};
use lkatta_bulle::draw::{self, ChatLayout, Text, hit};
use lkatta_bulle::etat::Pick;
use lkatta_coeur::config::Config;
use lkatta_coeur::especes::Espece;
use lkatta_coeur::fils::Entry;

use crate::discussion::Discussion;
use crate::sorties::{self, Sortie};

/// Échelle du maki (par rapport au bureau) et du texte.
const MAKI: f32 = 0.7;
const TEXTE: f32 = 1.0;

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
    sombre: bool,
}

impl Ecran {
    pub fn new(cfg: Config, largeur: u32, hauteur: u32, densite: f32, sombre: bool) -> Self {
        let espece = Espece::parse(&cfg.maki.espece).unwrap_or_default();
        draw::set_species(espece);
        draw::set_theme(if sombre { "sombre" } else { "clair" });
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
            sombre,
        };
        e.mise_en_page();
        e
    }

    /// Nouvelle taille (rotation, clavier qui s'ouvre).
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

    pub fn theme(&mut self, sombre: bool) {
        self.sombre = sombre;
        draw::set_theme(if sombre { "sombre" } else { "clair" });
    }

    fn wh(&self) -> (f32, f32) {
        (self.pixmap.width() as f32, self.pixmap.height() as f32)
    }

    /// Hauteur réservée au maki sous la bulle (px).
    fn bande_maki(&self) -> f32 {
        120.0 * MAKI * self.k
    }

    /// La bulle prend tout l'écran au-dessus du maki (dans les bornes du dessin).
    fn mise_en_page(&mut self) {
        let (w, h) = self.wh();
        let u = TEXTE * self.k;
        draw::regler_taille(10_000.0, 10_000.0);
        draw::regler_place((w - 16.0 * self.k) / u, (h - self.bande_maki() - 20.0 * self.k) / u);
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

    /// Dessine une image dans `out` (RGBA prémultiplié, comme `Bitmap.copyPixelsFromBuffer`).
    /// Rend le délai avant la prochaine image : 0 tout de suite, n millisecondes, −1 aucune.
    pub fn dessiner(&mut self, out: &mut [u8]) -> i32 {
        let dt = self.dernier.elapsed().as_secs_f32().min(0.1);
        self.dernier = Instant::now();
        self.temps += dt;
        self.discussion.poll();
        self.maki.step(dt, self.ctx());
        // Il reste entier à l'écran (sur le bureau, il peut sortir par un bord ; pas ici).
        let marge = 70.0 * MAKI * self.k;
        let w = self.pixmap.width() as f32;
        self.maki.pos.0 = self.maki.pos.0.clamp(marge.min(w / 2.0), (w - marge).max(w / 2.0));

        let (w, h) = self.wh();
        let k = self.k;
        let u = TEXTE * k;
        let t = draw::th();
        let fond = draw::mix(t.bg, (0, 0, 0), if self.sombre { 0.35 } else { 0.10 });
        self.pixmap.fill(tiny_skia::Color::from_rgba8(fond.0, fond.1, fond.2, 255));

        let pose = self.maki.pose();
        let (mx, my) = self.maki.pos;
        let s = MAKI * k;
        let head = match pose.kind {
            PoseKind::Sit => (mx + self.maki.dir * 14.0 * s, my - 88.0 * s),
            PoseKind::Sleep => (mx + self.maki.dir * 24.0 * s, my - 30.0 * s),
            _ => (mx + self.maki.dir * 30.0 * s, my - 72.0 * s),
        };
        let base = Transform::from_translate(mx, my).pre_scale(self.maki.dir * s, s);
        draw::maki(&mut self.pixmap, base, &pose);
        draw::puffs(&mut self.pixmap, (0.0, 0.0), 1.0, &self.maki.puffs);

        self.lay = None;
        if let Some(text) = &self.text {
            let bw = draw::chat_width(&self.discussion, u);
            let bas = h - self.bande_maki();
            let bx = ((w - bw) / 2.0).max(0.0);
            let caret = self.clavier && (self.temps * 2.0) as i64 % 2 == 0;
            let lay = draw::chat_bubble(&mut self.pixmap, text, &self.discussion, head.0.clamp(bx + 30.0 * k, bx + bw - 30.0 * k), bas + 14.0 * k, true, bx, bas, u, caret, self.clavier, self.temps);
            self.lay = Some(lay);
        }

        if out.len() == self.pixmap.data().len() {
            out.copy_from_slice(self.pixmap.data());
        }
        // Images à la suite tant qu'il bouge (ou n'est pas encore apparu) ; sinon au ralenti.
        if self.discussion.busy || !self.maki.visible() || self.maki.pose().kind != PoseKind::Sit {
            0
        } else if self.clavier {
            500
        } else {
            1000
        }
    }

    /// Appui bref à (x, y).
    pub fn toucher(&mut self, x: f32, y: f32) {
        let p = (x, y);
        let Some(lay) = self.lay.clone() else { return };
        let d = &mut self.discussion;
        if !hit(lay.rect, p) {
            // Appui sur le maki : il salue.
            if (x - self.maki.pos.0).abs() < 60.0 * self.k && y > self.maki.pos.1 - 120.0 * self.k {
                self.maki.set_attitude(lkatta_bulle::behavior::Attitude::Fier, 1.5);
            }
            return;
        }
        if let Some(_) = lay.stop.filter(|r| hit(*r, p)) {
            d.arreter();
        } else if let Some((_, a)) = lay.histo.iter().rev().find(|(r, _)| hit(*r, p)) {
            d.histo_act(a.clone());
            if d.histo.is_some() {
                self.clavier_ouvert(true);
            }
        } else if let Some((_, c)) = lay.cotes.iter().find(|(r, _)| hit(*r, p)) {
            d.basculer_cote(*c);
        } else if hit(lay.histo_btn, p) || (lay.fil.2 > 0.0 && hit(lay.fil, p)) {
            d.basculer_histo();
        } else if let Some((_, a)) = lay.picks.iter().find(|(r, _)| hit(*r, p)) {
            d.pick(a.clone());
        } else if lay.mode.2 > 0.0 && hit(lay.mode, p) {
            d.mode_suivant();
        } else if hit(lay.gear, p) {
            d.entries.push(Entry::Info(t!("Les réglages arrivent sur Android dans la prochaine version.").into()));
            d.scroll = 0;
        } else if hit(lay.chip, p) && d.histo.is_some() {
            d.histo = None;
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
            d.entries.push(Entry::Info(t!("Réponse copiée dans le presse-papiers.").into()));
        } else if hit(lay.input, p) || lay.histo_champ.is_some_and(|r| hit(r, p)) {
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
    }

    /// Glisser vertical de `dy` px (positif : le doigt descend, on remonte dans la discussion).
    pub fn glisser(&mut self, x: f32, y: f32, dy: f32) {
        let pas = 22.0 * TEXTE * self.k;
        self.glisse += dy;
        let n = (self.glisse / pas).trunc();
        if n == 0.0 {
            return;
        }
        self.glisse -= n * pas;
        let n = n as i64;
        let d = &mut self.discussion;
        let dans_liste = self.lay.as_ref().and_then(|l| l.picker).is_some_and(|r| hit(r, (x, y)));
        let plus = |v: usize, n: i64| if n > 0 { v + n as usize } else { v.saturating_sub((-n) as usize) };
        if dans_liste {
            // Liste du sélecteur ou de l'historique : le doigt qui monte descend dans la liste.
            if let Some(p) = &mut d.picker {
                p.scroll = plus(p.scroll, -n);
            }
            if let Some(h) = &mut d.histo {
                h.scroll = plus(h.scroll, -n).min(500);
            }
        } else {
            d.scroll = plus(d.scroll, n);
        }
    }

    pub fn texte(&mut self, t: &str) {
        self.discussion.taper(t);
    }

    pub fn effacer(&mut self, n: usize) {
        for _ in 0..n {
            self.discussion.effacer();
        }
    }

    /// Touches : 0 Entrée, 1 gauche, 2 droite, 3 début, 4 fin, 5 retour. Rend `false` si
    /// la touche n'a servi à rien (le retour quitte alors l'app).
    pub fn touche(&mut self, code: i32) -> bool {
        let d = &mut self.discussion;
        match code {
            0 => d.entree(),
            1 => d.input.gauche(false, false),
            2 => d.input.droite(false, false),
            3 => d.input.debut(false),
            4 => d.input.fin(false),
            5 => {
                if d.histo.is_some() {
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

    /// Une image se dessine à la taille d'un téléphone, et un appui dans la saisie demande le clavier.
    #[test]
    fn dessine_et_ouvre_le_clavier() {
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
}

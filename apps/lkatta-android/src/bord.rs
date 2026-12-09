//! Le maki flottant au bord de l'écran (docs/ANDROID.md) : une petite fenêtre par-dessus les
//! autres applis, où il est assis, à moitié rentré dans le bord, tourné vers l'écran. Il ne
//! bouge pas (aucune image tant que rien ne change) : il pense quand une réponse se prépare, et
//! lève la patte quand elle est arrivée pendant que la bulle était fermée.

use tiny_skia::{Pixmap, Transform};

use lkatta_bulle::behavior::{Expr, Pose, PoseKind};
use lkatta_bulle::draw;

/// Ce que montre le maki du bord.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Humeur {
    #[default]
    Calme,
    /// Une réponse se prépare.
    Pense,
    /// Une réponse est arrivée, bulle fermée.
    Nouvelle,
}

pub struct Bord {
    pixmap: Pixmap,
    temps: f32,
}

impl Bord {
    pub fn new(largeur: u32, hauteur: u32) -> Self {
        Self { pixmap: Pixmap::new(largeur.max(1), hauteur.max(1)).expect("taille du maki"), temps: 0.0 }
    }

    pub fn wh(&self) -> (u32, u32) {
        (self.pixmap.width(), self.pixmap.height())
    }

    /// Dessine le maki (fond transparent) contre le bord droit ou gauche de sa fenêtre.
    /// Rend le délai avant l'image suivante (ms ; −1 : aucune).
    pub fn dessiner(&mut self, out: &mut [u8], droite: bool, humeur: Humeur) -> i32 {
        let (w, h) = (self.pixmap.width() as f32, self.pixmap.height() as f32);
        self.pixmap.fill(tiny_skia::Color::TRANSPARENT);
        // Assis, il tient dans 120 unités de haut ; la queue part vers le bord et s'y cache.
        let s = h / 120.0;
        let dir = if droite { -1.0 } else { 1.0 };
        self.temps += 0.6;
        let pose = Pose {
            kind: PoseKind::Sit,
            pop: 1.0,
            time: self.temps,
            expr: match humeur {
                Humeur::Calme => Expr::Normal,
                Humeur::Pense => Expr::Normal,
                Humeur::Nouvelle => Expr::Happy,
            },
            look_up: if humeur == Humeur::Pense { 0.6 } else { 0.0 },
            point: humeur == Humeur::Nouvelle,
            ..Default::default()
        };
        // Le corps au ras du bord : la tête dépasse vers l'écran, le dos rentre dans le bord.
        let x = if droite { w - 18.0 * s } else { 18.0 * s };
        let base = Transform::from_translate(x, h * 0.97).pre_scale(dir * s, s);
        draw::maki(&mut self.pixmap, base, &pose);
        if out.len() == self.pixmap.data().len() {
            out.copy_from_slice(self.pixmap.data());
        }
        // Une réponse se prépare : on revient voir (et relever le travail) deux fois par seconde.
        if humeur == Humeur::Pense { 500 } else { -1 }
    }

    #[cfg(test)]
    pub fn image(&self) -> &Pixmap {
        &self.pixmap
    }
}

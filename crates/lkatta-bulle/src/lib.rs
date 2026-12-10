//! Le maki de L Katta et ce qui s'affiche autour, partagés par le bureau et l'app Android
//! (docs/ANDROID.md, étape 6a) : comportement (`behavior`, physique et humeur, testable sans
//! écran), dessin (`dessin`, une image tiny-skia) et saisie de texte (`saisie`). Chaque
//! plateforme affiche l'image et remet les événements (appui, glisser, texte, molette).

#[macro_use]
extern crate lkatta_coeur;

pub use lkatta_coeur::{brain, conseils, especes, flux, markdown, paths};

pub mod behavior;
pub mod dessin;
pub mod draw;
pub mod emule;
pub mod etat;
pub mod reglages;
pub mod saisie;
pub mod terminal;
pub mod vue;

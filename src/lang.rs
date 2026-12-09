//! Langue de l'interface : vit dans `lkatta-coeur` (textes et tables anglaises). Ici, seulement
//! le garde des essais du bureau : ils tournent en parallèle et attendent le français.

pub use lkatta_coeur::lang::*;

/// Applique le réglage « fr », « en » ou « auto » (sans effet pendant les essais).
pub fn regler(langue: &str) {
    if cfg!(test) {
        return;
    }
    lkatta_coeur::lang::regler(langue);
}

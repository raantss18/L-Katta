//! Numéro de chaque demande et arrêt (bouton « Arrêter », Échap) : une demande abandonnée qui
//! tourne encore en arrière-plan ne peut plus rien faire, même quand la suivante a commencé.

use std::sync::atomic::{AtomicU64, Ordering};

/// Chaque demande porte un numéro ; « Arrêter » (bouton ou Échap) arrête la demande en cours,
/// et elle seule : une demande abandonnée qui tourne encore en arrière-plan ne peut plus rien
/// faire, même quand la suivante a commencé.
static DEMANDE: AtomicU64 = AtomicU64::new(0);
static ARRETEE: AtomicU64 = AtomicU64::new(0);

/// Message d'erreur d'une demande arrêtée (reconnu par `est_arret`).
pub const ARRETE: &str = "⏹ arrêté";

thread_local! {
    /// Numéro de la demande traitée par ce fil (0 : la demande en cours).
    static MIENNE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Drapeau propre à ce fil : levé, ce fil s'arrête comme après « Arrêter » (modèle qui a
    /// perdu une course, crates/lkatta-coeur/src/moteur.rs).
    static ABANDON: std::cell::RefCell<Option<std::sync::Arc<std::sync::atomic::AtomicBool>>> = const { std::cell::RefCell::new(None) };
}

/// Ce fil s'arrêtera dès que `drapeau` sera levé.
pub fn abandon_si(drapeau: std::sync::Arc<std::sync::atomic::AtomicBool>) {
    ABANDON.with(|a| *a.borrow_mut() = Some(drapeau));
}

/// Début de la dernière demande (secondes depuis 1970).
static DEBUT: AtomicU64 = AtomicU64::new(0);

fn secondes() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Une demande a commencé il y a moins de 3 min : les travaux de fond (vecteurs des
/// documents) attendent, pour laisser la carte graphique au modèle qui répond.
pub fn occupe() -> bool {
    secondes().saturating_sub(DEBUT.load(Ordering::Relaxed)) < 180
}

/// Une nouvelle demande commence : rend son numéro.
pub fn nouvelle_demande() -> u64 {
    DEBUT.store(secondes(), Ordering::Relaxed);
    DEMANDE.fetch_add(1, Ordering::Relaxed) + 1
}

/// Le fil qui traite la demande `n` le dit au début de son travail.
pub fn adopter(n: u64) {
    MIENNE.with(|m| m.set(n));
}

/// Numéro de la demande de ce fil (ou de la demande en cours).
pub fn demande() -> u64 {
    let n = MIENNE.with(|m| m.get());
    if n == 0 { DEMANDE.load(Ordering::Relaxed) } else { n }
}

/// Arrête la demande en cours.
pub fn arreter() {
    ARRETEE.store(DEMANDE.load(Ordering::Relaxed), Ordering::Relaxed);
}

/// Demandes arrêtées une à une (`arreter_numero`), les plus récentes seulement.
static ARRETEES: std::sync::Mutex<Vec<u64>> = std::sync::Mutex::new(Vec::new());

/// Arrête la demande `n` seule : celles qui continuent en arrière-plan dans d'autres fils
/// (app Android) ne sont pas touchées, contrairement à `arreter`.
pub fn arreter_numero(n: u64) {
    let mut v = ARRETEES.lock().unwrap_or_else(|e| e.into_inner());
    if !v.contains(&n) {
        v.push(n);
    }
    if v.len() > 64 {
        v.remove(0);
    }
}

/// La demande de ce fil (ou la demande en cours) est-elle arrêtée ?
pub fn arrete() -> bool {
    if ABANDON.with(|a| a.borrow().as_ref().is_some_and(|d| d.load(Ordering::Relaxed))) {
        return true;
    }
    let n = MIENNE.with(|m| m.get());
    let n = if n == 0 { DEMANDE.load(Ordering::Relaxed) } else { n };
    n > 0 && (ARRETEE.load(Ordering::Relaxed) >= n || ARRETEES.lock().unwrap_or_else(|e| e.into_inner()).contains(&n))
}

/// Cette erreur vient-elle d'un arrêt demandé ?
pub fn est_arret(e: &str) -> bool {
    e.contains(ARRETE)
}


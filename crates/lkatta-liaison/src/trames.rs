//! Trames (longueur sur deux octets, puis le contenu) et échéance de la poignée de main.

use std::io::{Read, Write};
use std::time::{Duration, Instant};

/// Temps laissé à toute la poignée de main (ML-KEM, SPAKE2, Noise), du premier octet au dernier :
/// envoyer un octet de temps en temps ne tient pas une connexion ouverte plus longtemps.
pub const POIGNEE: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 20 });

/// Un flux sur lequel passe la liaison : TCP aujourd'hui, un tuyau en mémoire dans les essais.
/// En plus de lire et d'écrire, il sait borner l'attente d'une lecture et se fermer.
pub trait Flux: Read + Write {
    /// Délai des lectures suivantes (`None` : attendre sans fin). Une lecture qui le dépasse rend
    /// `WouldBlock` ou `TimedOut`.
    fn delai_lecture(&self, d: Option<Duration>) -> std::io::Result<()>;

    /// Délai des écritures suivantes ; sans effet pour un flux qui ne bloque pas en écriture.
    fn delai_ecriture(&self, _d: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }

    /// Ferme le flux dans les deux sens (appareil retiré) : plus rien n'y passe.
    fn couper(&self);
}

impl Flux for std::net::TcpStream {
    fn delai_lecture(&self, d: Option<Duration>) -> std::io::Result<()> {
        self.set_read_timeout(d)
    }

    fn delai_ecriture(&self, d: Option<Duration>) -> std::io::Result<()> {
        self.set_write_timeout(d)
    }

    fn couper(&self) {
        let _ = self.shutdown(std::net::Shutdown::Both);
    }
}

pub fn ecrire_trame<S: Write + ?Sized>(s: &mut S, b: &[u8]) -> std::io::Result<()> {
    let n = u16::try_from(b.len()).map_err(|_| std::io::Error::other("trame trop longue"))?;
    s.write_all(&n.to_be_bytes())?;
    s.write_all(b)
}

thread_local! {
    /// Heure limite de la poignée de main en cours sur ce fil (aucune une fois le canal ouvert).
    static ECHEANCE: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
}

/// Tant qu'elle vit, toutes les lectures de ce fil doivent finir avant l'heure limite.
pub struct Echeance(());

impl Echeance {
    pub fn dans(d: Duration) -> Echeance {
        ECHEANCE.set(Some(Instant::now() + d));
        Echeance(())
    }
}

impl Drop for Echeance {
    fn drop(&mut self) {
        ECHEANCE.set(None);
    }
}

/// `read_exact`, mais borné par l'échéance du fil : le délai de chaque lecture est le temps qui reste.
pub fn lire_tout<S: Flux + ?Sized>(s: &mut S, b: &mut [u8]) -> std::io::Result<()> {
    let Some(fin) = ECHEANCE.get() else { return s.read_exact(b) };
    let trop_long = || std::io::Error::new(std::io::ErrorKind::TimedOut, "poignée de main trop longue");
    let mut lu = 0;
    while lu < b.len() {
        let reste = fin.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()).ok_or_else(trop_long)?;
        s.delai_lecture(Some(reste))?;
        match s.read(&mut b[lu..]) {
            Ok(0) => return Err(std::io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => lu += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => return Err(trop_long()),
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

pub fn lire_trame<S: Flux + ?Sized>(s: &mut S) -> std::io::Result<Vec<u8>> {
    let mut n = [0u8; 2];
    lire_tout(s, &mut n)?;
    let mut b = vec![0u8; u16::from_be_bytes(n) as usize];
    lire_tout(s, &mut b)?;
    Ok(b)
}

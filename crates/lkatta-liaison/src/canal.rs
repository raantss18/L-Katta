//! Canal chiffré et authentifié avec un appareil : messages JSON dans le transport Noise.

use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::Value;

use crate::erreur::{Erreur, err};
use crate::trames::{Flux, ecrire_trame, lire_trame};

/// Canal chiffré et authentifié avec un appareil, sur n'importe quel flux (`Flux`).
pub struct Canal<F: Flux = TcpStream> {
    pub(crate) flux: F,
    pub(crate) noise: snow::TransportState,
    /// Clé publique de l'autre appareil (qui parle : notifications, outils, étapes 2 à 4).
    pub distante: Vec<u8>,
    pub pair: SocketAddr,
    /// Levé quand l'appareil est retiré : le canal ne lit ni n'écrit plus rien.
    pub(crate) coupe: Arc<AtomicBool>,
}

impl<F: Flux> Canal<F> {
    fn retire(&self) -> Result<(), Erreur> {
        if self.coupe.load(Ordering::SeqCst) {
            self.flux.couper();
            return Err(Erreur::Retire);
        }
        Ok(())
    }

    pub fn envoyer(&mut self, v: &Value) -> Result<(), Erreur> {
        self.retire()?;
        let texte = v.to_string();
        // Message découpé si besoin (une trame Noise : 65 535 octets au plus, étiquette comprise).
        let mut buf = vec![0u8; 65535];
        for morceau in texte.as_bytes().chunks(60_000) {
            let n = self.noise.write_message(morceau, &mut buf).map_err(err)?;
            ecrire_trame(&mut self.flux, &buf[..n]).map_err(err)?;
        }
        // Trame vide : fin du message.
        let n = self.noise.write_message(&[], &mut buf).map_err(err)?;
        ecrire_trame(&mut self.flux, &buf[..n]).map_err(err)
    }

    pub fn recevoir(&mut self) -> Result<Value, Erreur> {
        let mut texte = vec![];
        let mut buf = vec![0u8; 65535];
        loop {
            let m = lire_trame(&mut self.flux).map_err(err)?;
            // Retiré pendant l'attente : ce qui vient d'arriver n'est pas lu.
            self.retire()?;
            let n = self.noise.read_message(&m, &mut buf).map_err(|_| "trame altérée")?;
            if n == 0 {
                break;
            }
            texte.extend_from_slice(&buf[..n]);
            if texte.len() > 16 << 20 {
                return Err("message trop long".into());
            }
        }
        serde_json::from_slice(&texte).map_err(err)
    }

    /// Délai des lectures suivantes (`None` : attendre sans fin).
    pub fn delai(&self, d: Option<Duration>) {
        let _ = self.flux.delai_lecture(d);
    }
}

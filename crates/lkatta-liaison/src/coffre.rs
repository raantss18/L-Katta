//! Identité de l'appareil : où vivent sa clé privée X25519 et la clé de son coffre. Le crate ne
//! connaît aucun rangement : le maki de bureau donne le trousseau (Secret Service), l'app
//! Android un fichier chiffré par l'Android Keystore. Jamais un fichier en clair.

use zeroize::Zeroizing;

use crate::echange::{nouveau_coffre, nouvelle_paire, publique_de};

/// Rangement de l'identité d'un appareil.
pub trait Coffre {
    /// Clé privée X25519 et clé du coffre rangées ici ; `None` si rien n'est rangé (ou si c'est
    /// illisible). La clé du coffre manque pour une identité créée avant elle.
    fn lire(&self) -> Option<(Zeroizing<Vec<u8>>, Option<Zeroizing<[u8; 32]>>)>;

    /// Range (ou remplace) la clé privée et la clé du coffre.
    fn ecrire(&self, prive: &[u8], coffre: &[u8; 32]) -> Result<(), String>;

    /// Efface l'identité (avant de tout délier, ou à la désinstallation).
    fn effacer(&self);
}

/// Identité d'un appareil. Le coffre est une clé aléatoire sans lien avec X25519 : retrouver la
/// clé privée d'après la clé publique ne donne pas les secrets de paire.
pub struct Identite {
    pub prive: Zeroizing<Vec<u8>>,
    /// Toujours tirée de la clé privée (`publique_de`), jamais lue ailleurs.
    pub public: Vec<u8>,
    pub coffre: Zeroizing<[u8; 32]>,
}

impl Identite {
    /// Identité neuve, rangée nulle part (essais, aperçus).
    pub fn nouvelle() -> Identite {
        let (prive, public) = nouvelle_paire();
        Identite { prive: Zeroizing::new(prive), public, coffre: Zeroizing::new(nouveau_coffre()) }
    }
}

/// Identité de cet appareil : lue dans son rangement, créée (et rangée) à la première liaison.
pub fn identite(c: &dyn Coffre) -> Result<Identite, String> {
    if let Some((prive, coffre)) = c.lire()
        && let Some(public) = publique_de(&prive)
    {
        let coffre = match coffre {
            Some(c) => c,
            // Identité créée avant le coffre : on l'ajoute, la clé privée ne change pas.
            None => {
                let neuf = Zeroizing::new(nouveau_coffre());
                c.ecrire(&prive, &neuf)?;
                neuf
            }
        };
        return Ok(Identite { prive, public, coffre });
    }
    let i = Identite::nouvelle();
    c.ecrire(&i.prive, &i.coffre)?;
    Ok(i)
}

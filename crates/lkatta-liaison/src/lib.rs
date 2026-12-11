//! Liaison entre appareils de L Katta : le protocole seul (docs/LIAISON.md, docs/ANDROID.md).
//! Partagé par le maki de bureau et l'app Android : une seule implémentation, aucun repli.
//!
//! - Identité : paire X25519 propre à l'appareil et clé du coffre, rangées par un `Coffre`
//!   (trousseau du bureau, Android Keystore), jamais dans un fichier en clair.
//! - Canal : échange ML-KEM-768 puis Noise `XXpsk0_25519_ChaChaPoly_BLAKE2s` (hybride
//!   post-quantique) sur tout flux `Flux` (TCP, ou un tuyau en mémoire dans les essais) :
//!   authentification mutuelle et secret persistant. Seuls les appareils liés (clé publique et
//!   secret de paire connus) sont acceptés.
//! - Appairage : code à usage unique (8 caractères, 5 minutes) qui entre dans SPAKE2 et donne la
//!   clé `psk3` d'un Noise `XXpsk0+psk3` ; puis un code de vérification à 6 chiffres, tiré de la
//!   poignée de main et de deux aléas engagés avant d'être révélés, doit être confirmé sur LES
//!   DEUX appareils. Une tentative ratée consomme l'invitation (pas d'essais en série).
//!
//! Rien ici ne dépend de Wayland, du trousseau, du moteur ni des traductions : les erreurs sont
//! un `Erreur` (texte français par `Display`), que chaque application traduit à son bord.

mod canal;
mod coffre;
mod echange;
mod erreur;
mod liaison;
mod trames;
mod types;

#[cfg(test)]
mod tests;

pub use canal::Canal;
pub use coffre::{Coffre, Identite, identite};
pub use echange::{
    Kem, cle_de_session, condense, egaux, empreinte, engagement, etiquette, kem_initiateur, kem_repondeur, lier_kem, nom_propre,
    nouveau_code, nouveau_coffre, nouvelle_paire, pake, psk, publique_de, secret_de_paire, verification,
};
pub use erreur::Erreur;
pub use liaison::{CONFIRMATION, Etat, INVITATION, Liaison, ecrire_prive};
pub use trames::{Echeance, Flux, POIGNEE, ecrire_trame, lire_tout, lire_trame};
pub use types::{Appareil, Genre, Notif, PORT, adresse_complete, lire_qr, privee, qr_modules, qr_texte, tailscale};

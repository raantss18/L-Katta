//! Cœur de L Katta, partagé par le maki de bureau et l'app Android (docs/ANDROID.md, étape 6a).
//!
//! Rien ici ne touche à l'affichage ni aux services propres à une plateforme : ce qui dépend
//! de la machine passe par le trait [`hote::Hote`]. Le bureau n'y met que ce qui change dans le
//! Flatpak ; Android y mettra ses dossiers, son presse-papiers et son Keystore.
//!
//! Les modules arrivent ici un à un depuis le bureau, qui les réexporte sous les mêmes noms
//! (`crate::paths`, `crate::markdown`…) : son code ne change pas.

#[macro_use]
pub mod lang;
pub mod afaire;
pub mod apropos;
pub mod agenda;
pub mod brain;
pub mod cles;
pub mod colibri;
pub mod config;
pub mod conseils;
pub mod demandes;
pub mod distant;
pub mod echeances;
pub mod envoi;
pub mod especes;
pub mod fils;
pub mod flux;
pub mod fr;
pub mod hote;
pub mod maj;
pub mod markdown;
pub mod memoire;
pub mod moteur;
pub mod notifs;
pub mod paths;
pub mod pieces;
pub mod recherche;
pub mod reminders;
pub mod semantique;
pub mod souvenirs;
pub mod tri;
pub mod vues;
pub mod web;

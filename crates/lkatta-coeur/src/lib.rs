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
pub mod agenda;
pub mod config;
pub mod conseils;
pub mod echeances;
pub mod especes;
pub mod fr;
pub mod hote;
pub mod markdown;
pub mod paths;
pub mod reminders;
pub mod semantique;
pub mod web;

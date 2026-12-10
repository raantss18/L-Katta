//! Coordonnées de l'autrice et adresses du projet (« À propos » du bureau et d'Android).

pub const AUTEUR: &str = "RANIRIAMANJAKA Antsa";
pub const MAIL: &str = "antsa.raniriamanjaka@univ-antananarivo.mg";
pub const TELEPHONE: &str = "+261 33 43 838 82";
pub const WHATSAPP: &str = "https://wa.me/261334383882";
pub const SITE: &str = "https://raantss18.github.io/L-Katta/";
pub const DEPOT: &str = "https://github.com/raantss18/L-Katta";
/// Bouton « Écrire un e-mail » (même adresse que `MAIL`).
pub const ECRIRE: &str = "mailto:antsa.raniriamanjaka@univ-antananarivo.mg?subject=L%20Katta";
pub const PROBLEMES: &str = "https://github.com/raantss18/L-Katta/issues";

#[cfg(test)]
mod tests {
    #[test]
    fn ecrire_vise_le_mail() {
        assert!(super::ECRIRE.starts_with(&format!("mailto:{}?", super::MAIL)));
        assert!(super::PROBLEMES.starts_with(super::DEPOT));
    }
}

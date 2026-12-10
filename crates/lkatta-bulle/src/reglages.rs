//! Morceaux des réglages communs au bureau et à Android : chaque plateforme compose ses onglets
//! avec (`Vue::onglet`), et calcule de la même façon la valeur qu'un bouton enregistre.

use lkatta_coeur::config::Config;
use lkatta_coeur::especes::Espece;

use crate::draw::Ui;
use crate::etat::{Act, Champ, Panneau};
use crate::vue::Vue;

/// « Toi » : prénom et langue.
pub fn toi(ui: &mut Ui, vue: &dyn Vue) {
    ui.section(t!("Toi"));
    ui.field(vue, Champ::Prenom, t!("Ton prénom"), Some(t!("Enregistrer")));
    ui.chips(t!("Langue"), &[("auto", t!("Comme le système")), ("fr", "Français"), ("en", "English")], &vue.cfg().langue, "langue");
}

/// « Cerveau » : modèle du premier moteur actif, avec une note propre à la plateforme.
pub fn cerveau(ui: &mut Ui, vue: &dyn Vue, note: Option<&str>) {
    ui.section(t!("Cerveau"));
    let (i, nom) = vue.engines().first().cloned().unwrap_or_default();
    let m = vue.current_model(i);
    ui.note(&t!("{} · modèle : {}", nom, if m == "auto" { t!("automatique (le meilleur gratuit pour chaque demande)").to_string() } else { m }));
    if let Some(n) = note {
        ui.note(n);
    }
    ui.buttons(&[(t!("Choisir le modèle…"), Act::ChoisirModele, true), (t!("Rafraîchir les modèles"), Act::RafraichirCatalogue, false)]);
}

/// Thème des bulles (`systeme` : « Comme KDE », « Comme Android »…) et personnage.
pub fn allure(ui: &mut Ui, cfg: &Config, systeme: &str) {
    let m = &cfg.maki;
    ui.chips(t!("Thème des bulles"), &[("auto", systeme), ("clair", t!("Clair")), ("sombre", t!("Sombre"))], &m.theme, "maki.theme");
    let opts: Vec<(&str, &str)> = Espece::TOUTES.iter().map(|e| (e.id(), lkatta_coeur::lang::trd(e.nom()).split(" (").next().unwrap_or(""))).collect();
    ui.chips(t!("Personnage"), &opts, &m.espece, "maki.espece");
}

/// « À propos » : `presentation` dit la version et la plateforme.
pub fn apropos(ui: &mut Ui, presentation: &str) {
    use lkatta_coeur::apropos as a;
    ui.section("L Katta (Lemur Kata)");
    ui.note(presentation);
    ui.section(t!("Conçu par"));
    ui.note(a::AUTEUR);
    ui.note(&format!("{} {}", t!("E-mail :"), a::MAIL));
    ui.note(&format!("{} {}", t!("Téléphone et WhatsApp :"), a::TELEPHONE));
    ui.buttons(&[(t!("Écrire un e-mail"), Act::Ouvrir(a::ECRIRE), true), ("WhatsApp", Act::Ouvrir(a::WHATSAPP), false)]);
    ui.section(t!("Liens"));
    ui.buttons(&[(t!("Site"), Act::Ouvrir(a::SITE), false), (t!("Code source"), Act::Ouvrir(a::DEPOT), false), (t!("Signaler un problème"), Act::Ouvrir(a::PROBLEMES), false)]);
    ui.note(t!("Moteur d'IA dérivé de Tontolo, outils repris de mi-saina."));
}

/// Valeur enregistrée par `Act::Bascule(path)` : l'inverse de l'actuelle.
pub fn bascule(cfg: &Config, path: &str) -> &'static str {
    if cfg.get_bool(path) { "non" } else { "oui" }
}

/// Valeur enregistrée par `Act::Pas(path, pas, min, max)` : entière si le pas l'est.
pub fn pas(cfg: &Config, path: &str, step: f64, min: f64, max: f64) -> String {
    let v = (cfg.get_num(path) + step).clamp(min, max);
    if step.fract() == 0.0 { format!("{}", v.round() as i64) } else { format!("{v:.1}") }
}

/// `Act::Onglet(i)` : onglet borné à `n` onglets, en haut, sans champ actif ni message.
pub fn onglet(p: &mut Panneau, i: usize, n: usize) {
    p.onglet = i.min(n.saturating_sub(1));
    p.scroll = 0.0;
    p.focus = None;
    p.message = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valeurs_des_boutons() {
        let mut cfg = Config::default();
        cfg.maki.bulle_s = 59;
        assert_eq!(pas(&cfg, "maki.bulle_s", 1.0, 3.0, 60.0), "60");
        assert_eq!(pas(&cfg, "maki.bulle_s", 5.0, 3.0, 60.0), "60");
        cfg.maki.texte = 1.0;
        assert_eq!(pas(&cfg, "maki.texte", 0.1, 0.8, 2.2), "1.1");
        assert_eq!(pas(&cfg, "maki.texte", -0.5, 0.8, 2.2), "0.8");
        cfg.maki.acrobaties = true;
        assert_eq!(bascule(&cfg, "maki.acrobaties"), "non");
        cfg.maki.acrobaties = false;
        assert_eq!(bascule(&cfg, "maki.acrobaties"), "oui");
    }
}

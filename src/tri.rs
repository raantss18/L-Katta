//! Tri des notifications du bureau quand L Katta s'en occupe à sa place (`[notifs] gerer`).
//!
//! Chaque notification est classée dès qu'elle arrive, par des règles simples et locales :
//! - urgente (rendez-vous, mail, panne du système, urgence « critique » annoncée par
//!   l'application) : dite tout de suite dans une bulle, avec une solution pour une panne ;
//! - le reste : mis de côté et résumé d'un bloc toutes les dix minutes (durée réglable).
//!
//! Le résumé est fait par le modèle du maki quand il y a de quoi résumer, sinon par un simple
//! décompte. Les codes de connexion sont masqués avant tout résumé.

use crate::conseils::{Kind, Message};
use crate::notifs::Notif;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Genre {
    Agenda,
    Mail,
    /// Panne ou alerte du système : une solution est proposée.
    Systeme,
    Autre,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tri {
    pub genre: Genre,
    pub urgent: bool,
    /// Ce que le maki propose de faire (pannes du système).
    pub solution: Option<String>,
}

const AGENDAS: &[&str] = &["korganizer", "kalendar", "merkuro", "evolution-alarm", "gnome-calendar", "org.gnome.calendar", "calendar", "calendrier", "agenda", "kalarm", "khal", "lightning"];
const MAILS: &[&str] = &["thunderbird", "betterbird", "kmail", "evolution", "geary", "mailspring", "bluemail", "claws", "sylpheed", "tutanota", "protonmail", "proton mail", "mutt", "mail", "courriel"];
const RENDEZ_VOUS: &[&str] = &["commence dans", "starts in", "commence à", "starts at", "rappel d'événement", "event reminder", "réunion dans", "meeting in", "rendez-vous dans"];

/// Pannes reconnues : mots (tous ceux d'un groupe, en minuscules) et ce qu'on propose.
fn pannes() -> [(&'static [&'static [&'static str]], &'static str); 9] {
    [
        (&[&["smart", "disk is likely to fail", "défaillance du disque", "disk failure"]], "Le disque montre des signes de faiblesse : sauvegarde tes fichiers importants tout de suite. Je peux lire son état de santé avec toi."),
        (&[&["disque", "disk", "espace", "space", "stockage", "storage", "partition"], &["plein", "full", "faible", "low", "insuffisant", "running out", "presque", "saturé"]], "Il faut faire de la place : je peux vider les caches, la corbeille et les vieux paquets, en te montrant d'abord ce qui part."),
        (&[&["batterie", "battery"], &["faible", "low", "critique", "critical", "déchargée"]], "Branche le chargeur. Je peux baisser la luminosité pour tenir plus longtemps."),
        (&[&["mémoire", "memory", "ram", "oom"], &["faible", "low", "insuffisante", "out of", "saturée", "killed"]], "La mémoire est pleine : je peux te montrer les programmes les plus gourmands pour en fermer un."),
        (&[&["température", "temperature", "surchauffe", "overheat", "thermal"]], "La machine chauffe : je peux chercher le programme qui la fait travailler et te dire quoi fermer."),
        (&[&["mise à jour", "mises à jour", "update", "upgrade", "paquet", "package"], &["échec", "échoué", "failed", "erreur", "error", "impossible"]], "La mise à jour n'a pas abouti : je peux la relancer dans le terminal et lire l'erreur avec toi."),
        (&[&["monter", "mount", "périphérique", "device", "usb"], &["échec", "impossible", "failed", "erreur", "error", "unable"]], "Le périphérique n'a pas pu être ouvert : vérifie le câble, puis je peux regarder ce que dit le système."),
        (&[&["réseau", "network", "wi-fi", "wifi", "connexion", "connection", "vpn"], &["échec", "échoué", "failed", "perdue", "lost", "désactivé", "déconnecté", "disconnected", "impossible"]], "La connexion est tombée : je peux vérifier le réseau et tenter de le relancer."),
        (&[&["a planté", "s'est arrêté", "s'est fermé de façon inattendue", "crash", "closed unexpectedly", "stopped unexpectedly", "segmentation", "erreur fatale", "fatal error", "core dump", "service failed", "échec du service"]], "Un programme a planté : je peux lire le journal du système pour trouver la cause."),
    ]
}

fn panne(texte: &str) -> Option<&'static str> {
    pannes().iter().find(|(groupes, _)| groupes.iter().all(|g| g.iter().any(|m| texte.contains(m)))).map(|(_, s)| crate::lang::trd(s))
}

/// Classe une notification (application, titre, texte, urgence annoncée).
pub fn classer(n: &Notif) -> Tri {
    let app = format!("{} {}", n.app, n.id).to_lowercase();
    let texte = format!("{} {}", n.titre, n.texte).to_lowercase();
    let dans = |l: &[&str], t: &str| l.iter().any(|m| t.contains(m));
    if crate::echeances::bruit(&n.titre, &n.texte) {
        return Tri { genre: Genre::Autre, urgent: false, solution: None };
    }
    if dans(AGENDAS, &app) || dans(RENDEZ_VOUS, &texte) {
        return Tri { genre: Genre::Agenda, urgent: true, solution: None };
    }
    if dans(MAILS, &app) {
        return Tri { genre: Genre::Mail, urgent: true, solution: None };
    }
    if let Some(s) = panne(&texte) {
        return Tri { genre: Genre::Systeme, urgent: true, solution: Some(s.to_string()) };
    }
    Tri { genre: Genre::Autre, urgent: n.urgence >= 2, solution: None }
}

/// Un code de connexion (« Votre code : 482913 ») n'a rien à faire dans une bulle ni chez un modèle.
pub fn masquer(t: &str) -> String {
    use std::sync::OnceLock;
    static RE: OnceLock<regex_lite::Regex> = OnceLock::new();
    let bas = t.to_lowercase();
    let t = crate::souvenirs::masquer(t);
    if !["code", "otp", "vérification", "verification", "mot de passe", "password", "2fa", "connexion", "login", "sign in"].iter().any(|m| bas.contains(m)) {
        return t;
    }
    RE.get_or_init(|| regex_lite::Regex::new(r"\b\d[\d -]{2,8}\d\b").expect("regex")).replace_all(&t, "•••").into_owned()
}

fn court(s: &str, n: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() > n { format!("{}…", s.chars().take(n).collect::<String>().trim_end()) } else { s }
}

/// La bulle d'une notification urgente. `mails` : un compte mail est relié (bouton « Résumer »).
pub fn bulle_urgente(n: &Notif, t: &Tri, mails: bool) -> Message {
    let (titre, texte) = (court(&masquer(&n.titre), 90), court(&masquer(&n.texte), 260));
    let corps = |defaut: &str| if texte.is_empty() { defaut.to_string() } else { texte.clone() };
    match t.genre {
        Genre::Agenda => Message::new(Kind::Reminder, t!("Agenda : {}", titre), corps(&n.app)),
        Genre::Mail if mails => Message::new(Kind::Mail, t!("Mail : {}", titre), corps(&n.app)),
        Genre::Mail => Message::new(Kind::Info, t!("Mail : {}", titre), corps(&n.app)),
        Genre::Systeme => {
            let s = t.solution.clone().unwrap_or_default();
            let detail = if texte.is_empty() { titre.clone() } else { format!("{titre} — {texte}") };
            Message::new(Kind::Alert, t!("Un souci sur la machine ({})", n.app), format!("{detail}\n{s}"))
        }
        Genre::Autre => Message::new(Kind::Info, format!("{} : {}", n.app, titre), texte),
    }
}

/// Plusieurs mails arrivés ensemble : une seule bulle.
pub fn bulle_mails(l: &[&Notif], mails: bool) -> Message {
    let lignes = l.iter().take(4).map(|n| format!("• {}", court(&masquer(&n.titre), 70))).collect::<Vec<_>>().join("\n");
    Message::new(if mails { Kind::Mail } else { Kind::Info }, t!("{} nouveaux mails", l.len()), lignes)
}

/// Résumé sans modèle : ce qui compte, une ligne par application, et le bruit seulement compté.
pub fn decompte(l: &[Notif]) -> String {
    let (bruit, utiles): (Vec<&Notif>, Vec<&Notif>) = l.iter().partition(|n| crate::echeances::bruit(&n.titre, &n.texte));
    let mut apps: Vec<(&str, Vec<&Notif>)> = vec![];
    for n in &utiles {
        match apps.iter_mut().find(|(a, _)| *a == n.app) {
            Some((_, v)) => v.push(n),
            None => apps.push((&n.app, vec![n])),
        }
    }
    let mut s: Vec<String> = apps
        .iter()
        .take(5)
        .map(|(a, v)| {
            let titres = v.iter().take(2).map(|n| court(&masquer(if n.titre.is_empty() { &n.texte } else { &n.titre }), 50)).collect::<Vec<_>>().join(" ; ");
            if v.len() > 1 { format!("• {a} ×{} : {titres}", v.len()) } else { format!("• {a} : {titres}") }
        })
        .collect();
    if apps.len() > 5 {
        s.push(t!("• et {} autres applications", apps.len() - 5));
    }
    if !bruit.is_empty() {
        s.push(t!("({} sans intérêt écartée(s))", bruit.len()));
    }
    s.join("\n")
}

/// Résumé par le modèle du maki (codes masqués, 30 notifications au plus).
fn par_le_modele(l: &[&Notif]) -> Result<String, String> {
    use serde_json::{json, Value};
    let liste = l.iter().take(30).map(|n| format!("- {} | {} | {}", n.app, court(&masquer(&n.titre), 120), court(&masquer(&n.texte), 300))).collect::<Vec<_>>().join("\n");
    let consigne = t!("Tu résumes pour la personne les notifications que son ordinateur vient de recevoir (application | titre | texte). Écris un seul paragraphe de deux à quatre phrases courtes, dans sa langue, en la tutoyant (tu, tes ; jamais « vous ») : d'abord ce qui demande une action de sa part, puis le reste regroupé. Si l'une signale un problème de l'ordinateur, dis en une phrase quoi faire. Commence directement par le contenu, sans phrase d'introduction. Pas de liste, pas de numéros, pas de titre, pas d'emoji. Recopie les noms tels qu'ils sont écrits. N'invente rien.");
    let opts = crate::moteur::Options { max_tokens: 260, ..Default::default() };
    let mut dernier = None;
    // Un petit modèle local vouvoie parfois malgré la consigne : un second essai, pas plus.
    for essai in 0..2 {
        let rappel = if essai == 0 { String::new() } else { format!("\n{}", t!("Rappel : tutoie la personne, un seul paragraphe, sans liste.")) };
        let messages = vec![json!({"role": "system", "content": format!("{consigne}{rappel}")}), json!({"role": "user", "content": liste})];
        let (msg, _) = crate::moteur::complete(&messages, &json!([]), "auto", &opts, &mut |_| {})?;
        let Some(t) = nettoyer_resume(&crate::brain::clean(msg.get("content").and_then(Value::as_str).unwrap_or(""))) else { continue };
        if !vouvoie(&t) {
            return Ok(t);
        }
        dernier = Some(t);
    }
    dernier.ok_or_else(|| "résumé inutilisable".into())
}

/// Le résumé vouvoie-t-il la personne ? (en français seulement ; sans effet ailleurs). Le tiret
/// n'est pas une coupure : « rendez-vous » ne compte pas.
fn vouvoie(t: &str) -> bool {
    let b = format!(" {} ", t.to_lowercase().replace(['\'', '’', ',', '.', ':', ';', '!', '?'], " "));
    [" vous ", " vos ", " votre "].iter().any(|m| b.contains(m))
}

/// Met en forme la réponse du modèle : sans phrase d'introduction (« Voici le résumé : »), sans
/// numéros ni puces ni gras, en un seul paragraphe. Rien si elle est vide ou trop longue.
fn nettoyer_resume(t: &str) -> Option<String> {
    let mut lignes: Vec<String> = t
        .lines()
        .map(|l| {
            let l = l.trim().replace("**", "").replace("__", "");
            // « 1. », « 2) », « - », « • », « * » en tête de ligne.
            let sans_numero = l.trim_start_matches(|c: char| c.is_ascii_digit());
            let l = if sans_numero.len() < l.len() && (sans_numero.starts_with(". ") || sans_numero.starts_with(") ")) { sans_numero[2..].to_string() } else { l.clone() };
            let l = l.trim_start_matches(['-', '•', '*', '–', '#']).trim().to_string();
            l
        })
        .filter(|l| !l.is_empty())
        .collect();
    // Première ligne qui annonce la suite et finit par deux-points : retirée s'il reste autre chose.
    if lignes.len() > 1 && lignes[0].trim_end().ends_with(':') {
        lignes.remove(0);
    }
    let texte = lignes
        .iter()
        .map(|l| if l.ends_with(['.', '!', '?', '…', ':', ';']) { l.clone() } else { format!("{l}.") })
        .collect::<Vec<_>>()
        .join(" ");
    (!texte.is_empty() && texte.chars().count() <= 700).then_some(texte)
}

/// La bulle du point régulier, ou rien s'il n'y a que du bruit.
pub fn bilan(l: &[Notif], minutes: u32, avec_modele: bool) -> Option<Message> {
    let utiles: Vec<&Notif> = l.iter().filter(|n| !crate::echeances::bruit(&n.titre, &n.texte)).collect();
    if utiles.is_empty() {
        return None;
    }
    let texte = match utiles.len() {
        1 => {
            let n = utiles[0];
            let corps = court(&masquer(&n.texte), 220);
            if corps.is_empty() { format!("{} : {}", n.app, court(&masquer(&n.titre), 120)) } else { format!("{} : {} — {corps}", n.app, court(&masquer(&n.titre), 90)) }
        }
        _ if avec_modele => par_le_modele(&utiles).unwrap_or_else(|_| decompte(l)),
        _ => decompte(l),
    };
    let titre = if utiles.len() == 1 { t!("Une notification en {} min", minutes) } else { t!("{} notifications en {} min", utiles.len(), minutes) };
    Some(Message::new(Kind::News, titre, texte).with_link(LIEN))
}

/// Lien de la bulle du point régulier (boutons « Tout voir » / « OK »).
pub const LIEN: &str = "notifs:voir";

/// File d'attente du tri, partagée entre l'écoute et le fil qui parle.
#[derive(Default)]
pub struct File {
    pub urgentes: Vec<(Notif, Tri)>,
    pub autres: Vec<Notif>,
    /// Arrivée de la plus ancienne urgente en attente (on regroupe quelques secondes).
    pub depuis: Option<std::time::Instant>,
}

impl File {
    pub fn recevoir(&mut self, n: &Notif) {
        let t = classer(n);
        if t.urgent {
            self.depuis.get_or_insert_with(std::time::Instant::now);
            self.urgentes.push((n.clone(), t));
        } else {
            // Une même notification répétée (téléchargement qui avance…) remplace l'ancienne.
            self.autres.retain(|x| !(x.app == n.app && x.titre == n.titre));
            self.autres.push(n.clone());
            if self.autres.len() > 80 {
                self.autres.remove(0);
            }
        }
    }

    /// Les bulles urgentes à dire maintenant : les mails arrivés ensemble n'en font qu'une.
    pub fn urgentes(&mut self, mails: bool) -> Vec<Message> {
        self.depuis = None;
        let l = std::mem::take(&mut self.urgentes);
        let (m, reste): (Vec<_>, Vec<_>) = l.iter().partition(|(_, t)| t.genre == Genre::Mail);
        let mut out: Vec<Message> = reste.iter().map(|(n, t)| bulle_urgente(n, t, mails)).collect();
        match m.len() {
            0 => {}
            1 => out.push(bulle_urgente(&m[0].0, &m[0].1, mails)),
            _ => out.push(bulle_mails(&m.iter().map(|(n, _)| n).collect::<Vec<_>>(), mails)),
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(app: &str, titre: &str, texte: &str) -> Notif {
        Notif::new(app, titre, texte)
    }

    #[test]
    fn classe_agenda_mail_systeme_et_le_reste() {
        let t = classer(&n("KOrganizer", "Cours d'algèbre", "Dans 15 minutes, salle 12"));
        assert_eq!((t.genre, t.urgent), (Genre::Agenda, true));
        let t = classer(&n("Vivaldi", "Réunion d'équipe", "Commence dans 10 minutes"));
        assert_eq!((t.genre, t.urgent), (Genre::Agenda, true));
        let t = classer(&n("Thunderbird", "Hery Rakoto", "Le dossier pour lundi"));
        assert_eq!((t.genre, t.urgent), (Genre::Mail, true));
        let mut m = n("", "Nouveau message", "De Mamy");
        m.id = "org.gnome.Geary".into();
        assert_eq!(classer(&m).genre, Genre::Mail);
        let t = classer(&n("Signal", "Hery", "Tu viens ce soir ?"));
        assert_eq!((t.genre, t.urgent), (Genre::Autre, false));
        // Une application qui annonce une urgence critique passe tout de suite.
        let mut c = n("Signal", "Hery", "Appel manqué");
        c.urgence = 2;
        assert!(classer(&c).urgent);
        // Le bruit n'est jamais urgent.
        assert!(!classer(&n("Boutique", "Soldes : -50 % off", "limited time")).urgent);
    }

    #[test]
    fn propose_une_solution_aux_pannes() {
        crate::lang::regler("fr");
        for (app, titre, texte, mot) in [
            ("Disques", "Espace disque faible", "Il reste 1,2 Go sur « / »", "place"),
            ("Power Management", "Battery low", "8% remaining", "chargeur"),
            ("Discover", "Échec de la mise à jour", "Erreur lors de l'installation des paquets", "relancer"),
            ("DrKonqi", "Dolphin s'est fermé de façon inattendue", "", "journal"),
            ("NetworkManager", "Connexion Wi-Fi perdue", "", "réseau"),
            ("smartd", "SMART : disk is likely to fail soon", "", "sauvegarde"),
            ("Solid", "Impossible de monter le périphérique", "", "câble"),
        ] {
            let t = classer(&n(app, titre, texte));
            assert_eq!((t.genre, t.urgent), (Genre::Systeme, true), "{titre}");
            assert!(t.solution.as_deref().is_some_and(|s| s.to_lowercase().contains(mot)), "{titre} : {:?}", t.solution);
            let b = bulle_urgente(&n(app, titre, texte), &t, false);
            assert_eq!(b.kind, Kind::Alert);
            assert!(b.text.contains(t.solution.as_deref().unwrap_or("?")));
        }
        // Une simple information du système n'est pas une panne.
        assert_eq!(classer(&n("Discover", "Mises à jour installées", "12 paquets")).genre, Genre::Autre);
        assert_eq!(classer(&n("NetworkManager", "Connexion établie", "Wi-Fi maison")).genre, Genre::Autre);
    }

    #[test]
    fn masque_les_codes_de_connexion() {
        let code = concat!("48", "29", "13");
        let m = masquer(&format!("Votre code de vérification : {code}"));
        assert!(!m.contains(code) && m.contains("•••"), "{m}");
        // Sans mot qui parle de code, les nombres restent.
        assert_eq!(masquer("Rendez-vous à 1430 salle 2026"), "Rendez-vous à 1430 salle 2026");
    }

    #[test]
    fn resume_du_modele_remis_en_forme() {
        // Ce qu'un petit modèle local a vraiment rendu le 2026-12-07 (liste, introduction).
        let brut = "Voici le résumé de vos notifications :\n\n1. Le téléchargement de **rapport.pdf** est terminé.\n2. Hery propose un rendez-vous demain à 9 h\n- Claude attend une réponse.\n\nPour l'action immédiate, réponds à Hery.";
        let t = nettoyer_resume(brut).unwrap();
        assert_eq!(t, "Le téléchargement de rapport.pdf est terminé. Hery propose un rendez-vous demain à 9 h. Claude attend une réponse. Pour l'action immédiate, réponds à Hery.");
        // Déjà propre : inchangé ; une date en tête de phrase n'est pas un numéro de liste.
        assert_eq!(nettoyer_resume("Hery t'attend à 9 h. Rien d'autre.").unwrap(), "Hery t'attend à 9 h. Rien d'autre.");
        assert_eq!(nettoyer_resume("2026 commence bien.").unwrap(), "2026 commence bien.");
        // Une seule ligne qui finit par deux-points reste (rien d'autre à montrer).
        assert_eq!(nettoyer_resume("Trois messages de Signal :").unwrap(), "Trois messages de Signal :");
        assert!(nettoyer_resume("  \n ").is_none());
        assert!(nettoyer_resume(&"mot ".repeat(300)).is_none());
        assert!(vouvoie("Voici vos notifications.") && vouvoie("Vous devez répondre.") && vouvoie("C'est votre tour"));
        assert!(!vouvoie("Tu dois répondre à Hery, rendez-vous demain.") && !vouvoie("Vosges : neige annoncée."));
    }

    #[test]
    fn file_regroupe_et_resume() {
        crate::lang::regler("fr");
        let mut f = File::default();
        f.recevoir(&n("Signal", "Hery", "Salut"));
        f.recevoir(&n("Signal", "Mamy", "Tu es là ?"));
        f.recevoir(&n("Téléchargements", "fichier.iso", "40 %"));
        f.recevoir(&n("Téléchargements", "fichier.iso", "80 %"));
        f.recevoir(&n("Boutique", "Promo du jour", "flash sale"));
        f.recevoir(&n("Thunderbird", "Hery Rakoto", "Dossier"));
        f.recevoir(&n("Thunderbird", "Mamy Andria", "Facture"));
        f.recevoir(&n("KOrganizer", "Cours", "Dans 15 minutes"));
        assert_eq!(f.autres.len(), 4);
        assert!(f.depuis.is_some());
        let u = f.urgentes(true);
        assert_eq!(u.len(), 2);
        assert_eq!(u[0].kind, Kind::Reminder);
        assert_eq!((u[1].kind, u[1].title.as_str()), (Kind::Mail, "2 nouveaux mails"));
        assert!(f.urgentes.is_empty() && f.depuis.is_none());
        let b = bilan(&f.autres, 10, false).expect("bilan");
        assert_eq!(b.title, "3 notifications en 10 min");
        assert!(b.text.contains("Signal ×2") && b.text.contains("80 %") == false && b.text.contains("fichier.iso"), "{}", b.text);
        assert!(b.text.contains("(1 sans intérêt écartée(s))"), "{}", b.text);
        assert_eq!(b.link.as_deref(), Some(LIEN));
        // Rien que du bruit : pas de bulle.
        assert!(bilan(&[n("Boutique", "Promo", "soldes")], 10, false).is_none());
    }
}

//! Échéances repérées dans les notifications (et les mails) : « Travail à rendre — Nov 30,
//! Tomorrow », « réunion le 1er décembre à 14 h »… L Katta propose d'en faire un rappel, d'un
//! clic, une seule fois par échéance. Tout se lit sur place : rien n'est envoyé à un modèle.
//!
//! Il faut une date ET un mot qui dit qu'il y a quelque chose à faire ou à ne pas manquer (rendre,
//! date limite, réunion, examen, due, meeting…) : une notification qui parle seulement d'un jour
//! (« souvenir de ce jour ») ne donne rien. Le bruit (pubs, mises à jour d'applis du téléphone,
//! économiseur de batterie…) est écarté des résumés de notifications.

use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, NaiveTime, TimeZone, Weekday};

#[derive(Debug, Clone, PartialEq)]
pub struct Echeance {
    /// Ce qu'il y a à faire (titre de la notification, sinon son texte), court.
    pub quoi: String,
    pub jour: NaiveDate,
    pub heure: Option<NaiveTime>,
}

/// Mots qui disent qu'une date compte (français, anglais), comparés en minuscules.
const SIGNAUX: &[&str] = &[
    "rendre", "à remettre", "remise", "date limite", "échéance", "dernier délai", "avant le", "au plus tard", "pour le", "à envoyer", "envoyez", "devoir",
    "travail", "examen", "partiel", "quiz", "évaluation", "soutenance", "réunion", "rendez-vous", "rdv", "inscription", "convocation", "cours", "séance",
    "rappel", "deadline", "due", "submit", "assignment", "exam", "meeting", "appointment", "interview", "entretien", "webinar", "webinaire", "reminder",
    "expire", "expires", "renouveler", "payer", "facture", "paiement",
];

/// Notifications sans intérêt pour un résumé (comparées en minuscules).
const BRUIT: &[&str] = &[
    "updates available",
    "update available",
    "mises à jour disponibles",
    "added 1 game",
    "added a game",
    "tap to launch",
    "pick up where you left off",
    "continue watching",
    "reprendre la lecture",
    "battery saver",
    "économiseur de batterie",
    "still thinking about this day",
    "souvenirs de ce jour",
    "you have a new notification",
    "vous avez une nouvelle notification",
    "that item you loved",
    "still here",
    "% off",
    "promo",
    "soldes",
    "flash sale",
    "limited time",
    "boost speed",
    "black friday",
    "cyber week",
    "cyber monday",
    " deals",
    "2x rewards",
    "icymi",
];

/// Une notification sans intérêt (publicité, mise à jour d'applis du téléphone…) ?
pub fn bruit(titre: &str, texte: &str) -> bool {
    let t = format!("{titre} {texte}").to_lowercase();
    (titre.trim().is_empty() && texte.trim().is_empty()) || BRUIT.iter().any(|b| t.contains(b))
}

const MOIS_FR: [&str; 12] = ["janvier", "fevrier", "mars", "avril", "mai", "juin", "juillet", "aout", "septembre", "octobre", "novembre", "decembre"];
const MOIS_EN: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];

/// Numéro du mois : nom entier (français ou anglais, accents ignorés) ou abrégé (« nov »,
/// « déc. », « janv », « Sept »).
fn mois(mot: &str) -> Option<u32> {
    let m: String = mot.trim_matches(|c: char| !c.is_alphabetic()).to_lowercase().replace(['é', 'è'], "e").replace('û', "u");
    if m.len() < 3 || !m.chars().all(char::is_alphabetic) {
        return None;
    }
    MOIS_FR.iter().chain(MOIS_EN.iter()).position(|n| *n == m || n.starts_with(&m)).map(|i| (i % 12) as u32 + 1)
}

fn jour_du_mois(mot: &str) -> Option<u32> {
    let m = mot.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    let m = m.trim_end_matches("er").trim_end_matches("st").trim_end_matches("nd").trim_end_matches("rd").trim_end_matches("th");
    m.parse::<u32>().ok().filter(|d| (1..=31).contains(d))
}

/// Année d'une date sans année : celle d'aujourd'hui, ou la suivante si elle est passée depuis
/// plus d'un mois (« 5 janvier » lu en décembre).
fn avec_annee(aujourdhui: NaiveDate, m: u32, d: u32) -> Option<NaiveDate> {
    let x = NaiveDate::from_ymd_opt(aujourdhui.year(), m, d)?;
    if x < aujourdhui - Duration::days(31) { NaiveDate::from_ymd_opt(aujourdhui.year() + 1, m, d) } else { Some(x) }
}

fn jour_semaine(mot: &str) -> Option<Weekday> {
    let m = mot.trim_matches(|c: char| !c.is_alphabetic()).to_lowercase();
    let fr = ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"];
    let en = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
    let i = fr.iter().position(|x| *x == m).or_else(|| en.iter().position(|x| *x == m))?;
    Some([Weekday::Mon, Weekday::Tue, Weekday::Wed, Weekday::Thu, Weekday::Fri, Weekday::Sat, Weekday::Sun][i])
}

/// Date du texte : une date écrite en clair (« 5 décembre », « 30/11 ») d'abord, sinon un mot
/// relatif (« demain », « samedi »).
fn date(texte: &str, aujourdhui: NaiveDate) -> Option<NaiveDate> {
    date_passe(texte, aujourdhui, true).or_else(|| date_passe(texte, aujourdhui, false))
}

fn date_passe(texte: &str, aujourdhui: NaiveDate, en_clair: bool) -> Option<NaiveDate> {
    let bas = texte.to_lowercase();
    let mots: Vec<&str> = bas.split(|c: char| c.is_whitespace() || c == ',').filter(|m| !m.is_empty()).collect();
    for (i, m) in mots.iter().enumerate() {
        let propre = m.trim_matches(|c: char| !c.is_alphanumeric() && c != '/' && c != '-' && c != '\'');
        if !en_clair {
            match propre {
                "aujourd'hui" | "aujourd’hui" | "today" | "tonight" => return Some(aujourdhui),
                "demain" | "tomorrow" => return Some(aujourdhui + Duration::days(1)),
                "après-demain" => return Some(aujourdhui + Duration::days(2)),
                _ => {}
            }
            if propre == "ce" && mots.get(i + 1).is_some_and(|s| s.starts_with("soir")) {
                return Some(aujourdhui);
            }
            // « lundi », « vendredi prochain », « on Friday ».
            if let Some(w) = jour_semaine(m) {
                let mut x = aujourdhui + Duration::days(1);
                while x.weekday() != w {
                    x += Duration::days(1);
                }
                return Some(x);
            }
            continue;
        }
        // 30/11, 30/11/2026, 2026-11-30.
        let nums: Vec<&str> = propre.split(['/', '-', '.']).collect();
        if nums.len() >= 2 && nums.iter().all(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())) {
            let v: Vec<u32> = nums.iter().filter_map(|n| n.parse().ok()).collect();
            let d = match v.as_slice() {
                [a, m, d] if *a > 1900 => NaiveDate::from_ymd_opt(*a as i32, *m, *d),
                [d, m, a] if *a > 1900 => NaiveDate::from_ymd_opt(*a as i32, *m, *d),
                [d, m, a] if *a < 100 => NaiveDate::from_ymd_opt(2000 + *a as i32, *m, *d),
                [d, m] if propre.contains('/') => avec_annee(aujourdhui, *m, *d),
                _ => None,
            };
            if d.is_some() {
                return d;
            }
        }
        // « 30 novembre », « 1er décembre », « 30 Nov ».
        if let (Some(d), Some(mo)) = (jour_du_mois(m), mots.get(i + 1).and_then(|s| mois(s))) {
            return avec_annee(aujourdhui, mo, d);
        }
        // « Nov 30 », « November 30th ».
        if let (Some(mo), Some(d)) = (mois(m), mots.get(i + 1).and_then(|s| jour_du_mois(s))) {
            if m.chars().all(char::is_alphabetic) {
                return avec_annee(aujourdhui, mo, d);
            }
        }
    }
    None
}

/// Heure lisible : « 14h », « 14 h 30 », « 14:30 », « 2 pm », « 2:30 PM ».
fn heure(texte: &str) -> Option<NaiveTime> {
    let bas = texte.to_lowercase().replace(" h ", "h").replace(" h", "h");
    let mots: Vec<&str> = bas.split(|c: char| c.is_whitespace() || c == ',').filter(|m| !m.is_empty()).collect();
    for (i, m) in mots.iter().enumerate() {
        let m = m.trim_matches(|c: char| !c.is_alphanumeric() && c != ':');
        let pm = mots.get(i + 1).is_some_and(|s| s.starts_with("pm")) || m.ends_with("pm");
        let am = mots.get(i + 1).is_some_and(|s| s.starts_with("am")) || m.ends_with("am");
        let m = m.trim_end_matches("pm").trim_end_matches("am");
        let (h, mi) = if let Some((h, mi)) = m.split_once('h') {
            (h, if mi.is_empty() { "0" } else { mi })
        } else if let Some((h, mi)) = m.split_once(':') {
            (h, mi)
        } else if am || pm {
            (m, "0")
        } else {
            continue;
        };
        let (Ok(mut h), Ok(mi)) = (h.parse::<u32>(), mi.parse::<u32>()) else { continue };
        if pm && h < 12 {
            h += 12;
        }
        if let Some(t) = NaiveTime::from_hms_opt(h, mi, 0) {
            return Some(t);
        }
    }
    None
}

/// Une échéance dans cette notification ? Seulement à venir (aujourd'hui compris), dans les
/// quatre mois.
pub fn detecter(titre: &str, texte: &str, maintenant: DateTime<Local>) -> Option<Echeance> {
    if bruit(titre, texte) {
        return None;
    }
    let tout = format!("{titre} — {texte}");
    let bas = tout.to_lowercase();
    if !SIGNAUX.iter().any(|s| bas.contains(s)) {
        return None;
    }
    let aujourdhui = maintenant.date_naive();
    let jour = date(&tout, aujourdhui)?;
    if jour < aujourdhui || jour > aujourdhui + Duration::days(120) {
        return None;
    }
    let quoi = if titre.trim().chars().count() >= 4 { titre.trim() } else { texte.trim() };
    let quoi: String = quoi.lines().next().unwrap_or("").chars().take(100).collect();
    Some(Echeance { quoi, jour, heure: heure(&tout) })
}

/// Expéditeurs publicitaires : leurs « offre valable jusqu'à demain » ne sont pas des échéances.
const EXPEDITEURS_PUB: &[&str] = &["newsletter", "marketing", "promo", "deals", "offers", "offres", "shop", "store", "aliexpress", "amazon", "jobalerts", "news@", "info@", "hello@"];

/// Expéditeurs scolaires ou administratifs : leurs envois en masse (Pronote, université, ENT,
/// Moodle…) gardent leurs échéances.
const INSTITUTIONS: &[&str] = &["education", "edu", "univ", "ac-", "gouv", "pronote", "ent.", "moodle", "classroom", "ecole", "lycee", "college", "school"];

/// Une échéance dans un mail (expéditeur, objet, début du texte) ? `masse` : envoi en masse
/// (désinscription en un clic, `List-Unsubscribe-Post`) : seulement d'une institution.
pub fn depuis_mail(de: &str, sujet: &str, corps: &str, masse: bool, maintenant: DateTime<Local>) -> Option<Echeance> {
    let d = de.to_lowercase();
    let domaine = d.rsplit('@').next().unwrap_or("");
    if EXPEDITEURS_PUB.iter().any(|p| d.contains(p)) || masse && !INSTITUTIONS.iter().any(|i| domaine.contains(i)) {
        return None;
    }
    let debut: String = corps.chars().take(800).collect();
    detecter(sujet, &debut, maintenant).map(|e| Echeance { quoi: if sujet.trim().is_empty() { e.quoi } else { sujet.trim().chars().take(100).collect() }, ..e })
}

/// Quand le rappeler : une heure avant si l'heure est connue ; sinon la veille à 18 h, ou le
/// jour même à 8 h ; jamais dans le passé (dans 30 minutes au plus tôt).
pub fn quand_rappeler(e: &Echeance, maintenant: DateTime<Local>) -> DateTime<Local> {
    let local = |d: NaiveDate, h: u32| Local.from_local_datetime(&d.and_hms_opt(h, 0, 0).unwrap_or_default()).single();
    let au_plus_tot = maintenant + Duration::minutes(30);
    let candidats: Vec<DateTime<Local>> = match e.heure {
        Some(t) => Local.from_local_datetime(&e.jour.and_time(t)).single().map(|x| x - Duration::hours(1)).into_iter().collect(),
        None => [local(e.jour - Duration::days(1), 18), local(e.jour, 8)].into_iter().flatten().collect(),
    };
    candidats.into_iter().find(|c| *c >= au_plus_tot).unwrap_or(au_plus_tot)
}

/// Texte du rappel.
pub fn texte_rappel(e: &Echeance) -> String {
    let j = e.jour.format("%d/%m").to_string();
    match e.heure {
        Some(h) => t!("{} — le {} à {}", e.quoi, j, h.format("%H:%M")).to_string(),
        None => t!("{} — le {}", e.quoi, j).to_string(),
    }
}

/// Déjà proposée ? (une seule fois par échéance, même si la notification revient).
pub fn deja_proposee(e: &Echeance) -> bool {
    let cle = format!("{}|{}", e.jour, e.quoi.to_lowercase());
    let f = crate::paths::data_dir().join("echeances.json");
    let mut l: Vec<String> = std::fs::read_to_string(&f).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    if l.contains(&cle) {
        return true;
    }
    l.insert(0, cle);
    l.truncate(300);
    if let Ok(s) = serde_json::to_string(&l) {
        let _ = crate::paths::write_private(&f, s.as_bytes());
    }
    false
}

/// Lien porté par la bulle : « echeance:<quand RFC 3339>|<texte du rappel> ».
pub fn lien(e: &Echeance, maintenant: DateTime<Local>) -> String {
    format!("echeance:{}|{}", quand_rappeler(e, maintenant).to_rfc3339(), texte_rappel(e))
}

pub fn lire_lien(l: &str) -> Option<(DateTime<Local>, String)> {
    let (q, t) = l.strip_prefix("echeance:")?.split_once('|')?;
    Some((DateTime::parse_from_rfc3339(q).ok()?.with_timezone(&Local), t.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn le(y: i32, m: u32, d: u32, h: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(y, m, d, h, 0, 0).single().unwrap()
    }

    #[test]
    fn finds_deadlines_in_real_notifications() {
        let n = le(2026, 11, 28, 23);
        // Vue chez Antsa (KDE Connect, Google Classroom) : le titre est le travail.
        let e = detecter("UE2 Pédagogie 2 - Travail intermédiaire temps 2", "Nov 30, Tomorrow", n).unwrap();
        assert_eq!(e.jour, NaiveDate::from_ymd_opt(2026, 11, 30).unwrap());
        assert_eq!(e.quoi, "UE2 Pédagogie 2 - Travail intermédiaire temps 2");
        let e = detecter("Unicaen", "Pour le 1er décembre, envoyez au tuteur la version finale", n).unwrap();
        assert_eq!(e.jour, NaiveDate::from_ymd_opt(2026, 12, 1).unwrap());
        let e = detecter("Réunion pédagogique", "Mardi à 14h30, salle B12", n).unwrap();
        assert_eq!((e.jour, e.heure), (NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(), NaiveTime::from_hms_opt(14, 30, 0)));
        let e = detecter("Exam reminder", "Your exam is on 05/12 at 9:00 AM", n).unwrap();
        assert_eq!((e.jour, e.heure), (NaiveDate::from_ymd_opt(2026, 12, 5).unwrap(), NaiveTime::from_hms_opt(9, 0, 0)));
        let e = detecter("Inscription", "Date limite : 15 janvier", n).unwrap();
        assert_eq!(e.jour, NaiveDate::from_ymd_opt(2027, 1, 15).unwrap(), "janvier lu en novembre : l'an prochain");
    }

    #[test]
    fn ignores_dates_without_anything_to_do_and_noise() {
        let n = le(2026, 11, 28, 23);
        assert!(detecter("Still thinking about this day", "C'était fun !", n).is_none());
        assert!(detecter("Telegram", "On se voit demain ?", n).is_none(), "pas de mot d'échéance");
        assert!(detecter("2 updates available", "Android Switch and Google News", n).is_none());
        assert!(detecter("Devoir", "rendu le 3 novembre", n).is_none(), "passée");
        assert!(bruit("Added 1 game", "Tap to launch & boost speed"));
        assert!(bruit("Turned on Battery saver", "Turn off when device is 50% or fully charged"));
        assert!(bruit("That item you loved? Still here", "New mail from AliExpress"));
        assert!(!bruit("Tablette du salon", "Missed call from Hervé"));
        assert!(bruit("Last Chance: Black Friday Deals on Amazon End Tomorrow", ""));
        assert!(detecter("Last Chance: Black Friday Deals on Amazon End Tomorrow", "Due tomorrow", le(2026, 11, 28, 9)).is_none(), "une pub n'est pas une échéance");
        assert!(!bruit("UE2 Pédagogie 2 - Travail intermédiaire temps 2", "Nov 30, Tomorrow"));
    }

    #[test]
    fn deadlines_in_mails_but_not_in_ads() {
        let n = le(2026, 11, 28, 10);
        let e = depuis_mail("Tuteur Unicaen <tuteur@unicaen.fr>", "Travail intermédiaire", "Bonjour, merci de rendre votre travail avant le 1er décembre.", false, n).unwrap();
        assert_eq!((e.quoi.as_str(), e.jour), ("Travail intermédiaire", NaiveDate::from_ymd_opt(2026, 12, 1).unwrap()));
        assert!(depuis_mail("AliExpress <ae-edit@selections.aliexpress.com>", "Offre", "Paiement à régler avant demain !", false, n).is_none());
        assert!(depuis_mail("Shop <deals@exemple.com>", "Votre panier", "expire demain", false, n).is_none());
        // Envoi en masse : une publicité non, Pronote oui.
        assert!(depuis_mail("Cloudflare <events@em1.cloudflare.com>", "Join us", "Register before December 1", true, n).is_none());
        assert!(depuis_mail("Pronote <noreply@index-education.net>", "Devoir à rendre", "Devoir de maths à rendre pour le 3 décembre", true, n).is_some());
        // Une date en clair l'emporte sur un jour de la semaine.
        let e = depuis_mail("Collègue <x@gmail.com>", "Devoir en commun en 3e du samedi 5 décembre", "", false, n).unwrap();
        assert_eq!(e.jour, NaiveDate::from_ymd_opt(2026, 12, 5).unwrap());
    }

    #[test]
    fn reminds_at_a_sensible_time() {
        let e = Echeance { quoi: "Travail".into(), jour: NaiveDate::from_ymd_opt(2026, 11, 30).unwrap(), heure: None };
        // La veille à 18 h si possible.
        assert_eq!(quand_rappeler(&e, le(2026, 11, 28, 23)), le(2026, 11, 29, 18));
        // Trop tard pour la veille : le jour même à 8 h.
        assert_eq!(quand_rappeler(&e, le(2026, 11, 29, 20)), le(2026, 11, 30, 8));
        // Le jour même après 8 h : dans 30 minutes.
        assert_eq!(quand_rappeler(&e, le(2026, 11, 30, 10)), le(2026, 11, 30, 10) + Duration::minutes(30));
        let e = Echeance { heure: NaiveTime::from_hms_opt(14, 30, 0), ..e };
        assert_eq!(quand_rappeler(&e, le(2026, 11, 28, 23)), Local.with_ymd_and_hms(2026, 11, 30, 13, 30, 0).single().unwrap());
        let l = lien(&e, le(2026, 11, 28, 23));
        let (q, t) = lire_lien(&l).unwrap();
        assert_eq!(q, Local.with_ymd_and_hms(2026, 11, 30, 13, 30, 0).single().unwrap());
        assert!(t.contains("Travail") && t.contains("30/11") && t.contains("14:30"));
    }
}

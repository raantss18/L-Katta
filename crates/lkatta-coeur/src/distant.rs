//! Liaison, côté de celui qui demande (bureau et Android) : état de l'appairage et erreurs dans
//! la langue de la personne, question posée au maki d'un appareil lié et relais de ses étapes et
//! de ses demandes d'accord jusqu'à la réponse finie. Le protocole vit dans `lkatta-liaison`.

use std::time::{Duration, Instant};

use lkatta_liaison::{Canal, Erreur, Flux};
use serde_json::{Value, json};

use crate::brain::{Event, Host, Mode};
use crate::fils::Cote;

/// Silence le plus long accepté pendant une réponse (un modèle local lent, une recherche).
pub const SILENCE: Duration = Duration::from_secs(if cfg!(test) { 10 } else { 10 * 60 });

/// « 10/12 14:05 » (heure locale) d'une date RFC 3339 (`Appareil::vu`), sinon rien.
pub fn vu_le(date: &str) -> Option<String> {
    chrono::DateTime::parse_from_rfc3339(date).ok().map(|d| d.with_timezone(&chrono::Local).format("%d/%m %H:%M").to_string())
}

/// Heure d'un instant (secondes depuis 1970), à l'heure d'ici : « 18:42 » aujourd'hui, sinon
/// « 11/12 18:42 ».
pub fn heure_de(secs: i64) -> String {
    use chrono::TimeZone;
    let Some(d) = chrono::Local.timestamp_opt(secs, 0).single() else { return String::new() };
    let aujourd_hui = d.date_naive() == chrono::Local::now().date_naive();
    d.format(if aujourd_hui { "%H:%M" } else { "%d/%m %H:%M" }).to_string()
}

/// Texte court, secrets masqués.
pub fn couper(t: &str, n: usize) -> String {
    let t = crate::souvenirs::masquer(t.trim());
    if t.chars().count() <= n {
        return t;
    }
    let mut c: String = t.chars().take(n.saturating_sub(1)).collect();
    c.push('…');
    c
}

/// Erreur du protocole dans la langue de la personne. Le crate ne connaît que le français
/// (`Display`) : chaque cas reprend ici le même texte, par `t!`.
pub fn traduire(e: &Erreur) -> String {
    match e {
        Erreur::TropAncien => t!("l'autre appareil a une version trop ancienne de L Katta (échange post-quantique absent)").into(),
        Erreur::PoigneeRefusee => t!("poignée de main refusée (code ou clé incorrects)").into(),
        Erreur::Retire => t!("cet appareil a été retiré").into(),
        Erreur::Inconnu(qui) => t!("aucun appareil lié ne s'appelle « {} »", qui),
        Erreur::InvitationExpiree => t!("invitation expirée : recommence").into(),
        Erreur::EcouteImpossible(e) => t!("impossible d'écouter ({})", e),
        Erreur::Injoignable { qui, cause } => t!("{} injoignable ({})", qui, cause),
        Erreur::ARelier(nom) => t!("« {} » a été lié avec une version plus ancienne : retire-le puis relie-le, sur les deux appareils", nom),
        Erreur::De { nom, cause } => t!("{} : {}", nom, traduire(cause)),
        Erreur::Refuse { nom, cause } => t!("{} refuse la connexion (retiré de ses appareils liés ?) : {}", nom, traduire(cause)),
        Erreur::CleDifferente(nom) => t!("{} ne présente pas la clé notée à l'appairage : connexion refusée", nom),
        Erreur::CleQr => t!("la clé de l'autre appareil ne correspond pas au code QR : appairage refusé").into(),
        Erreur::Engagement => t!("l'autre appareil n'a pas tenu son engagement : appairage refusé").into(),
        Erreur::AnnuleIci => t!("appairage annulé ici").into(),
        Erreur::RefuseSur(nom) => t!("appairage refusé sur « {} »", nom),
        Erreur::AdresseInconnue(a) => t!("adresse inconnue : {}", a),
        Erreur::Autre(e) => e.clone(),
    }
}

/// État de l'appairage, comme celui du crate ; l'échec porte son texte déjà traduit.
#[derive(Debug, Clone, PartialEq)]
pub enum Etat {
    Rien,
    /// Invitation ouverte : code à donner à l'autre appareil (et texte du code QR).
    Invitation { code: String, qr: String, expire: Instant },
    /// Connexion en cours avec l'autre appareil.
    Connexion,
    /// Comparer ce code avec celui de l'autre appareil, puis confirmer.
    Verifier { nom: String, code: String },
    /// En attente de la confirmation de l'autre appareil.
    AttenteAutre { nom: String },
    Lie { nom: String },
    Echec(String),
}

impl From<lkatta_liaison::Etat> for Etat {
    fn from(e: lkatta_liaison::Etat) -> Etat {
        use lkatta_liaison::Etat as E;
        match e {
            E::Rien => Etat::Rien,
            E::Invitation { code, qr, expire } => Etat::Invitation { code, qr, expire },
            E::Connexion => Etat::Connexion,
            E::Verifier { nom, code } => Etat::Verifier { nom, code },
            E::AttenteAutre { nom } => Etat::AttenteAutre { nom },
            E::Lie { nom } => Etat::Lie { nom },
            E::Echec(e) => Etat::Echec(traduire(&e)),
        }
    }
}

impl From<Etat> for lkatta_liaison::Etat {
    fn from(e: Etat) -> lkatta_liaison::Etat {
        use lkatta_liaison::Etat as E;
        match e {
            Etat::Rien => E::Rien,
            Etat::Invitation { code, qr, expire } => E::Invitation { code, qr, expire },
            Etat::Connexion => E::Connexion,
            Etat::Verifier { nom, code } => E::Verifier { nom, code },
            Etat::AttenteAutre { nom } => E::AttenteAutre { nom },
            Etat::Lie { nom } => E::Lie { nom },
            Etat::Echec(m) => E::Echec(Erreur::Autre(m)),
        }
    }
}

/// Ce qui part avec la question : les derniers échanges (texte seulement), le côté et le mode.
pub fn demande(historique: &[Value], cote: Cote, mode: Mode) -> Value {
    let mut h: Vec<Value> = historique
        .iter()
        .filter(|m| (m["role"] == "user" || m["role"] == "assistant") && m["content"].as_str().is_some_and(|c| !c.trim().is_empty()))
        .map(|m| json!({"role": m["role"], "content": m["content"]}))
        .collect();
    if h.len() > 16 {
        h.drain(..h.len() - 16);
    }
    let cote = if cote == Cote::Code { "code" } else { "discussion" };
    let mode = match mode {
        Mode::Recherche => "recherche",
        Mode::Agent => "agent",
        Mode::Discussion => "discussion",
    };
    json!({"type": "demande", "historique": h, "cote": cote, "mode": mode})
}

/// Pose une question sur un canal déjà ouvert avec l'appareil `nom` : ses étapes et ses demandes
/// d'accord arrivent à `host`, sa réponse finie est rendue. `terminal` : une commande va
/// s'ouvrir dans le terminal de sa bulle (le bureau l'affiche ; Android pas encore).
pub fn demander<F: Flux>(c: &mut Canal<F>, nom: &str, demande: &Value, host: &mut dyn Host, terminal: &dyn Fn()) -> Result<String, String> {
    let parti = || t!("« {} » ne répond plus.", nom).to_string();
    c.delai(Some(SILENCE + Duration::from_secs(30)));
    c.envoyer(demande).map_err(|e| traduire(&e))?;
    loop {
        let m = c.recevoir().map_err(|_| parti())?;
        if crate::demandes::arrete() {
            return Err(crate::demandes::ARRETE.into());
        }
        match m["type"].as_str() {
            Some("etape") if m["genre"] == "terminal" => terminal(),
            Some("etape") if m["genre"] == "moteur" => host.event(Event::Engine(format!("{} · {}", nom, couper(m["texte"].as_str().unwrap_or(""), 80)))),
            Some("etape") => host.event(Event::Tool("distant".into(), format!("{} : {}", nom, couper(m["texte"].as_str().unwrap_or(""), 200)))),
            Some("accord?") => {
                let q = couper(m["question"].as_str().unwrap_or(""), 600);
                let oui = host.confirm(&t!("Le maki de « {} » demande : {}", nom, q));
                c.envoyer(&json!({"type": "accord", "oui": oui})).map_err(|_| parti())?;
            }
            Some("reponse") => return Ok(m["texte"].as_str().unwrap_or("").to_string()),
            Some("erreur") => return Err(t!("« {} » : {}", nom, m["texte"].as_str().unwrap_or("")).to_string()),
            Some("refus") => return Err(t!("Le maki de « {} » ne répond pas aux appareils liés (Réglages → Appareils, là-bas).", nom).into()),
            Some("occupe") => return Err(t!("Le maki de « {} » répond déjà à une autre question d'un appareil lié ; réessaie dans un moment.", nom).into()),
            _ => return Err(t!("« {} » ne connaît pas encore cette demande (mets L Katta à jour là-bas).", nom).into()),
        }
    }
}

/// Va chercher sur un ordinateur lié les notifications gardées pour cet appareil (une tablette
/// n'écoute pas : elle relève), puis dit lesquelles sont arrivées, pour qu'il les oublie.
pub fn relever<F: Flux>(c: &mut Canal<F>, nom: &str) -> Result<Vec<lkatta_liaison::Notif>, String> {
    c.delai(Some(Duration::from_secs(15)));
    c.envoyer(&json!({"type": "releve"})).map_err(|e| traduire(&e))?;
    let r = c.recevoir().map_err(|e| traduire(&e))?;
    if r["type"] != "notifs" {
        return Err(t!("« {} » ne connaît pas encore cette demande (mets L Katta à jour là-bas).", nom).into());
    }
    let liste: Vec<lkatta_liaison::Notif> = serde_json::from_value(r["liste"].clone()).unwrap_or_default();
    let ids: Vec<&str> = liste.iter().map(|n| n.id.as_str()).collect();
    c.envoyer(&json!({"type": "recu", "ids": ids})).map_err(|e| traduire(&e))?;
    Ok(liste)
}

/// Silence le plus long d'un canal de veille : l'ordinateur bat toutes les 2 minutes ; au-delà,
/// il est parti (veille, réseau coupé) et la tablette se reconnecte.
pub const MUET: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 330 });

/// Garde un canal de veille ouvert avec un ordinateur lié (bloc A3) : `signal` à chaque fois
/// que quelque chose nouveau attend cet appareil. Rend quand le canal tombe ou quand
/// `continuer` dit non (relu à chaque message, au moins toutes les 2 minutes).
pub fn veiller<F: Flux>(c: &mut Canal<F>, signal: &dyn Fn(), continuer: &dyn Fn() -> bool) -> Result<(), String> {
    c.delai(Some(MUET));
    c.envoyer(&json!({"type": "veille"})).map_err(|e| traduire(&e))?;
    loop {
        let m = c.recevoir().map_err(|e| traduire(&e))?;
        if !continuer() {
            return Ok(());
        }
        match m["type"].as_str() {
            Some("signal") => signal(),
            Some("battement") => {}
            // Un ordinateur trop ancien ne connaît pas la veille : le relevé régulier suffit.
            _ => return Err("veille inconnue là-bas".into()),
        }
    }
}

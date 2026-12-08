//! Administration à distance (docs/ADMIN.md) : voir et agir sur un ordinateur lié, par le canal
//! chiffré de la liaison. Tableau de bord, ronde du maki, réveil par le réseau.
//!
//! Règles : l'accord (Oui / Non) est donné sur l'appareil qui demande ; l'ordinateur qui exécute
//! refait tous les contrôles (réglage `[liaison] administration`, validation de l'action, règles
//! strictes), note l'action dans le journal de la liaison et la montre à l'écran. Les droits
//! d'administrateur passent par le terminal partagé : le mot de passe se tape sur l'appareil où
//! l'on est, il n'est jamais gardé.

use crate::admin::{self, Action, Suite};
use crate::liaison::{self, Liaison};
use lkatta_liaison::Appareil;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// Ce qu'un appareil lié peut faire ici (`[liaison] administration`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Niveau {
    Non,
    Voir,
    Agir,
}

impl Niveau {
    pub fn lire(s: &str) -> Niveau {
        match s.trim().to_lowercase().as_str() {
            "non" | "no" | "off" | "false" => Niveau::Non,
            "voir" | "view" => Niveau::Voir,
            _ => Niveau::Agir,
        }
    }
}

// --- Côté de l'ordinateur administré ---------------------------------------------------------

/// Cartes réseau physiques (nom, adresse MAC) : pour le réveil par le réseau depuis un autre appareil.
pub fn cartes(sys: &Path) -> Vec<Value> {
    let mut v = vec![];
    let Ok(d) = std::fs::read_dir(sys) else { return v };
    let mut noms: Vec<PathBuf> = d.flatten().map(|e| e.path()).collect();
    noms.sort();
    for p in noms {
        // Une carte physique a un périphérique ; ni boucle locale, ni tunnel, ni pont.
        if !p.join("device").exists() {
            continue;
        }
        let Ok(mac) = std::fs::read_to_string(p.join("address")) else { continue };
        let mac = mac.trim().to_lowercase();
        if mac_valide(&mac).is_some() && mac != "00:00:00:00:00:00" {
            v.push(json!({"nom": p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), "mac": mac}));
        }
    }
    v
}

/// Réponse à un message `admin` d'un appareil lié. `faire` exécute l'action (injectable : les
/// essais ne touchent pas la machine) ; `refus_regles` applique les règles strictes d'ici.
pub fn servir(l: &Liaison, de: &str, m: &Value, niveau: Niveau, refus_regles: &dyn Fn(&Action) -> Option<String>, faire: &dyn Fn(&Action) -> Result<Suite, String>) -> Value {
    let refus = |raison: String| json!({"type": "refus", "raison": raison});
    if niveau == Niveau::Non {
        return refus(t!("l'administration à distance est coupée sur « {} » (Réglages → Appareils)", l.nom));
    }
    if let Some(d) = m.get("voir") {
        let mut vue = admin::voir(d);
        if d["quoi"] == "etat" {
            vue["cartes"] = json!(cartes(Path::new("/sys/class/net")));
            vue["version"] = json!(env!("CARGO_PKG_VERSION"));
        }
        return json!({"type": "admin", "vue": vue});
    }
    let Some(a) = m.get("agir") else { return json!({"type": "inconnu"}) };
    if niveau != Niveau::Agir {
        return refus(t!("« {} » laisse seulement voir son état : agir à distance y est coupé (Réglages → Appareils)", l.nom));
    }
    // Tous les contrôles sont refaits ici : l'appareil qui demande n'est pas cru sur parole.
    let action = match Action::depuis(a) {
        Ok(a) => a,
        Err(e) => return refus(e),
    };
    if let Some(e) = refus_regles(&action) {
        l.noter(&format!("{de} : action refusée par les règles ({})", action.commande().ligne()));
        return refus(e);
    }
    let quoi = action.decrire();
    l.noter(&format!("{de} : {}", action.commande().ligne()));
    liaison::avertir(liaison::Avis::Admin(de.to_string(), quoi));
    match faire(&action) {
        Ok(Suite::Fait(t)) | Ok(Suite::Fenetre(t)) => json!({"type": "admin", "fait": t}),
        // Droits d'administrateur : la commande attend dans le terminal de la bulle d'ici, que
        // l'appareil qui demande suit (terminal partagé) pour y taper le mot de passe.
        Ok(Suite::Terminal(_)) => json!({"type": "admin", "terminal": true}),
        Err(e) => {
            l.noter(&format!("{de} : échec ({e})"));
            refus(e)
        }
    }
}

/// Règles strictes de cet ordinateur, appliquées à une action venue d'un appareil lié.
pub fn refus_des_regles(a: &Action) -> Option<String> {
    let regles = crate::regles::load();
    let c = a.commande();
    if let Some(e) = regles.command_refusal(&c.ligne()) {
        return Some(e);
    }
    if c.racine {
        if let Err(e) = regles.tool_allowed("terminal_executer") {
            return Some(e);
        }
        if !crate::config::Config::load().liaison.terminal {
            return Some(t!("cette action demande le mot de passe d'administrateur, et le terminal partagé est coupé sur cet ordinateur").to_string());
        }
    }
    None
}

// --- Côté de l'appareil qui demande ----------------------------------------------------------

fn appareil(nom: &str) -> Result<(Arc<Liaison>, Appareil), String> {
    let l = liaison::locale()?;
    let n = nom.trim().to_lowercase();
    let tous = l.appareils();
    // Nom exact, sinon début du nom (« portable » pour « portable-salon ») s'il n'y en a qu'un.
    let a = tous.iter().find(|a| a.nom.to_lowercase() == n).cloned().or_else(|| {
        let v: Vec<&Appareil> = tous.iter().filter(|a| !n.is_empty() && a.nom.to_lowercase().starts_with(&n)).collect();
        (v.len() == 1).then(|| v[0].clone())
    });
    a.map(|a| (l, a)).ok_or_else(|| t!("aucun appareil lié ne s'appelle « {} »", nom.trim()).to_string())
}

fn echanger(l: &Liaison, a: &Appareil, m: &Value, attente: Duration) -> Result<Value, String> {
    let mut c = l.connecter(a)?;
    c.delai(Some(attente));
    c.envoyer(m)?;
    let r = c.recevoir().map_err(|_| t!("« {} » n'a pas répondu à temps", a.nom).to_string())?;
    match r["type"].as_str() {
        Some("admin") => Ok(r),
        Some("refus") => Err(r["raison"].as_str().unwrap_or("refusé").to_string()),
        // Version d'avant l'administration à distance.
        _ => Err(t!("« {} » ne sait pas encore faire ça : mets-y L Katta à jour", a.nom).to_string()),
    }
}

fn voir_de(l: &Liaison, a: &Appareil, demande: &Value) -> Result<Value, String> {
    let mut r = echanger(l, a, &json!({"type": "admin", "voir": demande}), Duration::from_secs(25))?;
    let vue = r["vue"].take();
    if demande["quoi"] == "etat" {
        garder_cartes(l.dossier(), &a.nom, &vue["cartes"]);
    }
    Ok(vue)
}

/// Une vue (`etat`, `services`, `journal`, `processus`) d'un appareil lié.
pub fn voir_sur(nom: &str, demande: &Value) -> Result<Value, String> {
    let (l, a) = appareil(nom)?;
    voir_de(&l, &a, demande)
}

/// La même, en texte lisible, précédée du nom de l'appareil.
pub fn texte_sur(nom: &str, demande: &Value) -> String {
    match appareil(nom).and_then(|(l, a)| voir_de(&l, &a, demande).map(|v| (a.nom, v))) {
        Ok((n, v)) => format!("**{}**\n{}", n, admin::texte(&v)),
        Err(e) => e,
    }
}

/// Phrase de la question Oui / Non pour une action demandée à un autre appareil. L'action n'est
/// pas validée ici (services et processus sont ceux de l'autre ordinateur) : lui seul juge.
pub fn question(nom: &str, action: &Value) -> Result<String, String> {
    let (_, a) = appareil(nom)?;
    let act: Action = serde_json::from_value(action.clone()).map_err(|e| t!("action incomprise : {}", e))?;
    Ok(t!("Sur « {} » : {}", a.nom, act.decrire()))
}

/// Fait l'action sur l'appareil lié (l'accord a été donné ici). Si elle demande les droits
/// d'administrateur, son terminal s'ouvre ici pour y taper le mot de passe.
pub fn agir_sur(nom: &str, action: &Value) -> Result<String, String> {
    let (l, a) = appareil(nom)?;
    let r = echanger(&l, &a, &json!({"type": "admin", "agir": action}), Duration::from_secs(40))?;
    if r["terminal"] == true {
        let n = a.nom.clone();
        std::thread::spawn(move || {
            let _ = liaison::suivre_terminal(&n, true);
        });
        return Ok(t!("C'est lancé sur « {} » : la commande attend ton mot de passe dans son terminal, qui s'ouvre ici.", a.nom));
    }
    Ok(t!("Fait sur « {} » : {}", a.nom, r["fait"].as_str().unwrap_or("")))
}

// --- Tableau de bord -------------------------------------------------------------------------

/// Une ligne d'état courte : « processeur 12 % · mémoire 5,1/31 Go · / 71 % · 54 °C ».
pub fn ligne_etat(e: &Value) -> String {
    let mut p = vec![];
    if let Some(c) = e["cpu_pc"].as_f64() {
        p.push(t!("processeur {} %", c.round() as i64));
    }
    if let (Some(u), Some(tot)) = (e["memoire"]["utilise_mo"].as_f64(), e["memoire"]["total_mo"].as_f64()) {
        p.push(t!("mémoire {}/{} Go", format!("{:.1}", u / 1024.0), format!("{:.0}", tot / 1024.0)));
    }
    for d in e["disques"].as_array().into_iter().flatten().take(3) {
        if let (Some(m), Some(pc)) = (d["montage"].as_str(), d["pc"].as_f64()) {
            p.push(format!("{m} {} %", pc.round() as i64));
        }
    }
    if let Some(t) = e["temperatures"].as_array().into_iter().flatten().filter_map(|t| t["c"].as_f64()).fold(None, |m: Option<f64>, c| Some(m.map_or(c, |m| m.max(c)))) {
        p.push(format!("{} °C", t.round() as i64));
    }
    if let Some(b) = e["batterie"]["pc"].as_f64() {
        p.push(t!("batterie {} %", b.round() as i64));
    }
    if let Some(n) = e["maj"].as_u64().filter(|n| *n > 0) {
        p.push(t!("{} mises à jour", n));
    }
    if e["redemarrer"] == true {
        p.push(t!("à redémarrer").to_string());
    }
    p.join(" · ")
}

/// Services en panne (systemd) et services web tombés, par leur nom.
pub fn pannes(s: &Value) -> Vec<String> {
    let mut v = vec![];
    for portee in ["systeme", "utilisateur"] {
        for u in s[portee]["services"].as_array().into_iter().flatten() {
            if u["etat"] == "failed" {
                v.push(u["nom"].as_str().unwrap_or("?").to_string());
            }
        }
    }
    for cle in ["web", "sampana"] {
        for w in s[cle].as_array().into_iter().flatten() {
            if w["etat"] == "down" {
                v.push(w["nom"].as_str().unwrap_or("?").to_string());
            }
        }
    }
    v
}

fn bloc(nom: &str, ici: bool, etat: Result<Value, String>, services: Result<Value, String>) -> String {
    let titre = if ici { t!("**{}** (ici)", nom) } else { format!("**{nom}**") };
    let e = match etat {
        Ok(e) => e,
        Err(err) => return format!("{titre} — {}\n  {err}", t!("hors ligne ou injoignable")),
    };
    let mut t = format!("{titre} — {}", ligne_etat(&e));
    if let Ok(s) = services {
        let p = pannes(&s);
        t.push_str(&if p.is_empty() { format!("\n  {}", t!("Services : rien en panne.")) } else { format!("\n  {}", t!("En panne : {}.", p.join(", "))) });
    }
    t
}

/// Tableau de bord : cet ordinateur et chaque appareil lié, interrogés en même temps.
pub fn tableau() -> String {
    let ici = liaison::nom_machine();
    let appareils: Vec<Appareil> = liaison::deja().or_else(|| liaison::locale().ok()).map(|l| l.appareils()).unwrap_or_default();
    let fils: Vec<_> = appareils
        .iter()
        .map(|a| {
            let nom = a.nom.clone();
            std::thread::spawn(move || {
                let e = voir_sur(&nom, &json!({"quoi": "etat"}));
                let s = if e.is_ok() { voir_sur(&nom, &json!({"quoi": "services"})) } else { Err(String::new()) };
                (e, s)
            })
        })
        .collect();
    let mut blocs = vec![bloc(&ici, true, Ok(admin::voir(&json!({"quoi": "etat"}))), Ok(admin::voir(&json!({"quoi": "services"}))))];
    for (a, f) in appareils.iter().zip(fils) {
        let (e, s) = f.join().unwrap_or((Err("?".into()), Err(String::new())));
        blocs.push(bloc(&a.nom, false, e, s));
    }
    if appareils.is_empty() {
        blocs.push(t!("Aucun appareil lié : Réglages → Appareils pour en lier un.").to_string());
    } else {
        blocs.push(t!("Pour le détail : /etat, /services, /journal ou /processus suivi du nom de l'appareil. Pour agir, demande-le-moi (« relance tel service sur {} »).", appareils[0].nom));
    }
    blocs.join("\n\n")
}

// --- Ronde du maki ---------------------------------------------------------------------------

/// Ce que la ronde sait d'un appareil (gardé dans `liaison/ronde.json`).
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Vu {
    /// Dernière réponse (secondes Unix), et l'absence déjà signalée.
    pub en_ligne: i64,
    pub absence_dite: bool,
    /// Soucis déjà signalés (« disque:/ », « service:nom », « chaud »).
    pub dits: Vec<String>,
}

/// Absence signalée après ce délai (un ordinateur éteint la nuit n'est pas une panne).
pub const ABSENCE: i64 = 36 * 3600;

/// Ce qu'il faut dire après une visite : compare ce qui est vu à ce qui a déjà été dit, et met la
/// mémoire à jour. Chaque souci n'est dit qu'une fois, et oublié quand il a disparu.
pub fn constats(nom: &str, vu: &mut Vu, visite: Result<(&Value, &Value), ()>, maintenant: i64) -> Vec<(String, String)> {
    let mut v = vec![];
    let Ok((etat, services)) = visite else {
        if vu.en_ligne > 0 && !vu.absence_dite && maintenant - vu.en_ligne > ABSENCE {
            vu.absence_dite = true;
            let h = (maintenant - vu.en_ligne) / 3600;
            v.push((t!("« {} » ne répond plus", nom), t!("Pas de nouvelles depuis {} h. S'il devait rester allumé : vérifie qu'il l'est, et qu'il est sur le réseau.", h)));
        }
        return v;
    };
    if vu.absence_dite {
        v.push((t!("« {} » est de retour", nom), ligne_etat(etat)));
    }
    vu.en_ligne = maintenant;
    vu.absence_dite = false;
    let mut soucis: Vec<(String, String, String)> = vec![];
    for d in etat["disques"].as_array().into_iter().flatten() {
        if let (Some(m), Some(pc)) = (d["montage"].as_str(), d["pc"].as_f64()) {
            if pc >= 90.0 {
                soucis.push((format!("disque:{m}"), t!("Disque presque plein sur « {} »", nom), t!("{} est plein à {} %. Demande-moi « fais de la place sur {} » ou regarde /etat {}.", m, pc.round() as i64, nom, nom)));
            }
        }
    }
    for p in pannes(services) {
        soucis.push((format!("service:{p}"), t!("Un service est tombé sur « {} »", nom), t!("{} ne marche plus. Je peux le relancer : « relance {} sur {} ».", p, p, nom)));
    }
    if etat["temperatures"].as_array().into_iter().flatten().filter_map(|t| t["c"].as_f64()).any(|c| c >= 95.0) {
        soucis.push(("chaud".into(), t!("« {} » chauffe beaucoup", nom), t!("Plus de 95 °C. Regarde ce qui tourne : /processus {}.", nom)));
    }
    let avant = std::mem::take(&mut vu.dits);
    for (cle, titre, texte) in soucis {
        if !avant.contains(&cle) {
            v.push((titre, texte));
        }
        vu.dits.push(cle);
    }
    v
}

fn fichier_ronde(dossier: &Path) -> PathBuf {
    dossier.join("ronde.json")
}

/// Une ronde : chaque ordinateur lié est interrogé ; renvoie ce qu'il faut dire (titre, texte).
pub fn ronde() -> Vec<(String, String)> {
    let Some(l) = liaison::deja() else { return vec![] };
    let f = fichier_ronde(l.dossier());
    let mut memo: std::collections::BTreeMap<String, Vu> = std::fs::read_to_string(&f).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let maintenant = chrono::Local::now().timestamp();
    let mut dire = vec![];
    let appareils: Vec<Appareil> = l.appareils().into_iter().filter(|a| a.genre.ordinateur() && !a.a_relier()).collect();
    for a in &appareils {
        let vu = memo.entry(a.nom.clone()).or_default();
        let e = voir_de(&l, a, &json!({"quoi": "etat"}));
        let s = if e.is_ok() { voir_de(&l, a, &json!({"quoi": "services"})) } else { Err(String::new()) };
        let vide = json!({});
        let visite = match (&e, &s) {
            (Ok(e), s) => Ok((e, s.as_ref().unwrap_or(&vide))),
            _ => Err(()),
        };
        dire.extend(constats(&a.nom, vu, visite, maintenant));
    }
    memo.retain(|n, _| appareils.iter().any(|a| &a.nom == n));
    if let Ok(t) = serde_json::to_string_pretty(&memo) {
        let _ = std::fs::write(&f, t);
    }
    dire
}

// --- Réveil par le réseau (Wake-on-LAN) -------------------------------------------------------

fn fichier_cartes(dossier: &Path) -> PathBuf {
    dossier.join("cartes.json")
}

/// Garde les adresses MAC annoncées par un appareil (pour le réveiller quand il sera éteint).
fn garder_cartes(dossier: &Path, nom: &str, cartes: &Value) {
    let macs: Vec<String> = cartes.as_array().into_iter().flatten().filter_map(|c| c["mac"].as_str()).filter(|m| mac_valide(m).is_some()).map(str::to_lowercase).collect();
    if macs.is_empty() {
        return;
    }
    let f = fichier_cartes(dossier);
    let mut tout: std::collections::BTreeMap<String, Vec<String>> = std::fs::read_to_string(&f).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    if tout.get(nom) != Some(&macs) {
        tout.insert(nom.to_string(), macs);
        if let Ok(t) = serde_json::to_string_pretty(&tout) {
            let _ = std::fs::write(&f, t);
        }
    }
}

/// Six octets d'une adresse MAC « aa:bb:cc:dd:ee:ff ».
pub fn mac_valide(m: &str) -> Option<[u8; 6]> {
    let p: Vec<&str> = m.trim().split(':').collect();
    if p.len() != 6 || p.iter().any(|x| x.len() != 2) {
        return None;
    }
    let mut o = [0u8; 6];
    for (i, x) in p.iter().enumerate() {
        o[i] = u8::from_str_radix(x, 16).ok()?;
    }
    Some(o)
}

/// Le « paquet magique » : six octets à 0xFF, puis seize fois l'adresse MAC.
pub fn paquet_magique(mac: [u8; 6]) -> Vec<u8> {
    let mut p = vec![0xFF; 6];
    for _ in 0..16 {
        p.extend_from_slice(&mac);
    }
    p
}

/// Réveille un appareil lié éteint ou en veille, s'il est sur le même réseau local et que son
/// réveil par le réseau est activé (BIOS et carte). Le paquet part en diffusion ; rien ne dit
/// s'il a été entendu : on le saura quand l'appareil répondra.
pub fn reveiller(nom: &str) -> Result<String, String> {
    let (l, a) = appareil(nom)?;
    let tout: std::collections::BTreeMap<String, Vec<String>> = std::fs::read_to_string(fichier_cartes(l.dossier())).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let macs = tout.get(&a.nom).cloned().unwrap_or_default();
    if macs.is_empty() {
        return Err(t!("Je ne connais pas encore les cartes réseau de « {} » : il faut l'avoir vu une fois allumé (/etat {}).", a.nom, a.nom));
    }
    let s = std::net::UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    s.set_broadcast(true).map_err(|e| e.to_string())?;
    let mut partis = 0;
    for m in macs.iter().filter_map(|m| mac_valide(m)) {
        let p = paquet_magique(m);
        for port in [9u16, 7] {
            if s.send_to(&p, ("255.255.255.255", port)).is_ok() {
                partis += 1;
            }
        }
    }
    if partis == 0 {
        return Err(t!("Le paquet de réveil n'a pas pu partir (pas de réseau local ?).").to_string());
    }
    Ok(t!("Paquet de réveil envoyé à « {} ». Il ne marche que sur le même réseau local, avec le réveil par le réseau activé sur cet appareil ; je te dirai quand il répond (/appareils).", a.nom))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::admin::{Portee, VerbeService};

    fn liaison_essai(nom: &str) -> (Arc<Liaison>, PathBuf) {
        let d = std::env::temp_dir().join(format!("lkatta-distance-{nom}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        (liaison::essai_paire(&d, nom), d)
    }

    #[test]
    fn niveaux_du_reglage() {
        assert_eq!(Niveau::lire("non"), Niveau::Non);
        assert_eq!(Niveau::lire(" Voir "), Niveau::Voir);
        assert_eq!(Niveau::lire("agir"), Niveau::Agir);
        assert_eq!(Niveau::lire(""), Niveau::Agir);
    }

    #[test]
    fn servir_respecte_le_niveau_et_refait_les_controles() {
        let (l, d) = liaison_essai("servir");
        let faits = std::sync::Mutex::new(vec![]);
        let faire = |a: &Action| {
            faits.lock().unwrap().push(a.commande().ligne());
            Ok(Suite::Fait("ok".into()))
        };
        let sans_regle = |_: &Action| None;
        let agir = json!({"type": "admin", "agir": {"action": "service", "nom": "essai-inexistant.service", "portee": "utilisateur", "verbe": "relancer"}});
        // Coupé : ni voir ni agir.
        assert_eq!(servir(&l, "portable", &json!({"type": "admin", "voir": {"quoi": "processus"}}), Niveau::Non, &sans_regle, &faire)["type"], "refus");
        // Voir seulement : la vue passe, l'action non.
        let r = servir(&l, "portable", &json!({"type": "admin", "voir": {"quoi": "inconnu"}}), Niveau::Voir, &sans_regle, &faire);
        assert_eq!(r["type"], "admin");
        assert!(r["vue"].is_object());
        assert_eq!(servir(&l, "portable", &agir, Niveau::Voir, &sans_regle, &faire)["type"], "refus");
        assert!(faits.lock().unwrap().is_empty());
        // Agir : l'action validée est faite et notée au journal.
        let r = servir(&l, "portable", &agir, Niveau::Agir, &sans_regle, &faire);
        assert_eq!(r["fait"], "ok", "{r}");
        assert_eq!(faits.lock().unwrap().len(), 1);
        let journal = std::fs::read_to_string(d.join("journal.txt")).unwrap_or_default();
        assert!(journal.contains("portable : systemctl --user") && journal.contains("essai-inexistant.service"), "{journal}");
        // Nom d'unité forgé, action inconnue, règle stricte : refus, rien n'est fait.
        for mauvais in [
            json!({"action": "service", "nom": "x; rm -rf ~.service", "portee": "utilisateur", "verbe": "relancer"}),
            json!({"action": "formater", "disque": "/dev/sda"}),
            json!({"action": "arreter", "pid": 1, "nom": "systemd"}),
        ] {
            assert_eq!(servir(&l, "portable", &json!({"type": "admin", "agir": mauvais}), Niveau::Agir, &sans_regle, &faire)["type"], "refus");
        }
        let regle = |_: &Action| Some("interdit par les règles".to_string());
        assert_eq!(servir(&l, "portable", &agir, Niveau::Agir, &regle, &faire)["raison"], "interdit par les règles");
        assert_eq!(faits.lock().unwrap().len(), 1);
        // Droits d'administrateur : la réponse annonce le terminal.
        let terminal = |_: &Action| Ok(Suite::Terminal(PathBuf::from("/tmp/x")));
        let sys = json!({"type": "admin", "agir": {"action": "service", "nom": "essai-inexistant.service", "portee": "systeme", "verbe": "relancer"}});
        assert_eq!(servir(&l, "portable", &sys, Niveau::Agir, &sans_regle, &terminal)["terminal"], true);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn question_decrit_sans_valider_ici() {
        let a = Action::Service { nom: "nginx.service".into(), portee: Portee::Systeme, verbe: VerbeService::Relancer };
        let v = serde_json::to_value(&a).unwrap();
        let act: Action = serde_json::from_value(v).unwrap();
        assert!(act.decrire().contains("nginx.service"));
    }

    #[test]
    fn etat_en_une_ligne_et_pannes() {
        let e = json!({"cpu_pc": 12.4, "memoire": {"utilise_mo": 5222.0, "total_mo": 31744.0}, "disques": [{"montage": "/", "pc": 71.2}], "temperatures": [{"nom": "cpu", "c": 54.0}, {"nom": "gpu", "c": 61.0}], "maj": 3, "redemarrer": true});
        let l = ligne_etat(&e);
        assert!(l.contains("12 %") && l.contains("5.1/31") && l.contains("/ 71 %") && l.contains("61 °C") && l.contains('3'), "{l}");
        assert_eq!(ligne_etat(&json!({})), "");
        let s = json!({"systeme": {"services": [{"nom": "a.service", "etat": "failed"}, {"nom": "b.service", "etat": "active"}]}, "utilisateur": {"services": []}, "web": [{"nom": "Tableau", "etat": "down"}, {"nom": "Wiki", "etat": "up"}]});
        assert_eq!(pannes(&s), vec!["a.service", "Tableau"]);
    }

    #[test]
    fn ronde_dit_une_fois_puis_oublie() {
        let bon = json!({"disques": [{"montage": "/", "pc": 40.0}]});
        let plein = json!({"disques": [{"montage": "/", "pc": 96.0}]});
        let ok = json!({});
        let panne = json!({"systeme": {"services": [{"nom": "a.service", "etat": "failed"}]}});
        let mut vu = Vu::default();
        assert!(constats("portable", &mut vu, Ok((&bon, &ok)), 1000).is_empty());
        // Un souci nouveau est dit, puis plus répété.
        let c = constats("portable", &mut vu, Ok((&plein, &panne)), 2000);
        assert_eq!(c.len(), 2, "{c:?}");
        assert!(constats("portable", &mut vu, Ok((&plein, &panne)), 3000).is_empty());
        // Réglé puis revenu : redit.
        assert!(constats("portable", &mut vu, Ok((&bon, &ok)), 4000).is_empty());
        assert_eq!(constats("portable", &mut vu, Ok((&plein, &ok)), 5000).len(), 1);
        // Absent : rien avant le délai, une fois après, puis le retour est annoncé.
        assert!(constats("portable", &mut vu, Err(()), 5000 + 3600).is_empty());
        assert_eq!(constats("portable", &mut vu, Err(()), 5000 + ABSENCE + 1).len(), 1);
        assert!(constats("portable", &mut vu, Err(()), 5000 + ABSENCE + 9999).is_empty());
        let retour = constats("portable", &mut vu, Ok((&bon, &ok)), 5000 + ABSENCE + 20000);
        assert_eq!(retour.len(), 1);
        // Jamais vu : pas d'alerte d'absence.
        let mut neuf = Vu::default();
        assert!(constats("x", &mut neuf, Err(()), 10_000_000).is_empty());
    }

    #[test]
    fn paquet_de_reveil() {
        let m = mac_valide("AA:bb:0c:1D:2e:3F").unwrap();
        assert_eq!(m, [0xaa, 0xbb, 0x0c, 0x1d, 0x2e, 0x3f]);
        let p = paquet_magique(m);
        assert_eq!(p.len(), 102);
        assert!(p[..6].iter().all(|b| *b == 0xFF) && p[6..12] == m && p[96..] == m);
        for mauvais in ["", "aa:bb:cc:dd:ee", "aa:bb:cc:dd:ee:zz", "aabb.ccdd.eeff", "aa:bb:cc:dd:ee:ff:00"] {
            assert!(mac_valide(mauvais).is_none(), "{mauvais}");
        }
    }

    #[test]
    fn cartes_physiques_seulement() {
        let d = std::env::temp_dir().join(format!("lkatta-cartes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        for (nom, mac, physique) in [("lo", "00:00:00:00:00:00", false), ("enp3s0", "a0:b1:c2:d3:e4:f5", true), ("tailscale0", "", false), ("wlan0", "A0:B1:C2:D3:E4:F6", true)] {
            std::fs::create_dir_all(d.join(nom)).unwrap();
            std::fs::write(d.join(nom).join("address"), format!("{mac}\n")).unwrap();
            if physique {
                std::fs::create_dir_all(d.join(nom).join("device")).unwrap();
            }
        }
        let c = cartes(&d);
        assert_eq!(c, vec![json!({"nom": "enp3s0", "mac": "a0:b1:c2:d3:e4:f5"}), json!({"nom": "wlan0", "mac": "a0:b1:c2:d3:e4:f6"})]);
        garder_cartes(&d, "portable", &json!(c));
        let t = std::fs::read_to_string(fichier_cartes(&d)).unwrap();
        assert!(t.contains("a0:b1:c2:d3:e4:f5") && t.contains("portable"));
        let _ = std::fs::remove_dir_all(&d);
    }
}

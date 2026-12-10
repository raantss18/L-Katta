//! Vues de l'administration (docs/ADMIN.md) : le JSON rendu par `voir` sur un ordinateur, et
//! son écriture en phrases courtes. Partagé par le bureau (qui produit les vues) et par
//! Android (qui les demande à un ordinateur lié et les affiche).

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub fn nombre(v: f64, decimales: usize) -> String {
    let s = format!("{v:.decimales$}");
    if crate::lang::en() { s } else { s.replace('.', ",") }
}

/// « 512 Mo », « 1,2 Go ».
pub fn taille_mo(mo: u64) -> String {
    let s = if mo >= 1024 { format!("{} Go", nombre(mo as f64 / 1024.0, 1)) } else { format!("{mo} Mo") };
    if crate::lang::en() { s.replace("Go", "GB").replace("Mo", "MB") } else { s }
}

pub fn duree(s: u64) -> String {
    let (j, h, m) = (s / 86400, s % 86400 / 3600, s % 3600 / 60);
    if j > 0 {
        t!("{} j {} h", j, h)
    } else if h > 0 {
        t!("{} h {} min", h, m)
    } else {
        t!("{} min", m)
    }
}

pub fn court(s: &str, max: usize) -> String {
    if s.chars().count() <= max { s.to_string() } else { format!("{}…", s.chars().take(max).collect::<String>()) }
}


/// Réponse de `voir` : `{"quoi": "etat", …}`, `{"quoi": "erreur", "erreur": "…"}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "quoi", rename_all = "snake_case")]
pub enum Vue {
    Etat(Etat),
    Services(Services),
    Journal(Journal),
    Processus(Processus),
    Erreur { erreur: String },
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Memoire {
    pub total_mo: u64,
    pub utilise_mo: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Disque {
    pub montage: String,
    pub total_go: f64,
    pub libre_go: f64,
    /// Pourcentage utilisé.
    pub pc: u8,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Temperature {
    pub nom: String,
    pub c: f32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Batterie {
    pub pc: u8,
    /// Tel que le noyau le dit : « Charging », « Discharging », « Full », « Not charging ».
    pub etat: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secteur: Option<bool>,
}

/// État de la machine. Chaque champ manque si l'information n'existe pas ici.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Etat {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hote: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub systeme: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub noyau: Option<String>,
    /// Secondes depuis l'allumage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allume_s: Option<u64>,
    /// Charge moyenne sur 1, 5 et 15 minutes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub charge: Option<[f32; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coeurs: Option<u32>,
    /// Occupation du processeur (deux relevés de /proc/stat).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpu_pc: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memoire: Option<Memoire>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub echange: Option<Memoire>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub disques: Vec<Disque>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub temperatures: Vec<Temperature>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub batterie: Option<Batterie>,
    /// Mises à jour du système en attente (seulement si demandé : le compte passe par le réseau).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maj: Option<usize>,
    /// Le noyau en marche a été remplacé : redémarrer pour utiliser le nouveau.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub redemarrer: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Service {
    pub nom: String,
    /// « failed », « active », « inactive », « activating »… (colonne ACTIVE de systemd).
    pub etat: String,
    /// « running », « exited », « dead »… (colonne SUB).
    pub sous: String,
    pub description: String,
}

/// Services d'une portée (système ou session) : les plus utiles d'abord, liste bornée.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Groupe {
    pub services: Vec<Service>,
    pub en_panne: usize,
    pub en_marche: usize,
    pub total: usize,
}

/// Service web sondé : « up » (il répond, code < 500), « degraded » (code ≥ 500), « down ».
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Web {
    pub nom: String,
    pub etat: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub erreur: Option<String>,
    pub ms: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Services {
    /// La machine utilise-t-elle systemd ?
    pub systemd: bool,
    /// Le filtre demandé (les listes ne contiennent alors que ce qui lui correspond).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub filtre: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub systeme: Option<Groupe>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub utilisateur: Option<Groupe>,
    /// Services web déclarés dans `[[admin.services]]`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub web: Vec<Web>,
    /// Services suivis par un tableau de bord Sampana, s'il répond sur cette machine.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sampana: Vec<Web>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LigneJournal {
    /// Heure ISO de la dernière fois.
    pub quand: String,
    pub source: String,
    /// Message, secrets masqués.
    pub message: String,
    /// Nombre de fois où ce message est revenu.
    pub fois: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Journal {
    pub disponible: bool,
    pub lignes: Vec<LigneJournal>,
    /// Lignes d'erreur lues (avant regroupement).
    pub total: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Proc {
    pub pid: u32,
    pub nom: String,
    pub utilisateur: String,
    /// Pourcentage d'un cœur.
    pub cpu: f32,
    pub memoire_mo: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Processus {
    pub par_cpu: Vec<Proc>,
    pub par_memoire: Vec<Proc>,
    pub total: usize,
}


pub fn texte_etat(e: &Etat) -> String {
    let mut titre = match &e.hote {
        Some(h) => t!("Ordinateur « {} »", h),
        None => t!("Cet ordinateur").to_string(),
    };
    if let Some(s) = &e.systeme {
        titre.push_str(&format!(" — {s}"));
    }
    if let Some(n) = &e.noyau {
        titre.push_str(&t!(" (noyau {})", n));
    }
    let mut l = vec![titre];
    let mut marche = vec![];
    if let Some(s) = e.allume_s {
        marche.push(t!("Allumé depuis {}", duree(s)));
    }
    if let Some(c) = e.charge {
        marche.push(t!("charge {}", c.iter().map(|x| nombre(*x as f64, 2)).collect::<Vec<_>>().join(" ")));
    }
    if !marche.is_empty() {
        l.push(format!("• {}", marche.join(" · ")));
    }
    if let Some(p) = e.cpu_pc {
        let coeurs = e.coeurs.map(|c| t!(" ({} cœurs)", c)).unwrap_or_default();
        l.push(format!("• {}{coeurs}", t!("Processeur : {} %", nombre(p as f64, 0))));
    }
    let go = |mo: u64| nombre(mo as f64 / 1024.0, 1);
    if let Some(m) = &e.memoire {
        l.push(format!("• {}", t!("Mémoire : {} Go utilisés sur {} Go ({} %)", go(m.utilise_mo), go(m.total_mo), m.utilise_mo * 100 / m.total_mo.max(1))));
    }
    if let Some(m) = e.echange.as_ref().filter(|m| m.utilise_mo > 0) {
        l.push(format!("• {}", t!("Échange : {} Go utilisés sur {} Go", go(m.utilise_mo), go(m.total_mo))));
    }
    for d in &e.disques {
        l.push(format!("• {}", t!("Disque {} : {} Go libres sur {} Go ({} % utilisé)", d.montage, nombre(d.libre_go, if d.libre_go < 10.0 { 1 } else { 0 }), nombre(d.total_go, 0), d.pc)));
    }
    if !e.temperatures.is_empty() {
        l.push(format!("• {}", t!("Températures : {}", e.temperatures.iter().map(|x| format!("{} {} °C", x.nom, nombre(x.c as f64, 0))).collect::<Vec<_>>().join(" · "))));
    }
    if let Some(b) = &e.batterie {
        let etat = match b.etat.as_str() {
            "Charging" => t!("en charge").to_string(),
            "Discharging" => t!("sur batterie").to_string(),
            "Full" => t!("pleine").to_string(),
            "Not charging" => t!("branchée, ne charge pas").to_string(),
            autre => autre.to_string(),
        };
        l.push(format!("• {}", if etat.is_empty() { t!("Batterie : {} %", b.pc) } else { t!("Batterie : {} % ({})", b.pc, etat) }));
    }
    if let Some(n) = e.maj {
        l.push(format!("• {}", t!("Mises à jour en attente : {}", n)));
    }
    if e.redemarrer == Some(true) {
        l.push(format!("• {}", t!("Redémarrage conseillé : le noyau en marche a été remplacé.")));
    }
    l.join("\n")
}


pub fn sans_suffixe(nom: &str) -> &str {
    nom.strip_suffix(".service").unwrap_or(nom)
}

/// Noms montrés par ligne dans la bulle (le JSON, lui, garde toute la liste bornée).
pub const NOMS_MONTRES: usize = 18;

pub fn texte_groupe(l: &mut Vec<String>, titre: String, g: &Groupe, filtre: bool) {
    l.push(titre);
    for s in g.services.iter().filter(|s| s.etat == "failed") {
        l.push(if s.description.is_empty() { format!("✗ {}", sans_suffixe(&s.nom)) } else { format!("✗ {} — {}", sans_suffixe(&s.nom), s.description) });
    }
    let noms = |garder: &dyn Fn(&Service) -> bool| g.services.iter().filter(|s| s.etat != "failed" && garder(s)).map(|s| sans_suffixe(&s.nom).to_string()).collect::<Vec<_>>();
    let marche = noms(&|s| s.sous == "running");
    if !marche.is_empty() {
        let montres = marche.len().min(NOMS_MONTRES);
        let reste = if filtre { marche.len() - montres } else { g.en_marche.saturating_sub(montres) };
        let suite = if reste > 0 { format!(" … (+{reste})") } else { String::new() };
        l.push(format!("{}{suite}", t!("En marche : {}", marche[..montres].join(", "))));
    }
    let autres = noms(&|s| s.sous != "running");
    if !autres.is_empty() {
        let montres = autres.len().min(NOMS_MONTRES);
        let suite = if autres.len() > montres { format!(" … (+{})", autres.len() - montres) } else { String::new() };
        l.push(format!("{}{suite}", t!("Arrêtés ou en attente : {}", autres[..montres].join(", "))));
    }
}

pub fn texte_web(l: &mut Vec<String>, titre: &str, v: &[Web]) {
    if v.is_empty() {
        return;
    }
    l.push(titre.to_string());
    for w in v {
        let detail = match (&w.code, &w.erreur) {
            (Some(c), _) => format!(" ({c}, {} ms)", w.ms),
            (None, Some(e)) => format!(" ({e})"),
            _ => String::new(),
        };
        l.push(match w.etat.as_str() {
            "up" => format!("● {} : {}{detail}", w.nom, t!("en ligne")),
            "degraded" => format!("◐ {} : {}{detail}", w.nom, t!("en difficulté")),
            _ => format!("✗ {} : {}{detail}", w.nom, t!("injoignable")),
        });
    }
}

pub fn texte_services(s: &Services) -> String {
    let mut l = vec![];
    if !s.systemd {
        l.push(t!("Cette machine n'utilise pas systemd : je ne sais pas lister ses services.").to_string());
    }
    if let Some(g) = &s.systeme {
        texte_groupe(&mut l, t!("Services du système : {} en panne, {} en marche", g.en_panne, g.en_marche), g, !s.filtre.is_empty());
    }
    if let Some(g) = &s.utilisateur {
        texte_groupe(&mut l, t!("Services de ta session : {} en panne, {} en marche", g.en_panne, g.en_marche), g, !s.filtre.is_empty());
    }
    texte_web(&mut l, t!("Services web :"), &s.web);
    texte_web(&mut l, t!("Suivis par Sampana :"), &s.sampana);
    l.join("\n")
}


pub fn texte_journal(j: &Journal) -> String {
    if !j.disponible {
        return t!("Le journal du système (journalctl) n'est pas lisible sur cette machine.").into();
    }
    if j.lignes.is_empty() {
        return t!("Aucune erreur dans le journal depuis le démarrage.").into();
    }
    let mut l = vec![t!("Dernières erreurs du journal ({} depuis le démarrage, les mêmes regroupées) :", j.total)];
    for x in &j.lignes {
        let heure = x.quand.get(11..16).unwrap_or("");
        let fois = if x.fois > 1 { format!(" (×{})", x.fois) } else { String::new() };
        let source = if x.source.is_empty() { String::new() } else { format!("{} : ", x.source) };
        l.push(format!("• {heure} {source}{}{fois}", x.message));
    }
    l.join("\n")
}


pub fn texte_processus(p: &Processus) -> String {
    if p.par_memoire.is_empty() {
        return t!("Je n'arrive pas à lire les processus de cette machine.").into();
    }
    let ligne = |x: &Proc| format!("• {}", t!("{} (n° {}, {}) — {} % · {}", x.nom, x.pid, x.utilisateur, nombre(x.cpu as f64, 1), taille_mo(x.memoire_mo)));
    let mut l = vec![];
    if !p.par_cpu.is_empty() {
        l.push(t!("Les plus gourmands en processeur (sur {} processus) :", p.total));
        l.extend(p.par_cpu.iter().map(&ligne));
    }
    l.push(t!("Les plus gourmands en mémoire :").to_string());
    l.extend(p.par_memoire.iter().map(&ligne));
    l.join("\n")
}


/// Une vue (le JSON rendu par `voir`, d'ici ou d'un autre appareil) en phrases courtes,
/// lisibles dans la bulle.
pub fn texte(vue: &Value) -> String {
    match serde_json::from_value::<Vue>(vue.clone()) {
        Ok(Vue::Etat(e)) => texte_etat(&e),
        Ok(Vue::Services(s)) => texte_services(&s),
        Ok(Vue::Journal(j)) => texte_journal(&j),
        Ok(Vue::Processus(p)) => texte_processus(&p),
        Ok(Vue::Erreur { erreur }) => erreur,
        Err(e) => t!("réponse illisible : {}", e),
    }
}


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

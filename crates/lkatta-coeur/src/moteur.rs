//! Moteur intégré : choisit tout seul le meilleur modèle d'IA gratuit pour chaque demande,
//! et passe au suivant quand l'un est saturé. Porté de Tontolo (catalogue, classifieur,
//! routeur, quotas), sans Python ni serveur : L Katta fonctionne seul, sans compte.
//!
//! - Catalogue : liste de secours embarquée (assets/seed.json, issue de Tontolo), puis
//!   rafraîchie en ligne auprès des fournisseurs gratuits sans clé (LLM7, OVHcloud, Kilo,
//!   Pollinations), d'OpenRouter si une clé existe, et d'Ollama s'il tourne en local.
//! - Classifieur : devine le genre de demande (code, maths, rédaction…).
//! - Routeur : trie par qualité pour ce genre, fiabilité observée, disponibilité ; un
//!   modèle saturé est mis en pause (délai croissant, ou jusqu'à minuit si quota du jour).

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use regex_lite::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::paths;

const SEED: &str = include_str!("../../../assets/seed.json");
const REFRESH_SECS: u64 = 12 * 3600;

fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Fournisseur {
    pub id: String,
    pub nom: String,
    pub base_url: String,
    /// Fournisseur à clé : la clé est lue dans le trousseau au moment de l'appel, jamais
    /// enregistrée dans le catalogue.
    #[serde(default)]
    pub avec_cle: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Modele {
    pub provider: String,
    pub model_id: String,
    pub name: String,
    pub tools: bool,
    pub vision: bool,
    pub quality: HashMap<String, f32>,
    #[serde(default)]
    pub local: bool,
    /// Fournisseur payant : jamais choisi tout seul (sauf « payants en premier »).
    #[serde(default)]
    pub payant: bool,
}

impl Modele {
    pub fn key(&self) -> String {
        format!("{}:{}", self.provider, self.model_id)
    }
    pub fn score(&self, cat: &str) -> f32 {
        self.quality.get(cat).or(self.quality.get("chat")).copied().unwrap_or(0.4)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Catalogue {
    pub mis_a_jour: f64,
    pub fournisseurs: Vec<Fournisseur>,
    pub modeles: Vec<Modele>,
}

/// État d'un modèle : pause éventuelle et fiabilité observée.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct Etat {
    /// En pause jusqu'à (secondes Unix).
    until: f64,
    /// « pause » ou « quota du jour épuisé ».
    raison: String,
    echecs: u32,
    ok: f32,
    total: f32,
}

#[derive(Default, Serialize, Deserialize)]
struct Etats {
    modeles: HashMap<String, Etat>,
    /// Attente moyenne du premier mot chez les modèles en ligne, sur cette machine et ce
    /// réseau (secondes, moyenne glissante ; 0 = pas encore mesuré).
    #[serde(default)]
    premier_mot: f64,
    /// Usage du modèle local par heure de la journée (0 à 23, heure locale) : +1 à chaque
    /// réponse locale, tout le reste ×0,95 (l'usage ancien s'efface).
    #[serde(default)]
    heures: Vec<f32>,
    /// Dernière peine en ligne (échec, réseau coupé, premier mot qui tarde), secondes Unix.
    #[serde(default)]
    peine: f64,
    /// Mesures des modèles locaux sur cette machine (clé du modèle).
    #[serde(default)]
    mesures: HashMap<String, Mesure>,
}

/// Ce qu'un modèle local coûte sur CETTE machine, mesuré à chaque réponse (moyennes
/// glissantes ; 0 = pas encore mesuré).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Mesure {
    /// Attente du premier mot quand le modèle n'était pas chargé (secondes).
    pub froid: f64,
    /// Attente du premier mot, modèle déjà chargé (secondes).
    pub chaud: f64,
    /// Morceaux de texte par seconde une fois lancé (à peu près des jetons par seconde).
    pub debit: f64,
    /// Mémoire prise une fois chargé (octets), dont la part sur la carte graphique.
    pub memoire: u64,
    pub vram: u64,
    pub n: u32,
}

fn moyenne(ancien: f64, nouveau: f64) -> f64 {
    if ancien <= 0.0 { nouveau } else { ancien * 0.7 + nouveau * 0.3 }
}

/// Mesures des modèles locaux (pour le choix du modèle et les réglages).
pub fn mesures() -> HashMap<String, Mesure> {
    etats().lock().map(|e| e.mesures.clone()).unwrap_or_default()
}

/// Modèles chargés dans Ollama en ce moment : (nom, mémoire, part sur la carte graphique).
fn ollama_ps(racine: &str) -> Option<Vec<(String, u64, u64)>> {
    let v = get_json(&format!("{racine}/api/ps"), "")?;
    Some(v["models"].as_array()?.iter().filter_map(|m| Some((m["name"].as_str()?.to_string(), m["size"].as_u64().unwrap_or(0), m["size_vram"].as_u64().unwrap_or(0)))).collect())
}

fn racine_ollama(f: &Fournisseur) -> String {
    f.base_url.trim_end_matches('/').trim_end_matches("/v1").to_string()
}

/// Note une réponse du modèle local : premier mot (à froid ou à chaud), débit, mémoire prise.
fn noter_mesure(key: &str, froid: bool, premier: Option<Duration>, morceaux: u32, flux: Duration, memoire: Option<(u64, u64)>) {
    let Ok(mut e) = etats().lock() else { return };
    let m = e.mesures.entry(key.to_string()).or_default();
    if let Some(p) = premier {
        let p = p.as_secs_f64();
        if froid { m.froid = moyenne(m.froid, p) } else { m.chaud = moyenne(m.chaud, p) }
    }
    if morceaux >= 8 && flux > Duration::from_millis(200) {
        m.debit = moyenne(m.debit, morceaux as f64 / flux.as_secs_f64());
    }
    if let Some((mem, vram)) = memoire.filter(|(mem, _)| *mem > 0) {
        m.memoire = mem;
        m.vram = vram;
    }
    m.n += 1;
    save_etats(&e);
}

/// Choisit le modèle local d'après les mesures de cette machine et la mémoire libre du
/// moment : un modèle déjà chargé, ou dont la part en mémoire vive (mesurée, sinon la taille
/// du fichier) tient dans la mémoire libre ; puis le meilleur selon la qualité, en écartant
/// les trop lents (moins de 3 morceaux par seconde mesurés) tant qu'un autre convient.
fn choisir_local(candidats: &[Modele], cat: &str, mesures: &HashMap<String, Mesure>, charges: &[String], tailles: &HashMap<String, u64>, dispo: Option<u64>) -> Option<Modele> {
    let tient = |m: &Modele| {
        if charges.contains(&m.model_id) {
            return true;
        }
        let besoin = mesures.get(&m.key()).filter(|x| x.memoire > 0).map(|x| x.memoire.saturating_sub(x.vram)).or_else(|| tailles.get(&m.model_id).copied());
        match (besoin, dispo) {
            (Some(b), Some(d)) => d > b + 512 * 1024 * 1024,
            _ => true,
        }
    };
    let note = |m: &Modele| {
        let debit = mesures.get(&m.key()).map(|x| x.debit).unwrap_or(0.0);
        // Rapide : petit bonus ; lent : écarté en fin de liste.
        let vitesse = if debit <= 0.0 { 0.0 } else if debit < 3.0 { -1.0 } else { (debit / 40.0).min(0.2) };
        m.score(cat) as f64 + vitesse + if charges.contains(&m.model_id) { 0.15 } else { 0.0 }
    };
    candidats.iter().filter(|m| m.local && m.tools && tient(m)).max_by(|a, b| note(a).total_cmp(&note(b))).cloned()
}

/// Le modèle local à utiliser maintenant (Ollama interrogé : chargés, tailles).
fn local_du_moment(cat_: &Catalogue, cat: &str) -> Option<Modele> {
    let candidats: Vec<Modele> = cat_.modeles.iter().filter(|m| m.local && m.tools && pause_of(&m.key()).is_none()).cloned().collect();
    let f = cat_.fournisseurs.iter().find(|f| f.id == "ollama_local");
    let (charges, tailles) = match f {
        Some(f) if candidats.iter().any(|m| m.provider == f.id) => {
            let r = racine_ollama(f);
            let charges = ollama_ps(&r).unwrap_or_default().into_iter().map(|(n, _, _)| n).collect();
            let tailles = get_json(&format!("{r}/api/tags"), "")
                .and_then(|v| v["models"].as_array().cloned())
                .unwrap_or_default()
                .iter()
                .filter_map(|m| Some((m["name"].as_str()?.to_string(), m["size"].as_u64()?)))
                .collect();
            (charges, tailles)
        }
        _ => (vec![], HashMap::new()),
    };
    let (mut charges, mut tailles): (Vec<String>, HashMap<String, u64>) = (charges, tailles);
    if let Some(i) = crate::colibri::installe().filter(|i| candidats.iter().any(|m| m.provider == "colibri_local" && m.model_id == i.modele_id)) {
        if crate::colibri::repond(&i) {
            charges.push(i.modele_id.clone());
        }
        tailles.insert(i.modele_id.clone(), i.taille);
    }
    choisir_local(&candidats, cat, &mesures(), &charges, &tailles, memoire_dispo())
}

fn catalogue_file() -> std::path::PathBuf {
    paths::data_dir().join("catalogue.json")
}
fn etats_file() -> std::path::PathBuf {
    paths::data_dir().join("moteur-etats.json")
}

fn etats() -> &'static Mutex<Etats> {
    static E: OnceLock<Mutex<Etats>> = OnceLock::new();
    E.get_or_init(|| {
        Mutex::new(std::fs::read_to_string(etats_file()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default())
    })
}

fn save_etats(e: &Etats) {
    if let Ok(s) = serde_json::to_string(e) {
        let _ = paths::write_private(&etats_file(), s.as_bytes());
    }
}

// --- catalogue ------------------------------------------------------------------------

/// Catalogue de secours embarqué (fournisseurs compatibles OpenAI seulement).
pub fn seed() -> Catalogue {
    let v: Value = serde_json::from_str(SEED).unwrap_or_default();
    let mut fournisseurs = vec![];
    for (id, p) in v["providers"].as_object().into_iter().flatten() {
        let base = p["base_url"].as_str().unwrap_or("");
        if base.contains("huggingface.co") || base.is_empty() {
            continue;
        }
        fournisseurs.push(Fournisseur {
            id: id.clone(),
            nom: p["name"].as_str().unwrap_or(id).to_string(),
            base_url: base.trim_end_matches('/').to_string(),
            avec_cle: false,
        });
    }
    let modeles = v["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| fournisseurs.iter().any(|f| Some(f.id.as_str()) == m["provider"].as_str()))
        .filter(|m| m["is_free"].as_bool().unwrap_or(false) && !m["needs_key"].as_bool().unwrap_or(false))
        .filter(|m| m["output_modalities"].as_array().is_none_or(|o| o.iter().any(|x| x == "text")))
        .map(|m| Modele {
            provider: m["provider"].as_str().unwrap_or("").into(),
            model_id: m["model_id"].as_str().unwrap_or("").into(),
            name: m["name"].as_str().unwrap_or("").into(),
            tools: m["supports_tools"].as_bool().unwrap_or(false),
            vision: m["input_modalities"].as_array().is_some_and(|i| i.iter().any(|x| x == "image")),
            quality: m["quality"].as_object().map(|q| q.iter().filter_map(|(k, v)| v.as_f64().map(|f| (k.clone(), f as f32))).collect()).unwrap_or_default(),
            local: false,
            payant: false,
        })
        .collect();
    Catalogue { mis_a_jour: 0.0, fournisseurs, modeles }
}

/// Catalogue courant : copie rafraîchie s'il y en a une, sinon le secours embarqué.
pub fn catalogue() -> Catalogue {
    std::fs::read_to_string(catalogue_file())
        .ok()
        .and_then(|s| serde_json::from_str::<Catalogue>(&s).ok())
        .filter(|c| !c.modeles.is_empty())
        .unwrap_or_else(seed)
}

fn agent(secs: u64) -> ureq::Agent {
    agent_garde(secs, if secs > 200 { 240 } else { 60 })
}

/// Agent HTTP : `secs` au total, `premier` secondes au plus avant le début de la réponse.
fn agent_garde(secs: u64, premier: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(4)))
        // Premier octet de réponse : au-delà, le modèle est sans doute bloqué.
        .timeout_recv_response(Some(Duration::from_secs(premier)))
        .timeout_global(Some(Duration::from_secs(secs)))
        .http_status_as_error(false)
        .user_agent(concat!("lkatta/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

fn get_json(url: &str, key: &str) -> Option<Value> {
    let mut req = agent(15).get(url);
    if url.starts_with("https://api.anthropic.com/") {
        // L'API native d'Anthropic (liste des modèles) veut son propre en-tête.
        req = req.header("x-api-key", key).header("anthropic-version", "2023-06-01");
    } else if !key.is_empty() {
        req = req.header("Authorization", &format!("Bearer {key}"));
    }
    let mut r = req.call().ok()?;
    if !r.status().is_success() {
        return None;
    }
    r.body_mut().with_config().limit(20 * 1024 * 1024).read_json().ok()
}

/// Adresse par défaut de Colibrì (`coli serve`).
const COLIBRI: &str = "http://127.0.0.1:8000/v1";

/// Modèles annoncés par un Colibrì, si la réponse de `/v1/models` est bien la sienne : liste
/// au format OpenAI ET marque de Colibrì (`owned_by`, ou ses modèles « bonsai »). À une
/// adresse choisie exprès (`explicite`), une liste au format OpenAI suffit.
fn colibri_reconnu(v: &Value, explicite: bool) -> Option<Vec<String>> {
    let data = v.get("data")?.as_array()?;
    let ids: Vec<String> = data.iter().filter_map(|m| m.get("id")?.as_str().map(String::from)).collect();
    if ids.is_empty() {
        return None;
    }
    let marque = data.iter().any(|m| {
        let owned = m.get("owned_by").and_then(Value::as_str).unwrap_or("").to_lowercase();
        let id = m.get("id").and_then(Value::as_str).unwrap_or("").to_lowercase();
        owned.contains("colibri") || owned.contains("colibrì") || id.starts_with("bonsai")
    });
    (explicite || marque).then_some(ids)
}

/// Adresse choisie (`colibri` de la configuration) : `None` = jamais ; sinon (adresse,
/// choisie exprès ?).
fn adresse_colibri(reglage: &str) -> Option<(String, bool)> {
    match reglage.trim() {
        "non" | "no" | "false" => None,
        "" | "auto" => Some((COLIBRI.to_string(), false)),
        a => Some((a.trim_end_matches('/').to_string(), true)),
    }
}

/// Un Colibrì lancé sur cette machine : (adresse, modèles).
fn colibri() -> Option<(String, Vec<String>)> {
    let (url, explicite) = adresse_colibri(&crate::config::Config::load().colibri)?;
    // Installé par L Katta (F8c) : toujours au catalogue, même arrêté (il est lancé au
    // moment où il sert).
    if !explicite && let Some(i) = crate::colibri::installe().filter(|i| !i.modele_id.is_empty()) {
        return Some((i.url(), vec![i.modele_id]));
    }
    let v = get_json(&format!("{url}/models"), "")?;
    colibri_reconnu(&v, explicite).map(|ids| (url, ids))
}

/// Qualité estimée d'un modèle absent du catalogue : par famille (même début de nom)
/// sinon d'après sa taille (« 70b »…).
fn estimate(name: &str, known: &[Modele]) -> HashMap<String, f32> {
    let n = name.to_lowercase();
    let stem: String = n.split(['-', ':', '/', '.', '_']).take(2).collect::<Vec<_>>().join("-");
    if let Some(m) = known.iter().find(|m| {
        let k = m.name.to_lowercase();
        stem.len() > 4 && k.split(['-', ':', '/', '.', '_']).take(2).collect::<Vec<_>>().join("-") == stem
    }) {
        return m.quality.iter().map(|(k, v)| (k.clone(), v * 0.95)).collect();
    }
    let size = Regex::new(r"(\d+(?:\.\d+)?)\s*b\b").ok().and_then(|re| re.captures(&n)).and_then(|c| c[1].parse::<f32>().ok()).unwrap_or(8.0);
    let q = (0.3 + 0.12 * size.max(1.0).log10()).min(0.72);
    ["chat", "code", "math", "reasoning", "writing", "translation", "search", "agentic"].iter().map(|c| (c.to_string(), q)).collect()
}

fn is_text_chat(id: &str) -> bool {
    let l = id.to_lowercase();
    !["embed", "bge", "guard", "whisper", "diffusion", "tts", "flux", "lyria", "rerank", "moderation", "image", "veo", "dall-e", "audio", "realtime", "transcribe", "sora", "babbage", "davinci"]
        .iter()
        .any(|w| l.contains(w))
}

/// Rafraîchit le catalogue en ligne (sans bloquer : à lancer dans un fil).
pub fn refresh() -> Result<usize, String> {
    let base = seed();
    let mut fournisseurs = base.fournisseurs.clone();
    let mut modeles: Vec<Modele> = vec![];
    let mut seen_provider = vec![];
    let push = |list: &mut Vec<Modele>, provider: &str, id: &str, name: &str, tools: bool, vision: bool, known: &[Modele]| {
        if id.is_empty() || !is_text_chat(id) || list.iter().any(|m| m.provider == provider && m.model_id == id) {
            return;
        }
        let quality = known
            .iter()
            .find(|m| m.provider == provider && m.model_id == id)
            .map(|m| m.quality.clone())
            .unwrap_or_else(|| estimate(name, known));
        let payant = crate::cles::fournisseur(provider).is_some_and(|f| f.payant);
        list.push(Modele { provider: provider.into(), model_id: id.into(), name: name.into(), tools, vision, quality, local: provider.ends_with("_local"), payant });
    };
    for f in &base.fournisseurs {
        let Some(v) = get_json(&format!("{}/models", f.base_url), "") else { continue };
        seen_provider.push(f.id.clone());
        match f.id.as_str() {
            "pollinations" => {
                let items = v.as_array().or(v["data"].as_array()).cloned().unwrap_or_default();
                for m in &items {
                    if m["tier"].as_str().is_some_and(|t| t != "anonymous") || m["output_modalities"].as_array().is_some_and(|o| !o.iter().any(|x| x == "text")) {
                        continue;
                    }
                    let id = m["name"].as_str().or(m["id"].as_str()).unwrap_or("");
                    let known = base.modeles.iter().find(|k| k.provider == f.id && k.model_id == id);
                    let tools = m["tools"].as_bool().or(known.map(|k| k.tools)).unwrap_or(false);
                    push(&mut modeles, &f.id, id, m["description"].as_str().unwrap_or(id), tools, m["vision"].as_bool().unwrap_or(false), &base.modeles);
                }
            }
            _ => {
                for m in v["data"].as_array().into_iter().flatten() {
                    let id = m["id"].as_str().unwrap_or("");
                    // Kilo : seulement les gratuits ; LLM7 : pas le niveau « pro » payant ;
                    // OVHcloud : tout est gratuit.
                    let free = match f.id.as_str() {
                        "kilo" => m["isFree"].as_bool().unwrap_or(false) || id.ends_with(":free"),
                        "llm7" => m["tier"].as_str() != Some("pro") && m["model_type"].as_str().is_none_or(|t| t == "chat"),
                        _ => m["context_length"].as_i64().is_none_or(|c| c > 0),
                    };
                    if !free {
                        continue;
                    }
                    let tools = m["supported_parameters"].as_array().map(|p| p.iter().any(|x| x == "tools")).or(m["tools_calling"].as_bool()).unwrap_or(true);
                    let vision = m["architecture"]["input_modalities"].as_array().is_some_and(|i| i.iter().any(|x| x == "image"));
                    push(&mut modeles, &f.id, id, m["name"].as_str().unwrap_or(id), tools, vision, &base.modeles);
                }
            }
        }
    }
    // Fournisseurs injoignables : on garde leurs modèles du secours.
    for m in &base.modeles {
        if !seen_provider.contains(&m.provider) && !modeles.iter().any(|x| x.key() == m.key()) {
            modeles.push(m.clone());
        }
    }
    // Fournisseurs à clé (OpenRouter, Groq, Gemini, Mistral…) : ceux dont la clé est connue.
    for f in crate::cles::FOURNISSEURS {
        let Some(k) = crate::cles::cle(f.id) else { continue };
        let url = f.models_url.map(String::from).unwrap_or_else(|| format!("{}/models", f.base_url));
        let Some(v) = get_json(&url, &k) else { continue };
        fournisseurs.push(Fournisseur { id: f.id.into(), nom: f.nom.into(), base_url: f.base_url.into(), avec_cle: true });
        let items = v.as_array().or(v["data"].as_array()).or(v["models"].as_array()).cloned().unwrap_or_default();
        for m in &items {
            let id = m["id"].as_str().or(m["name"].as_str()).unwrap_or("");
            let id = id.strip_prefix("models/").unwrap_or(id);
            if f.free_suffix.is_some_and(|suf| !id.ends_with(suf)) {
                continue;
            }
            if f.id == "openrouter" && m["pricing"]["prompt"].as_str().is_some_and(|p| p != "0") {
                continue;
            }
            let tools = m["supported_parameters"].as_array().map(|p| p.iter().any(|x| x == "tools")).unwrap_or(true);
            let vision = m["architecture"]["input_modalities"].as_array().is_some_and(|i| i.iter().any(|x| x == "image"));
            let name = m["name"].as_str().or(m["display_name"].as_str()).unwrap_or(id);
            push(&mut modeles, f.id, id, name, tools, vision, &base.modeles);
        }
    }
    // Ollama local : modèles installés (utilisés surtout sans réseau).
    if let Some(v) = get_json("http://127.0.0.1:11434/api/tags", "") {
        fournisseurs.push(Fournisseur { id: "ollama_local".into(), nom: "Ollama (local)".into(), base_url: "http://127.0.0.1:11434/v1".into(), avec_cle: false });
        for m in v["models"].as_array().into_iter().flatten() {
            let id = m["name"].as_str().unwrap_or("");
            push(&mut modeles, "ollama_local", id, &format!("{id} (local)"), true, false, &base.modeles);
        }
    }
    // Colibrì (F8a) : seulement s'il est reconnu à sa réponse (le port 8000 sert à bien
    // d'autres programmes).
    if let Some((url, ids)) = colibri() {
        fournisseurs.push(Fournisseur { id: "colibri_local".into(), nom: "Colibrì (local)".into(), base_url: url, avec_cle: false });
        for id in ids {
            push(&mut modeles, "colibri_local", &id, &format!("{id} (Colibrì)"), true, false, &base.modeles);
        }
    }
    if modeles.is_empty() {
        return Err(t!("aucun fournisseur joignable").into());
    }
    let n = modeles.len();
    let c = Catalogue { mis_a_jour: now(), fournisseurs, modeles };
    let s = serde_json::to_string(&c).map_err(|e| e.to_string())?;
    paths::write_private(&catalogue_file(), s.as_bytes()).map_err(|e| e.to_string())?;
    Ok(n)
}

/// Rafraîchit si le catalogue a plus de 12 h.
pub fn refresh_if_old() {
    if now() - catalogue().mis_a_jour > REFRESH_SECS as f64 {
        let _ = refresh();
    }
}

// --- classifieur -------------------------------------------------------------------------

/// Genre de la demande, d'après des mots-clés pondérés (français, anglais, malgache).
pub fn classify(text: &str) -> &'static str {
    static RULES: OnceLock<Vec<(&'static str, Regex, f32)>> = OnceLock::new();
    let rules = RULES.get_or_init(|| {
        let r = |cat: &'static str, p: &str, w: f32| (cat, Regex::new(&format!("(?i){p}")).expect("regex"), w);
        vec![
            r("code", r"```", 3.0),
            r("code", r"\b(python|javascript|typescript|java|rust|golang|kotlin|dart|flutter|c\+\+|sql|bash|regex|html|css|react|django|fastapi|docker)\b", 2.0),
            r("code", r"\b(code|coder|fonction|function|bug|d[ée]bogue|debug|compile|script|classe|m[ée]thode|api|refactor|stack ?trace|exception|traceback)\b", 1.5),
            r("code", r"(def |class |import |#include|console\.log|public static)", 3.0),
            r("code", r"\b(kaody|programma)\b", 2.0),
            r("math", r"\$[^$]+\$|\\\(|\\\[|\\frac|\\int|\\sum|\\sqrt", 3.0),
            r("math", r"\b([ée]quation|int[ée]grale|d[ée]riv[ée]e|th[ée]or[èe]me|d[ée]montre|d[ée]monstration|matrice|probabilit[ée]|limite|polyn[ôo]me|calcule|r[ée]sous)\b", 2.0),
            r("math", r"\b(equation|integral|derivative|theorem|prove|proof|matrix|probability|solve|calculate|compute)\b", 2.0),
            r("math", r"\d+\s*[-+*/^]\s*\d+", 1.0),
            r("math", r"\b(kajy|fitoviana|porofo|latex|tikz|alg[èe]bre)\b", 2.0),
            r("translation", r"\b(tradui[st]|traduction|traduire|en anglais|en fran[çc]ais|en malgache|translate|translation|adikao|dikao)\b", 4.0),
            r("writing", r"\b(r[ée]dige|[ée]cris|po[èe]me|lettre|histoire|conte|article|discours|dissertation|r[ée]sum[ée]|slogan|courriel|e-?mail|write|poem|letter|story|essay|soraty|tantara|tononkalo|taratasy)\b", 2.0),
            r("writing", r"\b(dossier|manuel|cours|rapport|m[ée]moire|document|chapitres?)\b", 1.5),
            r("search", r"\b(actualit[ée]s?|aujourd'hui|derni[èe]res? (nouvelles|infos)|cette semaine|en ce moment|m[ée]t[ée]o|prix actuel|r[ée]cemment|qui a gagn[ée]|news|today|latest|weather|vaovao|androany)\b", 3.0),
            r("search", r"\b(cherche|recherche|trouve)\b.*\b(sur (le )?web|en ligne|internet|sources?)\b", 3.0),
            r("reasoning", r"\b(pourquoi|analyse|compare|raisonne|logique|[ée]nigme|strat[ée]gie|avantages et inconv[ée]nients|[ée]tape par [ée]tape|why|analy[sz]e|reason|step by step|nahoana|hazavao)\b", 1.5),
        ]
    });
    let mut scores: HashMap<&'static str, f32> = HashMap::new();
    for (cat, re, w) in rules {
        if re.is_match(text) {
            *scores.entry(cat).or_default() += w;
        }
    }
    scores.into_iter().filter(|(_, s)| *s >= 1.5).max_by(|a, b| a.1.total_cmp(&b.1)).map(|(c, _)| c).unwrap_or("chat")
}

// --- routeur ---------------------------------------------------------------------------

/// État lisible d'un modèle (pour le sélecteur) : `None` = disponible.
pub fn pause_of(key: &str) -> Option<String> {
    let e = etats().lock().ok()?;
    e.modeles.get(key).filter(|s| s.until > now()).map(|s| s.raison.clone())
}

fn reliability(key: &str) -> f32 {
    let e = etats().lock();
    let (ok, total) = e.ok().and_then(|e| e.modeles.get(key).map(|s| (s.ok, s.total))).unwrap_or((0.0, 0.0));
    (ok + 4.0) / (total + 5.0)
}

/// Modèles à essayer, du meilleur au moins bon, pour un genre de demande. Les modèles
/// payants ne viennent que choisis exprès, ou en tête si `payants` (« payants en premier »).
pub fn route(cat: &str, preferred: &str, cat_: &Catalogue, payants: bool) -> Vec<Modele> {
    let choisi = |m: &Modele| preferred != "auto" && !preferred.is_empty() && (m.key() == preferred || m.model_id == preferred);
    let mut v: Vec<(f32, Modele)> = cat_
        .modeles
        .iter()
        .filter(|m| m.tools && pause_of(&m.key()).is_none() && (!m.payant || payants || choisi(m)))
        .map(|m| {
            // Les modèles locaux passent après les gratuits en ligne (plus lents ici).
            let local = if m.local { -0.25 } else { 0.0 };
            let payant = if m.payant { 1.0 } else { 0.0 };
            (0.75 * m.score(cat) + 0.25 * reliability(&m.key()) + local + payant, m.clone())
        })
        .collect();
    v.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out: Vec<Modele> = v.into_iter().map(|(_, m)| m).collect();
    if preferred != "auto" && !preferred.is_empty() {
        if let Some(i) = out.iter().position(|m| m.key() == preferred || m.model_id == preferred) {
            let m = out.remove(i);
            out.insert(0, m);
        }
    }
    out
}

/// Un message sans texte visible ni appel d'outil.
fn reponse_vide(msg: &Value) -> bool {
    msg.get("tool_calls").and_then(Value::as_array).is_none_or(|a| a.is_empty()) && crate::brain::clean(msg.get("content").and_then(Value::as_str).unwrap_or("")).trim().is_empty()
}

/// Chaîne d'essais : 5 modèles au plus, dont 2 payants au plus en tête ; s'ils échouent,
/// les gratuits prennent le relais (jamais une chaîne faite que de modèles payants).
fn composer(chain: Vec<Modele>) -> Vec<Modele> {
    let (payants, gratuits): (Vec<Modele>, Vec<Modele>) = chain.into_iter().partition(|m| m.payant);
    let mut out: Vec<Modele> = payants.into_iter().take(2).collect();
    out.extend(gratuits.into_iter().take(5usize.saturating_sub(out.len()).max(3)));
    out
}

/// Modèles qui voient les images (outils inutiles), du meilleur au moins bon.
pub fn route_vision(cat_: &Catalogue, payants: bool) -> Vec<Modele> {
    let mut v: Vec<(f32, Modele)> = cat_
        .modeles
        .iter()
        .filter(|m| m.vision && pause_of(&m.key()).is_none() && (!m.payant || payants))
        .map(|m| (0.75 * m.score("chat") + 0.25 * reliability(&m.key()) + if m.payant { 1.0 } else { 0.0 }, m.clone()))
        .collect();
    v.sort_by(|a, b| b.0.total_cmp(&a.0));
    v.into_iter().map(|(_, m)| m).collect()
}

/// Clé refusée (401/403) : tous les modèles du fournisseur en pause pour 12 h.
fn pause_provider(provider: &str, models: &[Modele]) {
    let Ok(mut e) = etats().lock() else { return };
    for m in models.iter().filter(|m| m.provider == provider) {
        let st = e.modeles.entry(m.key()).or_default();
        st.until = now() + 12.0 * 3600.0;
        st.raison = "clé refusée".into();
    }
    save_etats(&e);
}

/// Conversation trop longue pour ce modèle : ce n'est pas sa faute (pas de pénalité).
fn contexte_trop_long(status: u16, msg: &str) -> bool {
    let l = msg.to_lowercase();
    matches!(status, 400 | 413 | 422) && ["context", "too long", "too many tokens", "maximum length", "trop long"].iter().any(|k| l.contains(k))
}

/// Délai d'attente annoncé par le fournisseur : `Retry-After` (secondes) ou
/// `x-ratelimit-reset*` (« 20s », « 1m30s », « 1.5s », secondes, ou date en ms).
fn attente(headers: &ureq::http::HeaderMap) -> Option<f64> {
    let get = |k: &str| headers.get(k).and_then(|v| v.to_str().ok()).map(str::trim).map(String::from);
    if let Some(v) = get("retry-after").and_then(|v| v.parse::<f64>().ok()) {
        return Some(v);
    }
    ["x-ratelimit-reset-requests", "x-ratelimit-reset", "x-ratelimit-reset-tokens"].iter().find_map(|k| get(k).and_then(|v| duree(&v)))
}

fn duree(v: &str) -> Option<f64> {
    if let Ok(n) = v.parse::<f64>() {
        // Date en millisecondes ou en secondes depuis 1970, ou nombre de secondes.
        return Some(if n > 1e12 { n / 1000.0 - now() } else if n > 1e9 { n - now() } else { n }).filter(|d| *d > 0.0);
    }
    let mut total = 0.0;
    let mut num = String::new();
    let mut it = v.chars().peekable();
    while let Some(c) = it.next() {
        if c.is_ascii_digit() || c == '.' {
            num.push(c);
            continue;
        }
        let n: f64 = num.parse().ok()?;
        num.clear();
        total += match c {
            'h' => n * 3600.0,
            'm' if it.peek() == Some(&'s') => {
                it.next();
                n / 1000.0
            }
            'm' => n * 60.0,
            's' => n,
            _ => return None,
        };
    }
    (num.is_empty() && total > 0.0).then_some(total)
}

/// Le réseau répond-il ? (deux résolveurs publics essayés en même temps, 1,5 s au plus)
fn en_ligne() -> bool {
    let (tx, rx) = std::sync::mpsc::channel();
    let adresses: Vec<std::net::SocketAddr> = ["1.1.1.1:443", "8.8.8.8:443"].iter().filter_map(|a| a.parse().ok()).collect();
    for &a in &adresses {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(std::net::TcpStream::connect_timeout(&a, Duration::from_millis(1500)).is_ok());
        });
    }
    drop(tx);
    let ok = rx.iter().take(adresses.len()).any(|ok| ok);
    noter_reseau(ok);
    ok
}

/// Dernier état connu du réseau : (quand, en ligne ?).
fn reseau() -> &'static Mutex<Option<(std::time::Instant, bool)>> {
    static R: OnceLock<Mutex<Option<(std::time::Instant, bool)>>> = OnceLock::new();
    R.get_or_init(|| Mutex::new(None))
}

/// Note ce qu'on vient d'apprendre du réseau (une réponse reçue = en ligne).
pub fn noter_reseau(en_ligne: bool) {
    if let Ok(mut r) = reseau().lock() {
        *r = Some((std::time::Instant::now(), en_ligne));
    }
}

/// Un état noté depuis `age` est-il encore bon ? En ligne : une minute ; hors ligne :
/// 15 secondes (le réseau revient vite, on regarde à nouveau).
fn etat_frais(en_ligne: bool, age: Duration) -> bool {
    age < Duration::from_secs(if en_ligne { 60 } else { 15 })
}

/// En ligne ? D'après l'état gardé s'il est récent, sinon on regarde (1,5 s au plus hors
/// ligne, un aller-retour en ligne).
pub fn en_ligne_vite() -> bool {
    if let Some((quand, ok)) = reseau().lock().ok().and_then(|r| *r)
        && etat_frais(ok, quand.elapsed())
    {
        return ok;
    }
    en_ligne()
}

// --- préchargement du modèle local (F2) -------------------------------------------------

/// Note l'attente du premier mot d'un modèle en ligne (moyenne glissante).
fn noter_premier_mot(d: Duration) {
    let Ok(mut e) = etats().lock() else { return };
    let s = d.as_secs_f64().min(60.0);
    e.premier_mot = if e.premier_mot == 0.0 { s } else { e.premier_mot * 0.8 + s * 0.2 };
    save_etats(&e);
}

/// Premier mot « qui tarde » : 2,5 fois l'attente habituelle mesurée ici, entre 4 et 20 s
/// (8 s tant que rien n'est mesuré). Au-delà, le local est chargé (F2) ou lancé en course (F3).
fn delai_premier_mot(moyenne: f64) -> Duration {
    if moyenne <= 0.0 { Duration::from_secs(8) } else { Duration::from_secs_f64((moyenne * 2.5).clamp(4.0, 20.0)) }
}

fn premier_mot_tarde() -> Duration {
    delai_premier_mot(etats().lock().map(|e| e.premier_mot).unwrap_or(0.0))
}

// --- au chaud selon l'usage (F4) ----------------------------------------------------------

/// Une réponse vient du modèle local : l'heure compte un usage de plus.
fn noter_usage_local() {
    use chrono::Timelike;
    let h = chrono::Local::now().hour() as usize;
    let Ok(mut e) = etats().lock() else { return };
    e.heures.resize(24, 0.0);
    e.heures.iter_mut().for_each(|x| *x *= 0.95);
    e.heures[h] += 1.0;
    save_etats(&e);
}

/// Les modèles en ligne peinent (échec, réseau coupé, premier mot qui tarde).
fn noter_peine() {
    let Ok(mut e) = etats().lock() else { return };
    e.peine = now();
    save_etats(&e);
}

/// Usage du local à cette heure ou à la suivante (on garde au chaud un peu avant).
fn usage_a(heures: &[f32], h: usize) -> f32 {
    let at = |i: usize| heures.get(i % 24).copied().unwrap_or(0.0);
    at(h).max(at(h + 1))
}

/// Garder le modèle local en mémoire ? Seulement s'il a la place (`place`, mêmes règles que
/// le préchargement) et s'il va servir : en ligne qui a peiné il y a moins de 30 min, ou heure
/// où il a déjà servi (au moins deux fois récemment).
fn garder_chaud(place: bool, peine_depuis: f64, usage: f32) -> bool {
    place && (peine_depuis < 1800.0 || usage >= 1.5)
}

/// Modèles chargés par L Katta lui-même : seuls ceux-là sont rendus (jamais un modèle chargé
/// par quelqu'un d'autre).
fn charges_par_nous() -> &'static Mutex<std::collections::HashSet<String>> {
    static C: OnceLock<Mutex<std::collections::HashSet<String>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// Entretien régulier (toutes les 10 min, démon du bureau) : charge le modèle local quand il
/// va servir, le rend quand il ne sert plus ou quand la mémoire libre manque.
pub fn entretenir_local() {
    let cat_ = catalogue();
    let choisi = local_du_moment(&cat_, "chat");
    entretenir_colibri(&cat_, choisi.as_ref());
    let Some(m) = choisi else { return };
    let Some(f) = cat_.fournisseurs.iter().find(|f| f.id == m.provider && f.id == "ollama_local") else { return };
    let racine = f.base_url.trim_end_matches('/').trim_end_matches("/v1").to_string();
    let noms = |v: Option<Value>| -> Vec<Value> { v.and_then(|v| v["models"].as_array().cloned()).unwrap_or_default() };
    let Some(ps) = get_json(&format!("{racine}/api/ps"), "") else { return };
    let charges: Vec<String> = noms(Some(ps)).iter().filter_map(|m| m["name"].as_str().map(String::from)).collect();
    let charge = charges.contains(&m.model_id);
    let taille = noms(get_json(&format!("{racine}/api/tags"), "")).iter().find(|x| x["name"] == m.model_id.as_str()).and_then(|x| x["size"].as_u64());
    let dispo = memoire_dispo();
    let place = if charge { dispo.is_none_or(|d| d > 512 * 1024 * 1024) } else { faut_precharger(&m.model_id, &charges, taille, dispo) };
    let (peine, usage) = etats().lock().map(|e| (e.peine, {
        use chrono::Timelike;
        usage_a(&e.heures, chrono::Local::now().hour() as usize)
    })).unwrap_or((0.0, 0.0));
    let nous = charges_par_nous().lock().map(|c| c.contains(&m.model_id)).unwrap_or(false);
    let garder = |keep: &str| {
        let _ = agent(300).post(format!("{racine}/api/generate")).send_json(json!({"model": m.model_id, "keep_alive": keep}));
    };
    if garder_chaud(place, now() - peine, usage) {
        // Chargé (ou gardé) pour 15 min : le prochain entretien décidera à nouveau.
        if !charge || nous {
            garder("15m");
            if let Ok(mut c) = charges_par_nous().lock() {
                c.insert(m.model_id.clone());
            }
        }
    } else if charge && nous && !crate::demandes::occupe() {
        // Plus utile (ou plus de place) : rendu tout de suite à la machine.
        garder("0");
        if let Ok(mut c) = charges_par_nous().lock() {
            c.remove(&m.model_id);
        }
    }
}

/// Colibrì installé par L Katta : lancé quand il va servir (mêmes règles que le modèle
/// d'Ollama), arrêté après 15 min de repos sinon.
fn entretenir_colibri(cat_: &Catalogue, choisi: Option<&Modele>) {
    let Some(i) = crate::colibri::installe() else { return };
    let f = cat_.fournisseurs.iter().find(|f| f.id == "colibri_local");
    let lui = choisi.is_some_and(|m| m.provider == "colibri_local" && m.model_id == i.modele_id);
    let (peine, usage) = etats().lock().map(|e| (e.peine, {
        use chrono::Timelike;
        usage_a(&e.heures, chrono::Local::now().hour() as usize)
    })).unwrap_or((0.0, 0.0));
    let place = match (choisi, f) {
        (Some(m), Some(f)) => place_pour_local(m, f),
        _ => false,
    };
    let chaud = lui && garder_chaud(place, now() - peine, usage);
    let tourne = crate::colibri::repond(&i);
    if chaud && !tourne {
        crate::colibri::demarrer(&i);
    } else if crate::colibri::a_arreter(tourne, crate::demandes::occupe(), chaud, crate::colibri::repos()) {
        crate::colibri::arreter();
    }
}

/// Sur secteur ? (ou sans batterie : ordinateur de bureau). Une course fait tourner la carte
/// graphique pour rien si le modèle en ligne gagne : jamais sur batterie.
fn secteur_depuis(sources: &[(String, bool)]) -> bool {
    let batterie = sources.iter().any(|(t, _)| t == "Battery");
    !batterie || sources.iter().any(|(t, en)| *en && t != "Battery")
}

fn sur_secteur() -> bool {
    let Ok(rd) = std::fs::read_dir("/sys/class/power_supply") else { return true };
    let lire = |p: std::path::PathBuf| std::fs::read_to_string(p).map(|s| s.trim().to_string()).unwrap_or_default();
    let sources: Vec<(String, bool)> = rd.flatten().map(|e| (lire(e.path().join("type")), lire(e.path().join("online")) == "1")).collect();
    secteur_depuis(&sources)
}

/// Le modèle local tient-il à côté de ce qui tourne ? Mêmes règles que le préchargement,
/// mais déjà chargé, c'est encore mieux.
fn place_pour_local(m: &Modele, f: &Fournisseur) -> bool {
    if let Some(i) = colibri_de(f) {
        return crate::colibri::repond(&i) || memoire_dispo().is_none_or(|d| d > i.taille + 512 * 1024 * 1024);
    }
    if f.id != "ollama_local" {
        return true;
    }
    let racine = f.base_url.trim_end_matches('/').trim_end_matches("/v1").to_string();
    let noms = |v: Option<Value>| -> Vec<Value> { v.and_then(|v| v["models"].as_array().cloned()).unwrap_or_default() };
    let charges: Vec<String> = noms(get_json(&format!("{racine}/api/ps"), "")).iter().filter_map(|m| m["name"].as_str().map(String::from)).collect();
    if charges.contains(&m.model_id) {
        return true;
    }
    let taille = noms(get_json(&format!("{racine}/api/tags"), "")).iter().find(|x| x["name"] == m.model_id.as_str()).and_then(|x| x["size"].as_u64());
    faut_precharger(&m.model_id, &charges, taille, memoire_dispo())
}

/// Le Colibrì installé par L Katta, si ce fournisseur est le sien.
fn colibri_de(f: &Fournisseur) -> Option<crate::colibri::Installe> {
    if f.id != "colibri_local" {
        return None;
    }
    crate::colibri::installe().filter(|i| i.url() == f.base_url.trim_end_matches('/'))
}

/// Préchargement décidé ? Seulement si le modèle n'est pas déjà chargé, si aucun autre modèle
/// de discussion n'occupe Ollama (on ne déloge jamais le modèle de quelqu'un d'autre ; un
/// petit modèle de vecteurs, celui du RAG, ne compte pas) et si la mémoire libre tient le
/// modèle (`taille` en octets, inconnue = on essaie).
fn faut_precharger(id: &str, charges: &[String], taille: Option<u64>, dispo: Option<u64>) -> bool {
    let autres = charges.iter().filter(|c| c.as_str() != id && !c.contains("embed"));
    autres.count() == 0 && !charges.iter().any(|c| c == id) && match (taille, dispo) {
        (Some(t), Some(d)) => d > t + 512 * 1024 * 1024,
        _ => true,
    }
}

/// Mémoire vive disponible (octets), lue dans /proc/meminfo.
fn memoire_dispo() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/meminfo").ok()?;
    let kb: u64 = s.lines().find_map(|l| l.strip_prefix("MemAvailable:"))?.trim().trim_end_matches("kB").trim().parse().ok()?;
    Some(kb * 1024)
}

/// Charge le modèle Ollama `id` en mémoire, dans un fil à part, sans rien lui demander
/// (`/api/generate` sans texte). Une fois par modèle toutes les 4 minutes au plus.
fn precharger(m: &Modele, f: &Fournisseur) {
    noter_peine();
    if let Some(i) = colibri_de(f) {
        // Colibrì dort : il démarre en quelques secondes, s'il a la place.
        if !crate::colibri::repond(&i) && place_pour_local(m, f) {
            std::thread::spawn(move || {
                crate::colibri::demarrer(&i);
            });
        }
        return;
    }
    if f.id != "ollama_local" {
        return;
    }
    static FAITS: OnceLock<Mutex<HashMap<String, std::time::Instant>>> = OnceLock::new();
    {
        let Ok(mut faits) = FAITS.get_or_init(Default::default).lock() else { return };
        if faits.get(&m.model_id).is_some_and(|t| t.elapsed() < Duration::from_secs(240)) {
            return;
        }
        faits.insert(m.model_id.clone(), std::time::Instant::now());
    }
    let racine = f.base_url.trim_end_matches('/').trim_end_matches("/v1").to_string();
    let id = m.model_id.clone();
    std::thread::spawn(move || {
        let noms = |v: Option<Value>| -> Vec<Value> { v.and_then(|v| v["models"].as_array().cloned()).unwrap_or_default() };
        let charges: Vec<String> = noms(get_json(&format!("{racine}/api/ps"), "")).iter().filter_map(|m| m["name"].as_str().map(String::from)).collect();
        let taille = noms(get_json(&format!("{racine}/api/tags"), "")).iter().find(|m| m["name"] == id.as_str()).and_then(|m| m["size"].as_u64());
        if !faut_precharger(&id, &charges, taille, memoire_dispo()) {
            return;
        }
        if let Ok(mut c) = charges_par_nous().lock() {
            c.insert(id.clone());
        }
        let _ = agent(300).post(format!("{racine}/api/generate")).send_json(json!({"model": id, "keep_alive": "10m"}));
    });
}

#[derive(Default)]
struct EtatGuet {
    /// Requête en ligne qui attend son premier mot, depuis quand.
    attend: Mutex<Option<std::time::Instant>>,
    fini: std::sync::atomic::AtomicBool,
}

/// Veille sur le premier mot d'un modèle en ligne : s'il tarde, le modèle local est chargé.
/// Le fil de veille s'arrête quand le `Guet` est lâché (fin de la complétion).
struct Guet(std::sync::Arc<EtatGuet>);

impl Guet {
    /// `action` est lancée une fois au plus, si un premier mot tarde plus que `delai`.
    fn lancer(action: Option<impl FnOnce() + Send + 'static>, delai: Duration) -> Guet {
        let e = std::sync::Arc::new(EtatGuet::default());
        if let Some(action) = action {
            let e2 = e.clone();
            std::thread::spawn(move || {
                use std::sync::atomic::Ordering;
                let pas = (delai / 8).clamp(Duration::from_millis(10), Duration::from_millis(250));
                while !e2.fini.load(Ordering::Relaxed) {
                    std::thread::sleep(pas);
                    if e2.attend.lock().ok().and_then(|a| *a).is_some_and(|t| t.elapsed() > delai) {
                        action();
                        return;
                    }
                }
            });
        }
        Guet(e)
    }
    /// `true` : une requête en ligne part (le chrono démarre) ; `false` : le premier mot
    /// est arrivé, ou c'est le local qui répond.
    fn attendre(&self, oui: bool) {
        if let Ok(mut a) = self.0.attend.lock() {
            *a = oui.then(std::time::Instant::now);
        }
    }
}

impl Drop for Guet {
    fn drop(&mut self) {
        self.0.fini.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Hors ligne, les modèles de la machine passent en tête (l'ordre est gardé entre eux) :
/// on ne perd plus de temps à attendre que les modèles en ligne échouent.
fn ordonner(mut chain: Vec<Modele>, en_ligne: bool) -> Vec<Modele> {
    if !en_ligne {
        chain.sort_by_key(|m| !m.local);
    }
    chain
}

fn record(key: &str, ok: bool, status: u16, msg: &str) {
    record_attente(key, ok, status, msg, None);
}

fn record_attente(key: &str, ok: bool, status: u16, msg: &str, attente: Option<f64>) {
    if !ok && contexte_trop_long(status, msg) {
        return;
    }
    let Ok(mut e) = etats().lock() else { return };
    let st = e.modeles.entry(key.to_string()).or_default();
    st.ok = st.ok * 0.97 + if ok { 1.0 } else { 0.0 };
    st.total = st.total * 0.97 + 1.0;
    if ok {
        st.echecs = 0;
        st.until = 0.0;
    } else if status != 400 {
        st.echecs += 1;
        let low = msg.to_lowercase();
        if status == 402 {
            st.until = now() + 12.0 * 3600.0;
            st.raison = "crédit épuisé".into();
        } else if let Some(a) = attente.filter(|a| *a > 0.0) {
            st.until = now() + a.clamp(5.0, 3600.0);
            st.raison = "limite de débit".into();
        } else if low.contains("daily") || low.contains("per day") || low.contains("per-day") || low.contains("quota") {
            // Quota du jour : jusqu'à minuit UTC.
            let t = now();
            st.until = (t / 86400.0).floor() * 86400.0 + 86400.0;
            st.raison = "quota du jour épuisé".into();
        } else {
            st.until = now() + (30.0 * 2f64.powi(st.echecs.min(6) as i32 - 1)).min(1800.0);
            st.raison = "en pause".into();
        }
    }
    save_etats(&e);
}

/// Réglages d'une complétion.
#[derive(Debug, Clone)]
pub struct Options {
    /// Modèles payants autorisés (et essayés en premier).
    pub payants: bool,
    pub max_tokens: u32,
    /// La demande contient une image : seuls les modèles de vision conviennent.
    pub vision: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self { payants: false, max_tokens: 1800, vision: false }
    }
}

/// Une complétion par le moteur intégré : essaie les meilleurs modèles l'un après l'autre.
/// Renvoie le message de l'assistant et le modèle qui a répondu.
/// Complète la conversation ; le texte arrive au fil de l'eau dans `on_delta` (une chaîne
/// vide veut dire « on recommence avec un autre modèle »).
pub fn complete(messages: &[Value], tools: &Value, preferred: &str, opts: &Options, on_delta: &mut dyn FnMut(&str)) -> Result<(Value, String), String> {
    let mut cat_ = catalogue();
    // Jamais rafraîchi (premier lancement, `lkatta demander` sans démon, app Android) : la
    // liste embarquée vieillit vite, les fournisseurs retirent leurs modèles. On la rafraîchit
    // avant de choisir (quelques secondes, une seule fois ; sans réseau, on garde le secours).
    // Le réseau n'est regardé que s'il y a un modèle local à mettre en tête.
    let local_dispo = cat_.modeles.iter().any(|m| m.local && m.tools && pause_of(&m.key()).is_none());
    let reseau_ok = !local_dispo || opts.vision || en_ligne_vite();
    if cat_.mis_a_jour == 0.0 && reseau_ok && refresh().is_ok() {
        cat_ = catalogue();
    }
    let last_user = messages.iter().rev().find(|m| m["role"] == "user").and_then(|m| m["content"].as_str()).unwrap_or("");
    let cat = classify(last_user);
    let mut chain = if opts.vision { route_vision(&cat_, opts.payants) } else { route(cat, preferred, &cat_, opts.payants) };
    chain = composer(chain);
    // Repli local : le meilleur modèle installé sur la machine (Ollama) est essayé en
    // dernier si aucun modèle en ligne ne répond, ou en tête sans réseau (`ordonner`).
    // Le modèle local est choisi d'après les mesures de cette machine (F5), sauf s'il a été
    // choisi exprès.
    let local_choisi = chain.first().is_some_and(|m| m.local && preferred != "auto" && !preferred.is_empty());
    if !opts.vision && !local_choisi && cat_.modeles.iter().any(|m| m.local) {
        chain.retain(|m| !m.local);
        if let Some(l) = local_du_moment(&cat_, cat) {
            chain.push(l);
        }
    }
    chain = ordonner(chain, reseau_ok);
    if chain.is_empty() {
        return Err(t!("tous les modèles gratuits sont en pause : réessaie dans un moment").into());
    }
    // Préchargement (F2) : le modèle local qui attend derrière des modèles en ligne est chargé
    // dès le premier signe de peine (un échec, un premier mot qui tarde), pour être chaud
    // quand son tour vient.
    let local = chain
        .iter()
        .position(|m| m.local)
        .filter(|&i| i > 0)
        .and_then(|i| cat_.fournisseurs.iter().find(|f| f.id == chain[i].provider).map(|f| (chain[i].clone(), f.clone())));
    let local_rang = chain.iter().position(|m| m.local);
    // Course (F3) : seulement sur secteur ; sinon, préchargement seul (F2).
    let course = local.is_some() && sur_secteur();
    let delai = premier_mot_tarde();
    let guet = Guet::lancer(local.clone().filter(|_| !course).map(|(m, f)| move || precharger(&m, &f)), delai);
    let mut on_delta = |d: &str| {
        if !d.is_empty() {
            guet.attendre(false);
        }
        on_delta(d)
    };
    let mut errors = vec![];
    let debut = std::time::Instant::now();
    let mut hors_ligne = false;
    // Le local a déjà répondu (mal) pendant une course : pas la peine de le relancer.
    let mut local_fini = false;
    for (rang, m) in chain.iter().enumerate() {
        if crate::demandes::arrete() {
            return Err(crate::demandes::ARRETE.into());
        }
        if m.local && local_fini {
            continue;
        }
        if !errors.is_empty()
            && !m.local
            && !course
            && let Some((lm, lf)) = &local
        {
            precharger(lm, lf);
        }
        // Trop de temps perdu en échecs : on s'arrête là plutôt que de faire attendre.
        if debut.elapsed() > Duration::from_secs(200) {
            errors.push(t!("(abandon : trop de temps perdu)").to_string());
            break;
        }
        // Sans réseau, seuls les modèles locaux peuvent répondre.
        if hors_ligne && !m.local {
            continue;
        }
        let Some(f) = cat_.fournisseurs.iter().find(|f| f.id == m.provider) else { continue };
        let issue = match &local {
            Some(l) if course && !m.local && !local_fini && local_rang.is_some_and(|r| r > rang) => {
                let c = courir((m.clone(), f.clone()), l.clone(), messages, tools, opts, &cat_.modeles, delai, &mut on_delta);
                local_fini |= c.local_fini;
                errors.extend(c.erreurs);
                hors_ligne |= c.hors_ligne;
                c.issue
            }
            _ => {
                on_delta("");
                guet.attendre(!m.local);
                essayer(m, f, messages, tools, opts, &cat_.modeles, &mut on_delta)
            }
        };
        match issue {
            Issue::Ok(msg, nom) => {
                // Qui a répondu : le local après une course gagnée, sinon ce modèle.
                let gagnant = if nom.ends_with(&format!("· {}", m.name)) { m } else { local.as_ref().map(|(l, _)| l).unwrap_or(m) };
                let choisi = preferred != "auto" && !preferred.is_empty();
                let texte = chain.first().and_then(|p| texte_repli(p, gagnant, choisi));
                REPLI.with(|r| *r.borrow_mut() = texte);
                return Ok((msg, nom));
            }
            Issue::Arret(e) => return Err(e),
            Issue::Echec(e) => errors.push(e),
            Issue::HorsLigne => {
                hors_ligne = true;
                errors.push(t!("pas de réseau").to_string());
            }
            Issue::Rien => {}
        }
    }
    Err(t!("Les modèles gratuits n'ont pas répondu ({}) :\n{}", cat, errors.join("\n")))
}

// --- fiabilité (F7) --------------------------------------------------------------------

thread_local! {
    /// Repli de la dernière complétion de ce fil (texte à montrer), pris par `repli`.
    static REPLI: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Le repli de la dernière complétion de ce fil, s'il y en a eu un : jamais de repli
/// silencieux vers un modèle plus faible (le fil le dit).
pub fn repli() -> Option<String> {
    REPLI.with(|r| r.borrow_mut().take())
}

/// Texte du repli : le local a répondu à la place des modèles en ligne, ou un autre modèle à
/// la place de celui choisi exprès. `None` : pas de repli à signaler.
fn texte_repli(premier: &Modele, gagnant: &Modele, choisi: bool) -> Option<String> {
    if gagnant.key() == premier.key() {
        return None;
    }
    if gagnant.local && !premier.local {
        return Some(t!("Réponse du modèle local {} : les modèles en ligne n'ont pas répondu à temps.", gagnant.name).to_string());
    }
    choisi.then(|| t!("{} a répondu à la place de {}, qui n'a pas répondu.", gagnant.name, premier.name).to_string())
}

/// Délai de garde sur le premier mot d'un modèle local : 3 fois son attente à froid mesurée
/// (entre 60 et 240 s) ; 240 s tant que rien n'est mesuré. Au-delà, il est abandonné.
fn garde_premier_mot_local(m: Option<&Mesure>) -> u64 {
    match m.map(|m| m.froid.max(m.chaud)).filter(|f| *f > 0.0) {
        Some(f) => (f * 3.0).clamp(60.0, 240.0) as u64,
        None => 240,
    }
}

// --- contexte court pour le local (F6) -------------------------------------------------

/// Historique gardé pour un modèle local (caractères, hors consignes) : un quart du budget
/// en ligne ; le local lit tout avant d'écrire, chaque millier de caractères se paie.
const BUDGET_LOCAL: usize = 12_000;
/// Outils proposés au plus à un modèle local.
const OUTILS_LOCAL: usize = 12;
/// Résultat d'outil gardé au plus pour un modèle local (caractères).
const SORTIE_LOCAL: usize = 3_000;

/// Mots utiles d'un texte (4 lettres et plus, en minuscules).
fn mots(t: &str) -> std::collections::HashSet<String> {
    t.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() >= 4).map(String::from).collect()
}

/// Contexte court pour un modèle local : les derniers échanges seulement (les questions plus
/// anciennes sont rappelées en une ligne chacune dans les consignes), les résultats d'outils
/// raccourcis, et les outils les plus utiles à cette question (ceux déjà appelés, puis ceux
/// dont la description partage des mots avec la question), dans leur ordre d'origine.
pub fn alleger(messages: &[Value], tools: &Value) -> (Vec<Value>, Value) {
    let (systeme, reste): (Vec<&Value>, Vec<&Value>) = messages.iter().partition(|m| m["role"] == "system");
    let reste: Vec<Value> = reste
        .into_iter()
        .map(|m| {
            let mut m = m.clone();
            if m["role"] == "tool"
                && let Some(c) = m["content"].as_str()
                && c.chars().count() > SORTIE_LOCAL
            {
                m["content"] = json!(format!("{}\n…(coupé)", c.chars().take(SORTIE_LOCAL).collect::<String>()));
            }
            m
        })
        .collect();
    let garde = crate::brain::Brain::ajuster(&reste, BUDGET_LOCAL);
    let omis = &reste[..reste.len() - garde.len()];
    let anciennes: Vec<String> = omis
        .iter()
        .filter(|m| m["role"] == "user")
        .filter_map(|m| m["content"].as_str())
        .map(|q| q.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(150).collect())
        .collect();
    let mut sortie: Vec<Value> = systeme.into_iter().cloned().collect();
    if !anciennes.is_empty() {
        let rappel = format!("\n\nQuestions plus anciennes de cette conversation (résumé) :\n- {}", anciennes[anciennes.len().saturating_sub(6)..].join("\n- "));
        match sortie.first_mut() {
            Some(s) => s["content"] = json!(format!("{}{rappel}", s["content"].as_str().unwrap_or(""))),
            None => sortie.push(json!({"role": "system", "content": rappel.trim()})),
        }
    }
    sortie.extend(garde);
    // Outils : ceux déjà appelés d'abord, puis les plus proches de la question.
    let Some(liste) = tools.as_array().filter(|l| l.len() > OUTILS_LOCAL) else { return (sortie, tools.clone()) };
    let appeles: std::collections::HashSet<String> = sortie
        .iter()
        .flat_map(|m| m["tool_calls"].as_array().cloned().unwrap_or_default())
        .filter_map(|c| c["function"]["name"].as_str().map(String::from))
        .collect();
    let question = mots(sortie.iter().rev().find(|m| m["role"] == "user").and_then(|m| m["content"].as_str()).unwrap_or(""));
    let mut notes: Vec<(usize, i64)> = liste
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let nom = t["function"]["name"].as_str().unwrap_or("");
            let texte = format!("{} {}", nom.replace('_', " "), t["function"]["description"].as_str().unwrap_or(""));
            let communs = mots(&texte).intersection(&question).count() as i64;
            (i, if appeles.contains(nom) { 1000 } else { 0 } + communs * 10 - i as i64 / 10)
        })
        .collect();
    notes.sort_by_key(|(_, n)| -n);
    let mut gardes: Vec<usize> = notes.into_iter().take(OUTILS_LOCAL).map(|(i, _)| i).collect();
    gardes.sort();
    (sortie, Value::Array(gardes.into_iter().map(|i| liste[i].clone()).collect()))
}

/// Fin d'un essai sur un modèle.
enum Issue {
    /// Réponse et « fournisseur · modèle ».
    Ok(Value, String),
    /// Demande arrêtée (ou course perdue).
    Arret(String),
    /// Échec à noter dans la liste des erreurs.
    Echec(String),
    /// Le réseau est coupé.
    HorsLigne,
    /// Rien à dire (course : les erreurs sont déjà rangées).
    Rien,
}

/// Un essai sur un modèle : demande en flux, puis renvoi sans « temperature » ou sans outils
/// si le modèle les refuse (une fois chacun). Le texte arrive dans `on_delta`.
fn essayer(m: &Modele, f: &Fournisseur, messages: &[Value], tools: &Value, opts: &Options, tous: &[Modele], on_delta: &mut dyn FnMut(&str)) -> Issue {
    let court;
    let (messages, tools) = if m.local {
        court = alleger(messages, tools);
        (&court.0[..], &court.1)
    } else {
        (messages, tools)
    };
    let mut body = json!({
        "model": m.model_id,
        "messages": messages,
        "temperature": 0.4,
        "max_tokens": opts.max_tokens,
        "stream": true,
    });
    if tools.as_array().is_some_and(|t| !t.is_empty()) {
        body["tools"] = tools.clone();
        body["tool_choice"] = json!("auto");
    }
    // Les modèles Claude récents refusent ce réglage.
    if f.id == "anthropic" {
        body.as_object_mut().map(|o| o.remove("temperature"));
    }
    let key = m.key();
    if let Some(i) = colibri_de(f)
        && !crate::colibri::demarrer(&i)
    {
        return Issue::Echec(t!("Colibrì ne démarre pas.").into());
    }
    for _essai in 0..3 {
        let agent = if m.local { agent_garde(300, garde_premier_mot_local(mesures().get(&key))) } else { agent(120) };
        let mut req = agent.post(format!("{}/chat/completions", f.base_url)).header("Content-Type", "application/json");
        if f.avec_cle {
            let Some(k) = crate::cles::cle(&f.id) else { return Issue::Rien };
            req = req.header("Authorization", &format!("Bearer {k}"));
            if f.id == "anthropic" {
                req = req.header("x-api-key", &k);
            }
        }
        // Attente du premier mot, mesurée chez les modèles en ligne (délai de F2 et F3) ; chez
        // le local, premier mot à froid ou à chaud et débit (F5).
        let ollama = (m.local && f.id == "ollama_local").then(|| racine_ollama(f));
        let froid = ollama.as_ref().is_some_and(|r| ollama_ps(r).is_some_and(|c| !c.iter().any(|(n, _, _)| *n == m.model_id)));
        let depart = std::time::Instant::now();
        let mut premier: Option<Duration> = None;
        let mut morceaux = 0u32;
        let mut on_delta = |d: &str| {
            if !d.is_empty() {
                morceaux += 1;
                if premier.is_none() {
                    premier = Some(depart.elapsed());
                    if !m.local {
                        noter_premier_mot(depart.elapsed());
                    }
                }
            }
            on_delta(d)
        };
        match req.send_json(&body) {
            Ok(mut r) => {
                let status = r.status().as_u16();
                let sse = r.headers().get("content-type").and_then(|v| v.to_str().ok()).is_some_and(|c| c.contains("event-stream"));
                let lu = if status < 400 { Some(crate::flux::lire(r.body_mut().as_reader(), sse, &mut on_delta)) } else { None };
                match lu {
                    Some(Ok((msg, _))) if !reponse_vide(&msg) => {
                        record(&key, true, status, "");
                        if m.local {
                            noter_usage_local();
                            if f.id == "colibri_local" {
                                crate::colibri::noter_usage();
                            }
                            // Tout local est mesuré (Colibrì garde son modèle chargé : à
                            // chaud) ; la mémoire n'est connue que par Ollama.
                            let flux = premier.map(|p| depart.elapsed().saturating_sub(p)).unwrap_or_default();
                            let memoire = ollama.as_ref().and_then(|r| ollama_ps(r)).and_then(|c| c.into_iter().find(|(n, _, _)| *n == m.model_id)).map(|(_, a, b)| (a, b));
                            noter_mesure(&key, froid, premier, morceaux, flux, memoire);
                        } else {
                            noter_reseau(true);
                        }
                        return Issue::Ok(msg, format!("{} · {}", f.nom, m.name));
                    }
                    Some(Ok(_)) => {
                        // Rien d'utile (seulement de la réflexion, ou rien) : au suivant.
                        record(&key, false, status, "réponse vide");
                        return Issue::Echec(format!("{} : {}", m.name, t!("réponse vide")));
                    }
                    Some(Err(e)) if crate::demandes::est_arret(&e) => return Issue::Arret(e),
                    _ => {
                        let err = match lu {
                            Some(Err(e)) => e,
                            _ => r.body_mut().read_json::<Value>().ok().and_then(|v| v.pointer("/error/message").and_then(Value::as_str).map(String::from)).unwrap_or_else(|| "réponse vide".into()),
                        };
                        let l = err.to_lowercase();
                        if status == 400 && l.contains("temperature") && body.get("temperature").is_some() {
                            body.as_object_mut().map(|o| o.remove("temperature"));
                            continue;
                        }
                        if (400..500).contains(&status) && (l.contains("does not support tools") || l.contains("tools are not supported") || l.contains("tool use is not supported")) && body.get("tools").is_some() {
                            body.as_object_mut().map(|o| {
                                o.remove("tools");
                                o.remove("tool_choice");
                            });
                            continue;
                        }
                        if status == 401 || status == 403 {
                            pause_provider(&m.provider, tous);
                        }
                        record_attente(&key, false, status, &err, attente(r.headers()));
                        if !m.local {
                            noter_peine();
                        }
                        return Issue::Echec(format!("{} : HTTP {status} {err}", m.name));
                    }
                }
            }
            Err(e) => {
                if crate::demandes::arrete() {
                    return Issue::Arret(crate::demandes::ARRETE.into());
                }
                // Réseau coupé : ce n'est la faute d'aucun modèle ; on file vers le local.
                if !m.local {
                    noter_peine();
                    if !en_ligne() {
                        return Issue::HorsLigne;
                    }
                }
                record(&key, false, 0, &e.to_string());
                return Issue::Echec(format!("{} : {e}", m.name));
            }
        }
    }
    Issue::Rien
}

/// Bilan d'une course.
struct Course {
    issue: Issue,
    erreurs: Vec<String>,
    hors_ligne: bool,
    /// Le local a fini (mal) : inutile de le relancer plus loin dans la chaîne.
    local_fini: bool,
}

enum Signal {
    Mot(usize, String),
    Fin(usize, Issue),
}

/// Course (F3) : le modèle en ligne `a` part seul ; si son premier mot tarde plus que `delai`,
/// le local `b` part aussi, et le premier qui écrit gagne : l'autre est arrêté (drapeau
/// d'abandon de son fil). Seul le message du gagnant est rendu : ses outils ne sont lancés
/// qu'une fois, jamais ceux du perdant.
#[allow(clippy::too_many_arguments)]
fn courir(a: (Modele, Fournisseur), b: (Modele, Fournisseur), messages: &[Value], tools: &Value, opts: &Options, tous: &[Modele], delai: Duration, on_delta: &mut dyn FnMut(&str)) -> Course {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let (tx, rx) = std::sync::mpsc::channel::<Signal>();
    let numero = crate::demandes::demande();
    let partage = Arc::new((messages.to_vec(), tools.clone(), opts.clone(), tous.to_vec()));
    let abandons = [Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false))];
    let lancer = |rang: usize, (m, f): (Modele, Fournisseur)| {
        let (tx, partage, abandon) = (tx.clone(), partage.clone(), abandons[rang].clone());
        std::thread::spawn(move || {
            crate::demandes::adopter(numero);
            crate::demandes::abandon_si(abandon);
            let tx2 = tx.clone();
            let (messages, tools, opts, tous) = &*partage;
            let issue = essayer(&m, &f, messages, tools, opts, tous, &mut |d: &str| {
                if !d.is_empty() {
                    let _ = tx2.send(Signal::Mot(rang, d.to_string()));
                }
            });
            let _ = tx.send(Signal::Fin(rang, issue));
        });
    };
    let mut c = Course { issue: Issue::Rien, erreurs: vec![], hors_ligne: false, local_fini: false };
    let tout_abandonner = || abandons.iter().for_each(|a| a.store(true, Ordering::Relaxed));
    on_delta("");
    lancer(0, a);
    let depart = std::time::Instant::now();
    let mut b = Some(b);
    let mut vivants = 1;
    let mut gagnant: Option<usize> = None;
    loop {
        if crate::demandes::arrete() {
            tout_abandonner();
            c.issue = Issue::Arret(crate::demandes::ARRETE.into());
            return c;
        }
        // Le premier mot tarde : le local part aussi, s'il a la place.
        if gagnant.is_none()
            && depart.elapsed() >= delai
            && let Some(l) = b.take()
            && place_pour_local(&l.0, &l.1)
        {
            noter_peine();
            lancer(1, l);
            vivants += 1;
        }
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(Signal::Mot(r, d)) => {
                if gagnant.is_none() {
                    gagnant = Some(r);
                    b = None;
                    abandons[1 - r].store(true, Ordering::Relaxed);
                }
                if gagnant == Some(r) {
                    on_delta(&d);
                }
            }
            Ok(Signal::Fin(r, issue)) => {
                vivants -= 1;
                let perdant = abandons[r].load(Ordering::Relaxed);
                match issue {
                    // Réponse sans texte (appels d'outils seulement) : la première finie gagne.
                    Issue::Ok(msg, nom) if !perdant => {
                        abandons[1 - r].store(true, Ordering::Relaxed);
                        c.issue = Issue::Ok(msg, nom);
                        return c;
                    }
                    Issue::Arret(e) if !perdant => {
                        tout_abandonner();
                        c.issue = Issue::Arret(e);
                        return c;
                    }
                    Issue::Echec(e) if !perdant => {
                        c.erreurs.push(e);
                        c.local_fini |= r == 1;
                    }
                    Issue::HorsLigne => {
                        c.hors_ligne = true;
                        c.erreurs.push(t!("pas de réseau").to_string());
                        // Le local n'a pas besoin du réseau : il part tout de suite.
                        if let Some(l) = b.take().filter(|l| place_pour_local(&l.0, &l.1)) {
                            lancer(1, l);
                            vivants += 1;
                        }
                    }
                    _ => {}
                }
                // Le gagnant a échoué en route : son texte est à reprendre.
                if gagnant == Some(r) {
                    gagnant = None;
                    on_delta("");
                }
                // Plus personne en lice (si l'en-ligne a échoué avant que le local parte, la
                // chaîne continue, avec une nouvelle course sur le modèle suivant).
                if vivants == 0 {
                    return c;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return c,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seed_is_usable_without_keys() {
        let c = seed();
        assert!(c.fournisseurs.iter().all(|f| !f.avec_cle && f.base_url.starts_with("https://")));
        assert!(c.modeles.iter().filter(|m| m.tools).count() >= 10, "{}", c.modeles.len());
        assert!(!c.fournisseurs.iter().any(|f| f.base_url.contains("huggingface")));
    }

    #[test]
    fn classifies_requests() {
        assert_eq!(classify("corrige ce bug dans ma fonction python"), "code");
        assert_eq!(classify("résous l'équation x^2 + 3x = 4"), "math");
        assert_eq!(classify("traduis ce texte en anglais"), "translation");
        assert_eq!(classify("rédige une lettre de motivation"), "writing");
        assert_eq!(classify("salut, ça va ?"), "chat");
    }

    #[test]
    fn routes_by_category_and_preference() {
        let c = seed();
        let code = route("code", "auto", &c, false);
        assert!(!code.is_empty() && code.iter().all(|m| m.tools));
        // Le meilleur en code a la meilleure note de code (à fiabilité égale).
        let best = code[0].score("code");
        assert!(code.iter().all(|m| m.score("code") <= best + 0.3));
        let pick = code.last().unwrap().key();
        assert_eq!(route("code", &pick, &c, false)[0].key(), pick);
    }

    #[test]
    fn hors_ligne_le_local_passe_en_tete() {
        let m = |id: &str, local: bool| Modele { provider: "p".into(), model_id: id.into(), name: id.into(), tools: true, vision: false, quality: HashMap::new(), local, payant: false };
        let chain = vec![m("a", false), m("b", false), m("l1", true), m("c", false), m("l2", true)];
        let ids = |v: Vec<Modele>| v.into_iter().map(|m| m.model_id).collect::<Vec<_>>();
        assert_eq!(ids(ordonner(chain.clone(), true)), ["a", "b", "l1", "c", "l2"]);
        assert_eq!(ids(ordonner(chain, false)), ["l1", "l2", "a", "b", "c"]);
        // Hors ligne : regardé à nouveau après 15 s ; en ligne : gardé une minute.
        assert!(etat_frais(false, Duration::from_secs(10)) && !etat_frais(false, Duration::from_secs(20)));
        assert!(etat_frais(true, Duration::from_secs(50)) && !etat_frais(true, Duration::from_secs(70)));
    }

    #[test]
    fn precharge_sans_deloger_personne() {
        let go = 1024 * 1024 * 1024;
        assert!(faut_precharger("qwen3:4b", &[], Some(3 * go), Some(6 * go)));
        assert!(faut_precharger("qwen3:4b", &[], None, None));
        // Déjà chargé : rien à faire.
        assert!(!faut_precharger("qwen3:4b", &["qwen3:4b".into()], Some(3 * go), Some(6 * go)));
        // Un autre modèle sert (à quelqu'un d'autre) : on ne le déloge pas.
        assert!(!faut_precharger("qwen3:4b", &["phi4:14b".into()], Some(3 * go), Some(16 * go)));
        assert!(faut_precharger("qwen3:4b", &["nomic-embed-text:latest".into()], Some(3 * go), Some(6 * go)));
        // Pas assez de mémoire libre.
        assert!(!faut_precharger("qwen3:4b", &[], Some(3 * go), Some(3 * go)));
    }

    #[test]
    fn guet_du_premier_mot() {
        use std::sync::atomic::{AtomicU32, Ordering};
        use std::sync::Arc;
        let essai = |scenario: &dyn Fn(&Guet)| {
            let n = Arc::new(AtomicU32::new(0));
            let n2 = n.clone();
            let g = Guet::lancer(Some(move || {
                n2.fetch_add(1, Ordering::SeqCst);
            }), Duration::from_millis(80));
            scenario(&g);
            drop(g);
            std::thread::sleep(Duration::from_millis(60));
            n.load(Ordering::SeqCst)
        };
        // Le premier mot tarde : le local est chargé, une seule fois.
        assert_eq!(essai(&|g| {
            g.attendre(true);
            std::thread::sleep(Duration::from_millis(300));
        }), 1);
        // Le premier mot arrive à temps : rien.
        assert_eq!(essai(&|g| {
            g.attendre(true);
            std::thread::sleep(Duration::from_millis(30));
            g.attendre(false);
            std::thread::sleep(Duration::from_millis(200));
        }), 0);
        // Fin de la complétion avant le délai : le fil s'arrête sans rien lancer.
        assert_eq!(essai(&|g| g.attendre(true)), 0);
    }

    #[test]
    fn au_chaud_selon_l_usage() {
        let mut h = vec![0.0; 24];
        h[8] = 2.0;
        h[23] = 1.0;
        h[0] = 1.6;
        // Heure d'usage, ou l'heure d'avant (on prend de l'avance) ; minuit suit 23 h.
        assert_eq!(usage_a(&h, 8), 2.0);
        assert_eq!(usage_a(&h, 7), 2.0);
        assert_eq!(usage_a(&h, 9), 0.0);
        assert_eq!(usage_a(&h, 23), 1.6);
        assert_eq!(usage_a(&[], 5), 0.0);
        // En ligne qui a peiné il y a 10 min : gardé ; il y a 2 h, sans usage : rendu.
        assert!(garder_chaud(true, 600.0, 0.0));
        assert!(!garder_chaud(true, 7200.0, 0.5));
        assert!(garder_chaud(true, 7200.0, 1.5));
        // Jamais sans la place, quoi qu'il arrive.
        assert!(!garder_chaud(false, 10.0, 5.0));
    }

    /// Entretien sur le vrai Ollama, en lecture seule tant qu'un autre modèle y est chargé
    /// (il ne doit être ni délogé ni rendu) : `cargo test -p lkatta-coeur entretien_reel --
    /// --ignored`, en comparant `/api/ps` avant et après.
    #[test]
    #[ignore]
    fn entretien_reel() {
        entretenir_local();
    }

    #[test]
    fn choix_du_local_d_apres_les_mesures() {
        let go = 1024 * 1024 * 1024;
        let m = |id: &str, q: f32| Modele { provider: "ollama_local".into(), model_id: id.into(), name: id.into(), tools: true, vision: false, quality: HashMap::from([("chat".to_string(), q)]), local: true, payant: false };
        let gros = m("gros", 0.8);
        let petit = m("petit", 0.6);
        let tous = vec![gros.clone(), petit.clone()];
        let tailles = HashMap::from([("gros".to_string(), 9 * go), ("petit".to_string(), 2 * go)]);
        let rien = HashMap::new();
        let nom = |x: Option<Modele>| x.map(|m| m.model_id).unwrap_or_default();
        // Sans mesure, assez de mémoire : le meilleur.
        assert_eq!(nom(choisir_local(&tous, "chat", &rien, &[], &tailles, Some(16 * go))), "gros");
        // Mémoire libre trop juste pour le gros : le petit.
        assert_eq!(nom(choisir_local(&tous, "chat", &rien, &[], &tailles, Some(6 * go))), "petit");
        // Déjà chargé : il tient forcément.
        assert_eq!(nom(choisir_local(&tous, "chat", &rien, &["gros".into()], &tailles, Some(go))), "gros");
        // Mesuré : la carte graphique en prend 7 Go, il ne reste que 2 Go en mémoire vive.
        let mesure = HashMap::from([("ollama_local:gros".to_string(), Mesure { memoire: 9 * go, vram: 7 * go, debit: 12.0, ..Default::default() })]);
        assert_eq!(nom(choisir_local(&tous, "chat", &mesure, &[], &tailles, Some(6 * go))), "gros");
        // Trop lent ici (2 morceaux/s) : écarté tant que le petit convient.
        let lent = HashMap::from([("ollama_local:gros".to_string(), Mesure { debit: 2.0, ..Default::default() })]);
        assert_eq!(nom(choisir_local(&tous, "chat", &lent, &[], &tailles, Some(16 * go))), "petit");
        // Rien ne tient : aucun.
        assert_eq!(nom(choisir_local(&tous, "chat", &rien, &[], &tailles, Some(go))), "");
    }

    /// Choix du local sur cette machine, en lecture seule : `cargo test -p lkatta-coeur
    /// choix_reel -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn choix_reel() {
        let c = catalogue();
        println!("local choisi : {:?}", local_du_moment(&c, "chat").map(|m| m.model_id));
        println!("mesures : {:?}", mesures());
    }

    #[test]
    fn contexte_court_pour_le_local() {
        let mut h = vec![json!({"role": "system", "content": "Consignes."})];
        for i in 0..20 {
            h.push(json!({"role": "user", "content": format!("question numéro {i} {}", "x".repeat(1500))}));
            h.push(json!({"role": "assistant", "content": "y".repeat(1500)}));
        }
        h.push(json!({"role": "user", "content": "Quel temps fait-il demain à Antananarivo ?"}));
        h.push(json!({"role": "assistant", "content": "", "tool_calls": [{"id": "1", "type": "function", "function": {"name": "lire_fichier", "arguments": "{}"}}]}));
        h.push(json!({"role": "tool", "tool_call_id": "1", "name": "lire_fichier", "content": "z".repeat(10_000)}));
        let outil = |n: &str, d: &str| json!({"type": "function", "function": {"name": n, "description": d}});
        let mut outils: Vec<Value> = (0..30).map(|i| outil(&format!("outil_{i}"), "fait autre chose")).collect();
        outils.push(outil("meteo", "Donne le temps qu'il fera demain dans une ville"));
        outils.push(outil("lire_fichier", "Lit un fichier"));
        let (m, t) = alleger(&h, &json!(outils));
        // Taille tenue, consignes en tête avec le rappel des anciennes questions.
        let taille: usize = m.iter().skip(1).map(|x| x.to_string().len()).sum();
        assert!(taille <= BUDGET_LOCAL + 200, "{taille}");
        let sys = m[0]["content"].as_str().unwrap();
        assert!(sys.starts_with("Consignes.") && sys.contains("question numéro"), "{sys}");
        // La dernière question et le résultat d'outil, raccourci, sont là.
        assert!(m.iter().any(|x| x["content"].as_str().is_some_and(|c| c.contains("Antananarivo"))));
        let sortie = m.iter().find(|x| x["role"] == "tool").unwrap()["content"].as_str().unwrap();
        assert!(sortie.chars().count() < SORTIE_LOCAL + 20);
        // Outils : 12 au plus, l'outil déjà appelé et celui qui parle du temps de demain gardés.
        let noms: Vec<&str> = t.as_array().unwrap().iter().map(|x| x["function"]["name"].as_str().unwrap()).collect();
        assert_eq!(noms.len(), OUTILS_LOCAL);
        assert!(noms.contains(&"meteo") && noms.contains(&"lire_fichier"), "{noms:?}");
        // Court déjà : rien ne change.
        let peu = vec![h[0].clone(), json!({"role": "user", "content": "salut"})];
        let (m2, t2) = alleger(&peu, &json!([outil("a", "b")]));
        assert_eq!(m2, peu);
        assert_eq!(t2.as_array().unwrap().len(), 1);
    }

    #[test]
    fn repli_jamais_silencieux() {
        let m = |id: &str, local: bool| Modele { provider: "p".into(), model_id: id.into(), name: id.into(), tools: true, vision: false, quality: HashMap::new(), local, payant: false };
        let (a, b, l) = (m("a", false), m("b", false), m("l", true));
        assert_eq!(texte_repli(&a, &a, true), None);
        // Le local après les modèles en ligne : toujours dit.
        assert!(texte_repli(&a, &l, false).is_some_and(|t| t.contains("local l")));
        // Un autre modèle gratuit en ligne : dit seulement si le premier était choisi exprès.
        assert_eq!(texte_repli(&a, &b, false), None);
        assert!(texte_repli(&a, &b, true).is_some_and(|t| t.contains("b a répondu à la place de a")));
        // Garde du premier mot local.
        assert_eq!(garde_premier_mot_local(None), 240);
        assert_eq!(garde_premier_mot_local(Some(&Mesure { froid: 10.0, ..Default::default() })), 60);
        assert_eq!(garde_premier_mot_local(Some(&Mesure { froid: 40.0, ..Default::default() })), 120);
        assert_eq!(garde_premier_mot_local(Some(&Mesure { froid: 200.0, ..Default::default() })), 240);
    }

    #[test]
    fn reconnait_colibri() {
        let liste = |owned: &str, id: &str| json!({"object": "list", "data": [{"id": id, "object": "model", "owned_by": owned}]});
        assert_eq!(colibri_reconnu(&liste("colibri", "qwen3-4b"), false), Some(vec!["qwen3-4b".to_string()]));
        assert_eq!(colibri_reconnu(&liste("library", "bonsai-4b"), false), Some(vec!["bonsai-4b".to_string()]));
        // Un autre serveur compatible OpenAI sur le port 8000 : pas pris pour Colibrì…
        assert_eq!(colibri_reconnu(&liste("vllm", "mistral-7b"), false), None);
        // … sauf à une adresse choisie exprès.
        assert!(colibri_reconnu(&liste("vllm", "mistral-7b"), true).is_some());
        // Pas une liste de modèles (une page web, une autre API) : non.
        assert_eq!(colibri_reconnu(&json!({"status": "ok"}), true), None);
        assert_eq!(colibri_reconnu(&json!({"data": []}), true), None);
        assert_eq!(adresse_colibri("auto"), Some((COLIBRI.to_string(), false)));
        assert_eq!(adresse_colibri(""), Some((COLIBRI.to_string(), false)));
        assert_eq!(adresse_colibri("non"), None);
        assert_eq!(adresse_colibri("http://127.0.0.1:9000/v1/"), Some(("http://127.0.0.1:9000/v1".to_string(), true)));
    }

    #[test]
    fn mesures_en_moyenne() {
        assert_eq!(moyenne(0.0, 4.0), 4.0);
        assert!((moyenne(10.0, 0.0) - 7.0).abs() < 1e-9);
    }

    #[test]
    fn delai_et_secteur() {
        assert_eq!(delai_premier_mot(0.0), Duration::from_secs(8));
        assert_eq!(delai_premier_mot(0.5), Duration::from_secs(4));
        assert_eq!(delai_premier_mot(3.0), Duration::from_secs_f64(7.5));
        assert_eq!(delai_premier_mot(30.0), Duration::from_secs(20));
        let s = |v: &[(&str, bool)]| secteur_depuis(&v.iter().map(|(t, o)| (t.to_string(), *o)).collect::<Vec<_>>());
        assert!(s(&[]));
        assert!(s(&[("Mains", true), ("Battery", false)]));
        assert!(!s(&[("Mains", false), ("Battery", false)]));
        assert!(s(&[("Battery", false), ("USB", true)]));
    }

    /// Faux fournisseur : attend `pause`, puis envoie `texte` en flux (deux morceaux, 100 ms
    /// d'écart). Rend son adresse.
    fn faux_serveur(pause: Duration, texte: &'static str) -> String {
        use std::io::{BufRead, BufReader, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let adresse = format!("http://{}/v1", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                std::thread::spawn(move || {
                    let mut r = BufReader::new(c.try_clone().unwrap());
                    let mut taille = 0;
                    loop {
                        let mut ligne = String::new();
                        if r.read_line(&mut ligne).unwrap_or(0) == 0 || ligne == "\r\n" {
                            break;
                        }
                        if let Some(v) = ligne.to_lowercase().strip_prefix("content-length:") {
                            taille = v.trim().parse().unwrap_or(0);
                        }
                    }
                    let mut corps = vec![0; taille];
                    let _ = std::io::Read::read_exact(&mut r, &mut corps);
                    std::thread::sleep(pause);
                    let mut c = c;
                    let _ = c.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n");
                    let (a, b) = texte.split_at(texte.len() / 2);
                    for morceau in [a, b] {
                        let _ = c.write_all(format!("data: {}\n\n", json!({"choices": [{"delta": {"content": morceau}}]})).as_bytes());
                        let _ = c.flush();
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    let _ = c.write_all(b"data: [DONE]\n\n");
                });
            }
        });
        adresse
    }

    /// Course entre deux faux fournisseurs. Écrit l'état du moteur : seulement avec un
    /// XDG_DATA_HOME d'essai (`XDG_DATA_HOME=$(mktemp -d) cargo test -p lkatta-coeur course --
    /// --ignored`).
    #[test]
    #[ignore]
    fn course_entre_en_ligne_et_local() {
        let d = std::env::var("XDG_DATA_HOME").unwrap_or_default();
        assert!(d.starts_with("/tmp/"), "XDG_DATA_HOME d'essai requis");
        let modele = |p: &str, local: bool| Modele { provider: p.into(), model_id: p.into(), name: p.into(), tools: true, vision: false, quality: HashMap::new(), local, payant: false };
        let f = |p: &str, url: String| Fournisseur { id: p.into(), nom: p.into(), base_url: url, avec_cle: false };
        let lancer = |pause_ligne: u64, delai: u64| {
            let a = (modele("ligne", false), f("ligne", faux_serveur(Duration::from_millis(pause_ligne), "réponse en ligne")));
            let b = (modele("local", true), f("local", faux_serveur(Duration::ZERO, "réponse locale")));
            let mut vu = String::new();
            let c = courir(a, b, &[json!({"role": "user", "content": "salut"})], &json!([]), &Options::default(), &[], Duration::from_millis(delai), &mut |d| {
                if d.is_empty() { vu.clear() } else { vu.push_str(d) }
            });
            let nom = match c.issue { Issue::Ok(_, nom) => nom, _ => String::new() };
            (nom, vu)
        };
        // L'en-ligne tarde : le local part après 200 ms et gagne ; on ne voit que son texte.
        assert_eq!(lancer(1500, 200), ("local · local".into(), "réponse locale".into()));
        // L'en-ligne répond vite : le local ne part jamais.
        assert_eq!(lancer(0, 400), ("ligne · ligne".into(), "réponse en ligne".into()));
    }

    /// Sans réseau (`unshare -rn` sur le binaire d'essai) : la réponse arrive vite et
    /// l'état est gardé (le second appel ne regarde plus).
    #[test]
    #[ignore]
    fn sans_reseau_reel() {
        let t = std::time::Instant::now();
        assert!(!en_ligne_vite());
        assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
        let t = std::time::Instant::now();
        assert!(!en_ligne_vite());
        assert!(t.elapsed() < Duration::from_millis(5));
    }

    #[test]
    fn reads_rate_limit_delays() {
        assert_eq!(duree("20s"), Some(20.0));
        assert_eq!(duree("1m30s"), Some(90.0));
        assert_eq!(duree("1.5s"), Some(1.5));
        assert_eq!(duree("250ms"), Some(0.25));
        assert_eq!(duree("2h"), Some(7200.0));
        assert_eq!(duree("45"), Some(45.0));
        assert_eq!(duree("bientôt"), None);
        assert!(contexte_trop_long(400, "This model's maximum context length is 8192 tokens"));
        assert!(!contexte_trop_long(429, "context"));
        let mut h = ureq::http::HeaderMap::new();
        h.insert("retry-after", "12".parse().unwrap());
        assert_eq!(attente(&h), Some(12.0));
    }

    #[test]
    fn paid_models_only_when_chosen_or_allowed() {
        let mut c = seed();
        let mut p = c.modeles.iter().find(|m| m.tools).unwrap().clone();
        p.provider = "anthropic".into();
        p.model_id = "claude-test".into();
        p.payant = true;
        let key = p.key();
        c.modeles.push(p);
        assert!(!route("chat", "auto", &c, false).iter().any(|m| m.payant));
        assert_eq!(route("chat", &key, &c, false)[0].key(), key);
        assert_eq!(route("chat", "auto", &c, true)[0].key(), key);
        // Jamais une chaîne faite que de modèles payants : des gratuits suivent.
        let mut beaucoup = c.clone();
        for i in 0..6 {
            let mut x = beaucoup.modeles.iter().find(|m| m.payant).unwrap().clone();
            x.model_id = format!("claude-{i}");
            beaucoup.modeles.push(x);
        }
        let ch = composer(route("chat", "auto", &beaucoup, true));
        assert_eq!(ch.iter().filter(|m| m.payant).count(), 2);
        assert!(ch.len() >= 5 && !ch[2].payant);
        assert!(reponse_vide(&json!({"content": "<think>hmm</think>"})));
        assert!(!reponse_vide(&json!({"content": "", "tool_calls": [{"id": "a"}]})));
    }

    #[test]
    fn estimates_unknown_models() {
        let q = estimate("Llama-3.3-70B-Instruct", &[]);
        let small = estimate("tiny-1b", &[]);
        assert!(q["chat"] > small["chat"]);
    }
}

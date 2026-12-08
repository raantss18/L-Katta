//! Ce que les deux côtés ont en commun : appareil lié, notification, adresses, code QR.

use std::net::{IpAddr, SocketAddr};

use base64::Engine;
use base64::engine::general_purpose::{STANDARD as B64, URL_SAFE_NO_PAD as B64URL};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::echange::empreinte;
use crate::erreur::{Erreur, err};

pub const PORT: u16 = 47830;

/// Genre d'un appareil, annoncé à l'appairage. Seul un ordinateur peut recevoir des clés.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Genre {
    /// Aussi tout appareil lié avant que le genre existe (0.3.8 et avant : des ordinateurs).
    #[default]
    Ordinateur,
    Tablette,
    Telephone,
    /// Genre annoncé par une version plus récente : jamais pris pour un ordinateur.
    #[serde(other)]
    Autre,
}

impl Genre {
    pub fn ordinateur(&self) -> bool {
        *self == Genre::Ordinateur
    }

    /// Genre lu dans le message d'appairage : absent (version sans genre) → ordinateur ;
    /// présent mais inconnu ou mal formé → `Autre`.
    pub fn annonce(v: &Value) -> Genre {
        if v.is_null() { Genre::Ordinateur } else { serde_json::from_value(v.clone()).unwrap_or(Genre::Autre) }
    }
}

/// Un appareil lié.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Appareil {
    pub nom: String,
    /// Clé publique X25519, en base64.
    pub cle: String,
    /// Dernière adresse connue (IP:port).
    pub adresse: String,
    pub ajoute: String,
    #[serde(default)]
    pub vu: String,
    /// Clés et comptes copiés vers cet appareil (noms seulement) : à changer s'il est retiré.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recus: Vec<String>,
    /// Secret de cette paire d'appareils, créé à l'appairage et mêlé à chaque connexion
    /// (authentification qui résiste aux ordinateurs quantiques). Écrit ici masqué par la clé
    /// du coffre de cet appareil, qui reste au trousseau : le fichier seul ne donne rien.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub secret: String,
    /// Ce qu'il a annoncé à l'appairage ; absent du fichier pour un ordinateur (et pour tout
    /// appareil lié avant le genre).
    #[serde(default, skip_serializing_if = "Genre::ordinateur")]
    pub genre: Genre,
}

impl Appareil {
    /// Lié par une version sans secret de paire : il faut le retirer puis le relier.
    pub fn a_relier(&self) -> bool {
        self.secret.is_empty()
    }

    /// Empreinte courte de la clé (à comparer à l'œil si besoin).
    pub fn empreinte(&self) -> String {
        B64.decode(&self.cle).map(|k| empreinte(&k)).unwrap_or_default()
    }
}

/// Une notification qui voyage entre appareils.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Notif {
    /// Identifiant aléatoire (une même notification n'est montrée qu'une fois).
    pub id: String,
    /// « rappel », « mail » ou « systeme ».
    pub genre: String,
    pub titre: String,
    pub texte: String,
    /// Sources (compte mail, agenda) sous forme d'empreintes : un appareil qui suit déjà les
    /// mêmes l'a affichée lui-même et ne la montre pas deux fois.
    #[serde(default)]
    pub sources: Vec<String>,
    /// Heure d'émission (secondes Unix).
    pub quand: i64,
}

impl Notif {
    /// Notification neuve, émise maintenant. Titre et texte sont pris tels quels : qui émet
    /// masque les secrets et coupe les longueurs avant (le maki : `liaison::nouvelle_notif`).
    pub fn nouvelle(genre: &str, titre: String, texte: String, sources: Vec<String>) -> Notif {
        let mut id = [0u8; 9];
        let _ = getrandom::fill(&mut id);
        Notif { id: B64URL.encode(id), genre: genre.into(), titre, texte, sources, quand: chrono::Local::now().timestamp() }
    }
}

// --- Adresses ---------------------------------------------------------------------------------

/// « 100.81.100.67 », « 100.81.100.67:47830 », « [fd7a::1]:47830 » ou un nom.
pub fn adresse_complete(a: &str) -> Result<SocketAddr, Erreur> {
    let a = a.trim();
    if let Ok(s) = a.parse::<SocketAddr>() {
        return Ok(s);
    }
    if let Ok(ip) = a.parse::<IpAddr>() {
        return Ok(SocketAddr::new(ip, PORT));
    }
    use std::net::ToSocketAddrs;
    let avec_port = if a.contains(':') { a.to_string() } else { format!("{a}:{PORT}") };
    avec_port.to_socket_addrs().map_err(err)?.next().ok_or_else(|| Erreur::AdresseInconnue(a.into()))
}

/// Adresse Tailscale (100.64.0.0/10, ou fd7a:115c:a1e0::/48 en IPv6).
pub fn tailscale(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => v.octets()[0] == 100 && (64..128).contains(&v.octets()[1]),
        IpAddr::V6(v) => v.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
    }
}

/// Adresse privée (réseau local ou Tailscale), jamais publique.
pub fn privee(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => v.is_private() || v.is_loopback() || tailscale(ip),
        IpAddr::V6(v) => v.is_loopback() || (v.segments()[0] & 0xfe00) == 0xfc00,
    }
}

// --- Code QR ----------------------------------------------------------------------------------

/// Texte d'un code QR : (adresse, code, empreinte de la clé).
pub fn lire_qr(t: &str) -> Option<(String, String, String)> {
    let q = t.trim().strip_prefix("lkatta://lier?")?;
    let mut a = None;
    let mut c = None;
    let mut k = None;
    for p in q.split('&') {
        let (n, v) = p.split_once('=')?;
        match n {
            "a" => a = Some(v.to_string()),
            "c" => c = Some(v.to_string()),
            "k" => k = Some(v.to_string()),
            _ => {}
        }
    }
    Some((a?, c?, k?))
}

/// Code QR en caractères (demi-blocs), pour la ligne de commande.
pub fn qr_texte(t: &str) -> String {
    let Ok(q) = qrcode::QrCode::new(t.as_bytes()) else { return String::new() };
    let w = q.width();
    let m = q.to_colors();
    let noir = |x: i64, y: i64| x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < w && m[y as usize * w + x as usize] == qrcode::Color::Dark;
    let mut s = String::new();
    let mut y = -2i64;
    while y < w as i64 + 2 {
        for x in -2..w as i64 + 2 {
            s.push(match (noir(x, y), noir(x, y + 1)) {
                (true, true) => ' ',
                (true, false) => '▄',
                (false, true) => '▀',
                (false, false) => '█',
            });
        }
        s.push('\n');
        y += 2;
    }
    s
}

/// Modules du code QR (pour le dessiner à l'écran) : largeur et cases noires.
pub fn qr_modules(t: &str) -> Option<(usize, Vec<bool>)> {
    let q = qrcode::QrCode::new(t.as_bytes()).ok()?;
    Some((q.width(), q.to_colors().into_iter().map(|c| c == qrcode::Color::Dark).collect()))
}

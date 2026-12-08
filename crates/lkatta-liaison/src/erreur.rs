//! Erreurs de la liaison. Le texte (`Display`) est en français ; qui veut une autre langue
//! traduit chaque cas à son bord (le maki de bureau : `liaison::traduire`).

/// Ce qui peut empêcher un appairage ou une connexion.
#[derive(Debug, Clone, PartialEq)]
pub enum Erreur {
    /// L'autre appareil ne fait pas l'échange post-quantique (ou plus ancien encore).
    TropAncien,
    /// Poignée de main Noise refusée : code ou clé incorrects.
    PoigneeRefusee,
    /// L'appareil a été retiré pendant que le canal était ouvert.
    Retire,
    /// Aucun appareil lié de ce nom (ou de cette empreinte).
    Inconnu(String),
    InvitationExpiree,
    /// Aucune adresse où écouter (détail de chaque essai).
    EcouteImpossible(String),
    Injoignable { qui: String, cause: String },
    /// Lié par une version sans secret de paire : à retirer puis à relier.
    ARelier(String),
    /// Erreur survenue avec l'appareil `nom`.
    De { nom: String, cause: Box<Erreur> },
    /// L'appareil `nom` refuse la connexion.
    Refuse { nom: String, cause: Box<Erreur> },
    /// L'appareil ne présente pas la clé notée à l'appairage.
    CleDifferente(String),
    /// La clé reçue n'est pas celle du code QR.
    CleQr,
    /// L'autre appareil n'a pas révélé l'aléa sur lequel il s'était engagé.
    Engagement,
    AnnuleIci,
    /// Appairage refusé sur l'autre appareil (son nom).
    RefuseSur(String),
    AdresseInconnue(String),
    /// Tout le reste (réseau, fichier, trame) : texte tel quel, jamais traduit.
    Autre(String),
}

impl std::fmt::Display for Erreur {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Erreur::TropAncien => f.write_str("l'autre appareil a une version trop ancienne de L Katta (échange post-quantique absent)"),
            Erreur::PoigneeRefusee => f.write_str("poignée de main refusée (code ou clé incorrects)"),
            Erreur::Retire => f.write_str("cet appareil a été retiré"),
            Erreur::Inconnu(qui) => write!(f, "aucun appareil lié ne s'appelle « {qui} »"),
            Erreur::InvitationExpiree => f.write_str("invitation expirée : recommence"),
            Erreur::EcouteImpossible(e) => write!(f, "impossible d'écouter ({e})"),
            Erreur::Injoignable { qui, cause } => write!(f, "{qui} injoignable ({cause})"),
            Erreur::ARelier(nom) => write!(f, "« {nom} » a été lié avec une version plus ancienne : retire-le puis relie-le, sur les deux appareils"),
            Erreur::De { nom, cause } => write!(f, "{nom} : {cause}"),
            Erreur::Refuse { nom, cause } => write!(f, "{nom} refuse la connexion (retiré de ses appareils liés ?) : {cause}"),
            Erreur::CleDifferente(nom) => write!(f, "{nom} ne présente pas la clé notée à l'appairage : connexion refusée"),
            Erreur::CleQr => f.write_str("la clé de l'autre appareil ne correspond pas au code QR : appairage refusé"),
            Erreur::Engagement => f.write_str("l'autre appareil n'a pas tenu son engagement : appairage refusé"),
            Erreur::AnnuleIci => f.write_str("appairage annulé ici"),
            Erreur::RefuseSur(nom) => write!(f, "appairage refusé sur « {nom} »"),
            Erreur::AdresseInconnue(a) => write!(f, "adresse inconnue : {a}"),
            Erreur::Autre(e) => f.write_str(e),
        }
    }
}

impl std::error::Error for Erreur {}

impl From<String> for Erreur {
    fn from(e: String) -> Erreur {
        Erreur::Autre(e)
    }
}

impl From<&str> for Erreur {
    fn from(e: &str) -> Erreur {
        Erreur::Autre(e.into())
    }
}

/// Erreur quelconque (réseau, JSON, Noise) → texte.
pub(crate) fn err(e: impl std::fmt::Display) -> Erreur {
    Erreur::Autre(e.to_string())
}

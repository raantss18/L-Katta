//! État de la bulle de discussion partagé par le bureau et Android : sélecteur de modèles,
//! historique des fils, panneau de réglages (onglets, champs, actions). La logique (ce que fait
//! chaque action) reste à la plateforme ; le dessin lit cet état.

use std::sync::mpsc::Receiver;

use lkatta_coeur::{brain, fils};

pub use lkatta_coeur::fils::Entry;

/// Catégories du sélecteur (clé du catalogue de Tontolo, libellé).
pub const CATS: [(&str, &str); 7] = [
    ("chat", "Discussion"),
    ("code", "Code"),
    ("math", "Maths"),
    ("writing", "Rédaction"),
    ("reasoning", "Raisonnement"),
    ("vision", "Vision"),
    ("search", "Recherche"),
];

/// Un clic dans le sélecteur de modèles.
#[derive(Debug, Clone, PartialEq)]
pub enum Pick {
    Open,
    Close,
    Engine(usize),
    Cat(usize),
    /// `None` = automatique (le moteur choisit).
    Model(Option<String>),
}

/// Sélecteur de modèles affiché dans la bulle.
pub struct Picker {
    /// Indice du moteur (0 = premier).
    pub moteur: usize,
    pub cat: usize,
    pub scroll: usize,
    pub models: Option<Result<Vec<brain::ModelInfo>, String>>,
    /// Liste en cours de chargement (rempli par la plateforme).
    pub rx: Option<Receiver<Result<Vec<brain::ModelInfo>, String>>>,
}

/// Panneau de l'historique (fils du côté affiché).
#[derive(Debug, Default)]
pub struct Histo {
    /// Recherche tapée (par le sens).
    pub requete: String,
    /// La saisie va à la recherche, ou au chemin d'un nouveau projet.
    pub saisie: HistoSaisie,
    pub chemin: String,
    pub scroll: usize,
    /// Fil dont la suppression attend confirmation.
    pub supprimer: Option<String>,
    pub message: Option<(bool, String)>,
    /// Fils affichés et projets, relus seulement quand la recherche ou les fils changent
    /// (pas à chaque image).
    pub cache: std::cell::RefCell<Option<(String, Vec<fils::Resume>, Vec<String>)>>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub enum HistoSaisie {
    #[default]
    Recherche,
    Chemin,
}

/// Un clic dans l'historique.
#[derive(Debug, Clone, PartialEq)]
pub enum HistoAct {
    Ouvrir(String),
    Nouveau,
    /// Côté Code : nouveau fil dans un autre projet (dossier déjà connu).
    Projet(String),
    /// Champ « autre dossier » : la saisie va au chemin.
    SaisirChemin,
    SaisirRecherche,
    ValiderChemin,
    Supprimer(String),
    Confirmer(bool),
}

/// Marque d'un fil dans la colonne des fils (app Android).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Marque {
    /// Une réponse est arrivée pendant qu'on était ailleurs.
    NonLu,
    /// La réponse s'écrit encore, en arrière-plan.
    EnCours,
    /// Le maki attend un accord dans ce fil.
    Accord,
}

/// Libellés traduits à l'affichage (`crate::lang::trd`).
pub const ONGLETS: [&str; 8] = ["Assistant", "Bulles", "Apparence", "Démarrage", "Mails", "Modèles d'IA", "À propos", "Appareils"];

/// Champ de saisie du panneau.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Champ {
    Prenom,
    MailAdresse,
    MailPasse,
    Agenda,
    Contacts,
    Cle(&'static str),
    /// Liaison : adresse de l'autre appareil, et le code qu'il affiche.
    LierAdresse,
    LierCode,
}

impl Champ {
    pub fn secret(&self) -> bool {
        matches!(self, Champ::MailPasse | Champ::Cle(_))
    }
}

/// Un clic dans le panneau.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    Onglet(usize),
    Fermer,
    Focus(Champ),
    /// Bascule un réglage oui/non (chemin du réglage).
    Bascule(&'static str),
    /// Ajoute `pas` à un réglage numérique, borné.
    Pas(&'static str, f64, f64, f64),
    /// Fixe un réglage à une valeur.
    Choix(&'static str, String),
    Enregistrer(Champ),
    OuvrirFichier(&'static str),
    ChoisirModele,
    VerifierMaj,
    /// Installer la version trouvée (même chemin que le bouton de la bulle : `lkatta maj`).
    InstallerMaj,
    TesterMail(usize),
    RetirerMail(usize),
    ObtenirCle(&'static str),
    OuvrirLien(&'static str),
    /// Ouvre une adresse (mail, WhatsApp, site) sans autre consigne.
    Ouvrir(&'static str),
    RetirerCle(&'static str),
    RafraichirCatalogue,
    /// Télécharge le modèle local conseillé (Ollama).
    TelechargerLocal(&'static str),
    /// Télécharger le modèle d'embedding conseillé (recherche dans les documents par le sens).
    TelechargerEmbedding(&'static str),
    /// Installe Colibrì et ce modèle de son catalogue (F8c).
    InstallerColibri(&'static str),
    /// Assistant de premier lancement : aller à l'étape n.
    Etape(usize),
    /// Assistant de premier lancement terminé.
    FinAccueil,
    /// Liaison : montrer un code ici, rejoindre un autre appareil, confirmer le code de
    /// vérification, annuler ; tester ou retirer un appareil lié ; remplir l'adresse.
    LierInviter,
    LierDecider(bool),
    LierAnnuler,
    TesterAppareil(String),
    RetirerAppareil(String),
    /// Copie des clés et comptes mail vers un appareil lié (étape 3).
    CopierOuvrir(String),
    /// Parler au maki de cet appareil lié (la bulle repasse à la discussion).
    ParlerA(String),
    /// Afficher ici le terminal de la bulle de cet appareil lié.
    TerminalDe(String),
    /// Envoyer à cet appareil lié des fichiers choisis ici, ou le texte copié.
    EnvoyerFichiers(String),
    EnvoyerPresse(String),
    /// État de cet ordinateur lié (Android ; le bureau a /etat <appareil>).
    EtatDe(String),
    CopierChoix(usize),
    CopierEnvoyer,
    CopierAnnuler,
    /// Accepter ou refuser ici une copie proposée par un autre appareil.
    CopieDecider(bool),
    LierAdresse(String),
    /// Lire le code QR de l'autre appareil par l'appareil photo (Android).
    LireQr,
}

/// Étapes de l'assistant de premier lancement (libellés traduits à l'affichage).
pub const ETAPES: [&str; 6] = ["Langue", "Toi", "Personnage", "Discrétion", "Cerveau", "Mails et agenda"];

pub struct Panneau {
    pub onglet: usize,
    /// Défilement vertical, en pixels logiques (avant mise à l'échelle).
    pub scroll: f32,
    pub champs: std::collections::HashMap<Champ, String>,
    pub focus: Option<Champ>,
    /// Dernier message (succès ?, texte).
    pub message: Option<(bool, String)>,
    /// Réponse attendue d'une action lancée en arrière-plan (test d'un mail…).
    pub rx: Option<Receiver<(bool, String)>>,
    /// Hauteur du contenu mesurée au dernier dessin (px logiques) : la bulle s'y ajuste.
    pub contenu: std::cell::Cell<f32>,
    /// Assistant de premier lancement : étape affichée (sinon, réglages ordinaires).
    pub accueil: Option<usize>,
}


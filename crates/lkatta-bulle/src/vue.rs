//! Ce que le dessin de la bulle lit de la discussion. Le bureau l'implémente sur sa `Chat`
//! (src/chat.rs) ; Android l'implémentera sur la sienne. Le dessin ne change jamais rien :
//! chaque clic revient à la plateforme sous forme d'action (`etat::Act`, `etat::Pick`…).

use std::path::PathBuf;
use std::time::Instant;

use lkatta_coeur::brain::{Cote, Mode, ModelInfo};
use lkatta_coeur::config::Config;
use lkatta_coeur::fils::{Entry, Fil, Resume};

use crate::draw::Ui;
use crate::etat::{CATS, Histo, Marque, ONGLETS, Panneau, Picker};
use crate::saisie::Saisie;
use crate::terminal::Terminal;

pub trait Vue {
    fn cfg(&self) -> &Config;
    /// Lignes de la discussion.
    fn entries(&self) -> &[Entry];
    /// Défilement de la discussion (lignes depuis le bas).
    fn scroll(&self) -> usize;
    /// Une réponse est en cours.
    fn busy(&self) -> bool;
    /// Accord demandé, s'il y en a un.
    fn confirm(&self) -> Option<&str>;
    /// Fichiers joints au prochain message.
    fn pieces(&self) -> &[PathBuf];
    /// Un fichier est glissé au-dessus de la bulle.
    fn depot_survol(&self) -> bool;
    /// Moteur qui a répondu en dernier.
    fn engine(&self) -> &str;
    fn picker(&self) -> Option<&Picker>;
    fn panneau(&self) -> Option<&Panneau>;
    /// Texte de la réponse qui arrive.
    fn flux(&self) -> &str;
    fn mode(&self) -> Mode;
    fn cote(&self) -> Cote;
    /// Appareil lié qui répond à la place de celui-ci.
    fn distant(&self) -> Option<&str>;
    /// Fil ouvert.
    fn fil(&self) -> &Fil;
    /// Début de la réponse en cours.
    fn debut(&self) -> Option<Instant>;
    fn histo(&self) -> Option<&Histo>;
    fn input(&self) -> &Saisie;
    /// Terminal de la bulle, s'il y en a un.
    fn console(&self) -> Option<&dyn Terminal>;
    /// Un sélecteur de fichiers de la plateforme est ouvert.
    fn choix_en_cours(&self) -> bool;
    /// Texte copié qu'on propose de joindre.
    fn presse_propose(&self) -> Option<String>;
    /// Fils de l'historique (selon la recherche) et projets connus.
    fn histo_fils(&self) -> Vec<Resume>;
    fn projets(&self) -> Vec<String>;
    /// Des appareils sont liés (le bouton « sur : ici » s'affiche).
    fn appareils_lies(&self) -> bool;
    /// Contenu d'un onglet des réglages (chaque plateforme a les siens).
    fn onglet(&self, ui: &mut Ui, n: usize);
    /// Contenu d'une étape de l'assistant de premier lancement.
    fn etape_accueil(&self, ui: &mut Ui, e: usize);

    /// Noms des onglets des réglages (traduits à l'affichage) ; `onglet(ui, n)` dessine le n-ième.
    fn onglets(&self) -> &'static [&'static str] {
        &ONGLETS
    }

    /// Section « Notifications » à côté de Discussion et Code (Android) : ouverte ?, nombre de
    /// lignes pas encore vues. Sans section (bureau) : rien.
    fn avis(&self) -> Option<(bool, usize)> {
        None
    }

    /// Colonne des fils à gauche (tablette) : la plateforme la veut-elle maintenant ? Le dessin
    /// ne la montre que si la bulle est assez large, et jamais sur le bureau (défaut).
    fn colonne_fils(&self) -> bool {
        false
    }

    /// Fils de la colonne : ceux de la section ouverte, du plus récent au plus ancien.
    fn fils_colonne(&self) -> Vec<Resume> {
        vec![]
    }

    /// Marque d'un fil : réponse pas encore lue, réponse en cours, accord attendu.
    fn marque_fil(&self, _id: &str) -> Option<Marque> {
        None
    }

    /// Fils d'une section qui ont du nouveau (réponse arrivée ou accord attendu) ailleurs que
    /// dans le fil ouvert.
    fn non_lus(&self, _cote: Cote) -> usize {
        0
    }

    /// Ligne d'état au-dessus de la saisie (aide de la section, accord donné, envoi en cours…) :
    /// ce qui ne mérite pas de rester dans le fil.
    fn statut(&self) -> Option<String> {
        None
    }

    /// Écran tactile (Android) : « Touche ici pour écrire », sans parler d'Échap ni d'Entrée.
    fn tactile(&self) -> bool {
        false
    }

    /// Moteurs actifs (indice, nom court).
    fn engines(&self) -> Vec<(usize, String)> {
        self.cfg().moteur.iter().enumerate().filter(|(_, m)| m.actif).map(|(i, m)| (i, m.nom.split(" (").next().unwrap_or(&m.nom).to_string())).collect()
    }

    fn current_model(&self, n: usize) -> String {
        self.cfg().moteur.get(n).map(|m| m.modele.clone()).unwrap_or_default()
    }

    /// Le moteur sait-il choisir tout seul (Tontolo) ?
    fn has_auto(&self, n: usize) -> bool {
        self.cfg().moteur.get(n).is_some_and(|m| m.url == "integre" || m.nom.to_lowercase().contains("tontolo") || m.url.contains(":8765"))
    }

    /// Modèles du moteur affiché, triés par qualité dans la catégorie choisie.
    fn picker_rows(&self) -> Vec<&ModelInfo> {
        let Some(p) = self.picker() else { return vec![] };
        let Some(Ok(list)) = &p.models else { return vec![] };
        let cat = CATS[p.cat.min(CATS.len() - 1)].0;
        let mut v: Vec<&ModelInfo> = list.iter().collect();
        if v.iter().any(|m| !m.quality.is_empty()) {
            // D'abord ceux qui peuvent agir (outils) et sont disponibles, puis par qualité.
            v.sort_by(|a, b| (a.pause.is_some(), !a.tools, -a.score(cat)).partial_cmp(&(b.pause.is_some(), !b.tools, -b.score(cat))).unwrap_or(std::cmp::Ordering::Equal));
        }
        v
    }

    /// Le clavier va au terminal (commande en cours, carte dépliée, aucun panneau).
    fn console_focus(&self) -> bool {
        self.console().is_some_and(|c| c.focus() && !c.reduite() && c.en_cours() && self.panneau().is_none() && self.picker().is_none() && self.histo().is_none())
    }
}

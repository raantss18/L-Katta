//! Onglets des réglages propres au bureau Linux (modèles locaux, documents, appareils liés,
//! démarrage, mises à jour, À propos) et étapes de l'assistant de premier lancement. Le dessin
//! de la bulle (lkatta-bulle) les appelle par `Vue::onglet` et `Vue::etape_accueil` ; Android
//! dessine les siens avec la même boîte à outils (`Ui`).

use lkatta_bulle::draw::{Ui, check, mix, paint, rrect, short, th};
use lkatta_bulle::vue::Vue;
use tiny_skia::Transform;

/// Le modèle local conseillé pour la machine, et de quoi l'installer.
pub(crate) fn section_local(ui: &mut Ui) {
    use crate::chat::Act;
    ui.section(t!("Modèle local (sans Internet)"));
    match crate::local::etat() {
        None => ui.note(t!("Je regarde ta machine…")),
        Some(e) => {
            let c = e.conseil;
            ui.note(&t!("Ta machine : {}. Conseillé : {} ({} Go à télécharger).", crate::local::resume(&e.machine), c.tag, format!("{:.1}", c.poids_go)));
            if e.pret() {
                ui.note(t!("Installé : je m'en sers quand les modèles en ligne ne répondent pas, ou sans réseau."));
            } else if e.ollama {
                if let Some(m) = e.un_modele() {
                    ui.note(&t!("Déjà là : {} (je m'en sers en secours).", m));
                }
                ui.buttons(&[(&t!("Télécharger {}", c.tag), Act::TelechargerLocal(c.tag), true)]);
            } else {
                ui.note(t!("Il faut d'abord installer Ollama (gratuit), puis revenir ici pour télécharger le modèle."));
                ui.buttons(&[(t!("Installer Ollama…"), Act::Ouvrir("https://ollama.com/download/linux"), true)]);
            }
        }
    }
}

/// Recherche dans les documents par le sens : modèle d'embedding proposé, jamais téléchargé
/// sans un clic (taille et usage annoncés). Conseil selon la mémoire de la machine.
/// Dans les réglages (`reglages`), on peut aussi couper le contexte joint et les vecteurs.
pub(crate) fn section_documents(ui: &mut Ui, cfg: &crate::config::Config, reglages: bool) {
    use crate::chat::Act;
    ui.section(t!("Tes documents"));
    ui.note(t!("Je lis tes documents sur place pour répondre à « d'après mes notes… », sources à l'appui. Rien ne quitte ta machine."));
    if reglages {
        ui.toggle(t!("Joindre mes documents aux questions qui en parlent"), cfg.documents.auto, Act::Bascule("documents.auto"));
        let v = if matches!(cfg.documents.vecteurs.trim(), "non" | "no") { "non" } else { "" };
        ui.chips(t!("Chercher aussi par le sens"), &[("", t!("Automatique")), ("non", t!("Non"))], v, "documents.vecteurs");
        if let Some((n, v)) = crate::rag::etat_affiche() {
            ui.note(&t!("Index : {} passages, {} avec vecteurs.", n, v));
        }
    }
    if matches!(cfg.documents.vecteurs.trim(), "non" | "no") {
        ui.note(t!("Recherche par le sens coupée dans les réglages : je cherche par les mots."));
        return;
    }
    match crate::local::etat() {
        None => ui.note(t!("Je regarde ta machine…")),
        Some(e) => {
            let deja = e.installes.as_ref().and_then(|l| l.iter().find(|n| crate::rag::est_embedding(n)).cloned());
            let tag = crate::rag::modele_conseille();
            if let Some(m) = deja {
                ui.note(&t!("Recherche par le sens prête ({}) : je prépare tes documents au calme, en tâche de fond.", m));
            } else if e.ollama {
                ui.note(&t!("Facultatif : pour trouver aussi par le sens (pas seulement les mots exacts), un petit modèle conseillé pour ta machine : {} ({} Mo à télécharger). Ses calculs se font quand tu ne travailles pas.", tag, crate::rag::poids_mo(tag)));
                ui.buttons(&[(&t!("Télécharger {}", tag), Act::TelechargerEmbedding(tag), false)]);
            } else {
                ui.note(t!("Je cherche par les mots. Avec Ollama (voir plus haut), je pourrai aussi chercher par le sens."));
            }
        }
    }
}

/// Onglet « Appareils » : cet appareil, les appareils liés, lier un nouvel appareil.
pub(crate) fn onglet_appareils(ui: &mut Ui, chat: &crate::chat::Chat) {
    use crate::chat::{Act, Champ};
    use crate::liaison::Etat;
    let l = crate::liaison::deja();
    // Copie proposée par un autre appareil : en tête, c'est ce qui presse.
    if let Some(o) = l.as_ref().and_then(|l| l.offre()) {
        ui.section(&t!("Copie proposée par « {} »", o.de));
        let noms: Vec<String> = o.elements.iter().map(|e| e.nom.clone()).collect();
        ui.note(&t!("À ranger au trousseau de cet ordinateur : {}.", noms.join(", ")));
        if !o.remplace.is_empty() {
            ui.note(&t!("Remplacerait ce qui est déjà ici : {}.", o.remplace.join(", ")));
        }
        let reste = o.expire.saturating_duration_since(std::time::Instant::now()).as_secs();
        ui.note(&t!("Accepte seulement si c'est toi qui l'as demandé depuis « {} ». Encore {} s.", o.de, reste));
        ui.buttons(&[(t!("Accepter"), Act::CopieDecider(true), true), (t!("Refuser"), Act::CopieDecider(false), false)]);
    }
    ui.section(t!("Lier un appareil"));
    let etat = l.as_ref().map(|l| l.etat()).unwrap_or(Etat::Rien);
    match etat {
        Etat::Invitation { code, qr, expire } => {
            let reste = expire.saturating_duration_since(std::time::Instant::now()).as_secs();
            let adr = l.as_ref().and_then(|l| l.ecoute.lock().ok().and_then(|v| v.first().map(|a| a.ip().to_string()))).unwrap_or_default();
            ui.note(&t!("Sur l'autre appareil : Réglages → Appareils, puis l'adresse {} et ce code (ou scanne le code QR). Valable encore {} min {} s, une seule fois.", adr, reste / 60, format!("{:02}", reste % 60)));
            ui.code_lien(&code, &qr);
            ui.buttons(&[(t!("Annuler"), Act::LierAnnuler, false)]);
        }
        Etat::Connexion => ui.note(t!("Connexion chiffrée en cours…")),
        Etat::Verifier { nom, code } => {
            ui.note(&t!("Compare avec « {} » : le même code doit s'afficher sur les deux appareils.", nom));
            ui.grand(&code);
            ui.buttons(&[(t!("Identique : lier"), Act::LierDecider(true), true), (t!("Différent : annuler"), Act::LierDecider(false), false)]);
        }
        Etat::AttenteAutre { nom } => ui.note(&t!("Confirme aussi sur « {} »…", nom)),
        e => {
            match e {
                Etat::Lie { nom } => ui.note(&t!("« {} » est lié.", nom)),
                Etat::Echec(m) => ui.note(&t!("Pas lié : {}", m)),
                _ => {}
            }
            ui.note(t!("Sur l'appareil qui a déjà L Katta et un écran à portée : montre un code. Sur l'autre : tape son adresse et ce code."));
            ui.buttons(&[(t!("Montrer un code ici"), Act::LierInviter, true)]);
            let v = crate::liaison::voisins();
            if !v.is_empty() {
                let b: Vec<(String, Act)> = v.into_iter().take(6).map(|(n, ip)| (n, Act::LierAdresse(ip))).collect();
                let b: Vec<(&str, Act, bool)> = b.iter().map(|(n, a)| (n.as_str(), a.clone(), false)).collect();
                ui.note(t!("Tes appareils en ligne sur Tailscale :"));
                ui.buttons(&b);
            }
            ui.field(chat, Champ::LierAdresse, t!("Adresse de l'autre appareil (ex. 100.64.0.11)"), None);
            ui.field(chat, Champ::LierCode, t!("Code affiché sur l'autre appareil (ex. K7QM-2XRA)"), Some(t!("Rejoindre")));
        }
    }
    ui.section(t!("Cet appareil"));
    match &l {
        Some(l) => {
            let ecoute: Vec<String> = l.ecoute.lock().map(|v| v.iter().map(ToString::to_string).collect()).unwrap_or_default();
            ui.note(&t!("{} · empreinte {}", l.nom, crate::liaison::empreinte(&l.public)));
            ui.note(&if ecoute.is_empty() { t!("Pas encore à l'écoute.").to_string() } else { t!("À l'écoute sur {} (chiffré de bout en bout).", ecoute.join(", ")) });
        }
        None => ui.note(t!("Pas encore lié. Relie tes ordinateurs et ta tablette : tout passe chiffré de bout en bout, par Tailscale s'il est là, sinon par ton réseau local ; jamais par un serveur.")),
    }
    let appareils = l.as_ref().map(|l| l.appareils()).unwrap_or_else(|| {
        std::fs::read_to_string(crate::liaison::dossier().join("appareils.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    });
    ui.section(t!("Appareils liés"));
    if appareils.is_empty() {
        ui.note(t!("Aucun pour l'instant."));
    }
    for a in &appareils {
        let vu = chrono::DateTime::parse_from_rfc3339(&a.vu).map(|d| d.with_timezone(&chrono::Local).format("%d/%m %H:%M").to_string());
        match vu {
            Ok(vu) => ui.note(&t!("{} · vu le {} · {}", a.nom, vu, a.adresse)),
            Err(_) => ui.note(&t!("{} · pas encore joint · {}", a.nom, a.adresse)),
        }
        if a.a_relier() {
            ui.note(t!("À relier : lié avec une version plus ancienne. Retire-le puis relie-le, sur les deux appareils."));
        }
        ui.buttons(&[(t!("Lui parler"), Act::ParlerA(a.nom.clone()), true), (t!("Son terminal"), Act::TerminalDe(a.nom.clone()), false), (t!("Tester"), Act::TesterAppareil(a.nom.clone()), false), (t!("Copier mes clés"), Act::CopierOuvrir(a.nom.clone()), false), (t!("Retirer"), Act::RetirerAppareil(a.nom.clone()), false)]);
        if let Some((cible, v)) = &chat.copie
            && cible == &a.nom
        {
            ui.note(&t!("Que copier vers « {} » ? Il faudra accepter là-bas aussi ; les valeurs ne partent qu'après.", a.nom));
            for (i, (e, oui)) in v.iter().enumerate() {
                ui.toggle(&e.nom, *oui, Act::CopierChoix(i));
            }
            ui.buttons(&[(t!("Copier"), Act::CopierEnvoyer, true), (t!("Annuler"), Act::CopierAnnuler, false)]);
        }
        if !a.recus.is_empty() {
            ui.note(&t!("A reçu : {}.", a.recus.join(", ")));
        }
    }
    if !appareils.is_empty() {
        let c = &chat.cfg().liaison;
        ui.section(t!("Notifications partagées"));
        ui.toggle(t!("Envoyer les miennes aux appareils liés"), c.envoyer, Act::Bascule("liaison.envoyer"));
        ui.toggle(t!("Afficher ici celles des appareils liés"), c.recevoir, Act::Bascule("liaison.recevoir"));
        if c.recevoir {
            ui.toggle(t!("Rappels et rendez-vous"), c.rappels, Act::Bascule("liaison.rappels"));
            ui.toggle(t!("Nouveaux mails (expéditeur et sujet)"), c.mails, Act::Bascule("liaison.mails"));
            ui.toggle(t!("Système : mise à jour finie, santé, sauvegarde"), c.systeme, Act::Bascule("liaison.systeme"));
        }
        ui.note(t!("Elles passent par le canal chiffré, en direct. Un appareil éteint les retrouve à son retour pendant une heure. Un mail ou un rendez-vous que cet appareil suit déjà n'est pas montré deux fois."));
        ui.section(t!("Questions des appareils liés"));
        ui.toggle(t!("Le maki d'ici leur répond"), c.demandes, Act::Bascule("liaison.demandes"));
        ui.note(t!("Avec ses modèles et ses fichiers, sans le clavier, l'écran ni le presse-papiers d'ici. Chaque action est demandée sur l'appareil qui pose la question ; une bulle le signale ici."));
        ui.toggle(t!("Partager le terminal de la bulle"), c.terminal, Act::Bascule("liaison.terminal"));
        ui.note(t!("Ils le voient et y tapent (le mot de passe se tape chez eux, chiffré, jamais gardé) ; le maki d'ici peut alors y lancer une commande ou la mise à jour du système à leur demande."));
        ui.chips(t!("Administrer cet ordinateur depuis eux"), &[("agir", t!("Voir et agir")), ("voir", t!("Voir seulement")), ("non", t!("Non"))], &c.administration, "liaison.administration");
        ui.note(t!("État, services, journal, programmes ; relancer un service, veille, redémarrage, extinction. Chaque action est acceptée sur l'appareil qui la demande, contrôlée et montrée ici ; les droits d'administrateur passent par le terminal partagé."));
        ui.toggle(t!("Ronde : le maki d'ici veille sur les autres"), c.ronde, Act::Bascule("liaison.ronde"));
        ui.note(t!("Il prévient si un ordinateur lié ne répond plus depuis longtemps, si un de ses services tombe ou si son disque se remplit. /appareils : le tableau de bord."));
        ui.section(t!("Fichiers et texte copié"));
        ui.toggle(t!("Recevoir leurs fichiers"), c.fichiers, Act::Bascule("liaison.fichiers"));
        ui.toggle(t!("Recevoir le texte qu'ils copient pour moi"), c.presse_papiers, Act::Bascule("liaison.presse_papiers"));
        ui.note(t!("Chaque fichier est demandé ici avant d'arriver, puis rangé dans le dossier de téléchargement, sous « L Katta », sans être ouvert. Le texte reçu va dans /presse ; ton presse-papiers ne change pas. Pour envoyer : /envoie <appareil> (fichiers joints, sinon le texte copié)."));
    }
}

/// Contenu d'un onglet du panneau de réglages.
pub(crate) fn onglet(ui: &mut Ui, chat: &crate::chat::Chat, n: usize) {
    use crate::chat::{Act, Champ};
    let cfg = chat.cfg();
    let s = ui.s;
    if n == 7 {
        return onglet_appareils(ui, chat);
    }
    match n {
        0 => {
            ui.section(t!("Toi"));
            ui.field(chat, Champ::Prenom, t!("Ton prénom"), Some(t!("Enregistrer")));
            ui.chips(t!("Langue"), &[("auto", t!("Comme le système")), ("fr", "Français"), ("en", "English")], &cfg.langue, "langue");
            ui.section(t!("Sa personnalité et ses règles"));
            ui.note(t!("Fichiers ouverts dans ton éditeur ; ils valent pour cet ordinateur et ce compte."));
            ui.buttons(&[(t!("Personnalité"), Act::OuvrirFichier("prompt.md"), false), (t!("Règles strictes"), Act::OuvrirFichier("regles.md"), false), (t!("Interdits"), Act::OuvrirFichier("regles.toml"), false), (t!("Ce qu'il sait de toi"), Act::OuvrirFichier("profil.md"), false)]);
            ui.section(t!("Contrôle de l'ordinateur"));
            ui.chips("", &[("demander", t!("Me demander")), ("confiance", t!("Confiance")), ("non", t!("Jamais"))], &cfg.controle, "controle");
            ui.note(match cfg.controle.as_str() {
                "non" => t!("Il ne touche à rien : ni fenêtres, ni clavier, ni son."),
                "confiance" => t!("Fenêtres, son, musique et luminosité sans demander. Fermer une fenêtre, taper et les raccourcis sont toujours demandés. Échap l'arrête."),
                _ => t!("Il demande avant chaque action : fenêtres, clavier, son, musique, luminosité. Jamais dans les gestionnaires de mots de passe, les banques ni les pages de connexion. Échap l'arrête."),
            });
            ui.section(t!("Cerveau"));
            let (i, nom) = chat.engines().first().cloned().unwrap_or_default();
            let m = chat.current_model(i);
            ui.note(&t!("{} · modèle : {}", nom, if m == "auto" { t!("automatique (le meilleur gratuit pour chaque demande)").to_string() } else { m }));
            ui.buttons(&[(t!("Choisir le modèle…"), Act::ChoisirModele, true), (t!("Rafraîchir les modèles"), Act::RafraichirCatalogue, false)]);
        }
        1 => {
            let m = &cfg.maki;
            ui.stepper(t!("Durée d'une bulle"), &format!("{} s", m.bulle_s), Act::Pas("maki.bulle_s", -1.0, 3.0, 60.0), Act::Pas("maki.bulle_s", 1.0, 3.0, 60.0));
            let c = if m.conseils_h == 0 { t!("jamais").to_string() } else { format!("{} h", m.conseils_h) };
            ui.stepper(t!("Une astuce toutes les"), &c, Act::Pas("maki.conseils_h", -1.0, 0.0, 24.0), Act::Pas("maki.conseils_h", 1.0, 0.0, 24.0));
            ui.stepper(t!("Remarques au plus toutes les"), &format!("{} min", m.parole_min), Act::Pas("maki.parole_min", -5.0, 5.0, 240.0), Act::Pas("maki.parole_min", 5.0, 5.0, 240.0));
            ui.toggle(t!("Numéros (arbre, escalade, téléportation)"), m.acrobaties, Act::Bascule("maki.acrobaties"));
            ui.stepper(t!("Un numéro au plus toutes les"), &format!("{} min", m.numeros_min), Act::Pas("maki.numeros_min", -5.0, 5.0, 240.0), Act::Pas("maki.numeros_min", 5.0, 5.0, 240.0));
            ui.note(t!("Les rappels s'affichent toujours, quels que soient ces réglages. Clic droit sur le maki : notifications et mode discret."));
            let g = &cfg.notifs;
            ui.section(t!("Notifications de l'ordinateur"));
            ui.toggle(t!("Le maki s'en occupe à la place du bureau"), g.gerer, Act::Bascule("notifs.gerer"));
            if g.gerer {
                ui.stepper(t!("Un point toutes les"), &format!("{} min", g.minutes), Act::Pas("notifs.minutes", -5.0, 5.0, 120.0), Act::Pas("notifs.minutes", 5.0, 5.0, 120.0));
                ui.toggle(t!("Résumé écrit par le modèle"), g.resume, Act::Bascule("notifs.resume"));
                ui.note(t!("Les popups du bureau sont coupés tant que L Katta tourne, et reviennent dès qu'il s'arrête. Rendez-vous, mails et pannes sont dits tout de suite, avec une solution pour une panne ; le reste est résumé d'un bloc. Tout reste dans le centre de notifications du bureau. Les codes de connexion sont masqués avant tout résumé."));
            } else {
                ui.note(t!("Il coupe les popups du bureau, dit tout de suite ce qui est urgent (rendez-vous, mails, pannes) et résume le reste toutes les dix minutes."));
            }
        }
        2 => {
            let m = &cfg.maki;
            ui.stepper(t!("Taille du texte"), &format!("× {:.1}", m.texte), Act::Pas("maki.texte", -0.1, 0.8, 2.2), Act::Pas("maki.texte", 0.1, 0.8, 2.2));
            ui.chips(t!("Thème des bulles"), &[("auto", t!("Comme KDE")), ("clair", t!("Clair")), ("sombre", t!("Sombre"))], &m.theme, "maki.theme");
            let opts: Vec<(&str, &str)> = crate::mascot::especes::Espece::TOUTES.iter().map(|e| (e.id(), crate::lang::trd(e.nom()).split(" (").next().unwrap_or(""))).collect();
            ui.chips(t!("Personnage"), &opts, &m.espece, "maki.espece");
            ui.stepper(t!("Taille"), &format!("× {:.1}", m.taille), Act::Pas("maki.taille", -0.1, 0.6, 2.5), Act::Pas("maki.taille", 0.1, 0.6, 2.5));
            ui.chips(t!("Où il se promène"), &[("bords", t!("Sur les bords")), ("libre", t!("Partout"))], &m.zone, "maki.zone");
            ui.toggle(t!("Passe d'un écran à l'autre"), m.ecrans_multiples, Act::Bascule("maki.ecrans_multiples"));
            ui.toggle(t!("Te suit sur l'écran où tu travailles"), m.suivre, Act::Bascule("maki.suivre"));
            ui.note(&t!("Bulle de discussion : {} × {}. Tire un de ses bords pour la redimensionner ; elle garde la même taille dans toutes les sections.", m.bulle_taille[0].round() as i64, m.bulle_taille[1].round() as i64));
            ui.buttons(&[(t!("Taille d'origine"), Act::Choix("maki.bulle_taille", format!("{},{}", lkatta_bulle::draw::TAILLE_DEFAUT.0 as i64, lkatta_bulle::draw::TAILLE_DEFAUT.1 as i64)), false)]);
        }
        3 => {
            ui.toggle(t!("Lancer à l'ouverture de session"), cfg.demarrage_auto, Act::Bascule("demarrage_auto"));
            ui.toggle(t!("Index local de mes fichiers"), cfg.index, Act::Bascule("index"));
            ui.toggle(t!("Lire le texte des fenêtres (accessibilité du bureau)"), crate::atspi::active_cache(), Act::Bascule("accessibilite"));
            ui.chips(t!("Mises à jour"), &[("proposer", t!("Me demander")), ("auto", t!("Automatiques")), ("non", t!("Jamais"))], &cfg.maj, "maj");
            ui.note(&t!("Version installée : {}.", crate::maj::current()));
            match (crate::maj::disponible(), crate::hote::gestionnaire()) {
                (Some(v), None) => {
                    ui.note(&t!("Version {} disponible.", v));
                    ui.buttons(&[(&t!("Installer la {}", v), Act::InstallerMaj, true), (t!("Vérifier maintenant"), Act::VerifierMaj, false)]);
                }
                (Some(v), Some(g)) => {
                    ui.note(&t!("Version {} disponible : mets-le à jour avec {}.", v, g));
                    ui.buttons(&[(t!("Vérifier maintenant"), Act::VerifierMaj, false)]);
                }
                (None, _) => ui.buttons(&[(t!("Vérifier maintenant"), Act::VerifierMaj, false)]),
            }
            let [a, b] = cfg.maki.sommeil;
            ui.stepper(t!("Il s'endort à"), &format!("{a} h"), Act::Pas("maki.sommeil.1", -1.0, 0.0, 23.0), Act::Pas("maki.sommeil.1", 1.0, 0.0, 23.0));
            ui.stepper(t!("Il se réveille à"), &format!("{b} h"), Act::Pas("maki.sommeil.2", -1.0, 0.0, 23.0), Act::Pas("maki.sommeil.2", 1.0, 0.0, 23.0));
        }
        4 => {
            if !cfg.mail.is_empty() {
                ui.section(t!("Mails"));
            }
            for (i, c) in cfg.mail.iter().enumerate() {
                ui.note(&t!("{} ({}) — branché", c.adresse, c.nom));
                ui.buttons(&[(t!("Tester"), Act::TesterMail(i), false), (t!("Retirer"), Act::RetirerMail(i), false)]);
            }
            if !cfg.mail.is_empty() {
                ui.toggle(t!("Me prévenir des nouveaux mails"), cfg.alertes.mails, Act::Bascule("alertes.mails"));
            }
            ui.section(if cfg.mail.is_empty() { t!("Brancher Gmail en 2 étapes") } else { t!("Ajouter un autre compte") });
            ui.note(t!("1. Crée un « mot de passe d'application » (il faut la validation en deux étapes) :"));
            ui.buttons(&[(t!("Ouvrir la page Google"), Act::OuvrirLien("https://myaccount.google.com/apppasswords"), false)]);
            ui.note(t!("2. Colle ton adresse et les 16 lettres données par Google :"));
            ui.field(chat, Champ::MailAdresse, t!("ton.adresse@gmail.com"), None);
            ui.field(chat, Champ::MailPasse, t!("Les 16 lettres (les espaces ne comptent pas)"), Some(t!("Brancher")));
            ui.note(t!("Autre messagerie : ton adresse et ton mot de passe habituel. Tout va dans le trousseau."));
            ui.section(t!("Agenda"));
            if crate::agenda::a_un_agenda(&cfg.agenda) {
                if !cfg.agenda.is_empty() {
                    ui.note(&t!("{} agenda(s) branché(s).", cfg.agenda.len()));
                }
                ui.toggle(t!("Me prévenir avant mes rendez-vous"), cfg.alertes.agenda, Act::Bascule("alertes.agenda"));
                ui.stepper(t!("Combien de temps avant"), &format!("{} min", cfg.alertes.avance_min), Act::Pas("alertes.avance_min", -5.0, 5.0, 120.0), Act::Pas("alertes.avance_min", 5.0, 5.0, 120.0));
            }
            ui.note(t!("Google Agenda : ouvre les réglages, choisis ton agenda à gauche, puis « Intégrer l'agenda » › copie l'« adresse secrète au format iCal »."));
            ui.buttons(&[(t!("Ouvrir les réglages de Google Agenda"), Act::OuvrirLien("https://calendar.google.com/calendar/r/settings"), false)]);
            ui.field(chat, Champ::Agenda, t!("Colle l'adresse iCal (ou un fichier .ics)"), Some(t!("Brancher")));
            ui.section(t!("Contacts"));
            ui.field(chat, Champ::Contacts, t!("Fichier .vcf (export de Google Contacts…)"), Some(t!("Enregistrer")));
        }
        5 => {
            section_local(ui);
            section_documents(ui, cfg, true);
            ui.section(t!("Fournisseurs gratuits"));
            ui.note(t!("Le moteur intégré marche sans aucune clé. Une clé gratuite ajoute les modèles d'un fournisseur ; elle reste dans le trousseau."));
            for payants in [false, true] {
                if payants {
                    ui.section(t!("Fournisseurs payants"));
                    ui.note(t!("Facturés à l'usage par le fournisseur. Leurs modèles ne servent que si tu les choisis dans la liste des modèles, ou en premier si tu l'actives ici."));
                    ui.toggle(t!("Utiliser mes modèles payants en premier"), cfg.payants_en_premier, Act::Bascule("payants_en_premier"));
                }
                for f in crate::cles::FOURNISSEURS.iter().filter(|f| f.payant == payants) {
                    let key = crate::cles::cle(f.id);
                    let hdr = 22.0 * s;
                    if ui.show(hdr) {
                        ui.text.draw(ui.pm, 12.5 * s, ui.x, ui.y + 3.0 * s, f.nom, th().text);
                        if let Some(k) = &key {
                            let st = t!("clé enregistrée {}", crate::cles::masked(k));
                            let sw = ui.text.width(10.5 * s, &st);
                            check(ui.pm, ui.x + ui.w - sw - 16.0 * s, ui.y + 5.0 * s, s * 0.9, th().acc);
                            ui.text.draw(ui.pm, 10.5 * s, ui.x + ui.w - sw, ui.y + 4.0 * s, &st, th().acc);
                        }
                    }
                    ui.y += hdr;
                    ui.note(crate::lang::trd(f.description));
                    if key.is_some() {
                        ui.buttons(&[(t!("Retirer la clé"), Act::RetirerCle(f.id), false)]);
                    } else {
                        ui.buttons(&[(t!("Obtenir une clé"), Act::ObtenirCle(f.id), false)]);
                        ui.field(chat, Champ::Cle(f.id), t!("Colle la clé ici"), Some(t!("Enregistrer")));
                    }
                    ui.y += 4.0 * s;
                }
            }
        }
        _ => {
            use crate::apropos as a;
            ui.section("L Katta (Lemur Kata)");
            ui.note(&t!("Version {} · licence Apache-2.0. Un petit lémurien assistant pour ton bureau Linux.", env!("CARGO_PKG_VERSION")));
            ui.section(t!("Conçu par"));
            ui.note(a::AUTEUR);
            ui.note(&format!("{} {}", t!("E-mail :"), a::MAIL));
            ui.note(&format!("{} {}", t!("Téléphone et WhatsApp :"), a::TELEPHONE));
            ui.buttons(&[(t!("Écrire un e-mail"), Act::Ouvrir("mailto:antsa.raniriamanjaka@univ-antananarivo.mg?subject=L%20Katta"), true), ("WhatsApp", Act::Ouvrir(a::WHATSAPP), false)]);
            ui.section(t!("Liens"));
            ui.buttons(&[(t!("Site"), Act::Ouvrir(a::SITE), false), (t!("Code source"), Act::Ouvrir(a::DEPOT), false), (t!("Signaler un problème"), Act::Ouvrir("https://github.com/raantss18/L-Katta/issues"), false)]);
            ui.note(t!("Moteur d'IA dérivé de Tontolo, outils repris de mi-saina."));
        }
    }
}

/// Une étape de l'assistant de premier lancement.
pub(crate) fn etape_accueil(ui: &mut Ui, chat: &crate::chat::Chat, e: usize) {
    use crate::chat::{Act, Champ};
    use crate::mascot::especes::Espece;
    let cfg = chat.cfg();
    let s = ui.s;
    match e {
        0 => {
            ui.note(t!("Bienvenue ! En quelques petites étapes, je m'adapte à toi. Tout se change plus tard dans les réglages (roue dentée)."));
            ui.chips(t!("Dans quelle langue parlons-nous ?"), &[("auto", t!("Comme le système")), ("fr", "Français"), ("en", "English")], &cfg.langue, "langue");
        }
        1 => {
            ui.section(t!("Comment t'appelles-tu ?"));
            ui.field(chat, Champ::Prenom, t!("Ton prénom"), None);
            ui.note(t!("Je t'appellerai ainsi dans mes bulles."));
            // Tour d'horizon : ce qu'il a trouvé sur la machine, à vérifier.
            ui.section(t!("Ce que j'ai trouvé sur ta machine"));
            match crate::environnement::si_pret() {
                Some(e) => ui.note(&e.resume()),
                None => ui.note(t!("Je regarde ton bureau et tes applications…")),
            }
            ui.note(t!("Je m'en servirai pour ouvrir tes fichiers et parler de tes applications. Une erreur ? Corrige-le dans le fichier ci-dessous, ou dis-le-moi."));
            ui.buttons(&[(t!("Ouvrir ce fichier"), Act::OuvrirFichier("environnement.toml"), false)]);
        }
        2 => {
            ui.section(t!("Quel lémurien veux-tu ?"));
            let gap = 6.0 * s;
            let cw = (ui.w - 2.0 * gap) / 3.0;
            let ch = 96.0 * s;
            for (i, sp) in Espece::TOUTES.iter().enumerate() {
                let (col, row) = (i % 3, i / 3);
                let r = (ui.x + col as f32 * (cw + gap), ui.y + row as f32 * (ch + gap), cw, ch);
                if r.1 >= ui.top - 1.0 && r.1 + r.3 <= ui.bottom + 1.0 {
                    let on = sp.id() == cfg.maki.espece;
                    // Fond de carte assez clair pour que les espèces noires (indri, aye-aye) se voient.
                    let fond = if th().sombre { mix(th().field, th().text, 0.42) } else { th().field };
                    rrect(ui.pm, r, 6.0 * s, &paint(fond), Some((if on { th().acc } else { th().field_border }, if on { 2.0 } else { 1.0 })));
                    let pose = crate::mascot::behavior::Pose { kind: crate::mascot::behavior::PoseKind::Sit, pop: 1.0, time: 0.6, bipede: sp.style().bipede, ..Default::default() };
                    let k = 0.55 * s / sp.pal().size.clamp(0.8, 1.3);
                    let base = Transform::from_translate(r.0 + r.2 / 2.0, r.1 + 70.0 * s).pre_scale(k, k);
                    crate::mascot::dessin::maki(ui.pm, base, &pose, &sp.pal(), crate::mascot::behavior::Attitude::Aucune);
                    let nom = crate::lang::trd(sp.nom()).split(" (").next().unwrap_or("").to_string();
                    let sz = 11.0 * s;
                    let nw = ui.text.width(sz, &nom);
                    let nc = if th().sombre { if on { (24, 60, 36) } else { th().bg } } else if on { th().acc } else { th().text };
                    ui.text.draw(ui.pm, sz, r.0 + (r.2 - nw).max(0.0) / 2.0, r.1 + 76.0 * s, &short(&nom, 18), nc);
                    ui.acts.push((r, Act::Choix("maki.espece", sp.id().to_string())));
                }
            }
            ui.y += 2.0 * (ch + gap) + 4.0 * s;
            if let Some(sp) = Espece::parse(&cfg.maki.espece) {
                ui.note(&format!("{} — {}", crate::lang::trd(sp.nom()), crate::lang::trd(sp.description())));
            }
            let m = &cfg.maki;
            ui.stepper(t!("Taille"), &format!("× {:.1}", m.taille), Act::Pas("maki.taille", -0.1, 0.6, 2.5), Act::Pas("maki.taille", 0.1, 0.6, 2.5));
        }
        3 => {
            let m = &cfg.maki;
            ui.note(t!("Je me tais pendant tes visios, tes présentations, en plein écran et en « Ne pas déranger ». Clic droit sur moi : notifications et mode discret."));
            ui.chips(t!("Où il se promène"), &[("bords", t!("Sur les bords")), ("libre", t!("Partout"))], &m.zone, "maki.zone");
            ui.toggle(t!("Numéros (arbre, escalade, téléportation)"), m.acrobaties, Act::Bascule("maki.acrobaties"));
            let c = if m.conseils_h == 0 { t!("jamais").to_string() } else { format!("{} h", m.conseils_h) };
            ui.stepper(t!("Une astuce toutes les"), &c, Act::Pas("maki.conseils_h", -1.0, 0.0, 24.0), Act::Pas("maki.conseils_h", 1.0, 0.0, 24.0));
            ui.toggle(t!("Lancer à l'ouverture de session"), cfg.demarrage_auto, Act::Bascule("demarrage_auto"));
        }
        4 => {
            ui.note(t!("Je marche sans compte ni clé, avec des modèles d'IA gratuits en ligne. Un modèle installé sur ta machine prend le relais sans Internet."));
            section_local(ui);
            ui.note(t!("Tu as une clé (gratuite, ou payante comme Anthropic ou OpenAI) ? Ajoute-la plus tard dans les réglages › Modèles d'IA."));
            section_documents(ui, cfg, false);
        }
        _ => {
            ui.note(t!("Facultatif : je peux te prévenir des nouveaux mails et de tes rendez-vous. Tu peux aussi le faire plus tard (/mails, /agenda)."));
            onglet(ui, chat, 4);
        }
    }
}

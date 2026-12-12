//! Démon : maki à l'écran + fils de fond (socket, rappels, presse-papiers, veille).

use std::time::Duration;


use crate::config::Config;
use crate::ipc::{self, Msg};
use crate::{clipboard, mascot, paths, reminders, tools, web};

pub fn run() -> Result<(), String> {
    if ipc::daemon_running() {
        return Err(t!("L Katta tourne déjà (lkatta quitter pour l'arrêter).").into());
    }
    let cfg = Config::load();
    let _ = crate::profile::ensure(false);
    // Garde-fou : jamais plus de quelques centaines de Mo, quoi qu'il arrive.
    crate::paths::fermer_dossiers();
    crate::garde::surveiller();
    // Liaison entre appareils : écoute (Tailscale ou réseau local) dès qu'un appareil est lié.
    if crate::liaison::a_des_appareils() {
        std::thread::spawn(|| {
            if let Err(e) = crate::liaison::demarrer() {
                eprintln!("liaison : {e}");
            }
        });
    }
    // Les commandes du maki s'affichent dans la bulle (terminal intégré).
    crate::console::activer_bulle();
    // Secrets gardés dans le journal des échanges par une version plus ancienne : masqués.
    std::thread::spawn(crate::memoire::purger_secrets);
    // Tour d'horizon du bureau et des applications (en arrière-plan : la bulle ne l'attend pas).
    crate::environnement::preparer();
    // Index des fichiers (fil discret) : se coupe dans les réglages (« index = false »).
    crate::index::surveiller();

    let (tx, rx) = smithay_client_toolkit::reexports::calloop::channel::channel::<Msg>();

    // Notifications des appareils liés : une bulle (jamais de lien ni d'action), et pour un
    // rappel la notification du bureau, comme un rappel d'ici.
    {
        let tx = std::sync::Mutex::new(tx.clone());
        crate::liaison::sur_notif(move |n, m| {
            if n.genre == "rappel" {
                let _ = tools::notify(&m.title, &m.text);
            }
            if let Ok(t) = tx.lock() {
                let _ = t.send(Msg::Bubble(m, n.genre != "systeme"));
            }
        });
    }

    // Copie de clés proposée par un appareil lié : la bulle mène à Réglages → Appareils, où
    // l'on accepte ou refuse ; une fois rangées, les réglages sont relus (compte mail ajouté).
    {
        let tx = std::sync::Mutex::new(tx.clone());
        crate::liaison::sur_avis(move |a| {
            use crate::conseils::{Kind, Message};
            let Ok(t) = tx.lock() else { return };
            match a {
                crate::liaison::Avis::Offre(de, noms) => {
                    let m = Message::new(Kind::News, t!("« {} » propose de copier ici", de), t!("{}. À accepter ou refuser dans les 2 minutes.", noms.join(", "))).with_link("liaison:copie");
                    let _ = t.send(Msg::Bubble(m, true));
                }
                crate::liaison::Avis::Copie(de, noms) if !noms.is_empty() => {
                    let _ = t.send(Msg::Reload);
                    let _ = t.send(Msg::Bubble(Message::new(Kind::Info, t!("Reçu de « {} »", de), t!("Rangé au trousseau : {}.", noms.join(", "))), true));
                }
                // Qui que ce soit devant cet écran voit qu'un appareil lié utilise le maki.
                crate::liaison::Avis::Terminal(de, titre) => {
                    let _ = t.send(Msg::Bubble(Message::new(Kind::Info, t!("« {} » suit le terminal d'ici", de), titre), true));
                }
                crate::liaison::Avis::Admin(de, quoi) => {
                    let _ = t.send(Msg::Bubble(Message::new(Kind::Info, t!("« {} » agit sur cet ordinateur", de), quoi), true));
                }
                crate::liaison::Avis::Demande(de, q) => {
                    let _ = t.send(Msg::Bubble(Message::new(Kind::Info, t!("« {} » parle au maki d'ici", de), q), true));
                }
                _ => {}
            }
        });
    }

    // Fichier proposé ou reçu, texte copié reçu d'un appareil lié (src/envoi.rs) : une bulle.
    {
        let tx = std::sync::Mutex::new(tx.clone());
        crate::envoi::sur_evenement(move |e| {
            if let Ok(t) = tx.lock() {
                let _ = t.send(Msg::Bubble(crate::envoi::bulle(&e), true));
            }
        });
    }

    // Socket de commande.
    {
        let tx = tx.clone();
        ipc::listen(move |m| {
            let _ = tx.send(m);
        })
        .map_err(|e| format!("socket : {e}"))?;
    }

    // Salutation.
    {
        let tx = tx.clone();
        let prenom = cfg.prenom.clone();
        std::thread::spawn(move || {
            // Il arrive (suspendu en haut, puis il tombe) avant de parler.
            std::thread::sleep(Duration::from_millis(3200));
            let alertes: Vec<String> = crate::sante::bilan_rapide().into_iter().map(|c| c.titre.to_lowercase()).collect();
            let mut evenements = crate::agenda::today_lines(&Config::load().agenda);
            // Choses à faire pour aujourd'hui (ou en retard).
            evenements.extend(crate::afaire::du_jour(chrono::Local::now()).into_iter().take(3).map(|c| format!("☐ {}", c.texte)));
            let m = crate::conseils::accueil(&prenom, chrono::Local::now(), &alertes, &evenements);
            crate::briefing::accueil_fait(chrono::Local::now());
            let _ = tx.send(Msg::Bubble(m, true));
        });
    }

    // Sauvegardes planifiées (réglages [sauvegarde] ; rien sans destination).
    {
        let tx = tx.clone();
        crate::sauvegarde::surveiller(move |m| {
            if m.kind == crate::conseils::Kind::Alert {
                crate::liaison::diffuser("systeme", &m.title, &m.text, vec![]);
            }
            let _ = tx.send(Msg::Bubble(m, false));
        });
    }

    // Briefing du matin et bilan du soir, une fois par jour (réglages [briefing]).
    {
        let tx = tx.clone();
        crate::briefing::surveiller(move |m| {
            let _ = tx.send(Msg::Bubble(m, true));
        });
    }

    // Une astuce de temps en temps (réglage maki.conseils_h, 0 = jamais).
    if cfg.maki.conseils_h > 0 {
        let tx = tx.clone();
        let every = Duration::from_secs(cfg.maki.conseils_h as u64 * 3600);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(25 * 60).min(every));
            loop {
                let _ = tx.send(Msg::Bubble(crate::conseils::astuce(), false));
                std::thread::sleep(every);
            }
        });
    }

    // Bureaux virtuels KDE : le maki retrouve sa place sur chacun.
    {
        let tx = tx.clone();
        std::thread::spawn(move || crate::kde::watch(|id| {
            let _ = tx.send(Msg::Desktop(id));
        }));
    }

    // Mises à jour : vérifiées toutes les 6 h en heure réelle (veille comprise, date gardée sur
    // disque) ; une version pas encore installée est reproposée une fois par jour.
    if cfg.maj != "non" {
        let tx = tx.clone();
        let auto = cfg.maj == "auto";
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(90));
            loop {
                let mut suivi = crate::maj::Suivi::charger();
                let t = crate::maj::maintenant();
                if suivi.a_verifier(t) {
                    match crate::maj::check() {
                        Err(_) => suivi.echec(t),
                        Ok(r) => {
                            suivi.verifiee = t;
                            if let Some(rel) = r {
                                let gestionnaire = crate::hote::gestionnaire();
                                if auto && gestionnaire.is_none() && crate::maj::install(&rel).is_ok() {
                                    suivi.enregistrer();
                                    let _ = tx.send(Msg::Say(t!("Je me suis mis à jour ({}). Je redémarre !", rel.version)));
                                    std::thread::sleep(Duration::from_secs(4));
                                    crate::maj::restart();
                                    let _ = tx.send(Msg::Quit);
                                    return;
                                }
                                if suivi.a_proposer(&rel.version, t) {
                                    suivi.proposee = rel.version.clone();
                                    suivi.proposee_le = t;
                                    let m = match gestionnaire {
                                        // Installé par Flatpak ou un paquet : c'est lui qui met à jour.
                                        Some(g) => crate::conseils::Message::new(
                                            crate::conseils::Kind::News,
                                            t!("Mise à jour {} disponible", rel.version),
                                            t!("Tu as la version {}. Mets-le à jour avec {}. {}", crate::maj::current(), g, rel.notes),
                                        )
                                        .with_link(rel.page.clone()),
                                        None => crate::conseils::Message::new(
                                            crate::conseils::Kind::News,
                                            t!("Mise à jour {} disponible", rel.version),
                                            t!("Tu as la version {}. {}", crate::maj::current(), rel.notes),
                                        )
                                        .with_link(format!("maj:{}", rel.page)),
                                    };
                                    let _ = tx.send(Msg::Bubble(m, true));
                                }
                            }
                        }
                    }
                    suivi.enregistrer();
                }
                // Réveil court : après une veille, la vérification attend au plus 10 minutes.
                std::thread::sleep(Duration::from_secs(600));
            }
        });
    }

    // Catalogue du moteur intégré : rafraîchi au démarrage puis toutes les 12 h.
    {
        std::thread::spawn(move || loop {
            crate::moteur::refresh_if_old();
            std::thread::sleep(Duration::from_secs(3600));
        });
    }

    // Modèle local au chaud selon l'usage (F4) : chargé quand il va servir, rendu sinon.
    std::thread::spawn(|| loop {
        std::thread::sleep(Duration::from_secs(600));
        crate::moteur::entretenir_local();
    });

    // Nouveaux mails : signalés dans une bulle (seulement ceux arrivés depuis le lancement).
    {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let mut seen: std::collections::HashMap<String, u64> = Default::default();
            loop {
                let cfg = Config::load();
                if cfg.alertes.mails {
                    for c in &cfg.mail {
                        let Ok(list) = crate::mail::list(c, true, 8) else { continue };
                        let max = list.iter().map(|e| e.uid).max().unwrap_or(0);
                        let first = !seen.contains_key(&c.adresse);
                        let last = seen.get(&c.adresse).copied().unwrap_or(max);
                        let fresh: Vec<&crate::mail::Entete> = list.iter().filter(|e| e.uid > last).collect();
                        seen.insert(c.adresse.clone(), max.max(last));
                        if first || fresh.is_empty() {
                            continue;
                        }
                        let who = |e: &crate::mail::Entete| e.de.split('<').next().unwrap_or(&e.de).trim().trim_matches('"').to_string();
                        let titre = if fresh.len() == 1 { t!("Nouveau mail").to_string() } else { t!("{} nouveaux mails", fresh.len()) };
                        let texte = fresh.iter().take(3).map(|e| format!("{}{} {}", who(e), if crate::lang::en() { ":" } else { " :" }, e.sujet)).collect::<Vec<_>>().join("\n");
                        crate::liaison::diffuser("mail", &titre, &texte, vec![crate::liaison::source(&format!("mail:{}", c.adresse))]);
                        let m = crate::conseils::Message::new(crate::conseils::Kind::Mail, titre, texte).with_link(format!("mails:{}", c.adresse));
                        let _ = tx.send(Msg::Bubble(m, true));
                    }
                }
                std::thread::sleep(Duration::from_secs(600));
            }
        });
    }

    // Ronde du maki : les autres ordinateurs liés sont visités de temps en temps (hors ligne
    // depuis longtemps, service tombé, disque presque plein). Chaque souci n'est dit qu'une fois.
    {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let mut derniere = std::time::Instant::now() - Duration::from_secs(12 * 60);
            loop {
                std::thread::sleep(Duration::from_secs(60));
                if derniere.elapsed() < Duration::from_secs(15 * 60) || !Config::load().liaison.ronde {
                    continue;
                }
                derniere = std::time::Instant::now();
                for (titre, texte) in crate::distance::ronde() {
                    let m = crate::conseils::Message::new(crate::conseils::Kind::Info, titre, texte);
                    crate::notifs::noter_point(&m.title, &m.text);
                    let _ = tx.send(Msg::Bubble(m, true));
                }
            }
        });
    }

    // Agenda : prévenir avant chaque rendez-vous.
    {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let mut warned: std::collections::HashSet<String> = Default::default();
            let mut cache: (std::time::Instant, Vec<crate::agenda::Evenement>) = (std::time::Instant::now() - Duration::from_secs(3600), vec![]);
            loop {
                let cfg = Config::load();
                if cfg.alertes.agenda && crate::agenda::a_un_agenda(&cfg.agenda) {
                    // Relu toutes les 30 min, ou dès qu'un événement est ajouté à l'agenda local.
                    let local_change = std::fs::metadata(crate::agenda::agenda_local())
                        .and_then(|m| m.modified())
                        .is_ok_and(|t| t.elapsed().unwrap_or_default() < cache.0.elapsed());
                    if cache.0.elapsed() > Duration::from_secs(1800) || local_change {
                        if let Ok(evs) = crate::agenda::upcoming(&cfg.agenda, 2) {
                            cache = (std::time::Instant::now(), evs);
                        }
                    }
                    let now = chrono::Local::now();
                    let avance = chrono::Duration::minutes(cfg.alertes.avance_min as i64);
                    for e in cache.1.iter().filter(|e| !e.journee && e.debut > now && e.debut - now <= avance) {
                        let key = format!("{}|{}", e.debut, e.titre);
                        if warned.insert(key) {
                            let mins = (e.debut - now).num_minutes().max(1);
                            let lieu = if e.lieu.is_empty() { String::new() } else { format!(" — {}", e.lieu) };
                            let m = crate::conseils::Message::new(
                                crate::conseils::Kind::Reminder,
                                t!("Dans {} min", mins),
                                format!("{} · {}{lieu}", crate::fr::heure(&e.debut), e.titre),
                            );
                            let sources = cfg.agenda.iter().map(|a| crate::liaison::source(&format!("agenda:{a}"))).collect();
                            crate::liaison::diffuser("rappel", &m.title, &m.text, sources);
                            let _ = tx.send(Msg::Bubble(m, true));
                        }
                    }
                }
                std::thread::sleep(Duration::from_secs(300));
            }
        });
    }

    // GNOME : l'extension de L Katta (pont des fenêtres) tenue à jour, ou proposée une fois.
    {
        let t = tx.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(20));
            if let Some(m) = crate::gnome::au_demarrage() {
                let _ = t.send(Msg::Say(m));
            }
        });
    }

    // Fenêtre active (script KWin), « Ne pas déranger », micro : pour rester discret.
    {
        let t1 = tx.clone();
        crate::bureau::demarrer(move |m| {
            let _ = t1.send(m);
        });
        let t3 = std::sync::Mutex::new(tx.clone());
        crate::bureau::raccourci(&cfg.maki.raccourci, move |m| {
            if let Ok(t) = t3.lock() {
                let _ = t.send(m);
            }
        });
        let t2 = std::sync::Mutex::new(tx.clone());
        crate::bureau::veiller(move |m| {
            if let Ok(t) = t2.lock() {
                let _ = t.send(m);
            }
        });
    }

    // Écran où l'on travaille : le maki peut l'y rejoindre.
    {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let mut last = String::new();
            loop {
                if let Some(n) = crate::kde::active_output() {
                    if n != last {
                        last = n.clone();
                        let _ = tx.send(Msg::ActiveOutput(n));
                    }
                }
                std::thread::sleep(Duration::from_millis(700));
            }
        });
    }

    // Rappels (vérifiés toutes les 15 s).
    {
        let tx = tx.clone();
        std::thread::spawn(move || {
            loop {
                for r in reminders::take_due(chrono::Local::now()) {
                    let _ = tools::notify(t!("Rappel de L Katta"), &r.texte);
                    crate::liaison::diffuser("rappel", t!("Rappel"), &r.texte, vec![]);
                    let _ = tx.send(Msg::Reminder(r.texte.clone()));
                }
                std::thread::sleep(Duration::from_secs(15));
            }
        });
    }

    // Notifications reçues (gardées localement pour /notifs). Quand le maki s'en occupe à la
    // place du bureau, elles sont aussi triées : l'urgent tout de suite, le reste en un point
    // régulier (src/tri.rs), et les popups du bureau sont coupés (src/silence.rs).
    // Un réglage laissé coupé par un plantage est d'abord remis.
    crate::silence::rendre();
    if cfg.notifications {
        let file = std::sync::Arc::new(std::sync::Mutex::new(crate::tri::File::default()));
        let gerer = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        {
            // Une échéance dans une notification (« travail à rendre demain ») : rappel proposé.
            let (tx, file, gerer) = (tx.clone(), file.clone(), gerer.clone());
            std::thread::spawn(move || {
                crate::notifs::ecouter(move |n| {
                    let maintenant = chrono::Local::now();
                    if let Some(e) = crate::echeances::detecter(&n.titre, &n.texte, maintenant) {
                        if !crate::echeances::deja_proposee(&e) {
                            let m = crate::conseils::Message::new(
                                crate::conseils::Kind::News,
                                t!("Une échéance : {}", e.quoi),
                                t!("Je t'en fais un rappel ? ({})", crate::echeances::quand_rappeler(&e, maintenant).format("%d/%m %H:%M")),
                            )
                            .with_link(crate::echeances::lien(&e, maintenant));
                            let _ = tx.send(Msg::Bubble(m, true));
                        }
                    }
                    if gerer.load(std::sync::atomic::Ordering::Relaxed) {
                        if let Ok(mut f) = file.lock() {
                            f.recevoir(n);
                        }
                    }
                })
            });
        }
        let tx = tx.clone();
        std::thread::spawn(move || {
            let mut dernier = std::time::Instant::now();
            let mut voulu = false;
            let mut essai: Option<std::time::Instant> = None;
            loop {
                let c = Config::load();
                if c.notifs.gerer != voulu {
                    voulu = c.notifs.gerer;
                    gerer.store(voulu, std::sync::atomic::Ordering::Relaxed);
                    dernier = std::time::Instant::now();
                    essai = None;
                    if !voulu {
                        crate::silence::rendre();
                        if let Ok(mut f) = file.lock() {
                            *f = crate::tri::File::default();
                        }
                    }
                }
                // Le service de notification n'est pas toujours là dès l'ouverture de session :
                // on réessaie de temps en temps tant que les popups ne sont pas coupés.
                if voulu && crate::silence::actif().is_none() && essai.is_none_or(|e| e.elapsed() > Duration::from_secs(60)) {
                    essai = Some(std::time::Instant::now());
                    if let Err(e) = crate::silence::couper() {
                        eprintln!("notifications : {e}");
                    }
                }
                if voulu {
                    // L'urgent : quelques secondes d'attente pour regrouper ce qui arrive ensemble.
                    let urgentes = file.lock().ok().filter(|f| f.depuis.is_some_and(|d| d.elapsed() >= Duration::from_secs(5))).map(|mut f| f.urgentes(!c.mail.is_empty())).unwrap_or_default();
                    for m in urgentes {
                        // Gardé pour en reparler (clic droit, /notifs).
                        crate::notifs::noter_point(&m.title, &m.text);
                        let _ = tx.send(Msg::Bubble(m, true));
                    }
                    if dernier.elapsed() >= Duration::from_secs(c.notifs.minutes as u64 * 60) {
                        dernier = std::time::Instant::now();
                        let l = file.lock().map(|mut f| std::mem::take(&mut f.autres)).unwrap_or_default();
                        if let Some(m) = crate::tri::bilan(&l, c.notifs.minutes, c.notifs.resume) {
                            crate::notifs::noter_point(&m.title, &m.text);
                            let _ = tx.send(Msg::Bubble(m, true));
                        }
                    }
                }
                std::thread::sleep(Duration::from_secs(3));
            }
        });
    }

    // Presse-papiers.
    if cfg.presse_papiers.actif {
        let max = cfg.presse_papiers.taille;
        std::thread::spawn(move || clipboard::watch(max, |_| {}));
    }

    // Mise à jour du système lancée par L Katta : bilan dès qu'elle finit (même si le maki a
    // été relancé entre-temps : tout est dans des fichiers).
    {
        let tx = tx.clone();
        std::thread::spawn(move || loop {
            if let Some(b) = crate::majsys::suivre() {
                let (titre, texte) = crate::majsys::message(&b);
                crate::liaison::diffuser("systeme", &titre, &texte, vec![]);
                let m = crate::conseils::Message::new(if b.reussie { crate::conseils::Kind::Info } else { crate::conseils::Kind::News }, titre, texte);
                let m = if b.coupure {
                    m.with_link("majsys:relancer")
                } else if !b.reussie || !b.pacnew.is_empty() {
                    m.with_link("majsys:expliquer")
                } else {
                    m
                };
                let _ = tx.send(Msg::Bubble(m, true));
            }
            std::thread::sleep(Duration::from_secs(15));
        });
    }

    // Veille discrète : santé de la machine et nouvelles importantes.
    {
        let tx = tx.clone();
        let cfg = cfg.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(90));
            loop {
                for m in watch_once(&cfg) {
                    if m.kind == crate::conseils::Kind::Alert {
                        crate::liaison::diffuser("systeme", &m.title, &m.text, vec![]);
                    }
                    let _ = tx.send(Msg::Bubble(m, false));
                }
                std::thread::sleep(Duration::from_secs(30 * 60));
            }
        });
    }

    let _ = std::fs::write(paths::runtime_dir().join("demon.pid"), std::process::id().to_string());
    let r = mascot::run(cfg, rx);
    crate::silence::rendre();
    crate::bureau::retirer_script();
    let _ = std::fs::remove_file(paths::socket_file());
    r
}

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct WatchState {
    #[serde(default)]
    arch_news: String,
    /// Constats déjà signalés.
    #[serde(default)]
    vus: Vec<String>,
    /// Semaine du dernier bilan hebdomadaire (« 2026-W46 »).
    #[serde(default)]
    semaine: String,
    /// Dernière proposition de mettre le système à jour (secondes Unix).
    #[serde(default)]
    maj_proposee: i64,
}

/// Proposer de mettre le système à jour : assez de paquets en attente, pas plus d'une fois tous
/// les trois jours, pas pendant une mise à jour en cours.
const MAJ_SEUIL: usize = 20;
const MAJ_ECART: i64 = 3 * 24 * 3600;

fn proposer_maj(attente: Option<usize>, en_cours: bool, derniere: i64, maintenant: i64) -> bool {
    !en_cours && attente.is_some_and(|n| n >= MAJ_SEUIL) && (maintenant - derniere >= MAJ_ECART || maintenant < derniere)
}

/// Un passage de veille ; renvoie les remarques nouvelles (une seule fois par constat).
fn watch_once(_cfg: &Config) -> Vec<crate::conseils::Message> {
    use crate::conseils::{Kind, Message};
    let path = paths::data_dir().join("veille.json");
    let mut st: WatchState =
        std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let mut hints = vec![];

    // Bilan de la semaine : une fois par semaine, à partir du lundi 9 h.
    let now = chrono::Local::now();
    let semaine = now.format("%G-W%V").to_string();
    if _cfg.bilan_hebdo && st.semaine != semaine && now.format("%H").to_string().parse::<u32>().unwrap_or(0) >= 9 {
        if !st.semaine.is_empty() {
            hints.push(Message::new(Kind::Info, t!("Bilan de la semaine"), crate::sante::bilan_semaine()));
        }
        st.semaine = semaine;
    }

    // Bilan de santé (porté de mi-saina) : on ne signale que ce qui compte, une fois.
    let constats = crate::sante::bilan();
    for c in constats.iter().filter(|c| c.gravite != "info") {
        if !st.vus.contains(&c.id) {
            hints.push(Message::new(Kind::Alert, c.titre.clone(), format!("{} {}", c.detail, c.conseil)));
        }
    }
    st.vus = constats.iter().map(|c| c.id.clone()).collect();

    // Échéances dans les nouveaux mails de Vivaldi Mail (sans compte relié) : arrivés depuis
    // moins d'un jour, non lus, boîte de réception ; une seule proposition par échéance.
    if _cfg.mail.is_empty() && crate::regles::load().lire_mails && crate::vivaldi::disponible() {
        let maintenant = chrono::Local::now();
        for m in crate::vivaldi::liste(1, true, 40) {
            if m.date.is_none_or(|d| maintenant.signed_duration_since(d) > chrono::Duration::hours(24)) {
                continue;
            }
            let corps = std::fs::read(&m.chemin).map(|b| crate::mail::body_text(&String::from_utf8_lossy(&b))).unwrap_or_default();
            if let Some(e) = crate::echeances::depuis_mail(&m.de, &m.sujet, &corps, m.masse, maintenant) {
                if !crate::echeances::deja_proposee(&e) {
                    hints.push(
                        Message::new(Kind::News, t!("Une échéance : {}", e.quoi), t!("Je t'en fais un rappel ? ({})", crate::echeances::quand_rappeler(&e, maintenant).format("%d/%m %H:%M")))
                            .with_link(crate::echeances::lien(&e, maintenant)),
                    );
                }
            }
        }
    }

    // Mises à jour du système : proposées d'un clic (le compte vient d'être fait par le bilan).
    let t = crate::maj::maintenant();
    let attente = crate::majsys::en_attente();
    if proposer_maj(attente, crate::majsys::en_cours(), st.maj_proposee, t) {
        st.maj_proposee = t;
        let n = attente.unwrap_or(0);
        hints.push(
            Message::new(Kind::News, t!("{} mises à jour en attente", n), t!("Je lance la mise à jour ? Tu valideras dans le terminal, et je te dirai quand c'est fini."))
                .with_link("majsys:lancer"),
        );
    }

    // Nouvelles Arch Linux (souvent une intervention manuelle avant mise à jour).
    if std::path::Path::new(&crate::hote::etc("/etc/arch-release")).exists() {
        if let Ok(items) = web::feed("https://archlinux.org/feeds/news/", 1) {
            if let Some(n) = items.first() {
                if !st.arch_news.is_empty() && n.titre != st.arch_news {
                    let m = Message::new(Kind::News, t!("Nouvelle Arch Linux"), t!("« {} » — à lire avant la prochaine mise à jour.", n.titre));
                    hints.push(if n.lien.is_empty() { m } else { m.with_link(n.lien.clone()) });
                }
                st.arch_news = n.titre.clone();
            }
        }
    }
    if let Ok(s) = serde_json::to_string(&st) {
        let _ = paths::write_private(&path, s.as_bytes());
    }
    hints
}

#[cfg(test)]
mod tests_maj {
    use super::*;

    #[test]
    fn system_updates_are_proposed_sparingly() {
        let j = 24 * 3600;
        assert!(proposer_maj(Some(25), false, 0, 10 * j));
        assert!(!proposer_maj(Some(5), false, 0, 10 * j), "trop peu de paquets");
        assert!(!proposer_maj(None, false, 0, 10 * j), "compte impossible");
        assert!(!proposer_maj(Some(25), true, 0, 10 * j), "mise à jour en cours");
        assert!(!proposer_maj(Some(25), false, 9 * j, 10 * j), "proposée hier");
        assert!(proposer_maj(Some(25), false, 7 * j, 10 * j));
    }
}

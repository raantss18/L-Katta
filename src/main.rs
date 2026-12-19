//! L Katta (Lemur Kata) — un petit maki assistant de bureau pour Linux/KDE.

#[macro_use]
extern crate lkatta_coeur;
// Modules du cœur partagé avec Android (crates/lkatta-coeur), sous leurs anciens noms.
use lkatta_bulle::saisie;
use lkatta_coeur::{afaire, agenda, brain, cles, colibri, config, conseils, demandes, echeances, fils, flux, fr, lang, markdown, memoire, moteur, paths, reminders, semantique, souvenirs, tri, web};
mod liaison;
mod envoi;

mod accords;
mod apropos;
mod autonomie;
mod briefing;
mod majsys;
mod vivaldi;
mod menage;
mod sauvegarde;
mod glibc;
mod hote;
mod garde;
mod bureau;
mod chat;
mod acces;
mod clipboard;
mod console;
mod daemon;
mod environnement;
mod fichiers;
mod film;
mod index;
mod inventaire;
mod install;
mod ipc;
mod kde;
mod mail;
mod maj;
mod mascot;
mod admin;
mod distance;
mod apps;
mod atspi;
mod sante;
mod profile;
mod regles;
mod rag;
mod local;
mod ecran;
mod controle;
mod notifs;
mod silence;
mod terminal;
mod tools;
mod toplevels;
mod gnome;

/// Aide (texte source français ; traduite par `t!` à l'affichage).
fn aide() -> &'static str {
    t!("L Katta — le petit maki assistant de ton ordinateur

Utilisation : lkatta [commande]

  (aucune) | demarrer     lance le maki à l'écran (démon)
  discuter                ouvre ou ferme la bulle de discussion (aussi : panneau)
  demander <question>     pose une question dans le terminal
  chercher <question>     recherche approfondie : plusieurs sources lues et citées
  agent <tâche>           mode agent : plan, actions jusqu'au bout, compte rendu
  regarder [question]     lit l'écran (capture et modèle de vision)
  bilan                   bilan de la semaine (place, cache, mises à jour, problèmes)
  dire <texte>            fait parler le maki
  discret [on|off]        moins de mouvements, pas de remarques spontanées
  cacher [on|off]         masque ou montre le maki
  acrobatie | salut       salto ou salut
  arbre                   fait pousser un arbre et y grimpe
  teleporter              disparaît dans un nuage et réapparaît ailleurs
  grimper                 bondit jusqu'au bord de l'écran et l'escalade
  ecran                   part sur un autre écran
  quitter                 arrête le maki
  rappel <quand> <texte>  ex. lkatta rappel 18h30 appeler Hery
  rappels                 liste les rappels
  journee | soiree        briefing du jour, ou bilan du soir
  menage [faire [postes]] ce qui peut être nettoyé ; « faire » nettoie (après accord)
  sauvegarde [maintenant] état des sauvegardes, ou en lancer une
  afaire [chose]          liste à faire (ou y ajoute une chose)
  trouve <mots>           retrouve des fichiers par leur nom ou leur contenu (index)
  index [dossier]         met l'index des fichiers à jour maintenant
  documents [question]    passages de tes documents pour une question (ou leur état)
  inventaire              matériel, système et logiciels de la machine
  reglages                montre les réglages (moteurs, modèles, zone…)
  demarrage on|off        lancer le maki à l'ouverture de session (ou non)
  maj                     cherche et installe la dernière version
  compte-mail <adresse>   ajoute un compte mail (mot de passe rangé dans le trousseau)
  catalogue               rafraîchit les modèles gratuits du moteur intégré
  especes                 les lémuriens au choix (lkatta regle espece indri)
  modeles [n] [filtre]    modèles proposés par le moteur n (défaut 1)
  regle <réglage> <val>   ex. regle zone libre · regle moteur 2 modele <nom>
  etat                    état de la machine
  actualites              dernières nouvelles des flux suivis
  profil                  remesure la machine et affiche le prompt système
  installer               installe dans ~/.local/bin et au démarrage de session
  desinstaller            retire le démarrage automatique et le raccourci
  apercu <fichier.png>    dessine les poses du maki dans une image
  accords [oublier]       programmes accordés une fois pour toutes (ou les retirer)
  apropos                 version, licence et crédits
  version

Souris : clic = bulle de discussion, glisser = l'attraper et le lancer (près d'un
bord, il s'y agrippe ; en haut, il s'y suspend), clic droit = notifications et discret,
clic molette = un numéro au hasard, clic sur une bulle = la fermer.
")
}

/// Noms anglais des commandes → nom français (celui que comprend aussi un démon plus ancien).
fn canon(cmd: &str) -> &str {
    match cmd {
        "start" => "demarrer",
        "chat" | "panel" => "discuter",
        "shortcut" => "raccourci",
        "ask" => "demander",
        "research" | "search" => "chercher",
        "say" => "dire",
        "quiet" => "discret",
        "hide" => "cacher",
        "flip" => "acrobatie",
        "wave" => "salut",
        "tree" => "arbre",
        "teleport" => "teleporter",
        "climb" => "grimper",
        "screen" => "ecran",
        "quit" => "quitter",
        "reminder" | "remind" => "rappel",
        "reminders" => "rappels",
        "todo" => "afaire",
        "find" => "trouve",
        "docs" => "documents",
        "inventory" => "inventaire",
        "settings" => "reglages",
        "set" => "regle",
        "autostart" => "demarrage",
        "update" => "maj",
        "mail-account" => "compte-mail",
        "catalog" => "catalogue",
        "species" => "especes",
        "models" => "modeles",
        "status" => "etat",
        "news" => "actualites",
        "today" => "journee",
        "cleanup" => "menage",
        "backup" => "sauvegarde",
        "evening" => "soiree",
        "profile" => "profil",
        "install" => "installer",
        "uninstall" => "desinstaller",
        "preview" => "apercu",
        "about" | "a-propos" => "apropos",
        "help" | "--help" | "-h" => "aide",
        "--version" | "-V" => "version",
        other => other,
    }
}

/// Traduit les lignes d'un texte qui figurent telles quelles dans les tables (titres de
/// `etat`, etc.) ; les autres restent intactes. Pour l'affichage seulement.
fn traduire_lignes(s: &str) -> String {
    if !lang::en() {
        return s.to_string();
    }
    // « n°3 — … » (rappels) : numéro à l'anglaise.
    s.lines().map(|l| l.strip_prefix("n°").map(|r| format!("#{r}")).unwrap_or_else(|| lang::trd(l).to_string())).collect::<Vec<_>>().join("\n")
}

fn main() {
    // Ce qui change pour le cœur dans le Flatpak (/etc de la machine, programmes de l'hôte).
    lkatta_coeur::hote::installer(Box::new(hote::Bureau));
    // Langue d'abord (sans créer de config.toml pour une simple commande d'aide).
    lang::regler("auto");
    if paths::config_file().exists() {
        config::Config::load();
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = canon(args.first().map(String::as_str).unwrap_or("demarrer"));
    let rest = args.get(1..).map(|r| r.join(" ")).unwrap_or_default();
    let r: Result<(), String> = match cmd {
        "demarrer" => daemon::run(),
        "demander" if !rest.is_empty() => chat::ask_cli(&rest, brain::Mode::Discussion),
        "chercher" if !rest.is_empty() => chat::ask_cli(&rest, brain::Mode::Recherche),
        "agent" if !rest.is_empty() => chat::ask_cli(&rest, brain::Mode::Agent),
        "regarder" | "look" => crate::ecran::regarder(&rest).map(|t| println!("{t}")),
        "afaire" if rest.is_empty() => {
            println!("{}", crate::afaire::texte(&crate::afaire::en_cours(), false));
            Ok(())
        }
        "afaire" => crate::afaire::ajouter(&rest, None, None).map(|c| println!("{}", t!("Noté (n°{}) : {}", c.id, c.texte))),
        "trouve" => crate::index::chercher(&rest, 20).map(|l| println!("{}", crate::index::texte(&l))),
        "documents" if rest.is_empty() => {
            println!("{}", crate::rag::resume());
            Ok(())
        }
        // Calcule tout de suite des vecteurs (sinon le fil d'index s'en charge au calme).
        "documents" if rest.split_whitespace().next() == Some("vecteurs") => {
            let n = rest.split_whitespace().nth(1).and_then(|x| x.parse().ok()).unwrap_or(2000);
            let t = std::time::Instant::now();
            let fait = crate::rag::vectoriser(n, true, std::time::Duration::from_secs(3600));
            println!("{} ({fait}, {:.0} s)", crate::rag::resume(), t.elapsed().as_secs_f32());
            Ok(())
        }
        "documents" => crate::rag::chercher(&rest, 6).map(|l| println!("{}", crate::rag::texte(&l, false))),
        "index" => {
            let d = if rest.is_empty() { crate::paths::home_dir() } else { crate::paths::expand(&rest) };
            crate::index::mettre_a_jour(&d).map(|b| println!("{}", t!("Index à jour : {} fichiers vus, {} relus, {} retirés.", b.vus, b.relus, b.retires)))
        }
        "inventaire" => {
            println!("{}", crate::inventaire::texte());
            Ok(())
        }
        "bilan" | "weekly" => {
            println!("{}", crate::sante::bilan_semaine());
            Ok(())
        }
        "dire" | "discret" | "cacher" | "acrobatie" | "salut" | "quitter" | "remarque" | "arbre" | "teleporter" | "grimper" | "discuter" | "panneau" | "ecran" | "raccourci" => {
            ipc::send(&format!("{cmd} {rest}")).map(|r| println!("{}", if r == "ok" { r } else { lang::trd(&r).to_string() })).map_err(|_| t!("le maki ne tourne pas (lancer : lkatta)").into())
        }
        "modeles" => {
            let cfg = config::Config::load();
            let n: usize = args.get(1).and_then(|x| x.parse().ok()).unwrap_or(1);
            let filtre = args.iter().skip(if args.get(1).is_some_and(|x| x.parse::<usize>().is_ok()) { 2 } else { 1 }).cloned().collect::<Vec<_>>().join(" ").to_lowercase();
            match cfg.moteur.get(n.saturating_sub(1)) {
                None => Err(t!("pas de moteur {}", n)),
                Some(m) => brain::list_models(m).map(|l| {
                    let hits: Vec<_> = l.iter().filter(|x| filtre.is_empty() || x.to_lowercase().contains(&filtre)).collect();
                    println!("{}", t!("{} : {} modèle(s)", m.nom, hits.len()));
                    for h in hits {
                        println!("  {h}");
                    }
                    println!("{}", t!("Choisir : lkatta regle moteur {} modele <nom>", n));
                }),
            }
        }
        "demarrage" => {
            let on = !matches!(args.get(1).map(String::as_str), Some("off" | "non" | "no" | "0"));
            let mut c = config::Config::load();
            c.demarrage_auto = on;
            c.save().map_err(|e| e.to_string()).and_then(|_| install::sync_autostart(on)).map(|m| println!("{m}"))
        }
        "maj" => update_now(),
        "compte-mail" => add_mail_account(args.get(1).map(String::as_str).unwrap_or("")),
        "catalogue" => {
            match moteur::refresh() {
                Ok(n) => println!("{}", t!("Catalogue rafraîchi : {} modèles.", n)),
                Err(e) => println!("{}", t!("Rafraîchissement impossible ({}) : catalogue de secours.", e)),
            }
            let c = moteur::catalogue();
            for f in &c.fournisseurs {
                let n = c.modeles.iter().filter(|m| m.provider == f.id).count();
                let t = c.modeles.iter().filter(|m| m.provider == f.id && m.tools).count();
                println!("{}", t!("  {} : {} modèles gratuits ({} avec outils)", f.nom, n, t));
            }
            Ok(())
        }
        "especes" => {
            println!("{}", mascot::especes::liste());
            println!("\n{}", t!("Choisir : lkatta regle espece sifaka"));
            Ok(())
        }
        "reglages" => {
            println!("{}", config::Config::load().summary());
            Ok(())
        }
        "regle" => {
            let toks = &args[1..];
            let k = if toks.first().map(String::as_str) == Some("moteur") { 3 } else { 1 };
            if toks.len() <= k {
                Err(t!("usage : lkatta regle <réglage> <valeur>   (ex. regle zone libre, regle moteur 2 modele <nom>)").into())
            } else {
                let mut c = config::Config::load();
                c.set_path(&toks[..k].join("."), &toks[k..].join(" ")).map(|m| {
                    println!("{}", t!("Réglé : {}", m));
                    let _ = ipc::send("recharger");
                })
            }
        }
        "rappel" => add_reminder(&args[1..]),
        "rappels" => {
            println!("{}", traduire_lignes(&tools::list_reminders()));
            Ok(())
        }
        "menage" => {
            if args.get(1).map(String::as_str) == Some("faire") {
                struct Term;
                impl brain::Host for Term {
                    fn confirm(&mut self, q: &str) -> bool {
                        eprint!("{q}\n[o/N] ");
                        let mut s = String::new();
                        let _ = std::io::stdin().read_line(&mut s);
                        matches!(s.trim(), "o" | "O" | "oui" | "y" | "yes")
                    }
                    fn event(&mut self, _: brain::Event) {}
                }
                menage::nettoyer(&args[2..].join(","), &mut Term).map(|m| println!("{m}"))
            } else {
                println!("{}", menage::rapport());
                Ok(())
            }
        }
        "sauvegarde" => {
            let cfg = config::Config::load();
            if args.get(1).map(String::as_str) == Some("maintenant") {
                sauvegarde::lancer_et_noter(&cfg.sauvegarde).map(|m| println!("{m}"))
            } else {
                println!("{}", sauvegarde::etat(&cfg.sauvegarde));
                Ok(())
            }
        }
        "journee" | "soiree" => {
            let cfg = config::Config::load();
            let now = chrono::Local::now();
            let m = if cmd == "journee" { briefing::du_matin(&cfg, now) } else { briefing::du_soir(&cfg, now) };
            println!("{}\n{}", m.title, m.text);
            Ok(())
        }
        "etat" => {
            println!("{}", traduire_lignes(&tools::system_status()));
            Ok(())
        }
        "actualites" => {
            println!("{}", tools::news("", &config::Config::load()));
            Ok(())
        }
        "profil" => profile::ensure(true).map_err(|e| e.to_string()).map(|_| {
            println!("{}", profile::system_prompt(&config::Config::load()));
            eprintln!("\n{}", t!("(fichiers : {} et {})", paths::prompt_file().display(), paths::machine_file().display()));
        }),
        "installer" => install::install(),
        "desinstaller" => install::uninstall(),
        "site-images" => install::site_images(args.get(1).map(String::as_str).unwrap_or("site/img/lemuriens")),
        "icone" => {
            let out = args.get(1).map(String::as_str).unwrap_or("lkatta.png");
            install::icon(256).save_png(out).map_err(|e| e.to_string()).map(|_| println!("{out}"))
        }
        "accords" => accords::cli(&args[1..]),
        "apropos" => {
            println!("{}", apropos::texte());
            Ok(())
        }
        "verifier-signature" => maj::verifier_fichiers(args.get(1).map(String::as_str).unwrap_or("SHA256SUMS"), args.get(2).map(String::as_str).unwrap_or("SHA256SUMS.sig")).map(|_| println!("signature valide")),
        "lire-fenetre" | "read-window" => crate::atspi::fenetre_active(None).map(|l| println!("[{} — {}]\n{}", l.application, l.titre, l.texte)),
        "gnome" => match args.get(1).map(String::as_str) {
            Some("retirer") | Some("remove") => gnome::retirer().map(|m| println!("{m}")),
            _ => gnome::installer().map(|m| println!("{m}")),
        },
        "x11-essai" => {
            let capture = args.iter().position(|a| a == "--capture").and_then(|i| args.get(i + 1)).map(String::as_str);
            let duree = args.iter().position(|a| a == "--duree").and_then(|i| args.get(i + 1)).and_then(|d| d.parse().ok()).unwrap_or(8.0);
            mascot::x11::essai(capture, duree)
        }
        "apercu-film" => film::rendre(args.get(1).map(String::as_str).unwrap_or("lkatta.mp4"), args.get(2).and_then(|x| x.parse().ok())),
        "apercu-fils" => install::preview_fils(args.get(1).map(String::as_str).unwrap_or("lkatta-fils.png")),
        "liaison" => liaison::cli(&args[1..]),
        // lkatta notifs : ce que le maki fait des notifications ; « rendre » remet les popups du
        // bureau (utile si un plantage les a laissés coupés et que L Katta ne tourne plus).
        "notifs" | "notifications" => match args.get(1).map(String::as_str) {
            Some("rendre") | Some("restore") => {
                silence::rendre();
                println!("{}", t!("Les popups du bureau sont remis comme avant."));
                Ok(())
            }
            _ => {
                let c = config::Config::load();
                println!("{}", silence::etat_texte(c.notifs.gerer));
                if c.notifs.gerer {
                    println!("{}", t!("Urgent (rendez-vous, mails, pannes) : dit tout de suite. Le reste : un point toutes les {} min.", c.notifs.minutes));
                }
                println!("{}", notifs::compte(&notifs::load()));
                Ok(())
            }
        },
        "apercu-appareils" => install::preview_appareils(args.get(1).map(String::as_str).unwrap_or("lkatta-appareils.png")),
        "apercu-terminal" => install::preview_console(args.get(1).map(String::as_str).unwrap_or("lkatta-terminal.png")),
        "apercu-discussion" => install::preview_chat(args.get(1).map(String::as_str).unwrap_or("lkatta-discussion.png")),
        "apercu-reglages" => install::preview_settings(args.get(1).map(String::as_str).unwrap_or("lkatta-reglages.png")),
        "mesure-bulle" => install::mesure_bulle(),
        "apercu-accueil" => install::preview_welcome(args.get(1).map(String::as_str).unwrap_or("lkatta-accueil.png")),
        "apercu-modeles" => install::preview_models(args.get(1).map(String::as_str).unwrap_or("lkatta-modeles.png")),
        "apercu-bulles" => install::preview_bubbles(args.get(1).map(String::as_str).unwrap_or("lkatta-bulles.png")),
        "apercu" => install::preview(args.get(1).map(String::as_str).unwrap_or("lkatta-apercu.png")),
        "version" => {
            println!("lkatta {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "aide" => {
            print!("{}", aide());
            Ok(())
        }
        other => Err(t!("commande inconnue : {}\n\n{}", other, aide())),
    };
    if let Err(e) = r {
        eprintln!("lkatta : {e}");
        std::process::exit(1);
    }
}

fn add_reminder(args: &[String]) -> Result<(), String> {
    // Le moment peut tenir en deux mots (« demain 9h », « dans 10m »).
    let now = chrono::Local::now();
    // `parse_when` comprend aussi l'anglais (« tomorrow at 9am », « in 10 min »).
    for n in [4usize, 3, 2, 1] {
        if args.len() > n {
            let when = args[..n].join(" ");
            if let Some(d) = reminders::parse_when(&when, now) {
                let r = reminders::add(d, &args[n..].join(" ")).map_err(|e| e.to_string())?;
                println!("{}", t!("Rappel n°{} : {} — {}", r.id, fr::date_longue(&d), r.texte));
                return Ok(());
            }
        }
    }
    Err(t!("usage : lkatta rappel <quand> <texte>  (quand : 10m, 2h, 18h30, demain 9h, 2026-11-09 14:00)").into())
}

fn add_mail_account(adresse: &str) -> Result<(), String> {
    if !adresse.contains('@') {
        return Err(t!("usage : lkatta compte-mail adresse@exemple.com").into());
    }
    let mut cfg = config::Config::load();
    if !cfg.mail.iter().any(|c| c.adresse == adresse) {
        cfg.mail.push(mail::Compte::guess(adresse));
        cfg.save().map_err(|e| e.to_string())?;
    }
    let c = cfg.mail.iter().find(|c| c.adresse == adresse).unwrap();
    println!("{}", t!("Compte {} : {} / {}", c.nom, c.imap, c.smtp));
    if adresse.ends_with("@gmail.com") {
        println!("{}", t!("Gmail : utilise un « mot de passe d'application » (myaccount.google.com › Sécurité › Mots de passe des applications)."));
    }
    println!("{}", t!("Tape le mot de passe (il va dans le trousseau, jamais dans un fichier) :"));
    mail::store_secret(adresse)?;
    match mail::list(c, true, 3) {
        Ok(l) => println!("{}", t!("Connexion réussie : {} mail(s) non lu(s) récent(s).", l.len())),
        Err(e) => println!("{}", t!("Enregistré, mais la connexion a échoué : {}", e)),
    }
    Ok(())
}

fn update_now() -> Result<(), String> {
    println!("{}", t!("Version installée : {}", maj::current()));
    let Some(rel) = maj::check()? else {
        println!("{}", t!("C'est déjà la dernière version."));
        return Ok(());
    };
    println!("{}", t!("Nouvelle version {} : téléchargement et vérification…", rel.version));
    let v = maj::install(&rel)?;
    println!("{}", t!("Version {} installée.", v));
    // Essai de mise à jour dans un dossier de test : on ne touche pas au maki qui tourne
    // (il serait arrêté, et la copie d'essai lancée à sa place sur l'écran de l'utilisateur).
    if std::env::var_os("LKATTA_FAUX_VERSION").is_some() {
        return Ok(());
    }
    if ipc::daemon_running() {
        let _ = ipc::send(&format!("dire {}", t!("Mise à jour {} installée, je reviens tout de suite !", v)));
        std::thread::sleep(std::time::Duration::from_secs(3));
        let _ = ipc::send("quitter");
        maj::restart();
        println!("{}", t!("Le maki redémarre avec la nouvelle version."));
    }
    Ok(())
}


# L Katta — notes pour les agents

- Rust 2024, binaire unique `lkatta` (src/main.rs). `cargo test` doit rester vert.
- Surcouche Wayland dans src/mascot (mod.rs : surfaces layer-shell, une sonde par écran ;
  crates/lkatta-bulle/src/behavior.rs : physique et comportement, testable ; crates/lkatta-bulle/src/draw.rs :
  dessin de la bulle, qui lit le trait `Vue`).
- Pas de fenêtre : la discussion est une bulle (src/chat.rs). Ne JAMAIS passer la surface en
  `KeyboardInteractivity::Exclusive` : la bulle volerait le clavier de l'utilisateur.
- Cerveau (crates/lkatta-coeur/src/brain.rs) : API compatible OpenAI, moteur Tontolo d'abord (~/GitHub/TONTOLO).
- Outils dans src/tools.rs : lecture seule directe, sinon `Host::confirm`. Jamais de sudo.
  Ce qui ne supprime ni ne remplace rien (src/accords.rs : `analyser`, cd, tubes, `2>&1`, jokers
  compris) : accordé une fois par programme (`accords.json`, `lkatta accords [oublier]`) ;
  l'analyse refuse tout ce qu'elle ne comprend pas. Ne jamais y ajouter un programme qui peut
  écraser, supprimer ou lancer un autre programme.
  Outils portés de mi-saina : src/sante.rs, src/apps.rs, crates/lkatta-coeur/src/memoire.rs. KDE : src/kde.rs.
- Discrétion avant tout (docs/ANALYSE.md §3) : il reste sur les bords, mouvements sobres,
  il s'arrête et s'assoit dès qu'une bulle s'affiche (`Maki::hush`). Cible : machine 8 Go.
- Espèces : crates/lkatta-coeur/src/especes.rs (palette, morphologie, démarche, numéro) ; le dessin lit
  l'espèce via `draw::set_species`. Bulles typées : crates/lkatta-coeur/src/conseils.rs (`Kind`, `Message`).
- Règles strictes : src/regles.rs (machine /etc/lkatta + utilisateur), vérifiées dans
  `tools::execute`. Konsole : src/terminal.rs. Mails : src/mail.rs (curl, trousseau).
  Agenda/contacts : crates/lkatta-coeur/src/agenda.rs. Mise à jour : src/maj.rs (releases GitHub, SHA-256).
- Moteur d'IA intégré : crates/lkatta-coeur/src/moteur.rs (porté de Tontolo, catalogue assets/seed.json) ;
  moteur « integre » en premier, Tontolo optionnel. AppImage : scripts/appimage.sh.
- Tester l'AppImage avec APPIMAGELAUNCHER_DISABLE=1 et un HOME de test : sinon
  AppImageLauncher ouvre une fenêtre sur l'écran de l'utilisateur.
- Ne pas tester en changeant de bureau virtuel ni en injectant des touches : l'utilisateur
  travaille sur cette machine pendant les essais.
- Versions : chaque chiffre 0..9 (0.0.9 → 0.1.0), toujours par `tool/version.py --bump`. Feuille de route : docs/TODO.md.
- `lkatta apercu fichier.png` dessine les poses. Dessin du maki : crates/lkatta-bulle/src/dessin.rs ; pas de
  dégradé tiny-skia (calculés pixel par pixel, ils doublaient le coût) : le volume se fait par
  ovales unis superposés (`volume`). Coût : `cargo test --release -p lkatta-bulle cout_dessin -- --ignored --nocapture`.
- Côtés et fils (crates/lkatta-coeur/src/fils.rs, avec `Entry`) : côté Discussion (sans outils d'écriture, `brain::OUTILS_CODE`)
  et côté Code (agent, dossier de projet via `paths::set_travail`). Un fichier par fil dans
  ~/.local/share/lkatta/fils/, index léger ; la bulle ne garde que le fil ouvert.
- Arrêt : `demandes::nouvelle_demande()` (cœur ; réexporté par controle) numérote chaque demande, le fil de travail fait
  `controle::adopter(n)` ; `arreter()` n'arrête que la demande en cours (flux, moteur, outils).
- Mémoire : deux tampons Wayland réutilisés par surface (jamais `create_buffer` à chaque image) ;
  garde-fou src/garde.rs (relance au-delà de 500 Mo). `lkatta apercu-fils x.png` (HOME d'essai).
- Temps : `Maki::step` suit le temps réel par pas de 50 ms (jamais un seul pas tronqué, sinon
  la danse ralentit aux cadences lentes) ; la cadence ne descend jamais sous 4 × le coût moyen
  d'une image (`cout_image`), pour tenir sur une machine 8 Go / 2 Go de carte graphique.
- Index des fichiers : src/index.rs (SQLite FTS5 via rusqlite « bundled », fil nice 19 + E/S idle,
  base ~/.local/share/lkatta/index.db). Inventaire : src/inventaire.rs. À faire : crates/lkatta-coeur/src/afaire.rs.
  Agenda et carnet locaux (ce que L Katta crée) : agenda.ics / contacts.vcf dans le dossier de
  données, lus avec les sources configurées. Tout doit marcher sur n'importe quelle distribution :
  chaque outil externe (lspci, pdftotext, xdg-user-dir, kscreen-doctor…) est facultatif.
- Publier une version : `tool/publier.sh notes.md` (signe SHA256SUMS avec release-keys/ed25519.pem,
  hors Git ; clé publique dans src/maj.rs). Jamais de version sans SHA256SUMS.sig : les L Katta
  installés la refuseraient. Seulement après un « oui » d'Antsa.
- Mises à jour du SYSTÈME : src/majsys.rs (gestionnaire, compte, lancement dans un terminal visible
  par `script`, suivi par fichiers dans ~/.local/share/lkatta/majsys/, bilan). Presse-papiers :
  `clipboard::secret` filtre mots de passe et jetons (jamais gardés ni envoyés à un modèle).
- Échéances : crates/lkatta-coeur/src/echeances.rs (notifications via `notifs::ecouter(callback)`, mails Vivaldi dans
  `watch_once`). Vivaldi Mail : src/vivaldi.rs (.eml lus en place ; `~/.config/vivaldi` reste
  interdit aux outils du modèle). Essais sur les vraies données : tests `#[ignore]` temporaires,
  en lecture seule, retirés avant le commit.
- Vérification des mises à jour (src/daemon.rs + `maj::Suivi`, ~/.local/share/lkatta/maj.json) : toutes
  les 6 h en heure réelle, réveil toutes les 10 min (jamais un long `sleep` : la veille ne compte pas).
- Essayer la mise à jour : HOME et dossiers XDG de test, `LKATTA_FAUX_VERSION=0.2.0 lkatta maj`
  (avec cette variable, le maki en marche n'est ni arrêté ni relancé).
- Relancer le maki installé : TOUJOURS `tool/relancer-maki.sh <AppImage>` (refuse si le service
  contient autre chose que le maki ; un `paru -Syu` lancé depuis la bulle y a été coupé le
  2026-11-14). Depuis 0.2.3 les terminaux ouverts par la bulle vivent dans leur propre scope.
- Lire une fenêtre : src/atspi.rs (bus d'accessibilité). Essai sans toucher à l'écran ni au réglage
  de session : KWrite dans un KWin virtuel (`kwin_wayland --virtual`, XDG_RUNTIME_DIR court) avec
  QT_LINUX_ACCESSIBILITY_ALWAYS_ON=1, puis `lkatta lire-fenetre`. Ne jamais tuer kwrite/kwin par
  nom (ceux de l'utilisateur) : laisser `timeout` les arrêter.
- Hors KDE : fenêtres par wlr-foreign-toplevel (src/toplevels.rs ; écouteur dans mascot/mod.rs,
  actions déposées par les outils et exécutées au tick), hyprctl et swaymsg en priorité.
  Environnement détecté : src/environnement.rs (environnement.toml).
- X11 (en cours, docs/TODO.md §3) : src/mascot/x11.rs. Essai : un script qui lance
  `lkatta x11-essai --capture x.png --duree 4`, passé SEUL à `kwin_wayland --virtual --xwayland`
  (kwin lance chaque argument après les options comme un programme séparé).
- Affichage : mascot/mod.rs = logique commune + Wayland (`App.wl`, facultatif) ; mascot/x11.rs =
  affichage X11 (`App.x11`). Essai X11 du vrai maki : script passé à `kwin_wayland --virtual
  --xwayland` qui lance lkatta avec LKATTA_AFFICHAGE=x11, XDG_* de test et
  LKATTA_X11_CAPTURE=image.png (dernière image envoyée).
- Essais dans un KWin virtuel : XDG_RUNTIME_DIR COURT (`mktemp -d /tmp/lkx.XXXX` ; un chemin long
  empêche le socket Wayland, kwin reste muet) et lkatta lancé par `dbus-run-session --` : sinon
  l'instance d'essai parle au vrai KWin et au vrai bus de session de l'utilisateur. X11 sans
  clics simulés : fenêtres de test par xterm (`-fullscreen` pour le plein écran), LKATTA_DEBUG=1
  affiche « fenêtre : … ». Clavier X11 : `Clavier::depuis_noms` (libxkbcommon) testable sans X.
- Glisser-déposer X11 : `examples/xdnd_source.rs` joue le gestionnaire de fichiers. Après un
  essai sous `dbus-run-session`, les portails activés (xdg-desktop-portal, xdg-document-portal
  et leur montage FUSE dans XDG_RUNTIME_DIR) survivent : les arrêter par PID après avoir vérifié
  dans /proc/PID/environ qu'ils parlent au bus d'essai, puis vérifier qu'aucun
  target/debug/lkatta ne reste.
- Programmes externes : TOUJOURS `crate::hote::commande(..)` (ou `commande_env`), jamais
  `Command::new` (sauf le binaire lui-même) : dans le Flatpak ils passent par
  `flatpak-spawn --host`. `config::which` regarde sur la machine. Paquets : packaging/aur
  (`tool/aur.sh`), packaging/flatpak. Glibc : `tool/glibc-max.sh` (2.35 max, src/glibc.rs).
  Fichiers de /etc : `hote::etc(..)` (/run/host/etc dans le Flatpak). Publier exige aussi
  `<release version="X.Y.Z">` dans packaging/flatpak/*.metainfo.xml. Essai du Flatpak :
  `dbus-run-session -- kwin_wayland --virtual …` (KWin et le Flatpak sur le bus d'essai),
  `flatpak install --user` du paquet puis `flatpak run --env=HOST_XDG_CONFIG_HOME=…` (dossiers
  d'essai sous ~ : /tmp n'est pas vu) ; désinstaller ensuite. `flatpak build` ne suffit pas
  (ni WAYLAND_DISPLAY ni $XDG_RUNTIME_DIR/app partagé).
- Dépôt Flatpak : `tool/depot-flatpak.sh` signe repo-flatpak (clé GPG du dépôt, publique dans
  packaging/flatpak/lkatta-depot.gpg, privée dans le trousseau d'Antsa) et écrit
  dist/flatpak-depot.tar.gz, joint à la version ; site.yml le dépose sous /flatpak/. Flathub :
  exclu (ils refusent les manifestes et demandes faits avec une IA, et les apps qui dépendent de l'hôte).
- Maki vivant : `bords_visibles` (behavior.rs) calcule les hauts de fenêtres non recouverts ; le
  script KWin (bureau.rs), l'extension GNOME (Version 3) et x11.rs envoient `toits` (fenêtres
  visibles, ordre d'empilement). Briefing : src/briefing.rs. Ménage : src/menage.rs (analyse en
  lecture seule, essais sur une arborescence temporaire). Sauvegardes : src/sauvegarde.rs
  (`lancer` n'écrit pas l'état : les essais ne touchent pas aux vraies données).
- Autonomie du côté Code : src/autonomie.rs (un accord par dossier de projet, en mémoire ; fichiers
  libres dans le dossier ; commandes libres dans le bac bubblewrap sans réseau ; `gardee()` =
  toujours demandé). Règle `autonomie` dans regles.toml. Ne jamais élargir l'accord au dossier
  personnel ni laisser une commande libre hors du bac.
- GNOME : extension pont dans assets/gnome/<uuid>/ (embarquée par include_str!, src/gnome.rs),
  ES modules GNOME 45+. Elle envoie la fenêtre active à org.lkatta.Maki (comme le script KWin)
  et offre /org/lkatta/Gnome chez org.gnome.Shell. Toute chaîne nouvelle passe par t!() ET
  crates/lkatta-coeur/src/lang/en_*.rs (test every_text_has_an_english_translation). Sous GNOME, « Ne pas
  déranger », raccourci global (raccourci personnalisé → `lkatta raccourci`) et échelle
  (champs sw/sh de l'extension, `facteur_scene`) passent par src/gnome.rs et on_fenetre.
- RAG : src/rag.rs (passages, vecteurs Ollama facultatifs, contexte joint, sources `source:`) sur
  les tables `passage_info`/`passages`/`vecteurs` de index.db (schéma 2 : tout est relu une fois).
  Essais sans toucher l'index du maki : `XDG_DATA_HOME=<scratch> lkatta index ~/Documents` puis
  `lkatta documents <question>` (LKATTA_DEBUG=1 montre les scores) ; pour `lkatta demander`,
  XDG_CONFIG_HOME d'essai aussi. Tout doit s'adapter à la machine (budget_base, durée de calcul)
  et à l'utilisateur (recently-used.xbel), jamais à la machine d'Antsa seule.
- Terminal de la bulle : src/console.rs. La commande ne vit jamais dans le maki (script -qfec,
  setsid, scope systemd, tube `entree` ouvert en lecture-écriture) ; la bulle lit `journal.txt`
  par `alacritty_terminal` et écrit dans le tube. Mot de passe : écho coupé lu par tcgetattr sur
  le tty noté par la commande (jamais sous Flatpak : /dev/pts n'y est pas celui de l'hôte).
  Essai réel : `LKATTA_CONSOLE_SANS_SCOPE=1 cargo test console_reelle -- --ignored` (dans un bac à
  sable, le scope systemd en sort et ne voit pas les mêmes /dev/pts). Aperçu :
  `lkatta apercu-terminal x.png` (HOME d'essai). Lecteur d'écran : src/acces.rs (AccessKit).
- Protocole de la liaison : crate `lkatta-liaison` (crates/lkatta-liaison, espace de travail Cargo ;
  docs/ANDROID.md) : trames, `Echeance`, ML-KEM, SPAKE2, Noise, `Canal<F: Flux>`, `Liaison` (appareils,
  appairage, `servir` / `connecter_sur` / `rejoindre_sur` sur tout flux), `Appareil` (`genre`), `Notif`,
  trait `Coffre`, `Erreur` (français, sans `t!`). src/liaison.rs garde le bureau : `Liaison` et `Canal`
  qui enveloppent ceux du crate (`Deref`), `traduire` (toute erreur nouvelle du crate y reçoit son
  `t!`), trousseau (`Trousseau`), notifications, copie, demandes, terminal, CLI. Essais du protocole :
  dans le crate (tuyau en mémoire, pair « 0.3.8 » sans genre) ; `cargo test` lance les deux.
- Liaison entre appareils : src/liaison.rs (docs/LIAISON.md). Noise par `snow`, identité au trousseau
  (`attrs_identite`, propre au dossier de données), appareils dans `liaison/appareils.json`. Essai entre
  deux profils sur la même machine : XDG_CONFIG_HOME/XDG_DATA_HOME distincts,
  `LKATTA_LIAISON_ADRESSE=127.0.0.1 LKATTA_LIAISON_PORT=479xx`, `lkatta liaison lier` / `rejoindre`,
  puis `lkatta liaison oublier` dans chaque profil (efface l'identité d'essai du trousseau). Ne pas
  forcer LANG à une langue absente : secret-tool refuse alors les accents. Aperçu de l'onglet :
  `lkatta apercu-appareils x.png`. Notifications (étape 2) : `liaison::diffuser` aux endroits du
  démon qui montrent une bulle (rappels, agenda, mails, majsys, alertes de veille et de sauvegarde) ;
  réception par `sur_notif` (bulle, jamais de lien). Essai : `lkatta liaison ecouter` d'un côté
  (affiche ce qui arrive), `lkatta liaison notifier texte` de l'autre. Copie des clés (étape 3) :
  `copier_avec` / `accueillir_copie` (rangement injectable). Ne jamais essayer l'acceptation entre
  deux profils de la même machine (le trousseau est commun : les vraies clés seraient réécrites) ;
  le test `copie_avec_accord_des_deux_cotes` simule le rangement. Questions à distance (étape 4) :
  `demande` / `Liaison::demander` côté demandeur, `accueillir_demande` (travail injectable) côté
  qui répond, `brain::HORS_DISTANCE` et `Brain::with_distant` ; bulle : `Chat::distant`, `/sur`,
  `/ici`. Essai réel : profils avec un seul `[[moteur]]` Ollama local (jamais de crédits payants),
  `lkatta liaison ecouter` d'un côté, `lkatta liaison demander <nom> [--code] question` de l'autre ;
  ne pas forcer `LANG` (le trousseau refuse alors les libellés accentués). Terminal partagé (4b) :
  `servir_terminal` (racine injectable) / `suivre_terminal_de` (base du miroir injectable) /
  `recopier` ; miroir = dossier `console/distant-…` (fichiers `distant`, `vu`, `mdp`), reconnu par
  `console::distant` dans `vivante` et `echo_coupe`. Essai réel : vraie commande sous `script` dans
  la racine du profil A (comme `console::lancer`), `lkatta liaison terminal <nom>` depuis B.
- Notifications gérées par le maki (`[notifs] gerer`, coupé par défaut) : src/notifs.rs écoute le bus
  (zbus, moniteur ; stockage et `Notif` dans crates/lkatta-coeur/src/notifs.rs), crates/lkatta-coeur/src/tri.rs classe (urgent tout de suite, le reste en un point régulier ; pannes
  et solutions dans `pannes()`), src/silence.rs coupe et rend les popups du bureau (un moteur par
  service de notification, `choisir`). Tant que `silence::actif()`, `bureau::ne_pas_deranger` ne
  doit pas prendre notre coupure pour celle de la personne. Essais réels (popups coupés deux
  secondes) : `XDG_DATA_HOME=<scratch> cargo test silence_reel -- --ignored` et `ecoute_reelle`.
- Envoi à la demande (src/envoi.rs, docs/LIAISON.md) : fichier (`fichier?` sans contenu → accord là-bas →
  `morceau`… `fin` → `recu`, condensé BLAKE2s) et texte copié (`texte`, jamais un secret, des deux côtés).
  `liaison::repondre` délègue à `envoi::accueillir` ; réception injectable (`Reception` : dossier, limite,
  place libre ; `ranger` pour le texte) : les essais n'écrivent que dans un dossier temporaire et ne touchent
  ni au presse-papiers ni à l'historique. Bulle : liens `envoi:fichier|dossier|texte:<n>` (`boutons`,
  `action_bulle`), `/envoie`, `/accepte`, `/refuse`. Jamais d'ouverture d'un fichier reçu, jamais d'écrasement.
- Liaison post-quantique : `kem_initiateur` / `kem_repondeur` (ML-KEM-768, crate `ml-kem`) avant
  chaque poignée de main, secret en `psk0`, prologue v2 + condensé. Jamais de repli vers un échange
  sans ML-KEM, jamais d'algorithme maison : seulement des primitives normalisées.
  Secret de paire (`secret_de_paire`, `etiquette`, `cle_de_session`, `Appareil::secret` masqué par
  `Liaison::masque`) : identité qui résiste au quantique ; un appareil sans secret est à relier.
  Appairage : le code d'invitation passe par SPAKE2 (`pake`, crate `spake2`), jamais utilisé comme clé.
  Poignée de main bornée par `Echeance` (20 s, lue par `lire_tout`) ; secrets en `Zeroizing` ;
  clé publique par `publique_de`, jamais lue de `identite.pub`.
- Administration de la machine : src/admin.rs (docs/ADMIN.md). `voir(json)` = lecture seule, JSON
  simple, rendu par `texte` ; `Action` (`valide`, `decrire`, `commande`, puis `executer` après
  l'accord) ; droits d'administrateur seulement par une ligne `sudo` passée au terminal de la bulle,
  jamais de mot de passe dans le code. Essais : sorties d'exemple inventées, jamais de vrai service
  relancé, d'extinction ni de programme étranger arrêté. Refusé depuis un appareil lié
  (`brain::OUTILS_ADMIN`) tant que l'étape à distance n'est pas faite.
- Administration à distance : src/distance.rs (docs/ADMIN.md) : `servir` (cible ; niveau, validation
  et règles refaits, action injectable pour les tests), `voir_sur` / `agir_sur` / `question`
  (demandeur), `tableau`, `ronde` + `constats` (pur, testé), `reveiller`. Essai réel entre deux
  profils : `lkatta liaison ecouter` d'un côté, `lkatta liaison admin|tableau|agir` de l'autre ;
  jamais d'action d'alimentation dans un essai.
- Cœur partagé avec Android : crate `lkatta-coeur` (crates/lkatta-coeur) : `t!` et tables anglaises
  (`lang`), markdown, paths, fr, reminders, afaire, echeances, web, agenda, conseils, semantique,
  config (avec `Compte` mail et `Niveau` de la liaison), especes, cles (trousseau par l'hôte,
  `PREFIXES_JETON`), demandes (numéro et arrêt), notifs (stockage ; l'écoute du bus reste dans
  src/notifs.rs), brain (avec `Host`, `Cote`), moteur, flux, memoire, souvenirs, recherche, tri.
  Trait `hote::Hote` : méthodes facultatives (sans réponse : XDG, PATH, secret-tool, aucun outil) ;
  `hote::hote()` rend l'installé ou le défaut ; `hote::commande` dans le cœur. Le bureau installe
  `hote::Bureau` au début de `main` : Flatpak, `profile::system_prompt` (consignes),
  `tools::schemas`/`tools::execute` (outils Linux). Il réexporte les modules sous les mêmes noms
  (`use lkatta_coeur::{…}` dans main.rs, `#[macro_use] extern crate lkatta_coeur`). Un essai qui
  installe un hôte vit dans crates/lkatta-coeur/tests/ (un processus à lui) : jamais dans les
  essais du crate. Langue figée pendant les essais par la fonction `essais` (dev-dependency du
  bureau), jamais dans une construction normale. Le test des traductions parcourt tout l'espace de
  travail. Rien dans ce crate ne doit dépendre de Wayland, X11, D-Bus ni du bureau :
  `tool/android-coeur.sh` doit rester vert.
- Maki partagé : crate `lkatta-bulle` (crates/lkatta-bulle) : behavior, dessin, saisie (sans t!,
  sans Wayland), réexportés par `mascot` (`pub use lkatta_bulle::{behavior, dessin}`) et main.rs.
  Bulle : `draw` (dessin, boîte à outils `Ui` publique), `etat` (Act, Champ, Pick, Picker,
  Panneau, Histo, ONGLETS, ETAPES, CATS), `vue::Vue` (ce que le dessin lit ; la `Chat` du bureau
  l'implémente en bas de src/chat.rs, Android aura la sienne), `terminal` (trait `Terminal`, cases,
  `facteur`/`zoom` ; `console::Console` l'implémente). La logique de la bulle (envoi, /commandes,
  actions) reste dans src/chat.rs. Onglets propres au bureau (modèles locaux, documents,
  appareils, démarrage, À propos, assistant) : src/mascot/onglets.rs, appelés par
  `Vue::onglet` / `Vue::etape_accueil`. Toute méthode de `Vue` se met en scope par
  `use lkatta_bulle::vue::Vue`. Après un changement du dessin, comparer les aperçus avant/après
  (`apercu-fils` et `apercu-appareils` varient avec l'heure et l'empreinte tirée au hasard).
- App Android (étape 6b) : crate `apps/lkatta-android` (cdylib `liblkatta_android.so` + rlib pour
  les essais) : `discussion.rs` (`Discussion` implémente `Vue` : questions, Oui/Non, arrêt, choix
  du modèle, historique ; côté Discussion seulement), `ecran.rs` (image, maki, appuis, glisser,
  clavier), `hote.rs` (`hote::Android` : dossiers de l'app, pas de programmes, pas encore de
  trousseau), `sorties.rs` (ce que Java doit faire : ouvrir, copier, clavier, fermer ; Java les
  relève après chaque image, Rust n'appelle jamais Java), `jni.rs` (fonctions de
  `io.github.raantss18.lkatta.Natif`). Coquille Java (pas de Kotlin ni de Gradle sur la machine) :
  android/ (manifeste, `Principale` = plein écran, `Flottant` = service du maki flottant et de la
  bulle par-dessus les autres applis, `MakiVue` = maki du bord, `BulleVue`, `Choix` = trombone,
  `Hote` = ce que la bulle demande à l'activité ou au service, `Natif`) ; pas de lambda (android.jar
  n'a pas LambdaMetafactory pour javac). `ecran::Disposition` : plein écran ou flottante (feuille du
  bas sur téléphone, sinon à côté du maki) ; `bord.rs` dessine le maki du bord (aucune image tant
  que rien ne change). Réglages : `Discussion::reglage`, onglets par `Vue::onglets` ; `[android]
  flottant` dans la configuration. Les essais de ecran.rs passent un par un (`seul()` : taille de
  la bulle et sorties communes au processus). Essai de la superposition sur l'émulateur :
  `adb shell appops set io.github.raantss18.lkatta SYSTEM_ALERT_WINDOW allow` ; taille de
  téléphone : `adb shell wm size 1080x2400` + `wm density 420`, puis `wm size reset` et
  `wm density reset`. APK : `tool/android-apk.sh` (arm64 + x86_64, icône par
  `lkatta icone`, clé de l'app `release-keys/lkatta-android.p12` ; `LKATTA_APK_DEBUG=1` : clé de
  débogage, essais seulement) → target/android/apk/lkatta-android-X.Y.Z.apk. Essais : AVD `lkatta_tab`
  (Pixel Tablet, android-36), port 5570, sans fenêtre (`emulator -avd lkatta_tab -port 5570
  -no-window`) ; jamais les AVD des autres projets. Aperçu sans émulateur :
  `LKATTA_APERCU=/chemin.png cargo test -p lkatta-android dessine`. Essais du crate : hôte dans un
  dossier temporaire (`essai::hote()`), jamais les données de la personne.
  Liaison d'Android (6c) : `liaison.rs` (identité par le `Coffre` `Keystore` : Java la déchiffre
  et la chiffre, `Identite.java`, jamais en clair sur le disque ; genre tablette ou téléphone ;
  aucun port ouvert). Côté demandeur commun au bureau : `lkatta_coeur::distant` (`Etat`,
  `traduire`, `demande`, `demander`). Essai réel : un profil d'essai du bureau
  (`XDG_DATA_HOME`/`XDG_CONFIG_HOME`/`XDG_CACHE_HOME` dans le dossier temporaire,
  `LKATTA_LIAISON_ADRESSE=127.0.0.1`, `LKATTA_LIAISON_PORT=47931`, `lkatta liaison lier` puis
  `ecouter`), l'émulateur rejoint `10.0.2.2:47931` ; ensuite `lkatta liaison oublier` dans ce
  profil (son identité d'essai quitte le trousseau) et le dossier est effacé.
  6c-2 : envoi (`lkatta_coeur::envoi` : départ d'un fichier ou d'un texte, `secret`, noms ;
  l'arrivée reste dans src/envoi.rs), vues de l'administration (`lkatta_coeur::vues`, types et
  texte ; `admin.rs` les produit), émulation du terminal (`lkatta_bulle::emule`, alacritty ;
  `console.rs` et `apps/lkatta-android/src/terminal.rs` s'en servent). Android : `liaison::voir`,
  `tableau`, `envoyer_fichier`, `envoyer_texte` ; `terminal::Distant` (fil réseau + `Echange`) ;
  texte copié lu par Java seulement à la demande (sortie `presse`, `Natif.presse`). Un fil
  d'envoi commence par `demandes::adopter(u64::MAX)` (sinon un « Arrêter » passé le coupe).
  Essai réel : Gboard corrige les commandes (`/appareils` → `/apparels`) : le couper le temps de
  l'essai (`adb shell ime disable …LatinIME`, puis `ime enable` et `ime set`) ; une commande du
  terminal partagé lancée à la main a besoin des fichiers `debut`, `pid`, `entree` (fifo) et
  `courante` dans `console/`, sinon l'ordinateur la croit finie.
  6c-3 : boîte du bureau (`BOITE`, `deposer`, `a_relever`, `releve`, `Liaison::servir_releve`),
  côté demandeur `lkatta_coeur::distant::relever` ; Android : `liaison::relever`,
  `Natif.releve` appelé par `Releve.java` (fil à part, toutes les 2 min). Essai :
  `lkatta liaison ecouter "texte"` dépose une notification pour les tablettes liées ; accorder
  `POST_NOTIFICATIONS` à l'app de l'émulateur (`pm grant`). Arrêter les processus d'essai par
  un PID lu avec `ps -eo pid,args | grep "[l]katta liaison ecouter"`, jamais `pgrep -f` (il
  trouve aussi la commande qui le lance).
  6c-2c : colis pour une tablette (src/envoi.rs : `colis.json` du dossier de la liaison,
  `garder_fichier`, `garder_texte`, `servir_colis`, `servir_prendre`, `servir_laisser`) ;
  réception commune `lkatta_coeur::envoi::recevoir_fichier` (bureau et Android), côté tablette
  `colis`, `prendre`, `laisser` ; Android : `liaison::Arrivee`, proposée par
  `Discussion::colis_arrives` (accord Oui / Non), sortie `ranger` → `Rangement.java`
  (MediaStore) → `Natif.range`. `servir_prendre` adopte `u64::MAX` (sinon un « Arrêter » passé
  coupe l'envoi). Essai : `lkatta liaison envoyer <tablette> <fichier>` ou `--texte …` dans le
  profil d'essai (le fichier des colis est partagé avec `ecouter`). Piège : `xdg-user-dir` ne
  lit PAS la variable `XDG_DOWNLOAD_DIR` : sans `$XDG_CONFIG_HOME/user-dirs.dirs` dans le
  profil d'essai, un fichier reçu va dans le vrai `~/Downloads/L Katta` (arrivé le 2026-12-11,
  effacé) ; écrire ce fichier avec `XDG_DOWNLOAD_DIR="<dossier d'essai>"` avant l'essai.
  6c-2b : code QR par l'appareil photo (`Scan.java` → `Natif.qr` → `qr::lire`, décodeur `rqrr` ;
  puis `Natif.qrLu` → `Discussion::qr_lu` → `liaison::rejoindre`). Essai : lancer l'émulateur
  avec `ANDROID_SDK_ROOT=$HOME/Android/Sdk` (sinon il cherche /opt/android-sdk) et
  `-camera-back imagefile:<image.png>` (relue à chaque ouverture de l'appareil photo, pas
  pendant ; seule la partie gauche est filmée : placer le code à gauche) ; `adb -s emulator-5570 reverse tcp:47931
  tcp:47931` pour que l'adresse 127.0.0.1 du code mène au profil d'essai ; image du code tirée
  de la sortie de `lkatta liaison lier` (stdin par une fifo pour répondre « o »). Ne jamais
  lancer `cargo fetch` : il télécharge les paquets de toutes les plateformes (Windows compris) ;
  `cargo build` ne prend que ceux d'ici.
  6j : publication. Vérification des versions commune dans `lkatta_coeur::maj` (clé publique,
  `signature_valide`, `empreinte_attendue`, `verifier`, `paquet_de`, `chercher`, `telecharger`) ;
  src/maj.rs garde l'installation du bureau. Android : `maj.rs` (`Etat`, `verifier`,
  `installer`, `ronde` appelée par `Natif_releve`), sortie `installer` → `Installation.java`
  (PackageInstaller ; Android demande l'accord). L'app a le numéro du bureau. Clé de l'app :
  `tool/android-cle.sh`, lancé une seule fois (avec une autre clé, Android refuserait les mises
  à jour). Essai de bout en bout sans publier (fait le 2026-12-11) : fausse version servie sur
  cette machine, build d'essai signé débogage avec une clé publique d'essai, puis source remise
  à l'identique et APK reconstruit.
  Section Notifications de l'app (bloc A1) : `apps/lkatta-android/src/avis.rs` (journal
  `avis.json`, `deposer` depuis n'importe quel fil, `tour` pour redessiner), `Vue::avis`
  (segment de l'en-tête, absent sur le bureau), `Discussion::ouvrir_avis` / `noter_avis` ; ce
  qui vient d'un ordinateur lié va dans ce journal, jamais dans `entries`. Essais qui touchent
  au journal : `crate::essai::seul()`. Aperçus : `LKATTA_APERCU_AVIS=x.png cargo test -p
  lkatta-android segment`.
  Section Code de l'app (bloc A2) : `Discussion::cote` / `cible_code` / `ordinateur_code`,
  `basculer_cote` rouvre le dernier fil de la section ; la question part avec `"cote": "code"`
  et `"dossier"` (chemin de l'ordinateur, forme vérifiée par `chemin_projet`, existence par
  `dossier_demande` dans src/liaison.rs). Rien ne s'exécute sur la tablette. Essai réel : profil
  d'essai avec le moteur intégré désactivé (`[[moteur]] url = "integre"`, `actif = false`) et un
  seul moteur Ollama ; ne jamais accepter une écriture hors du dossier d'essai (HOME reste le
  vrai). Pendant qu'une autre session publie depuis `~/GitHub/L-Katta-publication`, ne pas y
  toucher.
  Veille (bloc A3) : `veille` sur un canal (src/liaison.rs `servir_veille`, `sonner` à chaque
  dépôt dans `BOITE` ou dans les colis ; colis d'un autre processus relus toutes les 10 s) ;
  côté tablette `liaison::veille` (attente, appelée par `Releve.java` via `Natif.veille`) et un
  fil `veiller_sur` par ordinateur (`lkatta_coeur::distant::veiller`). Le canal ne porte que
  `signal` et `battement` : le contenu passe toujours par `releve` / `colis`. Mesure : temps
  par fil dans `/proc/<pid>/task/*/stat` de l'émulateur, réseau par `dumpsys batterystats`
  (après `--reset` et `dumpsys battery unplug`, puis `dumpsys battery reset`). Sans maki au
  bord, Android gèle l'app en arrière-plan (`isFrozen` dans `dumpsys activity processes`).
  Notifications de l'appareil (bloc A4) : `Ecoute.java` (NotificationListenerService, démarre
  Rust par `Hote.Outils.initialiser`) → `Natif.notification` → `apps/lkatta-android/src/ecoute.rs`
  (tri du cœur, urgent dans `avis`, `tour` = point régulier appelé par `Natif_releve`) ; accès
  lu par `Hote.Outils.ecoute` (`enabled_notification_listeners`), page par `Sortie::PageNotifs`.
  Jamais de contenu vers un modèle ni un ordinateur. Essai : accorder l'accès par la page
  d'Android (Réglages › Toi › Autoriser…) ou `cmd notification allow_listener
  io.github.raantss18.lkatta/.Ecoute`, puis `cmd notification post -t titre tag texte`.
  Fils rangés (A6) : colonne des fils (`Vue::colonne_fils`, `draw_colonne`, tablette seulement),
  ligne d'état (`Vue::statut`, `Discussion::bref` / `info` : jamais d'`Entry::Info` passagère
  dans le fil), réponses en arrière-plan (`EnFond` ; changer de fil appelle `detacher`, jamais
  `arreter` ; « Arrêter » passe par `demandes::arreter_numero`, qui laisse les autres fils).
  Code sur les fichiers de la tablette (A5) : `apps/lkatta-android/src/fichiers.rs` (outils limités
  au dossier du projet, `dans_projet` résout les liens ; changement = accord + copie dans
  `anciennes/`), `Dossier.java` (accès à tous les fichiers puis sélecteur → `Natif.dossier`),
  `Discussion::code_ici` / `ici_code` / `dossier_choisi`. Un projet de la tablette commence par
  `/storage/` ou `/sdcard` (`fichiers::est_local`) ; jamais la racine d'un stockage ni
  `Android/data`. Essai réel : l'app n'a pas de réglage de moteur ; une construction de test
  avec `android:debuggable="true"` (manifeste remis aussitôt) permet `run-as` pour poser un
  `config.toml` avec un `[[moteur]]` Ollama `http://10.0.2.2:11434/v1` ; reconstruire l'APK ensuite.
- Colibrì (F8c) : crates/lkatta-coeur/src/colibri.rs (`installe`, `demarrer` = `coli serve` seul,
  `arreter` = `coli stop`, `env_maison` : HOME et XDG dans `<données>/colibri/home`) ; installation
  sur un clic par `local::installer_colibri`. Jamais `coli web` ni `coli start` : ils ouvrent le
  navigateur (l'app ChatGPT s'est ouverte pendant un essai). Essai : profil d'essai
  (XDG_DATA_HOME…), dépôt et modèle recopiés dans `<données>/colibri/{src,modeles}` pour ne pas
  retélécharger ; arrêter ensuite (`coli stop` dans ce profil).
